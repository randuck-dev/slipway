//! Where slipway keeps things.
use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Facts dir (spec F-1): $SLIPWAY_STATE_DIR, else $CLAUDE_STATUS_DIR, else ~/.cache/claude-status.
pub fn state_dir() -> PathBuf {
    for var in ["SLIPWAY_STATE_DIR", "CLAUDE_STATUS_DIR"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
    }
    home().join(".cache/claude-status")
}

/// The user's own data (spec T-8, R-5): $SLIPWAY_DATA_DIR, else ~/.local/state/slipway.
pub fn data_dir() -> PathBuf {
    std::env::var_os("SLIPWAY_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state/slipway"))
}

/// A-8: the first server after the rename moves ~/.local/state/atlas (sections,
/// names, notes) to the default data dir, when that does not exist yet.
pub fn migrate_old_data() {
    if std::env::var_os("SLIPWAY_DATA_DIR").is_some_and(|v| !v.is_empty()) {
        return;
    }
    let (old, new) = (home().join(".local/state/atlas"), data_dir());
    if old.is_dir() && !new.exists() {
        let _ = std::fs::rename(&old, &new);
    }
}

/// Server socket (spec A-2): $SLIPWAY_SOCKET, else ~/.cache/slipway/slipway.sock.
pub fn socket() -> PathBuf {
    std::env::var_os("SLIPWAY_SOCKET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache/slipway/slipway.sock"))
}

/// When this binary was built (unix seconds), for spotting an older server (A-7).
pub fn build() -> u64 {
    env!("SLIPWAY_BUILD").parse().unwrap_or(0)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
