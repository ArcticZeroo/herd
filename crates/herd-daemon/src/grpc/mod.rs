//! gRPC server implementation.

pub mod agent;
pub mod convert;
pub mod daemon;
pub mod project;
pub mod server;
pub mod state;
pub mod task;

pub use server::run_server;
pub use state::AppState;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod integration_tests;

