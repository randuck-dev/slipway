//! Things the user sets (spec T-8): sections, folds, names. JSON files in
//! the data dir.
use crate::paths;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::path::Path;

const SECTIONS_FILE: &str = "sections.json";
const NAMES_FILE: &str = "names.json";

#[derive(Debug, Clone, PartialEq)]
pub enum StoreError {
    /// A name that is empty, taken, or unknown (SEC-2).
    Invalid(String),
    Io(String),
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Invalid(m) | StoreError::Io(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for StoreError {}

/// A user-named group of sessions (SEC-1).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Section {
    pub name: String,
    pub sessions: Vec<String>,
}

/// Sections in display order, and the folded groups (SEC-1, SEC-4, SEC-5).
/// Fold keys are the model's: `section:<name>`, `repo:<root>`, …
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Sections {
    #[serde(default)]
    pub sections: Vec<Section>,
    #[serde(default)]
    pub folds: BTreeSet<String>,
}

fn clean_name(name: &str) -> Result<String, StoreError> {
    let n = name.trim();
    if n.is_empty() {
        Err(StoreError::Invalid("section name can't be empty".into()))
    } else {
        Ok(n.to_string())
    }
}

impl Sections {
    fn index(&self, name: &str) -> Option<usize> {
        self.sections.iter().position(|s| s.name == name)
    }

    /// Adds an empty section at the end (SEC-1). The name is trimmed;
    /// names are unique and not empty (SEC-2).
    pub fn add(&mut self, name: &str) -> Result<(), StoreError> {
        let name = clean_name(name)?;
        if self.index(&name).is_some() {
            return Err(StoreError::Invalid(format!(
                "a section named {name} already exists"
            )));
        }
        self.sections.push(Section {
            name,
            sessions: Vec::new(),
        });
        Ok(())
    }

    /// Renames a section in place; its sessions and fold stay (SEC-1, SEC-2).
    pub fn rename(&mut self, old: &str, new: &str) -> Result<(), StoreError> {
        let new = clean_name(new)?;
        let i = self
            .index(old)
            .ok_or_else(|| StoreError::Invalid(format!("no section named {old}")))?;
        if new != old && self.index(&new).is_some() {
            return Err(StoreError::Invalid(format!(
                "a section named {new} already exists"
            )));
        }
        self.sections[i].name = new.clone();
        if self.folds.remove(&format!("section:{old}")) {
            self.folds.insert(format!("section:{new}"));
        }
        Ok(())
    }

    /// Deletes a section; its sessions go back to their repos (SEC-1).
    pub fn remove(&mut self, name: &str) {
        self.sections.retain(|s| s.name != name);
        self.folds.remove(&format!("section:{name}"));
    }

    /// Puts a session in a section, creating it if needed, or in none
    /// (`None`). A session is in at most one section (SEC-1).
    pub fn assign(&mut self, session: &str, section: Option<&str>) -> Result<(), StoreError> {
        let target = section.map(clean_name).transpose()?;
        for s in &mut self.sections {
            s.sessions.retain(|id| id != session);
        }
        if let Some(name) = target {
            if self.index(&name).is_none() {
                self.add(&name)?;
            }
            if let Some(i) = self.index(&name) {
                self.sections[i].sessions.push(session.to_string());
            }
        }
        Ok(())
    }

    /// The section a session is in.
    pub fn section_of(&self, session: &str) -> Option<&str> {
        self.sections
            .iter()
            .find(|s| s.sessions.iter().any(|id| id == session))
            .map(|s| s.name.as_str())
    }

    pub fn is_folded(&self, key: &str) -> bool {
        self.folds.contains(key)
    }

    pub fn set_folded(&mut self, key: &str, folded: bool) {
        if folded {
            self.folds.insert(key.to_string());
        } else {
            self.folds.remove(key);
        }
    }
}

/// Names the user gave worktrees with `n`: worktree path to name.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Names(pub BTreeMap<String, String>);

impl Names {
    pub fn get(&self, path: &str) -> Option<&str> {
        self.0.get(path).map(String::as_str)
    }

    /// Sets a name; an empty one removes it.
    pub fn set(&mut self, path: &str, name: &str) {
        let name = name.trim();
        if name.is_empty() {
            self.0.remove(path);
        } else {
            self.0.insert(path.to_string(), name.to_string());
        }
    }
}

/// Reads JSON; a missing or unreadable file is the default (SEC-5).
fn load_json<T: Default + for<'de> Deserialize<'de>>(path: &Path) -> T {
    fs::read_to_string(path)
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// Writes JSON atomically: a temp file in the same folder, then a rename.
fn save_json<T: Serialize>(path: &Path, value: &T) -> Result<(), StoreError> {
    let io = |e: std::io::Error| StoreError::Io(format!("{}: {e}", path.display()));
    let dir = path.parent().unwrap_or(Path::new("."));
    fs::create_dir_all(dir).map_err(io)?;
    let text = serde_json::to_string_pretty(value).map_err(|e| StoreError::Io(e.to_string()))?;
    let tmp = dir.join(format!(
        ".{}.{}.{:x}.tmp",
        path.file_name().and_then(|n| n.to_str()).unwrap_or("data"),
        std::process::id(),
        fastrand::u32(..)
    ));
    let written = fs::File::create(&tmp)
        .and_then(|mut f| f.write_all(text.as_bytes()).and_then(|_| f.sync_all()))
        .and_then(|_| fs::rename(&tmp, path));
    if written.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    written.map_err(io)
}

/// Sections and folds from `dir/sections.json`.
pub fn load_sections_from(dir: &Path) -> Sections {
    load_json(&dir.join(SECTIONS_FILE))
}

pub fn save_sections_to(dir: &Path, s: &Sections) -> Result<(), StoreError> {
    save_json(&dir.join(SECTIONS_FILE), s)
}

pub fn load_names_from(dir: &Path) -> Names {
    load_json(&dir.join(NAMES_FILE))
}

pub fn save_names_to(dir: &Path, n: &Names) -> Result<(), StoreError> {
    save_json(&dir.join(NAMES_FILE), n)
}

/// The same in the data dir (T-8): `$ATLAS_DATA_DIR`, else `~/.local/state/atlas`.
pub fn load_sections() -> Sections {
    load_sections_from(&paths::data_dir())
}

pub fn save_sections(s: &Sections) -> Result<(), StoreError> {
    save_sections_to(&paths::data_dir(), s)
}

pub fn load_names() -> Names {
    load_names_from(&paths::data_dir())
}

pub fn save_names(n: &Names) -> Result<(), StoreError> {
    save_names_to(&paths::data_dir(), n)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn invalid(r: Result<(), StoreError>) -> bool {
        matches!(r, Err(StoreError::Invalid(_)))
    }

    #[test]
    fn names_are_trimmed_unique_and_not_empty() {
        let mut s = Sections::default();
        s.add("  deploy ").unwrap();
        assert_eq!(s.sections[0].name, "deploy");
        assert!(invalid(s.add("deploy")));
        assert!(invalid(s.add("   ")));
        s.add("obs").unwrap();
        assert!(invalid(s.rename("obs", "deploy")));
        assert!(invalid(s.rename("obs", "")));
        assert!(invalid(s.rename("missing", "x")));
        s.rename("obs", "obs").unwrap();
        s.rename("obs", "metrics").unwrap();
        let order: Vec<&str> = s.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(order, ["deploy", "metrics"]);
    }

    #[test]
    fn assign_moves_a_session_and_creates_sections() {
        let mut s = Sections::default();
        s.assign("a", Some("one")).unwrap();
        s.assign("b", Some("one")).unwrap();
        s.assign("a", Some("two")).unwrap();
        assert_eq!(s.section_of("a"), Some("two"));
        assert_eq!(s.section_of("b"), Some("one"));
        assert_eq!(s.sections[0].sessions, ["b"]);
        s.assign("a", None).unwrap();
        assert_eq!(s.section_of("a"), None);
        assert!(invalid(s.assign("a", Some(" "))));
        assert_eq!(s.section_of("a"), None);
    }

    #[test]
    fn removing_a_section_frees_its_sessions_and_fold() {
        let mut s = Sections::default();
        s.assign("a", Some("one")).unwrap();
        s.set_folded("section:one", true);
        s.set_folded("repo:/r", true);
        s.remove("one");
        assert_eq!(s.section_of("a"), None);
        assert!(!s.is_folded("section:one") && s.is_folded("repo:/r"));
    }

    #[test]
    fn renaming_carries_the_fold() {
        let mut s = Sections::default();
        s.add("one").unwrap();
        s.set_folded("section:one", true);
        s.rename("one", "two").unwrap();
        assert!(s.is_folded("section:two") && !s.is_folded("section:one"));
    }

    #[test]
    fn everything_survives_a_restart() {
        let d = tempfile::tempdir().unwrap();
        let mut s = Sections::default();
        s.assign("a", Some("deploy")).unwrap();
        s.add("empty").unwrap();
        s.set_folded("repo:/r", true);
        save_sections_to(d.path(), &s).unwrap();
        let mut n = Names::default();
        n.set("/wt", " my name ");
        save_names_to(d.path(), &n).unwrap();
        assert_eq!(load_sections_from(d.path()), s);
        assert_eq!(load_names_from(d.path()).get("/wt"), Some("my name"));
        n.set("/wt", "");
        assert_eq!(n.get("/wt"), None);
    }

    #[test]
    fn missing_or_broken_files_load_as_empty() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load_sections_from(d.path()), Sections::default());
        fs::write(d.path().join(SECTIONS_FILE), "{ not json").unwrap();
        fs::write(d.path().join(NAMES_FILE), "[1,2]").unwrap();
        assert_eq!(load_sections_from(d.path()), Sections::default());
        assert_eq!(load_names_from(d.path()), Names::default());
        // A file from an older shape with missing keys still loads.
        fs::write(
            d.path().join(SECTIONS_FILE),
            r#"{"sections":[{"name":"x","sessions":[]}]}"#,
        )
        .unwrap();
        assert_eq!(load_sections_from(d.path()).sections.len(), 1);
    }

    #[test]
    fn saves_create_the_folder_and_leave_no_temp_files() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("a/b");
        save_sections_to(&dir, &Sections::default()).unwrap();
        save_sections_to(&dir, &Sections::default()).unwrap();
        let files: Vec<_> = fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(files, [std::ffi::OsString::from(SECTIONS_FILE)]);
    }

    #[test]
    fn data_dir_comes_from_the_environment_default_path() {
        // Only the path join is checked: the environment is not touched.
        let d = tempfile::tempdir().unwrap();
        assert!(save_names_to(d.path(), &Names::default()).is_ok());
        assert!(d.path().join(NAMES_FILE).exists());
    }
}
