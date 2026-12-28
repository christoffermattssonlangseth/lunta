//! Connect AI Agents… (Windows, Linux), as on the Mac (apple/Mac/AgentConnect.swift): adds Lunta's
//! MCP server, `lunta-mcp`, shipped beside this app (tauri.conf.json `externalBin`), to Claude Code,
//! Claude Desktop (Windows), Codex and Cursor, or takes it out again. The server finds the library
//! this app has open through core/src/agent_home.rs, and the app uploads the agent's change log
//! with its own when the library is in Google Drive (drivesync.rs).
use serde::Serialize;
use serde_json::{Map, Value};
use std::path::{Path, PathBuf};
use std::process::Command;

use lunta_core::agent_home::home;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Client {
    id: &'static str,
    name: &'static str,
    connected: bool,
    /// why it can't be connected from here (e.g. the `claude` command isn't installed)
    missing: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Status {
    server: String,
    server_found: bool,
    clients: Vec<Client>,
    config_json: String,
    /// Linux: the `lunta` command-line tool linked into ~/.local/bin
    cli: Option<bool>,
}

const CLIENTS: [(&str, &str); 4] = [("claude-code", "Claude Code"), ("claude-desktop", "Claude Desktop"), ("codex", "Codex"), ("cursor", "Cursor")];

fn exe_name(n: &str) -> String {
    format!("{n}{}", std::env::consts::EXE_SUFFIX)
}

/// The server beside this app's executable. From an AppImage that folder is a new temporary mount
/// at every start, so the server is copied to a fixed place, kept up to date at each start.
pub fn server() -> PathBuf {
    let beside = std::env::current_exe().ok().and_then(|e| e.parent().map(|d| d.join(exe_name("lunta-mcp")))).unwrap_or_default();
    if std::env::var_os("APPIMAGE").is_some() {
        let dir = std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".local/share")).join("Lunta").join("bin");
        let fixed = dir.join("lunta-mcp");
        let stale = match (std::fs::metadata(&beside), std::fs::metadata(&fixed)) {
            (Ok(a), Ok(b)) => a.len() != b.len() || a.modified().ok() > b.modified().ok(),
            (Ok(_), Err(_)) => true,
            _ => false,
        };
        if stale {
            let _ = std::fs::create_dir_all(&dir);
            let tmp = dir.join("lunta-mcp.new");
            if std::fs::copy(&beside, &tmp).is_ok() {
                let _ = std::fs::rename(&tmp, &fixed);
            }
        }
        return fixed;
    }
    beside
}

fn config_file(id: &str) -> Option<PathBuf> {
    match id {
        "claude-desktop" if cfg!(windows) => std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("Claude").join("claude_desktop_config.json")),
        // shared by the Codex app, its command-line tool and its editor extensions (TOML)
        "codex" => Some(std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| home().join(".codex")).join("config.toml")),
        "cursor" => Some(home().join(".cursor").join("mcp.json")),
        _ => None,
    }
}

/// Claude Code's `claude` command: the native installer's place, else on PATH (npm's claude.cmd on Windows).
fn claude_cli() -> Option<PathBuf> {
    let mut c = vec![home().join(".local").join("bin").join(exe_name("claude")), home().join(".claude").join("local").join(exe_name("claude"))];
    if let Some(path) = std::env::var_os("PATH") {
        for d in std::env::split_paths(&path) {
            c.push(d.join(exe_name("claude")));
            if cfg!(windows) {
                c.push(d.join("claude.cmd"));
            }
        }
    }
    c.into_iter().find(|p| p.is_file())
}

fn run(exe: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = if exe.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmd")) {
        let mut c = Command::new("cmd");
        c.arg("/C").arg(exe);
        c
    } else {
        Command::new(exe)
    };
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().map_err(|e| e.to_string())?;
    let o = String::from_utf8_lossy(&out.stdout).to_string();
    if out.status.success() {
        Ok(o)
    } else {
        let e = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if e.is_empty() { o } else { e })
    }
}

// ---- Codex (~/.codex/config.toml), edited by its tables as on the Mac ----

/// The table a TOML line opens, unquoted: "[mcp_servers.lunta]" or `[ mcp_servers."lunta".env ]` →
/// "mcp_servers.lunta(.env)"; None for any other line.
fn toml_table(line: &str) -> Option<String> {
    let t = line.trim();
    if !t.starts_with('[') || t.starts_with("[[") {
        return None;
    }
    let end = t.find(']')?;
    Some(t[1..end].chars().filter(|c| *c != ' ' && *c != '"').collect())
}

fn is_lunta_table(name: &str) -> bool {
    name == "mcp_servers.lunta" || name.starts_with("mcp_servers.lunta.")
}

fn codex_has_server(toml: &str) -> bool {
    toml.lines().any(|l| toml_table(l).is_some_and(|n| is_lunta_table(&n)))
}

/// The config with Lunta's server table (and its subtables) taken out and, given a server, put back
/// at the end; the rest of the file is kept as it is.
fn codex_config(toml: &str, server: Option<&str>) -> String {
    let mut kept = Vec::new();
    let mut in_lunta = false;
    for line in toml.split('\n') {
        if let Some(n) = toml_table(line) {
            in_lunta = is_lunta_table(&n);
        }
        if !in_lunta {
            kept.push(line);
        }
    }
    let mut out = kept.join("\n");
    while out.ends_with("\n\n") {
        out.pop();
    }
    let Some(server) = server else { return out };
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.is_empty() {
        out.push('\n');
    }
    // a TOML literal string: Windows paths keep their backslashes
    let quoted = if server.contains('\'') { format!("\"{}\"", server.replace('\\', "\\\\").replace('"', "\\\"")) } else { format!("'{server}'") };
    out + &format!("[mcp_servers.lunta]\ncommand = {quoted}\n")
}

fn read_json(f: &Path) -> Result<Map<String, Value>, String> {
    match std::fs::read_to_string(f) {
        Err(_) => Ok(Map::new()),
        Ok(t) if t.trim().is_empty() => Ok(Map::new()),
        Ok(t) => match serde_json::from_str::<Value>(&t) {
            Ok(Value::Object(m)) => Ok(m),
            _ => Err(format!("{} isn't valid JSON; not changing it.", f.file_name().unwrap_or_default().to_string_lossy())),
        },
    }
}

fn backup(f: &Path) {
    if f.exists() {
        let mut b = f.as_os_str().to_owned();
        b.push(".lunta-backup");
        let _ = std::fs::copy(f, PathBuf::from(b));
    }
}

fn is_connected(id: &str) -> bool {
    match id {
        "claude-code" => claude_cli().is_some_and(|c| run(&c, &["mcp", "get", "lunta"]).is_ok()),
        "codex" => config_file(id).and_then(|f| std::fs::read_to_string(f).ok()).is_some_and(|t| codex_has_server(&t)),
        _ => config_file(id)
            .and_then(|f| read_json(&f).ok())
            .is_some_and(|j| j.get("mcpServers").and_then(|s| s.get("lunta")).is_some()),
    }
}

fn cli_link() -> PathBuf {
    home().join(".local").join("bin").join("lunta")
}

fn config_json(server: &str) -> String {
    let v = serde_json::json!({ "mcpServers": { "lunta": { "command": server } } });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

#[tauri::command]
pub async fn agents_status() -> Result<Status, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let server = server();
        let s = server.to_string_lossy().to_string();
        let clients = CLIENTS
            .iter()
            .filter(|(id, _)| *id != "claude-desktop" || cfg!(windows)) // no Claude Desktop for Linux
            .map(|(id, name)| Client {
                id,
                name,
                connected: is_connected(id),
                missing: (*id == "claude-code" && claude_cli().is_none())
                    .then(|| "Claude Code’s “claude” command wasn’t found. Install Claude Code, then open this window again.".to_string()),
            })
            .collect();
        let cli = (!cfg!(windows)).then(|| std::fs::read_link(cli_link()).is_ok_and(|t| t == server));
        Status { server_found: server.is_file(), server: s.clone(), clients, config_json: config_json(&s), cli }
    })
    .await
    .map_err(|e| e.to_string())
}

/// Connects (on) or removes Lunta for one agent; the message to show.
#[tauri::command]
pub async fn agents_set(id: String, on: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || set(&id, on)).await.map_err(|e| e.to_string())?
}

fn set(id: &str, on: bool) -> Result<String, String> {
    let server = server();
    if on && !server.is_file() {
        return Err(format!("The agent server isn't where it should be ({}). Reinstall Lunta.", server.display()));
    }
    let s = server.to_string_lossy().to_string();
    let name = CLIENTS.iter().find(|(i, _)| *i == id).map(|(_, n)| *n).ok_or("Unknown agent")?;
    if id == "claude-code" {
        let claude = claude_cli().ok_or("Claude Code’s “claude” command wasn’t found. Install Claude Code, then try again.")?;
        let _ = run(&claude, &["mcp", "remove", "--scope", "user", "lunta"]);
        if on {
            run(&claude, &["mcp", "add", "--scope", "user", "lunta", "--", &s])?;
            return Ok("Start a new Claude Code session to load Lunta.".into());
        }
        return Ok(String::new());
    }
    let f = config_file(id).ok_or("This agent isn't available on this system.")?;
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
    }
    if id == "codex" {
        let old = std::fs::read_to_string(&f).unwrap_or_default();
        backup(&f);
        std::fs::write(&f, codex_config(&old, on.then_some(s.as_str()))).map_err(|e| e.to_string())?;
        return Ok(if on { "Start a new Codex session to load Lunta.".into() } else { String::new() });
    }
    let mut j = read_json(&f)?;
    let mut servers = j.remove("mcpServers").and_then(|v| if let Value::Object(m) = v { Some(m) } else { None }).unwrap_or_default();
    if on {
        servers.insert("lunta".into(), serde_json::json!({ "command": s }));
    } else {
        servers.remove("lunta");
    }
    j.insert("mcpServers".into(), Value::Object(servers));
    backup(&f);
    std::fs::write(&f, serde_json::to_string_pretty(&Value::Object(j)).map_err(|e| e.to_string())? + "\n").map_err(|e| e.to_string())?;
    Ok(if on { format!("Restart {name} to load Lunta.") } else { String::new() })
}

/// The folders agents may have manuscripts read from (core/src/agent_folders.rs).
#[tauri::command]
pub fn agents_folders() -> Vec<String> {
    lunta_core::agent_folders::read_list(&lunta_core::agent_folders::folders_file()).iter().map(|p| p.to_string_lossy().to_string()).collect()
}

/// Approves a folder for agents (never the library's, or one inside it); the list after.
#[tauri::command]
pub fn agents_add_folder(dir: String) -> Result<Vec<String>, String> {
    use lunta_core::agent_folders as af;
    // the library this app has open, as it told the agent (agent_home.rs)
    let root = std::fs::read_to_string(lunta_core::agent_home::library_root_file()).map(|s| PathBuf::from(s.trim())).unwrap_or_default();
    let l = af::add_folder(&af::folders_file(), Path::new(&dir), &af::always_refused(&root))?;
    Ok(l.iter().map(|p| p.to_string_lossy().to_string()).collect())
}

#[tauri::command]
pub fn agents_remove_folder(dir: String) -> Result<Vec<String>, String> {
    use lunta_core::agent_folders as af;
    let l = af::remove_folder(&af::folders_file(), Path::new(&dir))?;
    Ok(l.iter().map(|p| p.to_string_lossy().to_string()).collect())
}

/// Linux: links the server into ~/.local/bin as `lunta` (the command-line tool).
#[tauri::command]
pub fn agents_install_cli() -> Result<String, String> {
    #[cfg(unix)]
    {
        let link = cli_link();
        if let Some(d) = link.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(server(), &link).map_err(|e| e.to_string())?;
        Ok("Installed as ~/.local/bin/lunta. Try: lunta search lactate".into())
    }
    #[cfg(not(unix))]
    Err("The command-line tool is for Linux and macOS.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codex_tables_are_replaced_and_the_rest_kept() {
        let old = "model = \"o3\"\n\n[mcp_servers.other]\ncommand = \"x\"\n\n[mcp_servers.lunta]\ncommand = \"old\"\n\n[mcp_servers.lunta.env]\nA = \"1\"\n\n[profiles.fast]\nmodel = \"mini\"\n";
        let new = codex_config(old, Some(r"C:\Program Files\Lunta\lunta-mcp.exe"));
        assert!(new.contains("[mcp_servers.other]\ncommand = \"x\""));
        assert!(new.contains("[profiles.fast]\nmodel = \"mini\""));
        assert!(!new.contains("old") && !new.contains("[mcp_servers.lunta.env]"));
        assert!(new.ends_with("[mcp_servers.lunta]\ncommand = 'C:\\Program Files\\Lunta\\lunta-mcp.exe'\n"));
        assert!(codex_has_server(&new));
        let removed = codex_config(&new, None);
        assert!(!codex_has_server(&removed));
        assert!(removed.contains("[profiles.fast]"));
        assert_eq!(codex_config("", Some("/usr/bin/lunta-mcp")), "[mcp_servers.lunta]\ncommand = '/usr/bin/lunta-mcp'\n");
    }

    #[test]
    fn json_config_has_the_server() {
        let j: Value = serde_json::from_str(&config_json(r"C:\a\lunta-mcp.exe")).unwrap();
        assert_eq!(j["mcpServers"]["lunta"]["command"], r"C:\a\lunta-mcp.exe");
    }
}
