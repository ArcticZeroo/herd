use tonic::{Request, Response, Status};

use herd_proto::{CompleteTaskRequest, PauseTaskRequest, StartTaskRequest, Task};

use super::convert::process_status_to_proto;
use super::helpers::map_db_err;
use super::task::TaskServiceImpl;

impl TaskServiceImpl {
    pub(crate) async fn handle_start_task(
        &self,
        request: Request<StartTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let row = self.get_task_or_not_found(id)?;

        // Check if this task has an agent session ID for resumption
        let session_id = self.state.db.get_agent_session_id(id).ok().flatten();

        if let Some(ref _sid) = session_id {
            tracing::info!(task_id = %id, "task has agent session ID, will resume on next agent spawn");
        }

        // Update DB status to active
        self.state
            .db
            .update_task_status(id, "active")
            .map_err(map_db_err("update task status"))?;

        // Spawn agent if not already running
        let mut status_message = String::new();
        if self.state.process_manager.get_status(id).is_none() {
            if let Some(ref wt_path) = row.worktree_path {
                // Resolve project config to get agent command, working_dir, etc.
                let project_row = self
                    .state
                    .db
                    .get_project(&row.project_id)
                    .map_err(map_db_err("get project"))?;
                if let Some(project_row) = project_row {
                    if let Some(resolved) = self.state.config.resolve_project(&project_row.name) {
                        let worktree = std::path::Path::new(wt_path);
                        match self
                            .state
                            .process_manager
                            .spawn_agent(id, &resolved, worktree, None, session_id.as_deref())
                            .await
                        {
                            Ok(mp) => {
                                tracing::info!(task_id = %id, pid = mp.pid, "agent spawned for task");
                            }
                            Err(e) => {
                                status_message = format!("Agent spawn failed: {e}");
                                tracing::warn!(task_id = %id, error = %e, "failed to spawn agent");
                            }
                        }
                    } else {
                        status_message = format!("No agent config found for project '{}'", project_row.name);
                        tracing::warn!(task_id = %id, project = %project_row.name, "no resolved config for project, cannot spawn agent");
                    }
                } else {
                    status_message = "Project not found in database".to_string();
                }
            } else {
                status_message = "No worktree path set — worktree provisioning needed".to_string();
                tracing::warn!(task_id = %id, "task has no worktree_path, cannot spawn agent");
            }
        }

        let row = self.get_task_or_not_found(id)?;
        let processes = self.state.process_manager.list_processes();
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
            });
        Ok(Response::new(super::convert::task_row_to_proto_with_message(row, agent, status_message)))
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

    /// Enrich a task row with agent status from ProcessManager if available.
    /// Uses a single `list_processes()` call to avoid a double lookup.
    pub(crate) fn enrich_task(&self, row: crate::db::TaskRow) -> herd_proto::Task {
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
            });

        // Compute status message for active tasks with no running agent
        let status_message = if row.status == "active" && !has_agent {
            if row.worktree_path.is_none() {
                "No worktree path set — worktree provisioning needed".to_string()
            } else {
                "Agent not running".to_string()
            }
        } else {
            String::new()
        };

        super::convert::task_row_to_proto_with_message(row, agent, status_message)
    }
}
