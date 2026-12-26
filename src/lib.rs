//! StreamTube-CLI core library (`streamtube-cli` / `stube`).
//!
//! Contains the GUI-independent backend engine (`core`), central [`events`] bus,
//! command-line interface (`cli`), and interactive terminal UI (`tui`).
pub mod cli;
pub mod core;
pub mod events;
pub mod tui;

use clap::Parser;

pub const APP_VERSION: &str = concat!("streamtube-cli-", env!("CARGO_PKG_VERSION"));

/// Entry point shared by both `streamtube-cli` and `stube` binaries.
pub fn run() {
    // Parse CLI arguments first so `--help`, `--version`, and invalid flag errors
    // return instantly without touching SQLite or user data directories.
    let parsed = cli::Cli::parse();
    if let Err(msg) = parsed.validate() {
        eprintln!("error: {msg}");
        std::process::exit(2);
    }

    // Shell completion generation needs zero storage or network initialization.
    if let Some(cli::Command::Completions { shell }) = &parsed.command {
        cli::print_completions(*shell);
        return;
    }

    // The local stream proxy must never be reached through the user's proxy.
    // SAFETY: called at process startup before spawning background threads.
    unsafe {
        std::env::set_var("no_proxy", "127.0.0.1,localhost,::1");
        std::env::set_var("NO_PROXY", "127.0.0.1,localhost,::1");
    }
    core::perf::init();
    core::store::init();
    core::api::web::sweep_cookie_files();

    if let Err(err) = cli::commands::dispatch(parsed) {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}
