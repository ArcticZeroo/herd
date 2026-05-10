use std::sync::Arc;

use tonic::{Request, Response, Status};

use herd_proto::task_service_server::TaskService;
use herd_proto::{
    CompleteTaskRequest, CreateTaskRequest, DeleteTaskRequest, GetTaskRequest, ListTasksRequest,
    ListTasksResponse, PauseTaskRequest, SearchTasksRequest, SearchTasksResponse, StartTaskRequest,
    Task,
};

use super::helpers::{map_db_err, ok_or_not_found, require_field};
use super::state::AppState;

pub struct TaskServiceImpl {
    pub(crate) state: Arc<AppState>,
}

impl TaskServiceImpl {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }

    /// Helper: get a task from the DB or return NotFound.
    pub(crate) fn get_task_or_not_found(&self, id: &str) -> Result<crate::db::TaskRow, Status> {
        require_field(id, "id")?;
        let opt = self
            .state
            .db
            .get_task(id)
            .map_err(map_db_err("get task"))?;
        ok_or_not_found(opt, "task", id)
    }
}

/// Thin `TaskService` impl that delegates to submodules (`task_crud`, `task_lifecycle`).
#[tonic::async_trait]
impl TaskService for TaskServiceImpl {
    async fn list_tasks(
        &self,
        request: Request<ListTasksRequest>,
    ) -> Result<Response<ListTasksResponse>, Status> {
        self.handle_list_tasks(request).await
    }

    async fn get_task(
        &self,
        request: Request<GetTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        self.handle_get_task(request).await
    }

    async fn create_task(
        &self,
        request: Request<CreateTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        self.handle_create_task(request).await
    }

    async fn start_task(
        &self,
        request: Request<StartTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        self.handle_start_task(request).await
    }

    async fn pause_task(
        &self,
        request: Request<PauseTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        self.handle_pause_task(request).await
    }

    async fn complete_task(
        &self,
        request: Request<CompleteTaskRequest>,
    ) -> Result<Response<Task>, Status> {
        self.handle_complete_task(request).await
    }

    async fn delete_task(
        &self,
        request: Request<DeleteTaskRequest>,
    ) -> Result<Response<()>, Status> {
        self.handle_delete_task(request).await
    }

    async fn search_tasks(
        &self,
        request: Request<SearchTasksRequest>,
    ) -> Result<Response<SearchTasksResponse>, Status> {
        self.handle_search_tasks(request).await
    }
}
