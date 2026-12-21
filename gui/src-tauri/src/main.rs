// The shell of the slipway GUI (spec G-1): it spawns `slipway connect` (or
// `ssh <host> slipway connect`) and passes JSON lines both ways. It knows
// nothing else about slipway.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{BufRead, BufReader, Write};
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter, State};

struct Conn {
    child: Child,
    stdin: ChildStdin,
}

#[derive(Default)]
struct Shell {
    conn: Mutex<Option<Conn>>,
    /// Bumped on every connect/disconnect, so a stale reader thread stays quiet.
    generation: Arc<AtomicU64>,
}

fn expand_home(p: &str) -> PathBuf {
    match (p.strip_prefix("~/"), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(p),
    }
}

/// The given path, else `slipway` as the user's login shell finds it (a Finder-launched
/// app has a minimal PATH), else the build in ~/projects/slipway.
fn find_slipway(given: Option<&str>) -> Result<PathBuf, String> {
    if let Some(p) = given.map(str::trim).filter(|p| !p.is_empty()) {
        let path = expand_home(p);
        return if path.exists() {
            Ok(path)
        } else {
            Err(format!("slipway not found at {p}"))
        };
    }
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
    if let Ok(out) = Command::new(shell)
        .args(["-lc", "command -v slipway"])
        .stderr(Stdio::null())
        .output()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(line) = text.lines().map(str::trim).rfind(|l| l.starts_with('/')) {
            return Ok(PathBuf::from(line));
        }
    }
    let fallback = expand_home("~/projects/slipway/target/release/slipway");
    if fallback.exists() {
        return Ok(fallback);
    }
    Err("slipway not found: set its path in the settings".into())
}

/// The login shell's PATH. An app started from Finder or the Dock gets only
/// /usr/bin:/bin:/usr/sbin:/sbin, so a server it starts would find no tmux, gh or
/// git from Homebrew or Nix. Asked once; None when the shell gives nothing.
fn login_path() -> Option<&'static str> {
    static PATH: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| {
        let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".into());
        let out = Command::new(shell)
            .args(["-lc", "printf '\\nSLIPWAY_PATH=%s\\n' \"$PATH\""])
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        let text = String::from_utf8_lossy(&out.stdout);
        text.lines()
            .rev()
            .find_map(|l| l.strip_prefix("SLIPWAY_PATH="))
            .map(str::to_string)
            .filter(|p| !p.is_empty())
    })
    .as_deref()
}

/// A command with the login shell's PATH (see login_path).
fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut c = Command::new(program);
    if let Some(path) = login_path() {
        c.env("PATH", path);
    }
    c
}

/// Apple's ssh on macOS: it loads a key's passphrase from the Keychain by itself
/// (`UseKeychain`), also after a reboot, where a Nix or Homebrew ssh first on PATH
/// cannot, and BatchMode leaves no way to ask. Elsewhere, ssh from PATH.
fn ssh_program() -> &'static str {
    if cfg!(target_os = "macos") && std::path::Path::new("/usr/bin/ssh").exists() {
        "/usr/bin/ssh"
    } else {
        "ssh"
    }
}

/// Without a path set, the remote runs `slipway` from its PATH, else
/// ~/.cargo/bin/slipway: `ssh host cmd` starts a non-interactive shell, which
/// skips ~/.zshrc, where cargo's PATH line often is. Run by sh, whatever the
/// login shell, so the script means the same everywhere.
const REMOTE_CONNECT: &str = "sh -c 'if command -v slipway >/dev/null 2>&1; then exec slipway connect; \
elif [ -x \"$HOME/.cargo/bin/slipway\" ]; then exec \"$HOME/.cargo/bin/slipway\" connect; \
else echo \"slipway is not on the PATH of a non-interactive shell nor in ~/.cargo/bin: set its path in :settings\" >&2; exit 127; fi'";

fn status_ok(slipway: &PathBuf) -> bool {
    command(slipway)
        .arg("status")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// Starts `slipway serve` detached when none answers, and waits up to 3 s for it.
fn ensure_server(slipway: &PathBuf) -> Result<(), String> {
    if status_ok(slipway) {
        return Ok(());
    }
    command(slipway)
        .arg("serve")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .map_err(|e| format!("cannot start slipway serve: {e}"))?;
    let until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < until {
        if status_ok(slipway) {
            return Ok(());
        }
        thread::sleep(Duration::from_millis(100));
    }
    Err("slipway serve did not come up within 3 s".into())
}

fn close(shell: &Shell) {
    shell.generation.fetch_add(1, Ordering::SeqCst);
    if let Some(mut c) = shell.conn.lock().expect("conn lock").take() {
        let _ = c.child.kill();
        let _ = c.child.wait();
    }
}

#[tauri::command]
fn connect(
    app: AppHandle,
    shell: State<Shell>,
    remote: Option<String>,
    slipway_bin: Option<String>,
) -> Result<u64, String> {
    close(&shell);
    let remote = remote
        .map(|r| r.trim().to_string())
        .filter(|r| !r.is_empty());
    let mut cmd = match &remote {
        Some(host) => {
            // For a remote host the path, when given, is the one on that host.
            let given = slipway_bin
                .as_deref()
                .map(str::trim)
                .filter(|b| !b.is_empty());
            let mut c = command(ssh_program());
            c.args(["-o", "BatchMode=yes", host]);
            match given {
                Some(bin) => c.args([bin, "connect"]),
                None => c.arg(REMOTE_CONNECT),
            };
            c
        }
        None => {
            let slipway = find_slipway(slipway_bin.as_deref())?;
            ensure_server(&slipway)?;
            let mut c = command(slipway);
            c.arg("connect");
            c
        }
    };
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot start the connection: {e}"))?;
    let stdin = child.stdin.take().ok_or("no stdin")?;
    let stdout = child.stdout.take().ok_or("no stdout")?;
    let stderr = child.stderr.take().ok_or("no stderr")?;
    let generation = shell.generation.load(Ordering::SeqCst);

    let (app_out, gen_out) = (app.clone(), shell.generation.clone());
    thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            if gen_out.load(Ordering::SeqCst) != generation {
                return;
            }
            let _ = app_out.emit("slipway-line", line);
        }
        if gen_out.load(Ordering::SeqCst) == generation {
            let _ = app_out.emit("slipway-closed", "connection closed");
        }
    });
    let (app_err, gen_err) = (app, shell.generation.clone());
    thread::spawn(move || {
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if gen_err.load(Ordering::SeqCst) != generation {
                return;
            }
            let _ = app_err.emit("slipway-stderr", line);
        }
    });
    *shell.conn.lock().expect("conn lock") = Some(Conn { child, stdin });
    // The caller closes this connection by its id, so a late close from an
    // abandoned attempt can't end a newer connection.
    Ok(generation)
}

#[tauri::command]
fn send(shell: State<Shell>, line: String) -> Result<(), String> {
    let mut guard = shell.conn.lock().expect("conn lock");
    let conn = guard.as_mut().ok_or("not connected")?;
    conn.stdin
        .write_all(line.trim_end_matches('\n').as_bytes())
        .and_then(|()| conn.stdin.write_all(b"\n"))
        .and_then(|()| conn.stdin.flush())
        .map_err(|e| format!("write failed: {e}"))
}

#[tauri::command]
fn disconnect(shell: State<Shell>, generation: u64) {
    if shell.generation.load(Ordering::SeqCst) == generation {
        close(&shell);
    }
}

/// Opens a web link in the default browser.
#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err("only http(s) links can be opened".into());
    }
    Command::new("open")
        .arg(&url)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("cannot open {url}: {e}"))
}

/// The number of sessions that need you, on the dock icon (0 clears it).
#[tauri::command]
fn set_badge(window: tauri::WebviewWindow, count: u32) -> Result<(), String> {
    let badge = if count == 0 {
        None
    } else {
        Some(i64::from(count))
    };
    window.set_badge_count(badge).map_err(|e| e.to_string())
}

/// A system notification (macOS), for a session that starts waiting while the window is not focused.
/// The text goes to osascript as arguments, never into the script, so it cannot be interpreted.
#[tauri::command]
fn notify(title: String, body: String) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("osascript")
            .args([
                "-e",
                "on run argv",
                "-e",
                "display notification (item 2 of argv) with title (item 1 of argv)",
                "-e",
                "end run",
            ])
            .arg(&title)
            .arg(&body)
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("cannot notify: {e}"))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (title, body);
        Ok(())
    }
}

fn main() {
    tauri::Builder::default()
        .manage(Shell::default())
        .invoke_handler(tauri::generate_handler![
            connect, send, disconnect, open_url, set_badge, notify
        ])
        .run(tauri::generate_context!())
        .expect("error while running the slipway GUI");
}
