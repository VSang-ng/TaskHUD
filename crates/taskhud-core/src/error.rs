use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};
use thiserror::Error;

/// Frozen IPC error codes matching `AppErrorCode` in `src/types/hud.ts`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum AppErrorCode {
    ValidationError,
    NotFound,
    DbError,
    WindowError,
    ShortcutConflict,
}

/// Unified backend error type serialized strictly as `{ "code": "...", "message": "..." }`.
#[derive(Debug, Error)]
pub enum AppError {
    #[error("{0}")]
    ValidationError(String),

    #[error("{0}")]
    NotFound(String),

    #[error("{0}")]
    DbError(String),

    #[error("{0}")]
    WindowError(String),

    #[error("{0}")]
    ShortcutConflict(String),
}

impl AppError {
    pub fn code(&self) -> AppErrorCode {
        match self {
            Self::ValidationError(_) => AppErrorCode::ValidationError,
            Self::NotFound(_) => AppErrorCode::NotFound,
            Self::DbError(_) => AppErrorCode::DbError,
            Self::WindowError(_) => AppErrorCode::WindowError,
            Self::ShortcutConflict(_) => AppErrorCode::ShortcutConflict,
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let mut state = serializer.serialize_struct("AppError", 2)?;
        state.serialize_field("code", &self.code())?;
        state.serialize_field("message", &self.to_string())?;
        state.end()
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(err: rusqlite::Error) -> Self {
        match err {
            rusqlite::Error::QueryReturnedNoRows => {
                Self::NotFound("Requested record not found".to_string())
            }
            other => Self::DbError(other.to_string()),
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_error_serializes_strict_code_and_message_contract() {
        let err = AppError::ValidationError("Invalid title".to_string());
        let json = serde_json::to_value(&err).expect("serialize AppError");
        assert_eq!(
            json,
            serde_json::json!({
                "code": "VALIDATION_ERROR",
                "message": "Invalid title"
            })
        );

        let not_found = AppError::from(rusqlite::Error::QueryReturnedNoRows);
        let nf_json = serde_json::to_value(&not_found).expect("serialize NotFound");
        assert_eq!(nf_json["code"], "NOT_FOUND");
    }
}
