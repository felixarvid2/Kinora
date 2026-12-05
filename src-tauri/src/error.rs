use serde::Serialize;

/// Error returned to the frontend. Serialises to `{ kind, message }`.
#[derive(Debug, thiserror::Error, Serialize)]
#[serde(tag = "kind", content = "message", rename_all = "snake_case")]
pub enum CommandError {
    #[error("{0}")]
    NotFound(String),
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Playback(String),
    #[error("{0}")]
    Internal(String),
}

pub type CommandResult<T> = Result<T, CommandError>;

impl From<kinora_db::DbError> for CommandError {
    fn from(e: kinora_db::DbError) -> Self {
        use kinora_db::DbError;
        match e {
            DbError::NotFound { .. } => Self::NotFound(e.to_string()),
            DbError::Invalid(_) | DbError::Settings(_) => Self::Invalid(e.to_string()),
            other => {
                tracing::error!(error = %other, "database error");
                Self::Internal(other.to_string())
            }
        }
    }
}

impl From<kinora_core::Error> for CommandError {
    fn from(e: kinora_core::Error) -> Self {
        match e {
            kinora_core::Error::InvalidSettings(_) => Self::Invalid(e.to_string()),
            other => Self::Internal(other.to_string()),
        }
    }
}
