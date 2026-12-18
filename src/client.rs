//! The client side of the protocol (spec A-2 … A-4): connect to the local
//! socket (starting `slipway serve` when none answers) or to `ssh <host> slipway
//! connect`, send requests, read responses and events.
use crate::model::{Call, Event, Request, Response};
use crate::paths;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How long a request may take; new worktrees run git and start a harness.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(120);
/// How long to wait for a freshly started server (spec A-3).
const START_WAIT: Duration = Duration::from_secs(3);

type Pending = Arc<Mutex<HashMap<u64, Sender<Response>>>>;

/// One connection to a server. Requests block until their response arrives;
/// events (spec A-2) go to `events`.
pub struct Conn {
    writer: Mutex<Box<dyn Write + Send>>,
    next_id: AtomicU64,
    pending: Pending,
    pub events: Receiver<Event>,
    child: Option<Child>,
    /// True when the server runs on another machine (spec A-4).
    pub remote: bool,
}

impl Conn {
    /// Wrap a reader and writer speaking the protocol; a thread routes what
    /// the reader yields (a line with an "event" key is an event, else a response).
    pub fn from_stream(
        reader: impl Read + Send + 'static,
        writer: impl Write + Send + 'static,
    ) -> Conn {
        let pending: Pending = Arc::default();
        let (tx, events) = mpsc::channel();
        let routed = pending.clone();
        std::thread::spawn(move || route(reader, &routed, &tx));
        Conn {
            writer: Mutex::new(Box::new(writer)),
            next_id: AtomicU64::new(1),
            pending,
            events,
            child: None,
            remote: false,
        }
    }

    /// Connect to the local server, starting it when none answers (spec A-3, E-2).
    pub fn connect_local() -> Result<Conn, String> {
        let path = paths::socket();
        if let Some(note) = replace_older_server(&path)? {
            eprintln!("slipway: {note}");
        }
        let first = UnixStream::connect(&path);
        let stream = match first {
            Ok(s) => s,
            Err(_) => {
                start_server()?;
                wait_for_socket(&path)?
            }
        };
        let reader = stream
            .try_clone()
            .map_err(|e| format!("cannot use the socket: {e}"))?;
        Ok(Conn::from_stream(reader, stream))
    }

    /// Attach to a server on another machine through `ssh <host> slipway connect` (spec A-4).
    pub fn connect_remote(host: &str) -> Result<Conn, String> {
        let mut child = Command::new("ssh")
            .args([host, "slipway", "connect"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("cannot run ssh {host}: {e}"))?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            return Err(format!("cannot talk to ssh {host}"));
        };
        let mut conn = Conn::from_stream(stdout, stdin);
        conn.child = Some(child);
        conn.remote = true;
        Ok(conn)
    }

    /// Send one call and wait for its response: the result, or the server's error.
    pub fn request(&self, call: Call) -> Result<serde_json::Value, String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::channel();
        lock(&self.pending).insert(id, tx);
        let sent = self.send(&Request { id, call });
        if let Err(e) = sent {
            lock(&self.pending).remove(&id);
            return Err(e);
        }
        let reply = rx.recv_timeout(REQUEST_TIMEOUT);
        lock(&self.pending).remove(&id);
        match reply {
            Ok(r) if r.ok => Ok(r.result.unwrap_or(serde_json::Value::Null)),
            Ok(r) => Err(r.error.unwrap_or_else(|| "request failed".to_string())),
            Err(mpsc::RecvTimeoutError::Timeout) => Err("the server did not answer".to_string()),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err("connection to the server lost".to_string())
            }
        }
    }

    fn send(&self, req: &Request) -> Result<(), String> {
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        let mut w = lock(&self.writer);
        w.write_all(line.as_bytes())
            .and_then(|()| w.flush())
            .map_err(|e| format!("connection to the server lost: {e}"))
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Reader thread: responses go to whoever waits for that id, events to the channel.
fn route(reader: impl Read, pending: &Pending, events: &Sender<Event>) {
    for line in BufReader::new(reader).lines() {
        let Ok(line) = line else { break };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&line) else {
            continue;
        };
        if value.get("event").is_some() {
            if let Ok(ev) = serde_json::from_value::<Event>(value) {
                let _ = events.send(ev);
            }
        } else if let Ok(resp) = serde_json::from_value::<Response>(value)
            && let Some(tx) = lock(pending).remove(&resp.id)
        {
            let _ = tx.send(resp);
        }
    }
    // Closed: dropping the senders wakes every waiting request.
    lock(pending).clear();
}

/// A server built before this binary (or too old to say) is stopped and this
/// binary's server started instead (spec A-7). Returns what was done, if anything.
pub fn replace_older_server(path: &std::path::Path) -> Result<Option<String>, String> {
    let Ok(resp) = crate::server::call_once(path, Call::Stats) else {
        return Ok(None); // no server: nothing to replace
    };
    let theirs = resp
        .result
        .as_ref()
        .and_then(|v| v.get("build"))
        .and_then(|b| b.as_u64())
        .unwrap_or(0);
    if theirs >= paths::build() {
        return Ok(None);
    }
    let _ = crate::server::call_once(path, Call::Stop);
    let deadline = Instant::now() + START_WAIT;
    while UnixStream::connect(path).is_ok() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    start_server()?;
    wait_for_socket(path)?;
    Ok(Some(
        "the running server was an older build; restarted it".to_string(),
    ))
}

/// Start `slipway serve` detached, in its own process group (spec A-3).
fn start_server() -> Result<(), String> {
    let exe = std::env::current_exe()
        .map_err(|e| format!("cannot find myself to start the server: {e}"))?;
    Command::new(exe)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot start the server: {e}"))
}

/// Retry the socket for up to three seconds after starting the server.
fn wait_for_socket(path: &std::path::Path) -> Result<UnixStream, String> {
    let deadline = Instant::now() + START_WAIT;
    loop {
        match UnixStream::connect(path) {
            Ok(s) => return Ok(s),
            Err(e) if Instant::now() >= deadline => {
                return Err(format!(
                    "no server on {} and none started: {e}",
                    path.display()
                ));
            }
            Err(_) => std::thread::sleep(Duration::from_millis(50)),
        }
    }
}

#[cfg(test)]
pub mod testing {
    //! A fake server for tests: answers requests with a closure.
    use super::*;
    use std::os::unix::net::UnixStream;

    /// A connection whose far end answers each call with `handler`; the returned
    /// sender pushes events to the client.
    pub fn fake(
        handler: impl Fn(Call) -> Result<serde_json::Value, String> + Send + 'static,
    ) -> (Conn, Sender<String>) {
        let (client, server) = UnixStream::pair().expect("socketpair");
        let (ev_tx, ev_rx) = mpsc::channel::<String>();
        let server_w = server.try_clone().expect("clone");
        let mut w1 = server_w.try_clone().expect("clone");
        std::thread::spawn(move || {
            for line in ev_rx {
                if writeln!(w1, "{line}").is_err() {
                    break;
                }
            }
        });
        let mut w2 = server_w;
        std::thread::spawn(move || {
            for line in BufReader::new(server).lines() {
                let Ok(line) = line else { break };
                let Ok(req) = serde_json::from_str::<Request>(&line) else {
                    continue;
                };
                let resp = match handler(req.call) {
                    Ok(v) => Response {
                        id: req.id,
                        ok: true,
                        result: Some(v),
                        error: None,
                    },
                    Err(e) => Response {
                        id: req.id,
                        ok: false,
                        result: None,
                        error: Some(e),
                    },
                };
                let text = serde_json::to_string(&resp).unwrap_or_default();
                if writeln!(w2, "{text}").is_err() {
                    break;
                }
            }
        });
        let reader = client.try_clone().expect("clone");
        (Conn::from_stream(reader, client), ev_tx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn requests_match_responses_by_id() {
        let (conn, _ev) = testing::fake(|call| match call {
            Call::Snapshot => Ok(json!({"n": 1})),
            Call::Refresh => Err("nope".to_string()),
            _ => Ok(json!(null)),
        });
        assert_eq!(conn.request(Call::Snapshot), Ok(json!({"n": 1})));
        assert_eq!(conn.request(Call::Refresh), Err("nope".to_string()));
        assert_eq!(conn.request(Call::Stats), Ok(json!(null)));
    }

    #[test]
    fn events_are_routed_apart_from_responses() {
        let (conn, ev) = testing::fake(|_| Ok(json!("pong")));
        ev.send(r#"{"event":"changed","what":["sessions"]}"#.to_string())
            .ok();
        let got = conn.events.recv_timeout(Duration::from_secs(2));
        assert_eq!(got.map(|e| e.what), Ok(vec!["sessions".to_string()]));
        assert_eq!(conn.request(Call::Subscribe), Ok(json!("pong")));
    }

    #[test]
    fn a_closed_connection_fails_requests() {
        let (a, b) = UnixStream::pair().expect("pair");
        let conn = Conn::from_stream(a.try_clone().expect("clone"), a);
        drop(b);
        assert!(conn.request(Call::Snapshot).is_err());
    }
}
