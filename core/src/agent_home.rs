//! Where an app tells `lunta-mcp` (the AI agent server, src/bin/lunta-mcp.rs) about the library it
//! has open, and where the agent keeps its own cache and device id. The Mac app writes these from
//! Swift (apple/Shared/LibraryLocation.swift, DriveLibrarySync.swift); the Windows and Linux app
//! through the functions here. The same paths on each system, so the agent finds what the app wrote:
//!
//! - `handoff_dir()`: `library-root` (the open library's folder) and `remote-files.json` (the
//!   library's paper files that are only in Google Drive): macOS `~/Library/Application Support/Lunta`,
//!   Windows `%APPDATA%\Lunta`, Linux `$XDG_CONFIG_HOME/Lunta` (`~/.config/Lunta`).
//! - `agent_cache_dir()`: the agent's search index and `device-id`: macOS `~/Library/Caches/Lunta/agent`,
//!   Windows `%LOCALAPPDATA%\Lunta\agent`, Linux `$XDG_CACHE_HOME/Lunta/agent` (`~/.cache/Lunta/agent`).
use std::path::{Path, PathBuf};

fn env_dir(name: &str) -> Option<PathBuf> {
    std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The user's home folder (`HOME`, or `USERPROFILE` on Windows).
pub fn home() -> PathBuf {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE")).unwrap_or_else(std::env::temp_dir)
}

pub fn handoff_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Lunta")
    } else if cfg!(windows) {
        env_dir("APPDATA").unwrap_or_else(|| home().join("AppData").join("Roaming")).join("Lunta")
    } else {
        env_dir("XDG_CONFIG_HOME").unwrap_or_else(|| home().join(".config")).join("Lunta")
    }
}

pub fn agent_cache_dir() -> PathBuf {
    if cfg!(target_os = "macos") {
        home().join("Library/Caches/Lunta/agent")
    } else if cfg!(windows) {
        env_dir("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData").join("Local")).join("Lunta").join("agent")
    } else {
        env_dir("XDG_CACHE_HOME").unwrap_or_else(|| home().join(".cache")).join("Lunta").join("agent")
    }
}

pub fn library_root_file() -> PathBuf {
    handoff_dir().join("library-root")
}

pub fn remote_files_file() -> PathBuf {
    handoff_dir().join("remote-files.json")
}

/// The device id the agent writes its change log under (`ops/<id>.jsonl`). Made here if the agent
/// hasn't run yet (it then uses the same one), so an app that syncs through Google Drive can
/// publish the agent's log as its own from the start.
pub fn agent_device_id() -> Option<String> {
    let dir = agent_cache_dir();
    let f = dir.join("device-id");
    if let Ok(s) = std::fs::read_to_string(&f) {
        if !s.trim().is_empty() {
            return Some(s.trim().to_string());
        }
    }
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?.as_nanos();
    let id = format!("agent-{:08x}", (t as u64 ^ ((std::process::id() as u64) << 32)) as u32);
    std::fs::create_dir_all(&dir).ok()?;
    std::fs::write(&f, &id).ok()?;
    Some(id)
}

/// Tells the agent which library the app has open.
pub fn publish_library_root(root: &Path) {
    let _ = std::fs::create_dir_all(handoff_dir());
    let _ = std::fs::write(library_root_file(), root.to_string_lossy().as_bytes());
}

/// Tells the agent which of the library's paper files are only in Google Drive (paths relative to
/// the library root); an empty list when everything is on this computer.
pub fn publish_remote_files(root: &Path, files: &[String]) {
    let _ = std::fs::create_dir_all(handoff_dir());
    let v = serde_json::json!({ "root": root.to_string_lossy(), "files": files });
    let _ = std::fs::write(remote_files_file(), v.to_string());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_under_the_users_folders() {
        assert!(handoff_dir().ends_with("Lunta"));
        assert!(agent_cache_dir().ends_with("agent"));
        assert_eq!(library_root_file().parent(), Some(handoff_dir().as_path()));
    }
}
