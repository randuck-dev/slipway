//! Where atlas keeps things.
use std::path::PathBuf;

pub fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("/"))
}

/// Facts dir (spec F-1): $ATLAS_STATE_DIR, else $CLAUDE_STATUS_DIR, else ~/.cache/claude-status.
pub fn state_dir() -> PathBuf {
    for var in ["ATLAS_STATE_DIR", "CLAUDE_STATUS_DIR"] {
        if let Some(v) = std::env::var_os(var).filter(|v| !v.is_empty()) {
            return PathBuf::from(v);
        }
    }
    home().join(".cache/claude-status")
}

/// The user's own data (spec T-8, R-5): $ATLAS_DATA_DIR, else ~/.local/state/atlas.
pub fn data_dir() -> PathBuf {
    std::env::var_os("ATLAS_DATA_DIR")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".local/state/atlas"))
}

/// Server socket (spec A-2): $ATLAS_SOCKET, else ~/.cache/atlas/atlas.sock.
pub fn socket() -> PathBuf {
    std::env::var_os("ATLAS_SOCKET")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| home().join(".cache/atlas/atlas.sock"))
}

/// When this binary was built (unix seconds), for spotting an older server (A-7).
pub fn build() -> u64 {
    env!("ATLAS_BUILD").parse().unwrap_or(0)
}

pub fn now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}
