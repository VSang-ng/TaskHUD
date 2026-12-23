use std::process::ExitCode;

use taskhud_core::error::AppError;
use taskhud_core::paths::open_default_database;

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let json_mode = taskhud_cli::wants_json(&args);

    if let Some(meta_output) = taskhud_cli::try_handle_meta_args(&args) {
        println!("{meta_output}");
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
                println!("{output}");
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            print_error(&err, json_mode);
            exit_code_for_error(&err)
        }
    }
}

fn print_error(err: &AppError, json_mode: bool) {
    if json_mode {
        match serde_json::to_string_pretty(err) {
            Ok(serialized) => eprintln!("{serialized}"),
            Err(_) => eprintln!("Error: {err}"),
        }
    } else {
        eprintln!("Error: {err}");
    }
}

fn exit_code_for_error(err: &AppError) -> ExitCode {
    match err {
        AppError::ValidationError(_) => ExitCode::from(2),
        _ => ExitCode::FAILURE,
    }
}
