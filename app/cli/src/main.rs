//! Hackbook without a window: for the command line, and for AI agents over the Model Context
//! Protocol. Both have the same tools: see `tools.rs`.

mod line;
mod mcp;
mod tools;

use std::process::ExitCode;

fn main() -> ExitCode {
    // The same helper as in the window: it only reads one folder, with the rights of an administrator.
    if hackbook_host::run_helper_if_asked() {
        return ExitCode::SUCCESS;
    }
    // On Windows also to write the installer drive, after the person has allowed it.
    if hackbook_desk::run_writer_if_asked() {
        return ExitCode::SUCCESS;
    }
    if hackbook_host::is_administrator() {
        eprintln!("Please start Hackbook without administrator rights.");
        return ExitCode::FAILURE;
    }
    let words: Vec<String> = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    if words == ["mcp"] {
        mcp::serve(std::io::stdin().lock(), std::io::stdout());
        return ExitCode::SUCCESS;
    }
    line::run(&words)
}
