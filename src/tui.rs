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
mod view;

use crate::client::Conn;
use app::{App, run_loop};

/// The TUI (spec T-*), local or through `ssh <remote> slipway connect` (spec A-4).
pub fn run(remote: Option<String>) -> i32 {
    let conn = match &remote {
        Some(host) => Conn::connect_remote(host),
        None => Conn::connect_local(),
    };
    let conn = match conn {
        Ok(c) => c,
        Err(e) => {
            eprintln!("slipway: {e}");
            return 1;
        }
    };
    let client = if remote.is_none() {
        sys::rename_window("slipway");
        sys::client_name()
    } else {
        None
    };
    let mut app = App::new(conn, client.clone());
    if remote.is_none() {
        // Without a view (not in tmux, or tmux said no) ⏎ jumps as before (VW-9).
        match view::View::local(client) {
            Ok(v) => app.view = v,
            Err(e) => eprintln!("slipway: no session view: {e}"),
        }
    }
    let mut terminal = ratatui::init();
    let result = run_loop(&mut app, &mut terminal);
    ratatui::restore();
    app.view = None; // swaps the shown pane back and removes the slot (VW-7)
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("slipway: {e}");
            1
        }
    }
}
