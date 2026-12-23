//! Binary entrypoint for `taskhud-mcp` — local stdio MCP server for TaskHUD.

use std::io;
use std::process::ExitCode;

use taskhud_core::paths::open_default_database;
use taskhud_mcp::serve_stdio;

fn run() -> Result<(), String> {
    let (mut conn, _data_dir) =
        open_default_database().map_err(|err| format!("Failed to open TaskHUD database: {err}"))?;

    let stdin = io::stdin();
    let stdout = io::stdout();
    let reader = stdin.lock();
    let writer = stdout.lock();

    if let Err(err) = serve_stdio(reader, writer, &mut conn) {
        if err.kind() == io::ErrorKind::BrokenPipe {
            return Ok(());
        }
        return Err(format!("MCP stdio server error: {err}"));
    }

    Ok(())
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("taskhud-mcp error: {message}");
            ExitCode::FAILURE
        }
    }
}
