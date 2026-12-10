//! The TUI client (spec T-1 … T-8, R-1, R-4): rows from the server's
//! snapshot, keys → requests. It only shows and asks; the server does the work.
mod actions;
mod app;
mod input;
mod modal;
mod render;
mod review;
mod rows;
mod sys;
mod theme;

use crate::client::Conn;
use app::{App, run_loop};

/// The TUI (spec T-*), local or through `ssh <remote> atlas connect` (spec A-4).
pub fn run(remote: Option<String>) -> i32 {
    let conn = match &remote {
        Some(host) => Conn::connect_remote(host),
        None => Conn::connect_local(),
    };
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            eprintln!("atlas: {e}");
            return 1;
        }
    };
    let client = if remote.is_none() {
        sys::rename_window("atlas");
        sys::client_name()
    } else {
        None
    };
    let mut app = App::new(conn, client);
    let mut terminal = ratatui::init();
    let result = run_loop(&mut app, &mut terminal);
    ratatui::restore();
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("atlas: {e}");
            1
        }
    }
}
