//! gRPC server implementation.

pub mod agent;
pub mod convert;
pub mod daemon;
pub mod helpers;
pub mod project;
pub mod server;
pub mod state;
pub mod task;
mod task_crud;
mod task_lifecycle;

pub use server::run_server;
pub use state::AppState;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod integration_tests;

#[cfg(all(test, feature = "e2e-tests"))]
mod e2e_tests;

