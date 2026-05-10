use std::sync::Arc;

use tonic::{Request, Response, Status};

use herd_proto::project_service_server::ProjectService;
use herd_proto::{
    AddCheckoutRequest, CreateProjectRequest, DeleteProjectRequest, GetProjectRequest,
    ListProjectsRequest, ListProjectsResponse, Project,
};

use super::convert::project_row_to_proto;
use super::state::AppState;

pub struct ProjectServiceImpl {
    state: Arc<AppState>,
}

impl ProjectServiceImpl {
    pub fn new(state: Arc<AppState>) -> Self {
        Self { state }
    }
}

#[tonic::async_trait]
impl ProjectService for ProjectServiceImpl {
    async fn list_projects(
        &self,
        _request: Request<ListProjectsRequest>,
    ) -> Result<Response<ListProjectsResponse>, Status> {
        let rows = self
            .state
            .db
            .list_projects()
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        let projects: Vec<Project> = rows.into_iter().map(project_row_to_proto).collect();
        Ok(Response::new(ListProjectsResponse { projects }))
    }

    async fn get_project(
        &self,
        request: Request<GetProjectRequest>,
    ) -> Result<Response<Project>, Status> {
        let id = &request.get_ref().id;
        if id.is_empty() {
            return Err(Status::invalid_argument("id is required"));
        }

        let row = self
            .state
            .db
            .get_project(id)
            .map_err(|e| Status::internal(format!("db error: {e}")))?
            .ok_or_else(|| Status::not_found(format!("project {id} not found")))?;

        Ok(Response::new(project_row_to_proto(row)))
    }

    async fn create_project(
        &self,
        request: Request<CreateProjectRequest>,
    ) -> Result<Response<Project>, Status> {
        let req = request.into_inner();
        if req.name.is_empty() {
            return Err(Status::invalid_argument("name is required"));
        }

        let row = self
            .state
            .db
            .create_project(
                &req.name,
                &req.repo_path,
                &req.description,
                &req.remote_url,
                &req.checkouts,
                &req.main_branch,
            )
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        Ok(Response::new(project_row_to_proto(row)))
    }

    async fn delete_project(
        &self,
        request: Request<DeleteProjectRequest>,
    ) -> Result<Response<()>, Status> {
        let id = &request.get_ref().id;
        if id.is_empty() {
            return Err(Status::invalid_argument("id is required"));
        }

        let deleted = self
            .state
            .db
            .delete_project(id)
            .map_err(|e| Status::internal(format!("db error: {e}")))?;

        if !deleted {
            return Err(Status::not_found(format!("project {id} not found")));
        }

        Ok(Response::new(()))
    }

    async fn add_checkout(
        &self,
        request: Request<AddCheckoutRequest>,
    ) -> Result<Response<Project>, Status> {
        let req = request.into_inner();
        if req.project_id.is_empty() {
            return Err(Status::invalid_argument("project_id is required"));
        }
        if req.checkout_path.is_empty() {
            return Err(Status::invalid_argument("checkout_path is required"));
        }

        let row = self
            .state
            .db
            .add_project_checkout(&req.project_id, &req.checkout_path)
            .map_err(|e| {
                if e.to_string().contains("not found") || e.to_string().contains("NotFound") {
                    Status::not_found(format!("project {} not found", req.project_id))
                } else {
                    Status::internal(format!("db error: {e}"))
                }
            })?;

        Ok(Response::new(project_row_to_proto(row)))
    }
}
