//! slipway: drive many coding-agent sessions from one place. See spec/SPEC.md.
mod client;
mod collect;
mod diff;
mod facts;
mod git;
mod harness;
mod history;
mod hook;
mod model;
mod notes;
mod paths;
mod proc;
mod prs;
mod server;
mod sessions;
mod store;
mod stream;
mod tmux;
mod tui;

use clap::{Parser, Subcommand};
use std::io::Read;

#[derive(Parser)]
#[command(
    name = "slipway",
    about = "Drive many coding-agent sessions from one place"
)]
struct Cli {
    /// Attach the TUI to a server on this SSH host.
    #[arg(long, global = true)]
    remote: Option<String>,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// The TUI (also the default).
    Tui,
    /// Run the server.
    Serve,
    /// Stop the server.
    Stop,
    /// Say whether a server runs.
    Status {
        /// Machine-readable status: socket, build, tools and folders.
        #[arg(long)]
        json: bool,
    },
    /// Bridge stdin/stdout to the server's socket (for SSH).
    Connect,
    /// Process stats from the server.
    Stats,
    /// Report a session's state (JSON on stdin).
    Report,
    /// A harness's hook (its JSON on stdin).
    Hook { harness: String },
    /// Live sessions.
    Sessions {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        no_tmux: bool,
    },
    /// Conversations on disk.
    History {
        #[arg(long)]
        json: bool,
        #[arg(long)]
        all: bool,
        #[arg(long, value_parser = ["time", "path"], default_value = "time")]
        sort: String,
    },
    /// What a harness adapter says.
    Harness {
        name: String,
        part: Option<String>,
        arg: Option<String>,
    },
    /// Parse tool output from stdin.
    Parse {
        #[arg(value_parser = ["prs", "diff"])]
        what: String,
    },
    /// Notes.
    Notes {
        #[command(subcommand)]
        command: NotesCommand,
    },
    /// Print a tmux binding that jumps back to slipway.
    TmuxKey,
}

#[derive(Subcommand)]
enum NotesCommand {
    /// The message `s` sends for a session.
    Message { id: String },
}

fn stdin() -> String {
    let mut s = String::new();
    let _ = std::io::stdin().read_to_string(&mut s);
    s
}

fn cmd_harness(name: &str, part: Option<&str>, arg: Option<&str>) -> i32 {
    if name == "list" {
        for h in harness::all() {
            println!("{}", h.name());
        }
        return 0;
    }
    let Some(h) = harness::by_name(name) else {
        let known: Vec<&str> = harness::all().iter().map(|h| h.name()).collect();
        eprintln!(
            "slipway: unknown harness \"{name}\" (known: {})",
            known.join(", ")
        );
        return 2;
    };
    let line = match (part, arg) {
        (Some("start"), Some(a)) => h.start(a).join(" "),
        (Some("continue"), None) => h.continue_cmd().join(" "),
        (Some("resume"), Some(a)) => h.resume(a).join(" "),
        (Some("short-id"), Some(a)) => h.short_id(a),
        _ => {
            eprintln!(
                "slipway: usage: slipway harness <name> start <name>|continue|resume <id>|short-id <id>"
            );
            return 2;
        }
    };
    println!("{line}");
    0
}

fn main() {
    let cli = Cli::parse();
    let code = match cli.command {
        None | Some(Command::Tui) => tui::run(cli.remote),
        Some(Command::Serve) => {
            paths::migrate_old_data();
            server::cmd_serve()
        }
        Some(Command::Stop) => server::cmd_stop(),
        Some(Command::Status { json }) => server::cmd_status(json),
        Some(Command::Connect) => server::cmd_connect(),
        Some(Command::Stats) => server::cmd_stats(),
        Some(Command::Report) => facts::cmd_report(&stdin()),
        Some(Command::Hook { harness }) if harness == "claude" => hook::cmd_hook_claude(&stdin()),
        Some(Command::Hook { harness }) => {
            eprintln!("slipway hook: no hook for harness \"{harness}\"");
            0
        }
        Some(Command::Sessions { no_tmux, .. }) => sessions::cmd_sessions(no_tmux),
        Some(Command::History { all, sort, .. }) => history::cmd_history(all, sort == "path"),
        Some(Command::Harness { name, part, arg }) => {
            cmd_harness(&name, part.as_deref(), arg.as_deref())
        }
        Some(Command::Parse { what }) if what == "prs" => prs::cmd_parse(&stdin()),
        Some(Command::Parse { .. }) => diff::cmd_parse(&stdin()),
        Some(Command::Notes {
            command: NotesCommand::Message { id },
        }) => notes::cmd_message(&id),
        Some(Command::TmuxKey) => tmux::cmd_tmux_key(),
    };
    std::process::exit(code);
}
