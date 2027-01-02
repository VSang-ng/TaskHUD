use std::io::{self, Write};
use std::process::ExitCode;

use taskhud_core::error::AppError;
use taskhud_core::paths::open_default_database;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = taskhud_cli::wants_json(&args);

    if let Some(meta_output) = taskhud_cli::try_handle_meta_args(&args) {
        if let Err(err) = write_stdout_line(&meta_output) {
            let io_err = AppError::DbError(format!("Failed to write output: {err}"));
            print_error_to_stderr(&io_err, json_mode);
            return exit_code_for_error(&io_err);
        }
        return ExitCode::SUCCESS;
    }

    let (mut conn, _data_dir) = match open_default_database() {
        Ok(opened) => opened,
        Err(err) => {
            print_error(&err, json_mode);
            return exit_code_for_error(&err);
        }
    };

    match taskhud_cli::run_with_conn(&mut conn, &args) {
        Ok(output) => {
            if !output.is_empty() {
                if let Err(err) = write_stdout_line(&output) {
                    let io_err = AppError::DbError(format!("Failed to write output: {err}"));
                    print_error_to_stderr(&io_err, json_mode);
                    return exit_code_for_error(&io_err);
                }
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            print_error(&err, json_mode);
            exit_code_for_error(&err)
        }
    }
}

fn write_stdout_line(text: &str) -> io::Result<()> {
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    match writeln!(handle, "{text}").and_then(|()| handle.flush()) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(err) => Err(err),
    }
}

fn print_error(err: &AppError, json_mode: bool) {
    if json_mode {
        if let Ok(serialized) = serde_json::to_string_pretty(err) {
            if write_stdout_line(&serialized).is_ok() {
                return;
            }
        }
    }
    print_error_to_stderr(err, json_mode);
}

fn print_error_to_stderr(err: &AppError, json_mode: bool) {
    let stderr = io::stderr();
    let mut handle = stderr.lock();
    if json_mode {
        match serde_json::to_string_pretty(err) {
            Ok(serialized) => {
                let _ = writeln!(handle, "{serialized}");
            }
            Err(_) => {
                let _ = writeln!(handle, "Error: {err}");
            }
        }
    } else {
        let _ = writeln!(handle, "Error: {err}");
    }
}

fn exit_code_for_error(err: &AppError) -> ExitCode {
    match err {
        AppError::ValidationError(_) => ExitCode::from(2),
        AppError::NotFound(_) => ExitCode::from(3),
        AppError::DbError(_) | AppError::WindowError(_) | AppError::ShortcutConflict(_) => {
            ExitCode::from(4)
        }
    }
}
