//! notter-mcp: Notter's optional AI add-on.
//!
//! A small MCP (Model Context Protocol) server that lets the Claude desktop
//! app, Claude Code and other MCP clients search and read the user's notes,
//! and create or edit them when the user allows it. It never deletes notes,
//! uses no network, and writes only to the notes folder (through
//! notter-core's Library), its own index folder and Notter's version history
//! (the text a note had before an AI edit, so the user can go back to it).
//!
//! stdout carries protocol messages only; everything else goes to stderr.

mod config;
mod guide;
mod notes;
mod reminder;
mod server;
mod tools;

use std::io::IsTerminal;
use std::process::ExitCode;

use config::{Command, Config, USAGE, parse_args};

fn main() -> ExitCode {
    let args = match parse_args(std::env::args().skip(1)) {
        Ok(Command::Run(args)) => args,
        Ok(Command::Help) => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Ok(Command::Version) => {
            println!("notter-mcp {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("notter-mcp: {e}\n\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let exe = std::env::current_exe().ok();
    let config = Config::new(args, exe.as_deref());

    eprintln!("notter-mcp {} starting", env!("CARGO_PKG_VERSION"));
    if let Some(file) = config.settings_file() {
        eprintln!("notter-mcp: settings: {}", file.display());
    }
    match &config.index_dir {
        Some(dir) => eprintln!("notter-mcp: index folder: {}", dir.display()),
        None => eprintln!("notter-mcp: keeping the index in memory"),
    }
    if let Some(dir) = &config.history_dir {
        eprintln!("notter-mcp: version history: {}", dir.display());
    }
    let current = config.current();
    eprintln!(
        "notter-mcp: editing notes is {}",
        if current.allow_edits {
            "allowed"
        } else {
            "off"
        }
    );
    if std::io::stdin().is_terminal() {
        eprintln!("notter-mcp: waiting for an MCP client on stdin (see --help)");
    }

    let server = server::Server::new(config, Box::new(std::io::stdout()));
    server.start_loading();
    server.start_settings_watch();
    server.serve(std::io::stdin().lock());
    ExitCode::SUCCESS
}
