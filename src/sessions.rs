//! `atlas sessions` (spec S-1 … S-3).
use crate::facts::{self, SessionFile};
use std::path::Path;

/// Sort rank of a state: input, done, working (spec S-1).
fn rank(state: &str) -> u8 {
    match state {
        "input" => 0,
        "done" => 1,
        "working" => 2,
        _ => 3,
    }
}

/// Orders sessions input, done, working; within a state the one that entered
/// it last first, then by session id (spec S-1).
pub fn sort_sessions(sessions: &mut [SessionFile]) {
    sessions.sort_by(|a, b| {
        (rank(&a.state), std::cmp::Reverse(a.since), &a.session_id).cmp(&(
            rank(&b.state),
            std::cmp::Reverse(b.since),
            &b.session_id,
        ))
    });
}

/// The live sessions in `dir`, sorted (spec S-1, S-2). Dead ones are removed.
pub fn live_sessions_in(dir: &Path) -> Vec<SessionFile> {
    let mut sessions = facts::read_sessions(dir);
    sort_sessions(&mut sessions);
    sessions
}

/// The live sessions of the facts dir (spec F-1), sorted. What the server
/// adds from tmux, `ps` and background sessions (S-3) comes on top.
#[expect(dead_code, reason = "used by the server, wave 2")]
pub fn live_sessions() -> Vec<SessionFile> {
    live_sessions_in(&crate::paths::state_dir())
}

/// `atlas sessions --json [--no-tmux]` (spec S-1 … S-3). For now both modes
/// list the facts; the tmux parts belong to the server.
pub fn cmd_sessions(_no_tmux: bool) -> i32 {
    let sessions = {
        let mut s = facts::read_sessions(&crate::paths::state_dir());
        sort_sessions(&mut s);
        s
    };
    match serde_json::to_string_pretty(&sessions) {
        Ok(json) => {
            println!("{json}");
            0
        }
        Err(e) => {
            eprintln!("atlas sessions: {e}");
            1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(id: &str, state: &str, since: i64) -> SessionFile {
        SessionFile {
            harness: "claude".into(),
            session_id: id.into(),
            state: state.into(),
            cwd: String::new(),
            pid: 0,
            tmux_pane: String::new(),
            transcript: String::new(),
            title: String::new(),
            detail: String::new(),
            last_prompt: String::new(),
            updated: since,
            since,
        }
    }

    #[test]
    fn sorts_by_state_then_newest_then_id() {
        let mut v = vec![
            s("a", "working", 300),
            s("z", "done", 100),
            s("b", "done", 100),
            s("d", "done", 200),
            s("c", "input", 50),
        ];
        sort_sessions(&mut v);
        let ids: Vec<_> = v.iter().map(|x| x.session_id.as_str()).collect();
        assert_eq!(ids, ["c", "d", "b", "z", "a"]);
    }
}
