//! Streaming panes (spec ST-1 … ST-5): clients that cannot show a tmux pane
//! themselves (the GUI, a remote TUI) watch it here. One read-only tmux
//! control-mode client per tmux session with a watched pane feeds every
//! watcher of that session; it never resizes a window (ST-2).
use crate::model::{Event, PaneScreen};
use crate::tmux::Tmux;
use std::collections::{HashMap, VecDeque};
use std::io::{BufRead, BufReader};
use std::process::{Child, ChildStdin, ChildStdout};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// How long a new control client may take to attach before we go on anyway.
const ATTACH_WAIT: Duration = Duration::from_secs(2);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---- base64 and control-mode text ------------------------------------------

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding (ST-1, ST-3).
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(char::from(B64[((n >> (18 - 6 * i)) & 63) as usize]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes standard base64 (padding optional, whitespace ignored). None on
/// any other character.
pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in text.bytes() {
        if c == b'=' || c.is_ascii_whitespace() {
            continue;
        }
        let v = B64.iter().position(|b| *b == c)? as u32;
        acc = (acc << 6) | v;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// Undoes control mode's escaping: \ooo (three octal digits) is a byte, all
/// other bytes are themselves (ST-2).
pub fn unescape_output(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        let oct = |k: usize| data.get(i + k).filter(|d| (b'0'..=b'7').contains(d));
        match (data[i], oct(1), oct(2), oct(3)) {
            (b'\\', Some(a), Some(b), Some(c)) => {
                let v = u32::from(a - b'0') * 64 + u32::from(b - b'0') * 8 + u32::from(c - b'0');
                out.push((v & 0xff) as u8);
                i += 4;
            }
            (b, ..) => {
                out.push(b);
                i += 1;
            }
        }
    }
    out
}

/// One line of control-mode output.
#[derive(Debug, PartialEq)]
enum Line {
    Output {
        pane: String,
        data: Vec<u8>,
    },
    /// Start of a command reply block.
    Begin,
    /// End of a command reply block (%end or %error).
    End,
    Exit,
    /// Any other notification: the layout or the set of panes may have changed.
    Notice,
    /// Not a notification (text inside a reply block).
    Plain,
}

/// Parses `%output %<pane> <data>` and `%extended-output %<pane> <age> ... : <data>`.
fn parse_line(line: &[u8]) -> Line {
    if line.first() != Some(&b'%') {
        return Line::Plain;
    }
    let (word, rest) = match line.iter().position(|b| *b == b' ') {
        Some(i) => (&line[..i], &line[i + 1..]),
        None => (line, &line[line.len()..]),
    };
    match word {
        b"%output" => split_pane(rest, false),
        b"%extended-output" => split_pane(rest, true),
        b"%begin" => Line::Begin,
        b"%end" | b"%error" => Line::End,
        b"%exit" => Line::Exit,
        _ => Line::Notice,
    }
}

/// `%3 <data>`, or for the extended form `%3 <age> : <data>` (the age first).
fn split_pane(rest: &[u8], extended: bool) -> Line {
    let Some(sp) = rest.iter().position(|b| *b == b' ') else {
        return Line::Notice;
    };
    let Ok(pane) = std::str::from_utf8(&rest[..sp]) else {
        return Line::Notice;
    };
    let mut data = &rest[sp + 1..];
    if extended {
        let Some(colon) = data.windows(3).position(|w| w == b" : ") else {
            return Line::Notice;
        };
        data = &data[colon + 3..];
    }
    Line::Output {
        pane: pane.to_string(),
        data: unescape_output(data),
    }
}

/// How often a changing pane is redrawn for its watchers (at most).
const FRAME_EVERY: Duration = Duration::from_millis(40);

// ---- pane event delivery ----------------------------------------------------

struct Outbox {
    state: Mutex<OutboxState>,
    cv: Condvar,
}

struct OutboxState {
    /// Coalesced events: at most one pending `output` per pane, newest wins.
    events: VecDeque<Event>,
    senders: usize,
    closed: bool,
}

/// Bounded, coalescing event sink between the stream registry and one
/// connection's pane writer (ST-1): a slow client only keeps the newest frame
/// per pane instead of an unbounded queue of stale frames.
pub struct Subscriber {
    inner: Arc<Outbox>,
}

impl Clone for Subscriber {
    fn clone(&self) -> Self {
        lock(&self.inner.state).senders += 1;
        Subscriber {
            inner: Arc::clone(&self.inner),
        }
    }
}

/// Receives what a `Subscriber` accepted; one per connection.
pub struct EventReceiver {
    inner: Arc<Outbox>,
}

impl Subscriber {
    pub fn new() -> (Subscriber, EventReceiver) {
        let inner = Arc::new(Outbox {
            state: Mutex::new(OutboxState {
                events: VecDeque::new(),
                senders: 1,
                closed: false,
            }),
            cv: Condvar::new(),
        });
        (
            Subscriber {
                inner: Arc::clone(&inner),
            },
            EventReceiver { inner },
        )
    }

    pub fn send(&self, ev: Event) -> bool {
        let mut st = lock(&self.inner.state);
        if st.closed {
            return false;
        }
        if ev.event == "output" {
            if let Some(pane) = ev.pane.as_deref()
                && let Some(pos) = st
                    .events
                    .iter()
                    .position(|e| e.event == "output" && e.pane.as_deref() == Some(pane))
            {
                st.events[pos] = ev;
            } else {
                st.events.push_back(ev);
            }
        } else if ev.event == "closed" {
            if let Some(pane) = ev.pane.as_deref() {
                st.events.retain(|e| {
                    e.pane.as_deref() != Some(pane) || (e.event != "output" && e.event != "closed")
                });
            }
            st.events.push_back(ev);
        } else {
            st.events.push_back(ev);
        }
        self.inner.cv.notify_one();
        true
    }
}

impl Drop for Subscriber {
    fn drop(&mut self) {
        let mut st = lock(&self.inner.state);
        if st.senders > 0 {
            st.senders -= 1;
            if st.senders == 0 {
                st.closed = true;
                self.inner.cv.notify_all();
            }
        }
    }
}

impl Drop for EventReceiver {
    fn drop(&mut self) {
        let mut st = lock(&self.inner.state);
        st.closed = true;
        st.events.clear();
        self.inner.cv.notify_all();
    }
}

impl EventReceiver {
    pub fn recv(&self) -> Option<Event> {
        let mut st = lock(&self.inner.state);
        loop {
            if let Some(ev) = st.events.pop_front() {
                return Some(ev);
            }
            if st.closed {
                return None;
            }
            st = self.inner.cv.wait(st).unwrap_or_else(|e| e.into_inner());
        }
    }

    #[cfg(test)]
    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Event, std::sync::mpsc::RecvTimeoutError> {
        let deadline = std::time::Instant::now() + timeout;
        let mut st = lock(&self.inner.state);
        loop {
            if let Some(ev) = st.events.pop_front() {
                return Ok(ev);
            }
            if st.closed {
                return Err(std::sync::mpsc::RecvTimeoutError::Disconnected);
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return Err(std::sync::mpsc::RecvTimeoutError::Timeout);
            }
            let (g, _) = self
                .inner
                .cv
                .wait_timeout(st, deadline - now)
                .unwrap_or_else(|e| e.into_inner());
            st = g;
        }
    }
}

// ---- the registry ------------------------------------------------------------

struct Sub {
    conn: usize,
    tx: Subscriber,
}

struct Watch {
    session: String,
    subs: Vec<Sub>,
}

/// Set once the control client has attached (its first reply block ended).
#[derive(Default)]
struct Ready {
    done: Mutex<bool>,
    cv: Condvar,
}

impl Ready {
    fn set(&self) {
        *lock(&self.done) = true;
        self.cv.notify_all();
    }

    fn wait(&self, limit: Duration) {
        let g = lock(&self.done);
        let _ = self.cv.wait_timeout_while(g, limit, |d| !*d);
    }
}

struct Control {
    id: u64,
    child: Child,
    /// Kept open: tmux ends the client when its stdin closes.
    stdin: ChildStdin,
    ready: Arc<Ready>,
}

#[derive(Default)]
struct State {
    /// By pane id.
    watches: HashMap<String, Watch>,
    /// By session id.
    controls: HashMap<String, Control>,
    next_id: u64,
    /// Watched panes that changed since their last frame.
    dirty: std::collections::HashSet<String>,
    /// Size of the last frame sent per pane, to resize clients on change.
    sizes: HashMap<String, (u16, u16)>,
    /// Panes whose window a client resized (ST-4): given back their own size
    /// when nobody watches them any more.
    resized: std::collections::HashSet<String>,
    /// Panes this server scrolled back (copy mode), left again before typing.
    scrolled: std::collections::HashSet<String>,
}

impl State {
    /// Ends a session's control client when nothing in it is watched (ST-2).
    fn reap(&mut self, session: &str) {
        if self.watches.values().any(|w| w.session == session) {
            return;
        }
        if let Some(c) = self.controls.remove(session) {
            end(c);
        }
    }
}

fn end(mut c: Control) {
    drop(c.stdin);
    let _ = c.child.kill();
    let _ = c.child.wait();
}

fn closed(pane: &str) -> Event {
    Event {
        event: "closed".into(),
        what: vec![],
        pane: Some(pane.to_string()),
        data: None,
    }
}

/// Everything the server knows about watched panes. Cheap to clone.
#[derive(Clone)]
pub struct Streams {
    tmux: Tmux,
    state: Arc<Mutex<State>>,
}

impl Streams {
    pub fn new(tmux: Tmux) -> Streams {
        let s = Streams {
            tmux,
            state: Arc::new(Mutex::new(State::default())),
        };
        let frames = s.clone();
        std::thread::spawn(move || frames.frame_loop());
        s
    }

    /// Sends what tmux has rendered, not the raw output: a program's raw
    /// output only draws right on a terminal in exactly its state, and a
    /// client that starts from a snapshot isn't. At most one frame per pane
    /// every FRAME_EVERY.
    fn frame_loop(&self) {
        loop {
            std::thread::sleep(FRAME_EVERY);
            let panes: Vec<String> = lock(&self.state).dirty.drain().collect();
            for pane in panes {
                let Ok(frame) = self.tmux.pane_frame(&pane) else {
                    continue;
                };
                let size = (frame.cols, frame.rows);
                let resized = lock(&self.state).sizes.insert(pane.clone(), size) != Some(size);
                self.send_output(&pane, &frame.to_bytes(resized));
            }
        }
    }

    /// ST-1: starts watching `pane` for connection `conn`; its output events
    /// go to `tx`. Returns the screen as it is now.
    pub fn watch(&self, conn: usize, tx: &Subscriber, pane: &str) -> Result<PaneScreen, String> {
        let session = self.tmux.pane_session(pane).map_err(|e| e.to_string())?;
        let ready = self.register(&session, conn, tx, pane)?;
        // The control client reads from the moment it has attached, so the
        // screen below is never older than what it will send.
        ready.wait(ATTACH_WAIT);
        self.tmux.pane_screen(pane).map_err(|e| {
            self.unwatch(conn, pane);
            e.to_string()
        })
    }

    fn register(
        &self,
        session: &str,
        conn: usize,
        tx: &Subscriber,
        pane: &str,
    ) -> Result<Arc<Ready>, String> {
        let mut st = lock(&self.state);
        if !st.controls.contains_key(session) {
            let c = self.spawn_control(&mut st, session)?;
            st.controls.insert(session.to_string(), c);
        }
        let ready = st.controls.get(session).map(|c| Arc::clone(&c.ready));
        let w = st.watches.entry(pane.to_string()).or_insert_with(|| Watch {
            session: session.to_string(),
            subs: Vec::new(),
        });
        w.subs.retain(|s| s.conn != conn);
        w.subs.push(Sub {
            conn,
            tx: tx.clone(),
        });
        ready.ok_or_else(|| "tmux: no control client".to_string())
    }

    fn spawn_control(&self, st: &mut State, session: &str) -> Result<Control, String> {
        let mut child = self
            .tmux
            .control_command(session)
            .spawn()
            .map_err(|e| format!("tmux: {e}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            let _ = child.kill();
            return Err("tmux: no control pipes".into());
        };
        st.next_id += 1;
        let ready = Arc::new(Ready::default());
        let reader = Reader {
            id: st.next_id,
            session: session.to_string(),
            streams: self.clone(),
            ready: Arc::clone(&ready),
        };
        std::thread::spawn(move || reader.run(stdout));
        Ok(Control {
            id: st.next_id,
            child,
            stdin,
            ready,
        })
    }

    /// Stops `conn` watching `pane`.
    pub fn unwatch(&self, conn: usize, pane: &str) {
        let mut st = lock(&self.state);
        let Some(w) = st.watches.get_mut(pane) else {
            return;
        };
        w.subs.retain(|s| s.conn != conn);
        if w.subs.is_empty()
            && let Some(w) = st.watches.remove(pane)
        {
            st.reap(&w.session);
            self.release(&mut st, std::slice::from_ref(&pane.to_string()));
        }
    }

    /// Panes nobody watches any more: a window a client resized gets tmux's
    /// automatic size back (ST-4), and its frame state is forgotten.
    fn release(&self, st: &mut State, panes: &[String]) {
        for p in panes {
            st.sizes.remove(p);
            st.dirty.remove(p);
            if st.resized.remove(p) {
                let _ = self.tmux.resize_pane_window(p, 0, 0);
            }
        }
    }

    /// A connection closed: all its watches end (ST-1).
    pub fn drop_conn(&self, conn: usize) {
        let mut st = lock(&self.state);
        for w in st.watches.values_mut() {
            w.subs.retain(|s| s.conn != conn);
        }
        let empty: Vec<String> = st
            .watches
            .iter()
            .filter(|(_, w)| w.subs.is_empty())
            .map(|(p, _)| p.clone())
            .collect();
        for p in &empty {
            if let Some(w) = st.watches.remove(p) {
                st.reap(&w.session);
            }
        }
        self.release(&mut st, &empty);
    }

    /// ST-3: types base64 bytes into a pane.
    /// ST-6: scrolls a pane's history; its watchers get a new frame.
    pub fn scroll(&self, pane: &str, lines: i32) -> Result<(), String> {
        self.tmux.scroll(pane, lines).map_err(|e| e.to_string())?;
        let mut st = lock(&self.state);
        if lines < 0 {
            st.scrolled.insert(pane.to_string());
        }
        if st.watches.contains_key(pane) {
            st.dirty.insert(pane.to_string());
        }
        Ok(())
    }

    pub fn keys(&self, pane: &str, data: &str) -> Result<(), String> {
        // Typing goes to the program, not to copy mode: scroll back down first.
        if lock(&self.state).scrolled.remove(pane) {
            self.tmux.leave_mode(pane);
        }
        let bytes = base64_decode(data).ok_or("keys: data is not base64")?;
        self.tmux
            .send_bytes(pane, &bytes)
            .map_err(|e| e.to_string())
    }

    /// ST-4: resizes the pane's window.
    pub fn resize(&self, pane: &str, cols: u16, rows: u16) -> Result<(), String> {
        {
            let mut st = lock(&self.state);
            if cols == 0 && rows == 0 {
                st.resized.remove(pane);
            } else {
                st.resized.insert(pane.to_string());
            }
        }
        self.tmux
            .resize_pane_window(pane, cols, rows)
            .map_err(|e| e.to_string())
    }

    /// A watched pane printed something: draw a new frame of it soon.
    fn output(&self, pane: &str, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        let mut st = lock(&self.state);
        if st.watches.contains_key(pane) {
            st.dirty.insert(pane.to_string());
        }
    }

    /// Sends bytes to the watchers of a pane; drops those that went away.
    fn send_output(&self, pane: &str, data: &[u8]) {
        let ev = Event {
            event: "output".into(),
            what: vec![],
            pane: Some(pane.to_string()),
            data: Some(base64_encode(data)),
        };
        let mut st = lock(&self.state);
        let Some(w) = st.watches.get_mut(pane) else {
            return;
        };
        w.subs.retain(|s| s.tx.send(ev.clone()));
        if w.subs.is_empty() {
            if let Some(w) = st.watches.remove(pane) {
                st.reap(&w.session);
            }
            self.release(&mut st, &[pane.to_string()]);
        }
    }

    /// ST-5: tells watchers of panes in `session` that no longer exist.
    fn close_missing(&self, session: &str) {
        let Ok(panes) = self.tmux.list_panes() else {
            return;
        };
        let mut st = lock(&self.state);
        let gone: Vec<String> = st
            .watches
            .iter()
            .filter(|(p, w)| w.session == session && !panes.iter().any(|q| &q.id == *p))
            .map(|(p, _)| p.clone())
            .collect();
        self.close_panes(&mut st, session, &gone);
    }

    fn close_panes(&self, st: &mut State, session: &str, panes: &[String]) {
        let mut removed = Vec::new();
        for p in panes {
            if let Some(w) = st.watches.remove(p) {
                for s in w.subs {
                    let _ = s.tx.send(closed(p));
                }
                removed.push(p.clone());
            }
        }
        st.reap(session);
        self.release(st, &removed);
    }

    /// The control client of `session` ended: nothing more will arrive, so
    /// its remaining watchers are told their panes are closed (ST-5).
    fn control_ended(&self, session: &str, id: u64) {
        let mut st = lock(&self.state);
        if st.controls.get(session).is_some_and(|c| c.id == id) {
            if let Some(c) = st.controls.remove(session) {
                end(c);
            }
        } else if st.controls.contains_key(session) {
            return; // replaced by a newer client
        }
        let rest: Vec<String> = st
            .watches
            .iter()
            .filter(|(_, w)| w.session == session)
            .map(|(p, _)| p.clone())
            .collect();
        self.close_panes(&mut st, session, &rest);
    }
}

/// Reads one control client's output on its own thread.
struct Reader {
    id: u64,
    session: String,
    streams: Streams,
    ready: Arc<Ready>,
}

impl Reader {
    fn run(self, stdout: ChildStdout) {
        let mut rd = BufReader::new(stdout);
        let mut buf = Vec::new();
        let mut in_block = false;
        loop {
            buf.clear();
            match rd.read_until(b'\n', &mut buf) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            while matches!(buf.last(), Some(b'\n' | b'\r')) {
                buf.pop();
            }
            match parse_line(&buf) {
                Line::Begin => in_block = true,
                Line::End => {
                    in_block = false;
                    self.ready.set();
                }
                Line::Exit => break,
                _ if in_block => {}
                Line::Output { pane, data } => self.streams.output(&pane, &data),
                Line::Notice => self.streams.close_missing(&self.session),
                Line::Plain => {}
            }
        }
        self.ready.set();
        self.streams.control_ended(&self.session, self.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;
    use std::time::Instant;

    #[test]
    fn base64_round_trips_and_matches_known_values() {
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_decode("Zm9vYg==").as_deref(), Some(&b"foob"[..]));
        assert_eq!(base64_decode("Zm9vYg").as_deref(), Some(&b"foob"[..]));
        assert_eq!(base64_decode("Zm9v\nYmFy").as_deref(), Some(&b"foobar"[..]));
        assert_eq!(base64_decode("Zm9*"), None);
        for n in 0..40 {
            let data: Vec<u8> = (0..n).map(|i| (i * 37 + 5) as u8).collect();
            assert_eq!(base64_decode(&base64_encode(&data)), Some(data));
        }
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&all)), Some(all));
    }

    #[test]
    fn unescapes_octal_bytes_and_leaves_the_rest() {
        assert_eq!(unescape_output(br"a\015\012b"), b"a\r\nb");
        assert_eq!(unescape_output(br"x\134y"), b"x\\y");
        assert_eq!(unescape_output(b"\xc3\xa5!"), b"\xc3\xa5!");
        // Not three octal digits: kept as they are.
        assert_eq!(unescape_output(br"\12"), br"\12");
        assert_eq!(unescape_output(br"\089"), br"\089");
        assert_eq!(unescape_output(br"end\"), br"end\");
        assert_eq!(unescape_output(br"\033[0m"), b"\x1b[0m");
    }

    #[test]
    fn parses_control_lines() {
        let out = |p: &str, d: &[u8]| Line::Output {
            pane: p.into(),
            data: d.to_vec(),
        };
        assert_eq!(parse_line(br"%output %3 hi\015\012"), out("%3", b"hi\r\n"));
        assert_eq!(parse_line(b"%output %3 "), out("%3", b""));
        assert_eq!(
            parse_line(br"%extended-output %4 120 : a b\134"),
            out("%4", b"a b\\")
        );
        assert_eq!(parse_line(b"%begin 1 2 0"), Line::Begin);
        assert_eq!(parse_line(b"%end 1 2 0"), Line::End);
        assert_eq!(parse_line(b"%error 1 2 0"), Line::End);
        assert_eq!(parse_line(b"%exit"), Line::Exit);
        assert_eq!(parse_line(b"%window-pane-changed @1 %2"), Line::Notice);
        assert_eq!(parse_line(b"%pane-mode-changed %2"), Line::Notice);
        assert_eq!(parse_line(b"%output"), Line::Notice);
        assert_eq!(parse_line(b"plain text"), Line::Plain);
    }

    /// An isolated tmux server for one test.
    struct Rig {
        dir: std::path::PathBuf,
        name: String,
        tmux: Tmux,
    }

    impl Rig {
        fn start(cmd: &str) -> Option<Rig> {
            Command::new("tmux").arg("-V").output().ok()?;
            let id = format!("{:x}", fastrand::u32(..));
            let dir = std::path::PathBuf::from(format!("/tmp/slipway-s{id}"));
            std::fs::create_dir_all(&dir).ok()?;
            let name = format!("as{id}");
            let rig = Rig {
                tmux: Tmux::new(crate::proc::Runner::new())
                    .with_socket(&name)
                    .with_env("TMUX_TMPDIR", dir.to_str()?),
                dir,
                name,
            };
            let ok = rig
                .raw(&[
                    "new-session",
                    "-d",
                    "-s",
                    "main",
                    "-x",
                    "100",
                    "-y",
                    "30",
                    cmd,
                ])
                .status()
                .ok()?
                .success();
            ok.then_some(rig)
        }

        fn raw(&self, args: &[&str]) -> Command {
            let mut c = Command::new("tmux");
            c.args(["-L", &self.name])
                .args(args)
                .env("TMUX_TMPDIR", &self.dir)
                .env_remove("TMUX");
            c
        }

        fn out(&self, args: &[&str]) -> String {
            let o = self
                .raw(args)
                .output()
                .map(|o| o.stdout)
                .unwrap_or_default();
            String::from_utf8_lossy(&o).trim().to_string()
        }

        fn new_window(&self, cmd: &str) -> String {
            self.out(&[
                "new-window",
                "-d",
                "-P",
                "-F",
                "#{pane_id}",
                "-t",
                "main:",
                cmd,
            ])
        }

        fn clients(&self) -> usize {
            self.out(&["list-clients"]).lines().count()
        }
    }

    impl Drop for Rig {
        fn drop(&mut self) {
            let _ = self.raw(&["kill-server"]).output();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    macro_rules! rig {
        ($cmd:expr) => {
            match Rig::start($cmd) {
                Some(r) => r,
                None => {
                    eprintln!("skipped: no tmux");
                    return;
                }
            }
        };
    }

    /// Reads events until the output of `pane` contains `needle`; returns
    /// everything seen. Panics (with what it saw) after ten seconds.
    fn expect_output(rx: &EventReceiver, pane: &str, needle: &str) -> String {
        let end = Instant::now() + Duration::from_secs(10);
        let mut seen = Vec::new();
        while Instant::now() < end {
            let Ok(ev) = rx.recv_timeout(Duration::from_millis(100)) else {
                continue;
            };
            if ev.event == "output" && ev.pane.as_deref() == Some(pane) {
                seen.extend(base64_decode(&ev.data.unwrap_or_default()).unwrap_or_default());
                if String::from_utf8_lossy(&seen).contains(needle) {
                    return String::from_utf8_lossy(&seen).into_owned();
                }
            }
        }
        panic!("no {needle:?} in {:?}", String::from_utf8_lossy(&seen));
    }

    fn expect_closed(rx: &EventReceiver, pane: &str) {
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if let Ok(ev) = rx.recv_timeout(Duration::from_millis(100))
                && ev.event == "closed"
            {
                assert_eq!(ev.pane.as_deref(), Some(pane));
                assert!(ev.what.is_empty() && ev.data.is_none());
                return;
            }
        }
        panic!("no closed event for {pane}");
    }

    fn wait_for(what: &str, mut f: impl FnMut() -> bool) {
        for _ in 0..100 {
            if f() {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("timed out: {what}");
    }

    #[test]
    fn the_first_screen_has_earlier_output_and_later_output_follows() {
        let r = rig!("sh -c 'echo early; sleep 1; echo late; sleep 30'");
        let streams = Streams::new(r.tmux.clone());
        let (tx, rx) = Subscriber::new();
        std::thread::sleep(Duration::from_millis(300));
        let screen = streams.watch(1, &tx, "%0").unwrap();
        assert_eq!((screen.cols, screen.rows), (100, 30));
        assert!(
            screen.screen.starts_with("early\r\n"),
            "{:?}",
            screen.screen
        );
        assert!(!screen.screen.contains("late"));
        assert_eq!(screen.screen.split("\r\n").count(), 30);
        expect_output(&rx, "%0", "late");
    }

    #[test]
    fn watching_never_resizes_the_window() {
        let r = rig!("sh -c 'echo hi; sleep 30'");
        let width = || {
            r.out(&[
                "display-message",
                "-p",
                "-t",
                "%0",
                "#{window_width}x#{window_height}",
            ])
        };
        assert_eq!(width(), "100x30");
        let streams = Streams::new(r.tmux.clone());
        let (tx, _rx) = Subscriber::new();
        streams.watch(1, &tx, "%0").unwrap();
        assert_eq!(r.clients(), 1);
        assert_eq!(width(), "100x30");
        streams.resize("%0", 60, 20).unwrap();
        assert_eq!(width(), "60x20");
    }

    #[test]
    fn typed_keys_come_back_as_output() {
        let r = rig!("cat");
        let streams = Streams::new(r.tmux.clone());
        let (tx, rx) = Subscriber::new();
        streams.watch(1, &tx, "%0").unwrap();
        streams
            .keys("%0", &base64_encode("héllo wörld\r".as_bytes()))
            .unwrap();
        let seen = expect_output(&rx, "%0", "héllo wörld");
        assert!(seen.contains("héllo wörld"), "{seen:?}");
        assert!(streams.keys("main:0", "aA==").is_err());
        assert!(streams.keys("%0", "!!").is_err());
    }

    #[test]
    fn a_closed_pane_says_so_and_the_control_client_ends() {
        let r = rig!("sleep 60");
        let pane = r.new_window("sleep 60");
        let streams = Streams::new(r.tmux.clone());
        let (tx, rx) = Subscriber::new();
        streams.watch(1, &tx, &pane).unwrap();
        r.out(&["kill-pane", "-t", &pane]);
        expect_closed(&rx, &pane);
        wait_for("control client gone", || r.clients() == 0);
    }

    #[test]
    fn two_connections_share_a_pane_and_the_last_one_ends_the_client() {
        let r = rig!("cat");
        let streams = Streams::new(r.tmux.clone());
        let (tx1, rx1) = Subscriber::new();
        let (tx2, rx2) = Subscriber::new();
        streams.watch(1, &tx1, "%0").unwrap();
        streams.watch(2, &tx2, "%0").unwrap();
        assert_eq!(r.clients(), 1, "one control client per session");
        let typed = |s: &str| streams.keys("%0", &base64_encode(s.as_bytes())).unwrap();
        typed("one\r");
        expect_output(&rx1, "%0", "one");
        expect_output(&rx2, "%0", "one");
        streams.unwatch(1, "%0");
        typed("two\r");
        expect_output(&rx2, "%0", "two");
        assert_eq!(r.clients(), 1);
        streams.drop_conn(2);
        wait_for("control client gone", || r.clients() == 0);
        // A second watch starts a new client.
        streams.watch(3, &tx1, "%0").unwrap();
        assert_eq!(r.clients(), 1);
    }

    #[test]
    fn slow_subscriber_keeps_only_the_newest_frame_per_pane() {
        let (tx, rx) = Subscriber::new();
        let ev = |pane: &str, data: &str| Event {
            event: "output".into(),
            what: vec![],
            pane: Some(pane.into()),
            data: Some(data.into()),
        };
        for i in 0..100 {
            assert!(tx.send(ev("%0", &i.to_string())));
        }
        assert!(tx.send(ev("%1", "other")));
        let first = rx.recv().unwrap();
        assert_eq!(
            (first.pane.as_deref(), first.data.as_deref()),
            (Some("%0"), Some("99"))
        );
        let second = rx.recv().unwrap();
        assert_eq!(
            (second.pane.as_deref(), second.data.as_deref()),
            (Some("%1"), Some("other"))
        );
        assert!(rx.recv_timeout(Duration::from_millis(30)).is_err());
    }

    #[test]
    fn dropping_the_last_watch_releases_a_resized_window() {
        let r = rig!("cat");
        let width = || {
            r.out(&[
                "display-message",
                "-p",
                "-t",
                "%0",
                "#{window_width}x#{window_height}",
            ])
        };
        let streams = Streams::new(r.tmux.clone());
        let (tx, rx) = Subscriber::new();
        streams.watch(1, &tx, "%0").unwrap();
        streams.resize("%0", 60, 20).unwrap();
        assert_eq!(width(), "60x20");
        drop(rx);
        streams.keys("%0", &base64_encode(b"x")).unwrap();
        wait_for("window restored", || width() == "100x30");
        // The closed event path also releases its pane state when the pane closes.
        let (tx2, _rx2) = Subscriber::new();
        let pane = r.new_window("sleep 60");
        streams.watch(2, &tx2, &pane).unwrap();
        streams.resize(&pane, 40, 15).unwrap();
        r.out(&["kill-pane", "-t", &pane]);
        wait_for("closed watch released", || {
            !lock(&streams.state).watches.contains_key(&pane)
        });
    }

    #[test]
    fn only_real_panes_can_be_watched() {
        let r = rig!("cat");
        let streams = Streams::new(r.tmux.clone());
        let (tx, _rx) = Subscriber::new();
        assert!(streams.watch(1, &tx, "main:0").is_err());
        assert!(streams.watch(1, &tx, "%99").is_err());
        assert_eq!(r.clients(), 0);
    }
}
