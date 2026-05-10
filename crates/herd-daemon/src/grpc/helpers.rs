use herd_core::error::{DatabaseError, HerdError};
use tonic::Status;

/// Validate that a string field is non-empty, returning InvalidArgument if not.
pub fn require_field(value: &str, field_name: &str) -> Result<(), Status> {
    if value.is_empty() {
        Err(Status::invalid_argument(format!(
            "{field_name} is required"
        )))
    } else {
        Ok(())
    }
}

/// Map a database error to a gRPC internal error with logging.
pub fn map_db_err<E: std::fmt::Display>(context: &str) -> impl FnOnce(E) -> Status + '_ {
    move |e| {
        tracing::error!("{context}: {e}");
        Status::internal(format!("{context}: {e}"))
    }
}

/// Unwrap an Option or return NotFound.
pub fn ok_or_not_found<T>(opt: Option<T>, entity: &str, id: &str) -> Result<T, Status> {
    opt.ok_or_else(|| Status::not_found(format!("{entity} '{id}' not found")))
}

/// Map a `HerdError` to a gRPC `Status`, using `NotFound` for database not-found
/// errors and `Internal` for everything else.
pub fn map_db_err_with_not_found(e: HerdError) -> Status {
    match &e {
        HerdError::Database(DatabaseError::NotFound { entity, id }) => {
            Status::not_found(format!("{entity} '{id}' not found"))
        }
        _ => {
            tracing::error!("db error: {e}");
            Status::internal(format!("db error: {e}"))
        }
    }
}
