use std::sync::Arc;

use tonic::{Request, Response, Status};

use herd_proto::project_service_server::ProjectService;
use herd_proto::{
    AddGitRootRequest, CreateProjectRequest, DeleteProjectRequest, GetProjectRequest,
    ListProjectsRequest, ListProjectsResponse, Project,
};

use super::convert::project_row_to_proto;
use super::helpers::{map_db_err, map_db_err_with_not_found, ok_or_not_found, require_field};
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
            .map_err(map_db_err("list projects"))?;

        let projects: Vec<Project> = rows.into_iter().map(project_row_to_proto).collect();
        Ok(Response::new(ListProjectsResponse { projects }))
    }

    async fn get_project(
        &self,
        request: Request<GetProjectRequest>,
    ) -> Result<Response<Project>, Status> {
        let id = &request.get_ref().id;
        require_field(id, "id")?;

        let row = self
            .state
            .db
            .get_project(id)
            .map_err(map_db_err("get project"))?;
        let row = ok_or_not_found(row, "project", id)?;

        Ok(Response::new(project_row_to_proto(row)))
    }

    async fn create_project(
        &self,
        request: Request<CreateProjectRequest>,
    ) -> Result<Response<Project>, Status> {
        let req = request.into_inner();
        require_field(&req.name, "name")?;

        let row = self
            .state
            .db
            .create_project(
                &req.name,
                &req.repo_path,
                &req.description,
                &req.remote_url,
                &req.git_roots,
                &req.main_branch,
            )
            .map_err(map_db_err("create project"))?;

        Ok(Response::new(project_row_to_proto(row)))
    }

    async fn delete_project(
        &self,
        request: Request<DeleteProjectRequest>,
    ) -> Result<Response<()>, Status> {
        let id = &request.get_ref().id;
        require_field(id, "id")?;

        let deleted = self
            .state
            .db
            .delete_project(id)
            .map_err(map_db_err("delete project"))?;

        if !deleted {
            return Err(Status::not_found(format!("project {id} not found")));
        }

        Ok(Response::new(()))
    }

    async fn add_git_root(
        &self,
        request: Request<AddGitRootRequest>,
    ) -> Result<Response<Project>, Status> {
        let req = request.into_inner();
        require_field(&req.project_id, "project_id")?;
        require_field(&req.git_root_path, "git_root_path")?;

        // The DB layer returns DatabaseError::NotFound for missing projects;
        // map_db_err_with_not_found converts that to gRPC NotFound status.
        let row = self
            .state
            .db
            .add_project_git_root(&req.project_id, &req.git_root_path)
            .map_err(map_db_err_with_not_found)?;

        Ok(Response::new(project_row_to_proto(row)))
    }
}
