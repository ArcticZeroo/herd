use std::path::PathBuf;

use tonic::{Request, Response, Status};

use herd_proto::{CompleteTaskRequest, PauseTaskRequest, StartTaskRequest, Task};

use herd_core::config::ResolvedProjectConfig;

use super::convert::process_status_to_proto;
use super::helpers::map_db_err;
use super::task::TaskServiceImpl;

use crate::agent::process::ProcessStatus;
use crate::db::TaskRow;
use crate::worktree::git::Git;

impl TaskServiceImpl {
    // ── Full lifecycle: provision worktree → spawn agent ─────────────

    /// Provision a worktree + spawn agent for a newly-created task.
    /// Called from `handle_create_task` after the DB row exists.
    /// On success the task is "active" with a running agent.
    /// On failure the task is still "active" but has a status_message explaining why.
    pub(crate) async fn launch_task(
        &self,
        task_id: &str,
    ) -> Result<(TaskRow, String), Status> {
        let row = self.get_task_or_not_found(task_id)?;
        let mut status_message = String::new();

        // Resolve project config
        let project_row = self
            .state
            .db
            .get_project(&row.project_id)
            .map_err(map_db_err("get project"))?;
        let project_row = match project_row {
            Some(p) => p,
            None => {
                status_message = "Project not found in database".to_string();
                tracing::warn!(task_id = %task_id, "cannot launch: project not found");
                self.state.db.update_task_status(task_id, "failed").ok();
                self.persist_status_message(task_id, &status_message);
                let row = self.get_task_or_not_found(task_id)?;
                return Ok((row, status_message));
            }
        };
        let resolved = match self.state.config.resolve_project(&project_row.name) {
            Some(r) => r,
            None => {
                status_message = format!(
                    "No agent config found for project '{}'. Add a [[projects]] entry with name = \"{}\" to your herd config.",
                    project_row.name, project_row.name
                );
                tracing::warn!(task_id = %task_id, project = %project_row.name, "cannot launch: no config");
                self.state.db.update_task_status(task_id, "failed").ok();
                self.persist_status_message(task_id, &status_message);
                let row = self.get_task_or_not_found(task_id)?;
                return Ok((row, status_message));
            }
        };

        // Determine worktree path — provision one if missing
        let worktree_path = if let Some(ref existing) = row.worktree_path {
            PathBuf::from(existing)
        } else {
            match self.provision_worktree(&row, &project_row, &resolved).await {
                Ok(path) => path,
                Err(msg) => {
                    status_message = format!("Worktree provisioning failed: {msg}");
                    tracing::warn!(task_id = %task_id, reason = %status_message, "worktree provisioning failed");
                    self.state.db.update_task_status(task_id, "failed").ok();
                    self.persist_status_message(task_id, &status_message);
                    let row = self.get_task_or_not_found(task_id)?;
                    return Ok((row, status_message));
                }
            }
        };

        // Mark active
        self.state
            .db
            .update_task_status(task_id, "active")
            .map_err(map_db_err("update task status"))?;

        // Check for an existing session to resume
        let session_id = self.state.db.get_agent_session_id(task_id).ok().flatten();
        if session_id.is_some() {
            tracing::info!(task_id = %task_id, "task has agent session ID, will resume");
        }

        // Spawn agent
        let initial_prompt = if !row.description.is_empty() {
            Some(row.description.as_str())
        } else {
            None
        };
        // Spawn agent if not already running
        let process_running = matches!(
            self.state.process_manager.get_status(task_id),
            Some(ProcessStatus::Running)
        );
        if !process_running {
            match self
                .state
                .process_manager
                .spawn_agent(task_id, &resolved, &worktree_path, initial_prompt, session_id.as_deref())
                .await
            {
                Ok(mp) => {
                    tracing::info!(task_id = %task_id, pid = mp.pid, "agent spawned");
                    // Clear any previous failure message on success
                    self.persist_status_message(task_id, "");
                }
                Err(e) => {
                    status_message = format!("Agent spawn failed: {e}");
                    tracing::warn!(task_id = %task_id, error = %e, "failed to spawn agent");
                    self.state.db.update_task_status(task_id, "failed").ok();
                    self.persist_status_message(task_id, &status_message);
                }
            }
        } else {
            // Agent already running — clear any stale message
            self.persist_status_message(task_id, "");
        }

        let row = self.get_task_or_not_found(task_id)?;
        Ok((row, status_message))
    }

    /// Provision a git worktree for a task that doesn't have one yet.
    /// Picks a git root from the project's registered roots, fetches, creates worktree,
    /// runs setup commands, and updates the DB with the worktree path.
    async fn provision_worktree(
        &self,
        row: &TaskRow,
        project_row: &crate::db::ProjectRow,
        resolved: &ResolvedProjectConfig,
    ) -> Result<PathBuf, String> {
        let branch = row.branch.as_deref().unwrap_or("main");

        // Pick a git root from the project's registered roots
        let git_root = self.select_git_root(project_row, resolved).await?;

        tracing::info!(
            task_id = %row.id,
            git_root = %git_root.display(),
            branch = %branch,
            "provisioning worktree"
        );

        // Fetch latest
        if let Err(e) = Git::fetch_all(&git_root).await {
            tracing::warn!(error = %e, "fetch failed; proceeding with local state");
        }

        // Compute worktree path
        let worktree_path = Git::worktree_path(&git_root, branch);

        // Create the worktree
        if let Some(ref custom_cmd) = resolved.worktree_create_command {
            Git::worktree_add_custom(&git_root, &worktree_path, branch, custom_cmd)
                .await
                .map_err(|e| format!("Custom worktree create failed: {e}"))?;
        } else {
            let base = &resolved.main_branch;
            Git::worktree_add(&git_root, &worktree_path, branch, base)
                .await
                .map_err(|e| format!("Worktree create failed: {e}"))?;
        }

        tracing::info!(
            task_id = %row.id,
            path = %worktree_path.display(),
            "worktree created"
        );

        // Run setup commands
        if let Err(e) = self.run_setup_commands(&worktree_path, resolved).await {
            tracing::warn!(task_id = %row.id, error = %e, "setup commands failed (continuing)");
        }

        // Persist worktree path to DB
        let path_str = worktree_path.to_string_lossy().to_string();
        self.state
            .db
            .set_task_worktree_path(&row.id, &path_str)
            .map_err(|e| format!("Failed to save worktree path: {e}"))?;

        // Also record in worktrees table
        if let Err(e) = self.state.db.create_worktree(
            &project_row.name,
            Some(row.id.as_str()),
            &path_str,
            branch,
        ) {
            tracing::warn!(error = %e, "failed to persist worktree record to database");
        }

        Ok(worktree_path)
    }

    /// Select a git root for the project. Uses the first registered root that exists,
    /// or auto-clones if none exist and a remote_url is configured.
    async fn select_git_root(
        &self,
        project_row: &crate::db::ProjectRow,
        resolved: &ResolvedProjectConfig,
    ) -> Result<PathBuf, String> {
        // Try registered git roots from DB
        for root in &project_row.git_roots {
            let path = PathBuf::from(root);
            if path.exists() && path.join(".git").exists() {
                return Ok(path);
            }
        }

        // No valid root found — try to auto-clone if remote_url is configured
        if let Some(ref url) = resolved.remote_url {
            let dest = resolved.clone_base_dir.join(&resolved.name);
            if dest.exists() {
                tracing::info!(path = %dest.display(), "directory exists; using as git root");
                return Ok(dest);
            }
            tracing::info!(url = %url, dest = %dest.display(), "auto-cloning repository");
            Git::clone(url, &dest)
                .await
                .map_err(|e| format!("Auto-clone failed: {e}"))?;
            return Ok(dest);
        }

        Err(format!(
            "No git roots found for project '{}' and no remote_url configured for auto-clone",
            project_row.name,
        ))
    }

    /// Run setup commands inside a worktree.
    async fn run_setup_commands(
        &self,
        worktree_path: &PathBuf,
        config: &ResolvedProjectConfig,
    ) -> Result<(), String> {
        for cmd_str in &config.setup_commands {
            tracing::info!(cmd = %cmd_str, path = %worktree_path.display(), "running setup command");

            let cwd = match &config.working_dir {
                Some(rel) => worktree_path.join(rel),
                None => worktree_path.clone(),
            };

            let shell = if cfg!(windows) { "cmd" } else { "sh" };
            let flag = if cfg!(windows) { "/C" } else { "-c" };

            let output = tokio::process::Command::new(shell)
                .args([flag, cmd_str])
                .current_dir(&cwd)
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::piped())
                .spawn()
                .map_err(|e| format!("Setup command failed to start: {e}"))?
                .wait_with_output()
                .await
                .map_err(|e| format!("Setup command failed: {e}"))?;

            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                return Err(format!("Setup command '{cmd_str}' failed: {stderr}"));
            }
        }
        Ok(())
    }

    // ── RPC handlers ────────────────────────────────────────────────

    /// StartTask resumes a paused/recovered task. It assumes a worktree already
    /// exists (from a previous launch), and re-spawns the agent.
    pub(crate) async fn handle_start_task(
        &self,
        request: Request<StartTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let (row, status_message) = self.launch_task(id).await?;
        Ok(Response::new(self.enrich_task_with_message(row, status_message)))
    }

    pub(crate) async fn handle_pause_task(
        &self,
        request: Request<PauseTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let _row = self.get_task_or_not_found(id)?;

        // Stop agent if running
        if self.state.process_manager.get_status(id).is_some() {
            if let Err(e) = self.state.process_manager.stop_agent(id, false).await {
                tracing::warn!(task_id = %id, error = %e, "failed to stop agent during pause");
            }
        }

        self.state
            .db
            .update_task_status(id, "paused")
            .map_err(map_db_err("update task status"))?;

        let row = self.get_task_or_not_found(id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    pub(crate) async fn handle_complete_task(
        &self,
        request: Request<CompleteTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let _row = self.get_task_or_not_found(id)?;

        // Stop agent if running
        if self.state.process_manager.get_status(id).is_some() {
            if let Err(e) = self.state.process_manager.stop_agent(id, false).await {
                tracing::warn!(task_id = %id, error = %e, "failed to stop agent during complete");
            }
        }

        self.state
            .db
            .update_task_status(id, "done")
            .map_err(map_db_err("update task status"))?;

        // Log cleanup info
        let task_row = self.get_task_or_not_found(id)?;
        if let Some(ref branch) = task_row.branch {
            tracing::info!(
                task_id = %id,
                branch = %branch,
                "task completed; cleanup can be triggered via merge detector"
            );
        }

        let row = self.get_task_or_not_found(id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    // ── Enrichment helpers ──────────────────────────────────────────

    /// Enrich a task row with agent status from ProcessManager if available.
    pub(crate) fn enrich_task(&self, row: TaskRow) -> herd_proto::Task {
        self.enrich_task_with_message(row, String::new())
    }

    /// Enrich a task row with agent status and an explicit status message.
    pub(crate) fn enrich_task_with_message(
        &self,
        row: TaskRow,
        explicit_message: String,
    ) -> herd_proto::Task {
        let processes = self.state.process_manager.list_processes();
        let has_agent = processes.iter().any(|(tid, _)| tid == &row.id);
        let agent = processes
            .iter()
            .find(|(tid, _)| tid == &row.id)
            .map(|(_, status)| herd_proto::AgentStatus {
                agent_id: row.id.clone(),
                task_id: row.id.clone(),
                process_status: process_status_to_proto(*status),
                pid: 0,
                restart_count: 0,
                started_at: None,
                exit_code: None,
                client_attached: false,
            })
            .or_else(|| {
                // No running process, but if the task has a session ID the agent
                // ran previously — show "stopped" instead of "not started".
                if row.agent_session_id.is_some() {
                    Some(herd_proto::AgentStatus {
                        agent_id: row.id.clone(),
                        task_id: row.id.clone(),
                        process_status: herd_proto::AgentProcessStatus::Stopped as i32,
                        pid: 0,
                        restart_count: 0,
                        started_at: None,
                        exit_code: None,
                        client_attached: false,
                    })
                } else {
                    None
                }
            });

        // Priority: explicit message (from launch_task) > persisted DB message > computed fallback
        let status_message = if !explicit_message.is_empty() {
            explicit_message
        } else if let Some(ref db_msg) = row.status_message {
            if !db_msg.is_empty() {
                db_msg.clone()
            } else if row.status == "active" && !has_agent {
                "Agent not running — try resuming the task".to_string()
            } else {
                String::new()
            }
        } else if row.status == "active" && !has_agent {
            "Agent not running — try resuming the task".to_string()
        } else {
            String::new()
        };

        super::convert::task_row_to_proto_with_message(row, agent, status_message)
    }

    /// Persist a status message to the DB so it survives dashboard refreshes.
    fn persist_status_message(&self, task_id: &str, message: &str) {
        let msg = if message.is_empty() { None } else { Some(message) };
        if let Err(e) = self.state.db.set_task_status_message(task_id, msg) {
            tracing::warn!(task_id = %task_id, error = %e, "failed to persist status_message");
        }
    }
}
