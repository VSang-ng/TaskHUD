pub use taskhud_core::error::*;

/// Converts a `tauri::Error` into `AppError::WindowError` without violating orphan rules.
pub fn from_tauri(err: tauri::Error) -> AppError {
    AppError::WindowError(err.to_string())
}

/// Extension trait for mapping `Result<T, tauri::Error>` into `AppResult<T>`.
pub trait TauriResultExt<T> {
    fn map_tauri_err(self) -> AppResult<T>;
}

impl<T> TauriResultExt<T> for Result<T, tauri::Error> {
    fn map_tauri_err(self) -> AppResult<T> {
        self.map_err(from_tauri)
    }
}
