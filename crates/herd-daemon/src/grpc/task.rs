use std::sync::Arc;

use tonic::{Request, Response, Status};

use herd_proto::task_service_server::TaskService;
use herd_proto::{
    CompleteTaskRequest, CreateTaskRequest, DeleteTaskRequest, GetTaskRequest, ListTasksRequest,
    ListTasksResponse, PauseTaskRequest, SearchTasksRequest, SearchTasksResponse, StartTaskRequest,
    Task,
};

use super::convert::{proto_status_to_str, task_row_to_proto};
use super::state::AppState;

pub struct TaskServiceImpl {
    state: Arc<AppState>,
}

impl TaskServiceImpl {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Helper: get a task from the DB or return NotFound.
    fn get_task_or_not_found(&self, id: &str) -> Result<crate::db::TaskRow, Status> {
        if id.is_empty() {
            return Err(Status::invalid_argument("id is required"));
        }
        self.state
            .db
            .get_task(id)
            .map_err(|e| Status::internal(format!("db error: {e}")))?
            .ok_or_else(|| Status::not_found(format!("task {id} not found")))
    }

    /// Enrich a task row with agent status from ProcessManager if available.
    fn enrich_task(&self, row: crate::db::TaskRow) -> Task {
        let agent = self.state.process_manager.get_status(&row.id).map(|_status| {
            // Get full ManagedProcess info
            let processes = self.state.process_manager.list_processes();
            let mp_status = processes.iter().find(|(tid, _)| tid == &row.id);
            herd_proto::AgentStatus {
                agent_id: row.id.clone(),
                task_id: row.id.clone(),
                process_status: mp_status
                    .map(|(_, s)| super::convert::process_status_to_proto(*s))
                    .unwrap_or(0),
                pid: 0,
                restart_count: 0,
                started_at: None,
                exit_code: None,
                client_attached: false,
            }
        });
        task_row_to_proto(row, agent)
    }
}

#[tonic::async_trait]
impl TaskService for TaskServiceImpl {
    async fn list_tasks(
        &self,
        request: Request<ListTasksRequest>,
    ) -> Result<Response<ListTasksResponse>, Status> {
        let req = request.into_inner();
        let project_id = req.project_id.as_deref();

        let status_strings: Vec<&str> = req.statuses.iter().map(|s| proto_status_to_str(*s)).collect();
        let statuses = if status_strings.is_empty() {
            None
        } else {
            Some(status_strings.as_slice())
        };

        let rows = self
            .state
            .db
            .list_tasks(project_id, statuses)
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        let tasks: Vec<Task> = rows.into_iter().map(|r| self.enrich_task(r)).collect();
        Ok(Response::new(ListTasksResponse { tasks }))
    }

    async fn get_task(
        &self,
        request: Request<GetTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let row = self.get_task_or_not_found(&request.get_ref().id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    async fn create_task(
        &self,
        request: Request<CreateTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let req = request.into_inner();
        if req.title.is_empty() {
            return Err(Status::invalid_argument("title is required"));
        }

        let branch = if req.branch.is_empty() {
            None
        } else {
            Some(req.branch.as_str())
        };

        let row = self
            .state
            .db
            .create_task(&req.project_id, &req.title, &req.description, branch)
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        // Set worktree_path if provided (e.g., for adopted sessions)
        if !req.worktree_path.is_empty() {
            let _ = self.state.db.set_task_worktree_path(&row.id, &req.worktree_path);
        }

        // Set agent session ID if provided (for resumption of adopted sessions)
        if !req.agent_session_id.is_empty() {
            let _ = self.state.db.update_agent_session_id(&row.id, &req.agent_session_id);
        }

        // Re-fetch to get updated worktree_path
        let row = self.get_task_or_not_found(&row.id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    async fn start_task(
        &self,
        request: Request<StartTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let row = self.get_task_or_not_found(id)?;

        // Check if this task has an agent session ID for resumption
        let session_id = self
            .state
            .db
            .get_agent_session_id(id)
            .ok()
            .flatten();

        if let Some(ref _sid) = session_id {
            tracing::info!(task_id = %id, "task has agent session ID, will resume on next agent spawn");
        }

        // Update DB status to active
        self.state
            .db
            .update_task_status(id, "active")
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        // Spawn agent if not already running
        if self.state.process_manager.get_status(id).is_none() {
            if let Some(ref wt_path) = row.worktree_path {
                // Resolve project config to get agent command, working_dir, etc.
                let project_row = self.state.db.get_project(&row.project_id)
                    .map_err(|e| Status::internal(format!("db error: {e}")))?;
                if let Some(project_row) = project_row {
                    if let Some(resolved) = self.state.config.resolve_project(&project_row.name) {
                        let worktree = std::path::Path::new(wt_path);
                        match self.state.process_manager.spawn_agent(
                            id,
                            &resolved,
                            worktree,
                            None,
                            session_id.as_deref(),
                        ).await {
                            Ok(mp) => {
                                tracing::info!(task_id = %id, pid = mp.pid, "agent spawned for task");
                            }
                            Err(e) => {
                                tracing::warn!(task_id = %id, error = %e, "failed to spawn agent");
                                // Don't fail the RPC — task is active, agent just didn't start
                            }
                        }
                    } else {
                        tracing::warn!(task_id = %id, project = %project_row.name, "no resolved config for project, cannot spawn agent");
                    }
                }
            } else {
                tracing::warn!(task_id = %id, "task has no worktree_path, cannot spawn agent");
            }
        }

        let row = self.get_task_or_not_found(id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    async fn pause_task(
        &self,
        request: Request<PauseTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let _row = self.get_task_or_not_found(id)?;

        // Stop agent if running
        if self.state.process_manager.get_status(id).is_some() {
            let _ = self.state.process_manager.stop_agent(id, false).await;
        }

        self.state
            .db
            .update_task_status(id, "paused")
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        let row = self.get_task_or_not_found(id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    async fn complete_task(
        &self,
        request: Request<CompleteTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let id = &request.get_ref().id;
        let _row = self.get_task_or_not_found(id)?;

        // Stop agent if running
        if self.state.process_manager.get_status(id).is_some() {
            let _ = self.state.process_manager.stop_agent(id, false).await;
        }

        self.state
            .db
            .update_task_status(id, "done")
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        // Trigger cleanup check asynchronously — fire and forget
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

    async fn delete_task(
        &self,
        request: Request<DeleteTaskRequest>,
    ) -> Result<Response<()>, Status> {
        let req = request.into_inner();
        if req.id.is_empty() {
            return Err(Status::invalid_argument("id is required"));
        }

        // Stop agent if running
        if self.state.process_manager.get_status(&req.id).is_some() {
            let _ = self.state.process_manager.stop_agent(&req.id, req.force).await;
        }

        let deleted = self
            .state
            .db
            .delete_task(&req.id)
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        if !deleted {
            return Err(Status::not_found(format!("task {} not found", req.id)));
        }

        Ok(Response::new(()))
    }

    async fn search_tasks(
        &self,
        request: Request<SearchTasksRequest>,
    ) -> Result<Response<SearchTasksResponse>, Status> {
        let req = request.into_inner();
        if req.query.is_empty() {
            return Err(Status::invalid_argument("query is required"));
        }

        let limit = if req.limit == 0 { 50 } else { req.limit as i64 };

        let rows = self
            .state
            .db
            .search_tasks(&req.query, limit)
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        let tasks: Vec<Task> = rows.into_iter().map(|r| self.enrich_task(r)).collect();
        Ok(Response::new(SearchTasksResponse { tasks }))
    }
}
