use tonic::{Request, Response, Status};

use herd_proto::{
    CreateTaskRequest, DeleteTaskRequest, GetTaskRequest, ListTasksRequest, ListTasksResponse,
    SearchTasksRequest, SearchTasksResponse, Task,
};

use super::convert::proto_status_to_str;
use super::helpers::{map_db_err, require_field};
use super::task::TaskServiceImpl;

impl TaskServiceImpl {
    pub(crate) async fn handle_list_tasks(
        &self,
        request: Request<ListTasksRequest>,
    ) -> Result<Response<ListTasksResponse>, Status> {
        let req = request.into_inner();
        let project_id = req.project_id.as_deref();

        let status_strings: Vec<&str> = req
            .statuses
            .iter()
            .map(|s| proto_status_to_str(*s))
            .collect();
        let statuses = if status_strings.is_empty() {
            None
        } else {
            Some(status_strings.as_slice())
        };

        let rows = self
            .state
            .db
            .list_tasks(project_id, statuses)
            .map_err(map_db_err("list tasks"))?;

        let tasks: Vec<Task> = rows.into_iter().map(|r| self.enrich_task(r)).collect();
        Ok(Response::new(ListTasksResponse { tasks }))
    }

    pub(crate) async fn handle_get_task(
        &self,
        request: Request<GetTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let row = self.get_task_or_not_found(&request.get_ref().id)?;
        Ok(Response::new(self.enrich_task(row)))
    }

    pub(crate) async fn handle_create_task(
        &self,
        request: Request<CreateTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        let req = request.into_inner();
        require_field(&req.title, "title")?;

        let branch = if req.branch.is_empty() {
            None
        } else {
            Some(req.branch.as_str())
        };

        let row = self
            .state
            .db
            .create_task(&req.project_id, &req.title, &req.description, branch)
            .map_err(map_db_err("create task"))?;

        // If caller already has a worktree path (e.g. adopt flow), store it
        if !req.worktree_path.is_empty() {
            self.state
                .db
                .set_task_worktree_path(&row.id, &req.worktree_path)
                .map_err(map_db_err("set worktree path"))?;
        }

        if !req.agent_session_id.is_empty() {
            self.state
                .db
                .update_agent_session_id(&row.id, &req.agent_session_id)
                .map_err(map_db_err("set agent session id"))?;
        }

        // Full lifecycle: provision worktree (if needed) → spawn agent
        let (final_row, status_message) = self.launch_task(&row.id).await?;
        Ok(Response::new(self.enrich_task_with_message(final_row, status_message)))
    }

    pub(crate) async fn handle_delete_task(
        &self,
        request: Request<DeleteTaskRequest>,
    ) -> Result<Response<()>, Status> {
        let req = request.into_inner();
        require_field(&req.id, "id")?;

        // Stop agent if running
        if self.state.process_manager.get_status(&req.id).is_some() {
            if let Err(e) = self.state.process_manager.stop_agent(&req.id, req.force).await {
                tracing::warn!(task_id = %req.id, error = %e, "failed to stop agent during delete");
            }
        }

        let deleted = self
            .state
            .db
            .delete_task(&req.id)
            .map_err(map_db_err("delete task"))?;

        if !deleted {
            return Err(Status::not_found(format!("task {} not found", req.id)));
        }

        Ok(Response::new(()))
    }

    pub(crate) async fn handle_search_tasks(
        &self,
        request: Request<SearchTasksRequest>,
    ) -> Result<Response<SearchTasksResponse>, Status> {
        let req = request.into_inner();
        require_field(&req.query, "query")?;

        let limit = if req.limit == 0 { 50 } else { req.limit as i64 };

        let rows = self
            .state
            .db
            .search_tasks(&req.query, limit)
            .map_err(map_db_err("search tasks"))?;

        let tasks: Vec<Task> = rows.into_iter().map(|r| self.enrich_task(r)).collect();
        Ok(Response::new(SearchTasksResponse { tasks }))
    }
}
