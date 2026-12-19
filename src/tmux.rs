//! tmux and ps (spec J-1 … J-5, R-7, S-3): panes, harness processes,
//! jumping, windows by id, bracketed paste.
use crate::harness;
use crate::model::PaneScreen;
use crate::proc::{Output, RunError, RunOpts, Runner};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq)]
pub enum TmuxError {
    Run(RunError),
    /// tmux ran and said no, or was given something that is not a pane id.
    Failed(String),
}

impl From<RunError> for TmuxError {
    fn from(e: RunError) -> Self {
        TmuxError::Run(e)
    }
}

impl std::fmt::Display for TmuxError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TmuxError::Run(e) => write!(f, "{e}"),
            TmuxError::Failed(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for TmuxError {}

/// One tmux pane (S-3).
#[derive(Debug, Clone, PartialEq)]
pub struct Pane {
    pub id: String,
    pub pid: u32,
    pub session: String,
    pub window_id: String,
    pub window_name: String,
    pub cwd: String,
}

/// A row of `ps`.
#[derive(Debug, Clone, PartialEq)]
pub struct Proc {
    pub pid: u32,
    pub ppid: u32,
    /// As ps prints it (a path on macOS).
    pub comm: String,
}

/// A harness process running somewhere under a pane (S-3).
#[derive(Debug, Clone, PartialEq)]
pub struct HarnessProc {
    pub pane_id: String,
    pub harness: &'static str,
    pub pid: u32,
}

/// A window made by `new_window`.
#[derive(Debug, Clone, PartialEq)]
pub struct NewWindow {
    pub window_id: String,
    pub pane_id: String,
}

/// A Claude background session (S-3). `state` is a claude-status state.
#[derive(Debug, Clone, PartialEq)]
pub struct Background {
    /// The id `claude attach` takes.
    pub id: String,
    pub session_id: String,
    pub name: String,
    /// `input`, `working` or `done`.
    pub state: String,
}

/// A pane as the session view sees it (VW-1 … VW-8): where it is, how wide, and
/// the marks slipway put on it (empty when unset).
#[derive(Debug, Clone, PartialEq)]
pub struct ViewPane {
    pub id: String,
    pub window_id: String,
    pub width: u16,
    pub window_width: u16,
    /// `@slipway_slot`: this pane is the view slot (placeholder) of the slipway pane named here.
    pub slot: String,
    /// `@slipway_placeholder_for`: this pane stands in for the lent pane named here.
    pub placeholder_for: String,
    /// `@slipway_owner`: the slipway pane the marks above belong to.
    pub owner: String,
}

const VIEW_FORMAT: &str = "#{pane_id}\t#{window_id}\t#{pane_width}\t#{window_width}\t#{@slipway_slot}\t#{@slipway_placeholder_for}\t#{@slipway_owner}";

/// Parses `list-panes -a -F` with `VIEW_FORMAT`; bad lines are skipped.
pub fn parse_view_panes(text: &str) -> Vec<ViewPane> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            let [
                id,
                window_id,
                width,
                window_width,
                slot,
                placeholder_for,
                owner,
            ] = f[..]
            else {
                return None;
            };
            is_pane_id(id).then_some(())?;
            Some(ViewPane {
                id: id.into(),
                window_id: window_id.into(),
                width: width.parse().ok()?,
                window_width: window_width.parse().ok()?,
                slot: slot.into(),
                placeholder_for: placeholder_for.into(),
                owner: owner.into(),
            })
        })
        .collect()
}

/// Parses `#{pane_width} #{pane_height} #{cursor_x} #{cursor_y}` (ST-1).
pub fn parse_geometry(text: &str) -> Option<(u16, u16, u16, u16)> {
    let mut it = text.split_whitespace().map(|n| n.parse::<u16>().ok());
    let v = (it.next()??, it.next()??, it.next()??, it.next()??);
    it.next().is_none().then_some(v)
}

/// Joins `capture-pane` lines with `\r\n` and drops the final line break, so
/// a terminal emulator ends up with the cursor on the last line (ST-1).
pub fn screen_text(capture: &str) -> String {
    let body = capture.strip_suffix('\n').unwrap_or(capture);
    body.replace('\n', "\r\n")
}

/// A pane as tmux has rendered it (ST-1).
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub cols: u16,
    pub rows: u16,
    pub cursor_x: u16,
    pub cursor_y: u16,
    pub cursor_shown: bool,
    pub lines: Vec<String>,
}

impl Frame {
    /// Bytes that repaint a terminal of this size with this frame, whatever
    /// it showed before: a resize when the size changed (`CSI 8 t`), then
    /// each row cleared and written at its own position, then the cursor.
    pub fn to_bytes(&self, resize: bool) -> Vec<u8> {
        let mut s = String::with_capacity(self.lines.iter().map(|l| l.len() + 16).sum());
        if resize {
            s.push_str(&format!("\x1b[8;{};{}t", self.rows, self.cols));
        }
        s.push_str("\x1b[?25l");
        for row in 0..self.rows as usize {
            s.push_str(&format!("\x1b[{};1H\x1b[0m\x1b[2K", row + 1));
            if let Some(line) = self.lines.get(row) {
                s.push_str(line);
            }
        }
        s.push_str(&format!(
            "\x1b[0m\x1b[{};{}H",
            self.cursor_y + 1,
            self.cursor_x + 1
        ));
        if self.cursor_shown {
            s.push_str("\x1b[?25h");
        }
        s.into_bytes()
    }
}

/// Mouse wheel events for a program that turned on mouse reporting (ST-6):
/// one per line, button 64 (up) or 65 (down) at 1-based cell (col, row), in
/// SGR encoding when the program asked for it, else the X10 encoding.
pub fn wheel_events(lines: i32, col: u16, row: u16, sgr: bool) -> Vec<u8> {
    let button: u16 = if lines < 0 { 64 } else { 65 };
    let one = if sgr {
        format!("\x1b[<{button};{col};{row}M").into_bytes()
    } else {
        let enc = |v: u16| u8::try_from((v + 32).min(255)).unwrap_or(255);
        vec![0x1b, b'[', b'M', enc(button), enc(col), enc(row)]
    };
    one.repeat(lines.unsigned_abs() as usize)
}

/// A real tmux pane id: `%` and digits (J-1, VW-9).
pub fn is_pane_id(s: &str) -> bool {
    s.strip_prefix('%')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn is_window_id(s: &str) -> bool {
    s.strip_prefix('@')
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn check_pane(pane: &str) -> Result<(), TmuxError> {
    if is_pane_id(pane) {
        Ok(())
    } else {
        Err(TmuxError::Failed(format!("not a tmux pane id: {pane:?}")))
    }
}

const PANE_FORMAT: &str =
    "#{pane_id}\t#{pane_pid}\t#{session_name}\t#{window_id}\t#{window_name}\t#{pane_current_path}";

/// Parses the output of `list-panes -a -F` with `PANE_FORMAT`; bad lines are skipped.
pub fn parse_panes(text: &str) -> Vec<Pane> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.splitn(6, '\t').collect();
            let [id, pid, session, window_id, window_name, cwd] = f[..] else {
                return None;
            };
            is_pane_id(id).then_some(())?;
            Some(Pane {
                id: id.into(),
                pid: pid.parse().ok()?,
                session: session.into(),
                window_id: window_id.into(),
                window_name: window_name.into(),
                cwd: cwd.into(),
            })
        })
        .collect()
}

/// Parses `ps -axo pid=,ppid=,comm=` (comm may hold spaces).
pub fn parse_ps(text: &str) -> Vec<Proc> {
    text.lines()
        .filter_map(|l| {
            let (pid, rest) = l.trim_start().split_once(char::is_whitespace)?;
            let (ppid, comm) = rest.trim_start().split_once(char::is_whitespace)?;
            Some(Proc {
                pid: pid.parse().ok()?,
                ppid: ppid.parse().ok()?,
                comm: comm.trim().to_string(),
            })
        })
        .collect()
}

/// Harness processes at or below each pane's process (S-3), nearest first.
pub fn find_harness_processes(panes: &[Pane], procs: &[Proc]) -> Vec<HarnessProc> {
    let mut children: HashMap<u32, Vec<&Proc>> = HashMap::new();
    for p in procs {
        children.entry(p.ppid).or_default().push(p);
    }
    let by_pid: HashMap<u32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let mut found = Vec::new();
    for pane in panes {
        let mut seen = HashSet::from([pane.pid]);
        let mut queue: VecDeque<u32> = VecDeque::from([pane.pid]);
        while let Some(pid) = queue.pop_front() {
            if let Some(p) = by_pid.get(&pid)
                && let Some(h) = harness_of(&p.comm)
            {
                found.push(HarnessProc {
                    pane_id: pane.id.clone(),
                    harness: h,
                    pid,
                });
            }
            for c in children.get(&pid).into_iter().flatten() {
                if seen.insert(c.pid) {
                    queue.push_back(c.pid);
                }
            }
        }
    }
    found
}

fn harness_of(comm: &str) -> Option<&'static str> {
    let base = comm.rsplit('/').next().unwrap_or(comm);
    harness::all()
        .iter()
        .find(|h| h.is_process(base))
        .map(|h| h.name())
}

/// Parses `claude agents --json` (S-3): `blocked` is input, `busy` is working,
/// anything else done. Only background sessions; garbage gives none.
pub fn parse_agents(text: &str) -> Vec<Background> {
    let Ok(serde_json::Value::Array(items)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    let s = |v: &serde_json::Value, k: &str| {
        v.get(k)
            .and_then(|x| x.as_str())
            .filter(|x| !x.is_empty())
            .map(str::to_owned)
    };
    items
        .iter()
        .filter(|a| s(a, "kind").as_deref() == Some("background"))
        .filter_map(|a| {
            let session_id = s(a, "sessionId")?;
            let state = if s(a, "state").as_deref() == Some("blocked") {
                "input"
            } else if s(a, "status").as_deref() == Some("busy") {
                "working"
            } else {
                "done"
            };
            Some(Background {
                id: s(a, "id").unwrap_or_else(|| session_id.clone()),
                name: s(a, "name").unwrap_or_default(),
                session_id,
                state: state.into(),
            })
        })
        .collect()
}

/// Talks to one tmux server. The default is the user's; tests use
/// `with_socket` and `TMUX_TMPDIR` to stay away from it.
#[derive(Clone)]
pub struct Tmux {
    runner: Runner,
    socket: Option<String>,
    env: Vec<(String, String)>,
}

impl Tmux {
    pub fn new(runner: Runner) -> Self {
        Tmux {
            runner,
            socket: None,
            env: Vec::new(),
        }
    }

    /// Uses `tmux -L <name>`.
    pub fn with_socket(mut self, name: &str) -> Self {
        self.socket = Some(name.into());
        self
    }

    #[cfg(test)]
    pub fn with_env(mut self, key: &str, value: &str) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    fn call(&self, args: &[&str], high: bool) -> Result<Output, TmuxError> {
        let mut argv = vec!["tmux"];
        if let Some(s) = &self.socket {
            argv.extend(["-L", s]);
        }
        argv.extend_from_slice(args);
        let opts = RunOpts {
            high,
            env: self.env.clone(),
            ..RunOpts::default()
        };
        Ok(self.runner.run(&argv, opts)?)
    }

    /// Like `call` but a non-zero exit is an error.
    fn run(&self, args: &[&str]) -> Result<String, TmuxError> {
        let o = self.call(args, false)?;
        if o.ok() {
            Ok(o.stdout)
        } else {
            Err(TmuxError::Failed(format!(
                "tmux {}: {}",
                args.first().unwrap_or(&""),
                o.stderr.trim()
            )))
        }
    }

    /// Every pane of every session (S-3). No server running: none.
    pub fn list_panes(&self) -> Result<Vec<Pane>, TmuxError> {
        let o = self.call(&["list-panes", "-a", "-F", PANE_FORMAT], true)?;
        if o.ok() {
            return Ok(parse_panes(&o.stdout));
        }
        let e = o.stderr.to_lowercase();
        if e.contains("no server running") || e.contains("error connecting") {
            return Ok(Vec::new());
        }
        Err(TmuxError::Failed(o.stderr.trim().to_string()))
    }

    /// Switches the client to a pane's window and pane (J-1). `client` is a
    /// tmux client name or tty; the server has none of its own, so the
    /// TUI passes the one it runs in.
    pub fn jump_to_pane(&self, pane: &str, client: Option<&str>) -> Result<(), TmuxError> {
        check_pane(pane)?;
        self.run(&["select-window", "-t", pane])?;
        self.run(&["select-pane", "-t", pane])?;
        match client {
            Some(c) => self.run(&["switch-client", "-c", c, "-t", pane])?,
            None => self.run(&["switch-client", "-t", pane])?,
        };
        Ok(())
    }

    /// Makes a window in `session` running `argv` in `cwd` (J-2 … J-5),
    /// without switching to it, marks it `@claude 1`. Windows are
    /// targeted by id from here on, never by name (GAP-10, GAP-20).
    pub fn new_window(
        &self,
        session: &str,
        cwd: &Path,
        argv: &[String],
        name: Option<&str>,
    ) -> Result<NewWindow, TmuxError> {
        let cwd = cwd.to_string_lossy();
        let target = if session.starts_with('$') {
            format!("{session}:")
        } else {
            format!("={session}:")
        };
        let mut args = vec![
            "new-window",
            "-d",
            "-P",
            "-F",
            "#{window_id} #{pane_id}",
            "-t",
            &target,
            "-c",
            &cwd,
        ];
        if let Some(n) = name {
            args.extend(["-n", n]);
        }
        args.extend(argv.iter().map(String::as_str));
        let out = self.run(&args)?;
        let (window_id, pane_id) = out.trim().split_once(' ').unwrap_or(("", ""));
        if !is_window_id(window_id) || !is_pane_id(pane_id) {
            return Err(TmuxError::Failed(format!(
                "unexpected new-window output: {out:?}"
            )));
        }
        // Best effort: the window works without the mark.
        let _ = self.run(&["set-option", "-w", "-t", window_id, "@claude", "1"]);
        Ok(NewWindow {
            window_id: window_id.into(),
            pane_id: pane_id.into(),
        })
    }

    /// Pastes `text` into a pane as a bracketed paste and presses Enter (R-7).
    pub fn send_notes(&self, pane: &str, text: &str) -> Result<(), TmuxError> {
        check_pane(pane)?;
        let keys = |s: &str| self.run(&["send-keys", "-t", pane, "-l", "--", s]);
        keys("\x1b[200~")?;
        for chunk in chunks(text, 8000) {
            keys(chunk)?;
        }
        keys("\x1b[201~")?;
        // Let the program take the paste before the Enter arrives.
        std::thread::sleep(Duration::from_millis(150));
        self.run(&["send-keys", "-t", pane, "Enter"])?;
        Ok(())
    }

    /// Closes a pane (C-4).
    pub fn close_pane(&self, pane: &str) -> Result<(), TmuxError> {
        check_pane(pane)?;
        self.run(&["kill-pane", "-t", pane]).map(|_| ())
    }

    /// The command for a control-mode client of a tmux session (ST-2):
    /// `ignore-size` keeps it from ever resizing a window. It is not
    /// `read-only`: tmux lets commands from other processes (`send-keys`,
    /// `new-window`) pick the attached client as theirs and would refuse
    /// them all; slipway never writes to its stdin. Piped stdin and stdout; the
    /// caller spawns it.
    pub fn control_command(&self, session: &str) -> std::process::Command {
        let mut cmd = std::process::Command::new("tmux");
        if let Some(s) = &self.socket {
            cmd.args(["-L", s]);
        }
        cmd.args(["-C", "attach", "-t", session, "-f", "ignore-size"]);
        cmd.env_remove("TMUX");
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        cmd.stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        cmd
    }

    /// The id (`$N`) of the session a pane lives in (ST-1).
    pub fn pane_session(&self, pane: &str) -> Result<String, TmuxError> {
        check_pane(pane)?;
        let out = self.run(&["display-message", "-p", "-t", pane, "#{session_id}"])?;
        Ok(out.trim().to_string())
    }

    /// Size, cursor and current screen of a pane (ST-1). The screen is
    /// `capture-pane -e -p` with lines joined by `\r\n`, ready for a terminal emulator.
    pub fn pane_screen(&self, pane: &str) -> Result<PaneScreen, TmuxError> {
        check_pane(pane)?;
        let geo = self.run(&[
            "display-message",
            "-p",
            "-t",
            pane,
            "#{pane_width} #{pane_height} #{cursor_x} #{cursor_y}",
        ])?;
        let capture = self.run(&["capture-pane", "-e", "-p", "-t", pane])?;
        let (cols, rows, cursor_x, cursor_y) = parse_geometry(&geo)
            .ok_or_else(|| TmuxError::Failed(format!("tmux: unexpected size {geo:?}")))?;
        Ok(PaneScreen {
            pane: pane.to_string(),
            cols,
            rows,
            cursor_x,
            cursor_y,
            screen: screen_text(&capture),
        })
    }

    /// One rendered frame of a pane, in a single tmux call: its size, cursor
    /// and whether the cursor shows, then every row with trailing spaces kept
    /// (so background colours reach the edge).
    pub fn pane_frame(&self, pane: &str) -> Result<Frame, TmuxError> {
        check_pane(pane)?;
        let out = self.run(&[
            "display-message",
            "-p",
            "-t",
            pane,
            "#{pane_width} #{pane_height} #{cursor_x} #{cursor_y} #{cursor_flag} #{pane_in_mode} #{e|+:#{scroll_position},0}",
            ";",
            "capture-pane",
            "-e",
            "-p",
            "-N",
            "-t",
            pane,
        ])?;
        let (head, body) = out.split_once('\n').unwrap_or((out.as_str(), ""));
        let nums: Vec<u16> = head
            .split_whitespace()
            .filter_map(|n| n.parse().ok())
            .collect();
        let [cols, rows, cursor_x, cursor_y, flag, in_mode, scrolled] = nums[..] else {
            return Err(TmuxError::Failed(format!(
                "tmux: unexpected frame {head:?}"
            )));
        };
        // Scrolled back in copy mode (ST-6): what shows is that much history up.
        let lines: Vec<String> = if in_mode != 0 && scrolled > 0 {
            let (top, bottom) = (
                -i32::from(scrolled),
                i32::from(rows) - 1 - i32::from(scrolled),
            );
            self.run(&[
                "capture-pane",
                "-e",
                "-p",
                "-N",
                "-S",
                &top.to_string(),
                "-E",
                &bottom.to_string(),
                "-t",
                pane,
            ])?
            .lines()
            .map(str::to_string)
            .collect()
        } else {
            body.lines().map(str::to_string).collect()
        };
        Ok(Frame {
            cols,
            rows,
            cursor_x,
            cursor_y,
            // In copy mode (scrolled back, ST-6) the program's cursor isn't where you look.
            cursor_shown: flag != 0 && in_mode == 0,
            lines,
        })
    }

    /// Scrolls a pane's history (ST-6): through copy mode, which ends by itself
    /// at the bottom (`-e`). A program on the alternate screen has no history
    /// there, so it gets arrow keys, as a terminal would send. `lines` < 0 is back.
    pub fn scroll(&self, pane: &str, lines: i32) -> Result<(), TmuxError> {
        check_pane(pane)?;
        if lines == 0 {
            return Ok(());
        }
        let info = self.run(&[
            "display-message",
            "-p",
            "-t",
            pane,
            "#{alternate_on} #{pane_in_mode} #{mouse_any_flag} #{mouse_sgr_flag} #{pane_width} #{pane_height}",
        ])?;
        let f: Vec<&str> = info.split_whitespace().collect();
        let flag = |i: usize| f.get(i) == Some(&"1");
        let num = |i: usize| f.get(i).and_then(|v| v.parse::<u16>().ok()).unwrap_or(1);
        let (alt, in_mode, mouse, sgr) = (flag(0), flag(1), flag(2), flag(3));
        let n = lines.unsigned_abs().to_string();
        if !in_mode && mouse {
            // The program asked for mouse events (Claude Code full screen does):
            // send it wheel events, as a terminal would, mid-pane.
            let bytes = wheel_events(lines, num(4) / 2 + 1, num(5) / 2 + 1, sgr);
            return self.send_bytes(pane, &bytes);
        }
        if alt && !in_mode {
            let key = if lines < 0 { "Up" } else { "Down" };
            return self
                .run(&["send-keys", "-t", pane, "-N", &n, key])
                .map(|_| ());
        }
        if lines < 0 {
            if !in_mode {
                self.run(&["copy-mode", "-e", "-t", pane])?;
            }
            self.run(&["send-keys", "-t", pane, "-X", "-N", &n, "scroll-up"])?;
        } else if in_mode {
            self.run(&["send-keys", "-t", pane, "-X", "-N", &n, "scroll-down"])?;
        }
        Ok(())
    }

    /// Leaves copy mode, if the pane is in it (before typing into it, ST-6).
    pub fn leave_mode(&self, pane: &str) {
        if check_pane(pane).is_ok() {
            let _ = self.run(&["send-keys", "-t", pane, "-X", "cancel"]);
        }
    }

    /// Types raw bytes into a pane, as `send-keys -H` in chunks (ST-3).
    pub fn send_bytes(&self, pane: &str, bytes: &[u8]) -> Result<(), TmuxError> {
        check_pane(pane)?;
        for chunk in bytes.chunks(256) {
            let hex: Vec<String> = chunk.iter().map(|b| format!("{b:02x}")).collect();
            let mut args = vec!["send-keys", "-t", pane, "-H"];
            args.extend(hex.iter().map(String::as_str));
            self.run(&args)?;
        }
        Ok(())
    }

    /// Resizes the window a pane is in (ST-4).
    pub fn resize_pane_window(&self, pane: &str, cols: u16, rows: u16) -> Result<(), TmuxError> {
        check_pane(pane)?;
        let window = self.run(&["display-message", "-p", "-t", pane, "#{window_id}"])?;
        let window = window.trim();
        if !is_window_id(window) {
            return Err(TmuxError::Failed(format!("tmux: no window for {pane}")));
        }
        if cols == 0 && rows == 0 {
            // Back to tmux's own sizing (ST-4).
            return self.run(&["resize-window", "-A", "-t", window]).map(|_| ());
        }
        let (x, y) = (cols.max(1).to_string(), rows.max(1).to_string());
        self.run(&["resize-window", "-t", window, "-x", &x, "-y", &y])
            .map(|_| ())
    }

    /// Every pane with what the session view needs to know about it (VW-1 … VW-8).
    pub fn view_panes(&self) -> Result<Vec<ViewPane>, TmuxError> {
        let o = self.call(&["list-panes", "-a", "-F", VIEW_FORMAT], false)?;
        if o.ok() {
            return Ok(parse_view_panes(&o.stdout));
        }
        let e = o.stderr.to_lowercase();
        if e.contains("no server running") || e.contains("error connecting") {
            return Ok(Vec::new());
        }
        Err(TmuxError::Failed(o.stderr.trim().to_string()))
    }

    /// Splits `target` into a left and a right pane; the right one is new, runs
    /// `argv`, doesn't take focus. Returns its id (VW-1).
    pub fn split_beside(&self, target: &str, argv: &[String]) -> Result<String, TmuxError> {
        check_pane(target)?;
        let mut args = vec![
            "split-window",
            "-h",
            "-d",
            "-P",
            "-F",
            "#{pane_id}",
            "-t",
            target,
            "-l",
            "50%",
        ];
        args.extend(argv.iter().map(String::as_str));
        let out = self.run(&args)?;
        let id = out.trim();
        check_pane(id)?;
        Ok(id.to_string())
    }

    /// Swaps two panes' places, whichever windows they are in; focus stays (VW-2).
    pub fn swap_panes(&self, a: &str, b: &str) -> Result<(), TmuxError> {
        check_pane(a)?;
        check_pane(b)?;
        self.run(&["swap-pane", "-d", "-s", a, "-t", b]).map(|_| ())
    }

    /// Moves `pane` to the right of `target`, in its window (VW-8).
    pub fn join_beside(&self, pane: &str, target: &str) -> Result<(), TmuxError> {
        check_pane(pane)?;
        check_pane(target)?;
        self.run(&[
            "join-pane",
            "-h",
            "-d",
            "-l",
            "50%",
            "-s",
            pane,
            "-t",
            target,
        ])
        .map(|_| ())
    }

    /// Moves `pane` into a window of its own, without switching to it.
    pub fn break_out(&self, pane: &str) -> Result<(), TmuxError> {
        check_pane(pane)?;
        self.run(&["break-pane", "-d", "-s", pane]).map(|_| ())
    }

    /// Sets a pane option (`@name`), or unsets it with None.
    pub fn set_pane_option(
        &self,
        pane: &str,
        name: &str,
        value: Option<&str>,
    ) -> Result<(), TmuxError> {
        check_pane(pane)?;
        match value {
            Some(v) => self.run(&["set-option", "-p", "-t", pane, name, v]),
            None => self.run(&["set-option", "-p", "-u", "-t", pane, name]),
        }
        .map(|_| ())
    }

    /// Restarts a pane's process with `argv`, killing the old one (VW-5).
    pub fn respawn(&self, pane: &str, argv: &[String]) -> Result<(), TmuxError> {
        check_pane(pane)?;
        let mut args = vec!["respawn-pane", "-k", "-t", pane];
        args.extend(argv.iter().map(String::as_str));
        self.run(&args).map(|_| ())
    }

    /// Sets a pane's width in columns (VW-1).
    pub fn resize_width(&self, pane: &str, columns: u16) -> Result<(), TmuxError> {
        check_pane(pane)?;
        self.run(&["resize-pane", "-t", pane, "-x", &columns.to_string()])
            .map(|_| ())
    }

    /// Zooms or unzooms the window around `pane` (no-op when already so).
    pub fn set_zoom(&self, pane: &str, zoomed: bool) -> Result<(), TmuxError> {
        check_pane(pane)?;
        let now = self.run(&["display-message", "-p", "-t", pane, "#{window_zoomed_flag}"])?;
        if (now.trim() == "1") != zoomed {
            self.run(&["resize-pane", "-Z", "-t", pane])?;
        }
        Ok(())
    }

    /// Gives a pane focus in its window.
    pub fn select_pane(&self, pane: &str) -> Result<(), TmuxError> {
        check_pane(pane)?;
        self.run(&["select-pane", "-t", pane]).map(|_| ())
    }

    /// The process table (S-3).
    pub fn process_table(&self) -> Result<Vec<Proc>, TmuxError> {
        let o = self.runner.run(
            &["ps", "-axo", "pid=,ppid=,comm="],
            RunOpts {
                high: true,
                ..RunOpts::default()
            },
        )?;
        if !o.ok() {
            return Err(TmuxError::Failed(format!("ps: {}", o.stderr.trim())));
        }
        Ok(parse_ps(&o.stdout))
    }

    /// Claude background sessions (S-3, J-2). Empty when `claude` fails.
    pub fn background_sessions(&self) -> Result<Vec<Background>, TmuxError> {
        let o = self
            .runner
            .run(&["claude", "agents", "--json"], RunOpts::default())?;
        Ok(if o.ok() {
            parse_agents(&o.stdout)
        } else {
            Vec::new()
        })
    }
}

/// Splits `s` into pieces of at most `max` bytes, on character boundaries.
fn chunks(s: &str, max: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut rest = s;
    while !rest.is_empty() {
        let mut end = max.min(rest.len());
        while !rest.is_char_boundary(end) {
            end -= 1;
        }
        let (a, b) = rest.split_at(end);
        out.push(a);
        rest = b;
    }
    out
}

/// What `slipway tmux-key` prints: the binding, with a comment.
pub fn tmux_key_text() -> String {
    "# slipway: prefix + a jumps back to slipway's sidebar (the window named \"slipway\" in the current session, left pane).\n\
     bind-key a select-window -t :=slipway \\; select-pane -t ':=slipway.{top-left}'\n"
        .to_string()
}

/// `slipway tmux-key`: prints a tmux binding that jumps back to slipway.
pub fn cmd_tmux_key() -> i32 {
    print!("{}", tmux_key_text());
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    #[test]
    fn wheel_events_are_one_per_line_in_the_asked_encoding() {
        assert_eq!(
            wheel_events(-2, 40, 12, true),
            b"\x1b[<64;40;12M\x1b[<64;40;12M".to_vec()
        );
        assert_eq!(
            wheel_events(1, 1, 1, false),
            vec![0x1b, b'[', b'M', 97, 33, 33]
        );
    }

    #[test]
    fn pane_ids_are_percent_and_digits() {
        assert!(is_pane_id("%0") && is_pane_id("%123"));
        for bad in ["", "%", "%a", "12", "main:0.1", "%1 ", "@1", "%-1"] {
            assert!(!is_pane_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn parses_panes_and_skips_junk() {
        let text = "%1\t100\tmain\t@1\tzsh\t/tmp\nnonsense\n%2\tx\ts\t@2\tw\t/\n%3\t7\ts 2\t@3\tname with space\t/a b\n";
        let p = parse_panes(text);
        assert_eq!(p.len(), 2);
        assert_eq!(p[1].session, "s 2");
        assert_eq!(p[1].window_name, "name with space");
        assert_eq!(p[1].cwd, "/a b");
    }

    #[test]
    fn parses_ps_with_paths_and_spaces() {
        let p = parse_ps(
            "    1     0 /sbin/launchd\n  523   1 /Applications/Some App/bin/x y\nbad line\n",
        );
        assert_eq!(p.len(), 2);
        assert_eq!((p[1].pid, p[1].ppid), (523, 1));
        assert_eq!(p[1].comm, "/Applications/Some App/bin/x y");
    }

    fn pane(id: &str, pid: u32) -> Pane {
        Pane {
            id: id.into(),
            pid,
            session: "s".into(),
            window_id: "@1".into(),
            window_name: "w".into(),
            cwd: "/".into(),
        }
    }

    fn proc(pid: u32, ppid: u32, comm: &str) -> Proc {
        Proc {
            pid,
            ppid,
            comm: comm.into(),
        }
    }

    #[test]
    fn finds_harnesses_below_a_pane_by_basename() {
        let panes = [pane("%1", 10), pane("%2", 20), pane("%3", 30)];
        let procs = [
            proc(10, 1, "zsh"),
            proc(11, 10, "/usr/bin/env"),
            proc(12, 11, "/opt/bin/claude"),
            proc(20, 1, "zsh"),
            proc(21, 20, "vim"),
            proc(30, 1, "pi"),
            proc(31, 30, "claude"),
        ];
        let f = find_harness_processes(&panes, &procs);
        let got: Vec<(&str, &str, u32)> = f
            .iter()
            .map(|h| (h.pane_id.as_str(), h.harness, h.pid))
            .collect();
        assert!(got.contains(&("%1", "claude", 12)), "{got:?}");
        assert!(got.iter().all(|g| g.0 != "%2"), "{got:?}");
        assert!(got.contains(&("%3", "claude", 31)), "{got:?}");
    }

    #[test]
    fn process_cycles_do_not_hang() {
        let f = find_harness_processes(&[pane("%1", 1)], &[proc(1, 2, "a"), proc(2, 1, "b")]);
        assert!(f.is_empty());
    }

    #[test]
    fn maps_agent_states() {
        let json = r#"[
          {"kind":"background","sessionId":"s1","id":"a1","name":"fix","state":"blocked","status":"busy"},
          {"kind":"background","sessionId":"s2","id":"a2","status":"busy"},
          {"kind":"background","sessionId":"s3","status":"idle"},
          {"kind":"interactive","sessionId":"s4"},
          {"kind":"background"}
        ]"#;
        let a = parse_agents(json);
        let s: Vec<(&str, &str, &str)> = a
            .iter()
            .map(|b| (b.session_id.as_str(), b.id.as_str(), b.state.as_str()))
            .collect();
        assert_eq!(
            s,
            [
                ("s1", "a1", "input"),
                ("s2", "a2", "working"),
                ("s3", "s3", "done")
            ]
        );
        assert!(parse_agents("not json").is_empty());
        assert!(parse_agents("{}").is_empty());
    }

    #[test]
    fn chunks_respect_characters() {
        let s = "aé".repeat(10);
        let c = chunks(&s, 4);
        assert_eq!(c.concat(), s);
        assert!(c.iter().all(|p| p.len() <= 4));
        assert!(chunks("", 4).is_empty());
    }

    #[test]
    fn key_binding_is_one_comment_and_one_binding() {
        let t = tmux_key_text();
        let lines: Vec<&str> = t.lines().collect();
        assert_eq!(lines.len(), 2);
        assert!(lines[0].starts_with("# "));
        assert!(lines[1].starts_with("bind-key "));
    }

    /// A private tmux server on a short socket dir; killed on drop.
    struct Server {
        dir: std::path::PathBuf,
        name: String,
        tmux: Tmux,
    }

    impl Server {
        fn start() -> Option<Server> {
            Command::new("tmux").arg("-V").output().ok()?;
            let id = format!("{:x}", fastrand::u32(..));
            let dir = std::path::PathBuf::from(format!("/tmp/slipway-t{id}"));
            std::fs::create_dir_all(&dir).ok()?;
            let name = format!("at{id}");
            let ok = Command::new("tmux")
                .args([
                    "-L",
                    &name,
                    "new-session",
                    "-d",
                    "-s",
                    "main",
                    "-x",
                    "100",
                    "-y",
                    "30",
                    "cat",
                ])
                .env("TMUX_TMPDIR", &dir)
                .env_remove("TMUX")
                .status()
                .ok()?
                .success();
            let tmux = Tmux::new(Runner::new())
                .with_socket(&name)
                .with_env("TMUX_TMPDIR", dir.to_str()?);
            ok.then_some(Server { dir, name, tmux })
        }

        fn capture(&self, pane: &str) -> String {
            self.tmux
                .run(&["capture-pane", "-p", "-t", pane])
                .unwrap_or_default()
        }

        fn wait_for(&self, pane: &str, needle: &str) -> bool {
            for _ in 0..50 {
                if self.capture(pane).contains(needle) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        }
    }

    impl Drop for Server {
        fn drop(&mut self) {
            let _ = Command::new("tmux")
                .args(["-L", &self.name, "kill-server"])
                .env("TMUX_TMPDIR", &self.dir)
                .output();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    macro_rules! server {
        () => {
            match Server::start() {
                Some(s) => s,
                None => {
                    eprintln!("skipped: no tmux");
                    return;
                }
            }
        };
    }

    #[test]
    fn parses_view_panes_with_empty_marks() {
        let text = "%1\t@1\t48\t100\t\t\t\n%2\t@2\t10\t10\t%1\t\t%1\nbad\n%x\t@1\t1\t1\t\t\t\n%3\t@3\tw\t1\t\t\t\n";
        let p = parse_view_panes(text);
        assert_eq!(p.len(), 2);
        assert_eq!((p[0].width, p[0].window_width), (48, 100));
        assert_eq!(p[0].slot, "");
        assert_eq!((p[1].slot.as_str(), p[1].owner.as_str()), ("%1", "%1"));
    }

    #[test]
    fn the_key_binding_goes_back_to_the_sidebar_and_tmux_accepts_it() {
        let t = tmux_key_text();
        assert!(t.contains("select-pane"), "{t}");
        let s = server!();
        let file = s.dir.join("slipway.conf");
        std::fs::write(&file, &t).unwrap();
        s.tmux
            .run(&["source-file", file.to_str().unwrap()])
            .expect("tmux reads the binding");
        let keys = s.tmux.run(&["list-keys", "-T", "prefix"]).unwrap();
        assert!(
            keys.contains("select-pane") && keys.contains("slipway"),
            "{keys}"
        );
    }

    #[test]
    fn view_helpers_split_swap_mark_and_respawn() {
        let s = server!();
        let sh = |c: &str| ["sh", "-c", c].map(String::from);
        let right = s
            .tmux
            .split_beside("%0", &sh("echo one; sleep 99"))
            .unwrap();
        let w = s
            .tmux
            .new_window("main", Path::new("/tmp"), &sh("echo two; sleep 99"), None)
            .unwrap();
        s.tmux.swap_panes(&right, &w.pane_id).unwrap();
        let panes = s.tmux.view_panes().unwrap();
        let win = |id: &str| panes.iter().find(|p| p.id == id).unwrap().window_id.clone();
        assert_eq!(win(&right), w.window_id);
        assert_eq!(win(&w.pane_id), win("%0"));
        s.tmux
            .set_pane_option(&right, "@slipway_slot", Some("%0"))
            .unwrap();
        let panes = s.tmux.view_panes().unwrap();
        assert_eq!(panes.iter().find(|p| p.id == right).unwrap().slot, "%0");
        s.tmux
            .set_pane_option(&right, "@slipway_slot", None)
            .unwrap();
        s.tmux.respawn(&right, &sh("echo three; sleep 99")).unwrap();
        assert!(s.wait_for(&right, "three"));
        s.tmux.resize_width("%0", 20).unwrap();
        let panes = s.tmux.view_panes().unwrap();
        assert_eq!(panes.iter().find(|p| p.id == "%0").unwrap().width, 20);
        assert!(
            s.tmux.split_beside("main:0", &sh("true")).is_err(),
            "only pane ids"
        );
    }

    #[test]
    fn parses_geometry_and_joins_screen_lines() {
        assert_eq!(parse_geometry("80 24 3 5\n"), Some((80, 24, 3, 5)));
        assert_eq!(parse_geometry("80 24 3"), None);
        assert_eq!(parse_geometry("80 24 3 5 6"), None);
        assert_eq!(parse_geometry("a b c d"), None);
        assert_eq!(screen_text("a\n\nb\n"), "a\r\n\r\nb");
        assert_eq!(screen_text(""), "");
    }

    #[test]
    fn screen_keys_and_resize_helpers() {
        let s = server!();
        let pane = "%0";
        s.tmux.send_bytes(pane, b"hello\r").unwrap();
        assert!(s.wait_for(pane, "hello"));
        // The echo of what was typed can show before the program's own output.
        let mut screen = s.tmux.pane_screen(pane).unwrap();
        for _ in 0..50 {
            if screen.screen.starts_with("hello\r\nhello") {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            screen = s.tmux.pane_screen(pane).unwrap();
        }
        assert_eq!((screen.cols, screen.rows), (100, 30));
        assert!(
            screen.screen.starts_with("hello\r\nhello"),
            "{:?}",
            screen.screen
        );
        assert_eq!(s.tmux.pane_session(pane).unwrap(), "$0");
        s.tmux.resize_pane_window(pane, 60, 20).unwrap();
        let screen = s.tmux.pane_screen(pane).unwrap();
        assert_eq!((screen.cols, screen.rows), (60, 20));
        assert!(s.tmux.send_bytes("main:0", b"x").is_err());
        assert!(s.tmux.pane_screen("bogus").is_err());
        let mut cmd = s.tmux.control_command("$0");
        let dbg = format!("{cmd:?}");
        assert!(dbg.contains("ignore-size"), "{dbg}");
        let _ = cmd.spawn().map(|mut c| c.kill());
    }

    #[test]
    fn no_server_means_no_panes() {
        let t = Tmux::new(Runner::new())
            .with_socket("slipway-never-started")
            .with_env("TMUX_TMPDIR", "/tmp/slipway-t-empty");
        assert_eq!(t.list_panes(), Ok(Vec::new()));
    }

    #[test]
    fn lists_panes_with_ids_and_cwd() {
        let s = server!();
        let panes = s.tmux.list_panes().unwrap();
        assert_eq!(panes.len(), 1);
        assert!(is_pane_id(&panes[0].id));
        assert_eq!(panes[0].session, "main");
        assert!(panes[0].pid > 0 && panes[0].window_id.starts_with('@'));
    }

    #[test]
    fn new_window_by_id_in_a_cwd_with_the_claude_mark() {
        let s = server!();
        let dir = tempfile::tempdir().unwrap();
        let cwd = dir.path().canonicalize().unwrap();
        let argv: Vec<String> = ["sh", "-c", "pwd; echo \"arg=$0\"; sleep 30", "x y"]
            .map(String::from)
            .to_vec();
        let w = s
            .tmux
            .new_window("main", &cwd, &argv, Some("my win"))
            .unwrap();
        assert!(w.window_id.starts_with('@') && is_pane_id(&w.pane_id));
        assert!(
            s.wait_for(&w.pane_id, "arg=x y"),
            "{}",
            s.capture(&w.pane_id)
        );
        assert!(s.capture(&w.pane_id).contains(cwd.to_str().unwrap()));
        let mark = s
            .tmux
            .run(&["show-options", "-w", "-t", &w.window_id, "@claude"])
            .unwrap();
        assert_eq!(mark.trim(), "@claude 1");
        let p = s.tmux.list_panes().unwrap();
        let mine = p.iter().find(|p| p.id == w.pane_id).unwrap();
        assert_eq!(
            (mine.window_id.as_str(), mine.window_name.as_str()),
            (w.window_id.as_str(), "my win")
        );
        // A second window with the same name is a different window.
        let w2 = s
            .tmux
            .new_window("main", &cwd, &argv, Some("my win"))
            .unwrap();
        assert_ne!(w.window_id, w2.window_id);
        assert!(s.tmux.new_window("nosuch", &cwd, &argv, None).is_err());
    }

    #[test]
    fn jumps_selecting_window_and_pane() {
        let s = server!();
        let first = s.tmux.list_panes().unwrap().remove(0);
        let argv = vec!["cat".to_string()];
        let w = s
            .tmux
            .new_window("main", Path::new("/"), &argv, None)
            .unwrap();
        // No client is attached here, so only the selection can be checked.
        let _ = s.tmux.jump_to_pane(&w.pane_id, None);
        let active = s
            .tmux
            .run(&["display-message", "-p", "-t", "main:", "#{window_id}"])
            .unwrap();
        assert_eq!(active.trim(), w.window_id);
        let _ = s.tmux.jump_to_pane(&first.id, None);
        let active = s
            .tmux
            .run(&["display-message", "-p", "-t", "main:", "#{window_id}"])
            .unwrap();
        assert_eq!(active.trim(), first.window_id);
        for bad in ["main:0.1", "1", "", "%x"] {
            assert!(matches!(
                s.tmux.jump_to_pane(bad, None),
                Err(TmuxError::Failed(_))
            ));
        }
    }

    #[test]
    fn sends_notes_as_a_paste_then_enter() {
        let s = server!();
        let pane = s.tmux.list_panes().unwrap().remove(0).id;
        s.tmux
            .send_notes(&pane, "## wt\n- a.rs:3: \"quote\" $HOME 'x'\n- -dash")
            .unwrap();
        assert!(s.wait_for(&pane, "-dash"), "{}", s.capture(&pane));
        let seen = s.capture(&pane);
        assert!(seen.contains("- a.rs:3: \"quote\" $HOME 'x'"), "{seen}");
        assert!(s.tmux.send_notes("nope", "x").is_err());
    }

    #[test]
    fn finds_the_process_under_a_real_pane() {
        let s = server!();
        let procs = s.tmux.process_table().unwrap();
        let panes = s.tmux.list_panes().unwrap();
        assert!(
            procs.iter().any(|p| p.pid == panes[0].pid),
            "pane process in ps"
        );
        // No harness runs there.
        assert!(find_harness_processes(&panes, &procs).is_empty());
    }

    #[test]
    fn closes_a_pane() {
        let s = server!();
        let argv = vec!["cat".to_string()];
        let w = s
            .tmux
            .new_window("main", Path::new("/"), &argv, None)
            .unwrap();
        s.tmux.close_pane(&w.pane_id).unwrap();
        assert!(
            s.tmux
                .list_panes()
                .unwrap()
                .iter()
                .all(|p| p.id != w.pane_id)
        );
        assert!(s.tmux.close_pane("bogus").is_err());
    }
}
