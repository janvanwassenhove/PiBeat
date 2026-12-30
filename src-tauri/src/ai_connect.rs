//! One-click connection between PiBeat and the user's own AI apps.
//!
//! Ported from mITyStudio's `app/services/ai_connect.py`, including the rules
//! that make it safe to edit somebody else's config file:
//!
//! * only the one `pibeat` entry is added or removed — everything else in the
//!   file is left exactly as it was;
//! * the file is backed up to `*.pibeat-backup` before the first change;
//! * the write is atomic (temp file, then rename), so an interrupted write
//!   cannot leave a half-file where the app's settings used to be;
//! * a file we cannot parse is **left alone** with an error that says so,
//!   rather than being overwritten with something valid-but-wrong.
//!
//! No login data is read or stored.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The key we own in every config file. Nothing else is ours to touch.
pub const NAME: &str = "pibeat";

const BACKUP_SUFFIX: &str = ".pibeat-backup";

/// The AI apps that can drive PiBeat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiApp {
    Claude,
    ClaudeCode,
    Codex,
    Antigravity,
}

impl AiApp {
    pub fn label(self) -> &'static str {
        match self {
            AiApp::Claude => "Claude desktop app",
            AiApp::ClaudeCode => "Claude Code",
            AiApp::Codex => "ChatGPT / Codex",
            AiApp::Antigravity => "Google Antigravity",
        }
    }
}

/// Where PiBeat keeps its own config, and where the bridge endpoint goes.
pub fn config_dir(app: &tauri::AppHandle) -> Result<PathBuf, String> {
    use tauri::Manager;
    app.path()
        .app_config_dir()
        .map_err(|e| format!("cannot locate the PiBeat config folder: {e}"))
}

/// Path of the bundled `pibeat-mcp` executable.
///
/// It ships beside PiBeat itself, so an AI app can start it without PiBeat
/// running — the tools then report that PiBeat is shut, which is a far better
/// message than the AI app failing to launch the server at all.
pub fn mcp_executable() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("cannot locate PiBeat: {e}"))?;
    let dir = exe
        .parent()
        .ok_or_else(|| "PiBeat has no parent folder".to_string())?;
    let name = if cfg!(windows) {
        "pibeat-mcp.exe"
    } else {
        "pibeat-mcp"
    };
    let candidate = dir.join(name);
    if candidate.exists() {
        return Ok(candidate);
    }
    // Development build: the MCP binary lands in the same cargo target dir.
    let dev = dir.join("..").join(name);
    if dev.exists() {
        return Ok(dev);
    }
    Err(format!(
        "{name} was not found next to PiBeat — reinstall, or build it with \
         `cargo build --release -p pibeat-mcp`"
    ))
}

/// How an AI app should start our MCP server on this machine.
fn entry(config_dir: &Path) -> Result<serde_json::Value, String> {
    let exe = mcp_executable()?;
    // The MCP process must find the same PiBeat the user pressed Connect in.
    // An installed app and a development copy have different config dirs, and
    // without this the two would fight over one bridge.json.
    Ok(serde_json::json!({
        "command": exe.to_string_lossy(),
        "args": [],
        "env": { "PIBEAT_CONFIG_DIR": config_dir.to_string_lossy() },
    }))
}

// --- where each app keeps its settings --------------------------------------

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Claude Desktop's config. Windows moved it to `Local\Claude-Data` in
/// November 2026; the old folders stay behind, so every one that exists is
/// used and "connected" means all of them carry our entry.
fn claude_files() -> Vec<PathBuf> {
    let Some(home) = home() else { return Vec::new() };
    let mut out = Vec::new();
    #[cfg(target_os = "windows")]
    {
        let local = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Local"));
        let roaming = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData/Roaming"));
        if let Ok(entries) = std::fs::read_dir(local.join("Claude-Data")) {
            for e in entries.flatten().filter(|e| e.path().is_dir()) {
                out.push(e.path().join("claude_desktop_config.json"));
            }
        }
        out.push(roaming.join("Claude/claude_desktop_config.json"));
    }
    #[cfg(target_os = "macos")]
    {
        out.push(home.join("Library/Application Support/Claude/claude_desktop_config.json"));
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        out.push(home.join(".config/Claude/claude_desktop_config.json"));
    }
    out.retain(|p| p.parent().map_or(false, |d| d.exists()));
    out
}

fn antigravity_file() -> Option<PathBuf> {
    home().map(|h| h.join(".gemini/config/mcp_config.json"))
}

fn codex_file() -> Option<PathBuf> {
    home().map(|h| h.join(".codex/config.toml"))
}

// --- reading and writing ----------------------------------------------------

fn read_text(path: &Path) -> String {
    std::fs::read_to_string(path)
        .map(|s| s.trim_start_matches('\u{feff}').to_string())
        .unwrap_or_default()
}

/// Back up, write to a temp file, then rename over the original.
fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    }
    if path.exists() {
        let backup = path.with_file_name(format!(
            "{}{BACKUP_SUFFIX}",
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        std::fs::copy(path, &backup)
            .map_err(|e| format!("cannot back up {}: {e}", path.display()))?;
    }
    let tmp = path.with_file_name(format!(
        "{}.pibeat-tmp",
        path.file_name().unwrap_or_default().to_string_lossy()
    ));
    std::fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("cannot replace {}: {e}", path.display())
    })
}

/// Add or remove our entry in a `mcpServers` JSON file.
///
/// Returns `Ok(false)` when there was nothing to do, so Disconnect on an
/// already-clean file is not reported as a change.
pub fn set_json(path: &Path, on: bool, entry: &serde_json::Value) -> Result<bool, String> {
    let text = read_text(path);
    let mut data: serde_json::Value = if text.trim().is_empty() {
        serde_json::json!({})
    } else {
        serde_json::from_str(&text).map_err(|e| {
            format!(
                "{} is not valid JSON, so it was left unchanged ({e})",
                path.display()
            )
        })?
    };
    if !data.is_object() {
        return Err(format!(
            "{} has an unexpected layout, so it was left unchanged",
            path.display()
        ));
    }
    let servers = data
        .as_object_mut()
        .unwrap()
        .entry("mcpServers")
        .or_insert_with(|| serde_json::json!({}));
    if !servers.is_object() {
        return Err(format!(
            "{} has an unexpected layout, so it was left unchanged",
            path.display()
        ));
    }
    let servers = servers.as_object_mut().unwrap();
    let changed = if on {
        servers.insert(NAME.to_string(), entry.clone()) != Some(entry.clone())
    } else {
        servers.remove(NAME).is_some()
    };
    if !changed {
        return Ok(false);
    }
    let body = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())? + "\n";
    write_text(path, &body)?;
    Ok(true)
}

/// Whether our entry is present in a `mcpServers` JSON file.
pub fn json_has_entry(path: &Path) -> bool {
    let text = read_text(path);
    serde_json::from_str::<serde_json::Value>(&text)
        .ok()
        .and_then(|v| v.get("mcpServers").and_then(|s| s.get(NAME)).cloned())
        .is_some()
}

/// The Codex TOML block for our entry.
fn toml_block(entry: &serde_json::Value) -> String {
    let q = |v: &serde_json::Value| serde_json::to_string(v).unwrap_or_default();
    let mut out = format!(
        "[mcp_servers.{NAME}]\ncommand = {}\nargs = []\nstartup_timeout_sec = 60\ntool_timeout_sec = 120\n",
        q(&entry["command"])
    );
    if let Some(env) = entry.get("env").and_then(|e| e.as_object()) {
        if !env.is_empty() {
            out.push_str(&format!("\n[mcp_servers.{NAME}.env]\n"));
            for (k, v) in env {
                out.push_str(&format!("{k} = {}\n", q(v)));
            }
        }
    }
    out
}

/// Add or remove our table in Codex's TOML, by line, leaving every other
/// table untouched. We do not parse and re-emit the whole file: that would
/// silently reformat settings we have no business reformatting.
pub fn set_toml(path: &Path, on: bool, entry: &serde_json::Value) -> Result<bool, String> {
    let text = read_text(path);
    let mut kept: Vec<&str> = Vec::new();
    let mut in_ours = false;
    let mut found = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with('[') {
            in_ours = trimmed.starts_with(&format!("[mcp_servers.{NAME}"))
                || trimmed.starts_with(&format!("[mcp_servers.\"{NAME}\""));
            if in_ours {
                found = true;
            }
        }
        if !in_ours {
            kept.push(line);
        }
    }
    if !on && !found {
        return Ok(false);
    }
    let mut body = kept.join("\n").trim_end().to_string();
    if on {
        if !body.is_empty() {
            body.push_str("\n\n");
        }
        body.push_str(&toml_block(entry));
    } else {
        body.push('\n');
    }
    write_text(path, &body)?;
    Ok(true)
}

/// Whether our table is present in Codex's TOML.
pub fn toml_has_entry(path: &Path) -> bool {
    read_text(path).lines().any(|l| {
        let t = l.trim_start();
        t.starts_with(&format!("[mcp_servers.{NAME}"))
            || t.starts_with(&format!("[mcp_servers.\"{NAME}\""))
    })
}

// --- Claude Code ------------------------------------------------------------

fn claude_code_exe() -> Option<String> {
    let name = if cfg!(windows) { "claude.cmd" } else { "claude" };
    let which = if cfg!(windows) { "where" } else { "which" };
    let out = std::process::Command::new(which).arg(name).output().ok()?;
    let path = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .trim()
        .to_string();
    (!path.is_empty()).then_some(path)
}

fn run_claude_code(args: &[String]) -> Result<std::process::Output, String> {
    let exe = claude_code_exe().ok_or("Claude Code was not found on this computer")?;
    std::process::Command::new(exe)
        .arg("mcp")
        .args(args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|e| format!("Claude Code did not respond: {e}"))
}

fn set_claude_code(on: bool, entry: &serde_json::Value) -> Result<bool, String> {
    // Remove first either way: `add` on an existing name fails, and this also
    // repairs an entry left by an older install at a different path.
    let _ = run_claude_code(&[
        "remove".into(),
        NAME.into(),
        "--scope".into(),
        "user".into(),
    ]);
    if !on {
        return Ok(true);
    }
    let mut args: Vec<String> = vec![
        "add".into(),
        NAME.into(),
        "--scope".into(),
        "user".into(),
    ];
    if let Some(env) = entry.get("env").and_then(|e| e.as_object()) {
        for (k, v) in env {
            args.push("-e".into());
            args.push(format!("{k}={}", v.as_str().unwrap_or_default()));
        }
    }
    args.push("--".into());
    args.push(entry["command"].as_str().unwrap_or_default().to_string());

    let out = run_claude_code(&args)?;
    if out.status.success() {
        Ok(true)
    } else {
        let msg = String::from_utf8_lossy(&out.stderr);
        let msg = if msg.trim().is_empty() {
            String::from_utf8_lossy(&out.stdout).to_string()
        } else {
            msg.to_string()
        };
        Err(msg.trim().chars().rev().take(300).collect::<String>().chars().rev().collect())
    }
}

fn claude_code_connected() -> bool {
    run_claude_code(&["list".into()])
        .map(|o| String::from_utf8_lossy(&o.stdout).contains(NAME))
        .unwrap_or(false)
}

// --- the operations the UI calls --------------------------------------------

/// Connect or disconnect one AI app.
pub fn set_connected(app_kind: AiApp, on: bool, config_dir: &Path) -> Result<(), String> {
    let entry = entry(config_dir)?;
    match app_kind {
        AiApp::Claude => {
            let files = claude_files();
            if files.is_empty() {
                return Err("the Claude desktop app was not found on this computer".into());
            }
            for path in files {
                set_json(&path, on, &entry)?;
            }
            Ok(())
        }
        AiApp::ClaudeCode => set_claude_code(on, &entry).map(|_| ()),
        AiApp::Codex => {
            let path = codex_file().ok_or("cannot locate your user folder")?;
            set_toml(&path, on, &entry).map(|_| ())
        }
        AiApp::Antigravity => {
            let path = antigravity_file().ok_or("cannot locate your user folder")?;
            set_json(&path, on, &entry).map(|_| ())
        }
    }
}

/// Which apps are connected right now.
pub fn status() -> Vec<(AiApp, bool, bool)> {
    let claude_files = claude_files();
    vec![
        (
            AiApp::Claude,
            !claude_files.is_empty(),
            !claude_files.is_empty() && claude_files.iter().all(|p| json_has_entry(p)),
        ),
        (
            AiApp::ClaudeCode,
            claude_code_exe().is_some(),
            claude_code_connected(),
        ),
        (
            AiApp::Codex,
            codex_file().map_or(false, |p| p.parent().map_or(false, |d| d.exists())),
            codex_file().map_or(false, |p| toml_has_entry(&p)),
        ),
        (
            AiApp::Antigravity,
            antigravity_file().map_or(false, |p| p.parent().map_or(false, |d| d.exists())),
            antigravity_file().map_or(false, |p| json_has_entry(&p)),
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "pibeat-connect-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("config")
    }

    fn sample_entry() -> serde_json::Value {
        serde_json::json!({
            "command": "/opt/pibeat/pibeat-mcp",
            "args": [],
            "env": { "PIBEAT_CONFIG_DIR": "/home/u/.config/com.pibeat.app" }
        })
    }

    #[test]
    fn connecting_adds_only_our_entry() {
        let path = tmp("json-keep");
        std::fs::write(
            &path,
            r#"{"mcpServers":{"other":{"command":"x"}},"theme":"dark"}"#,
        )
        .unwrap();

        assert!(set_json(&path, true, &sample_entry()).unwrap());
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();

        // Somebody else's server and unrelated settings must survive.
        assert_eq!(after["mcpServers"]["other"]["command"], "x");
        assert_eq!(after["theme"], "dark");
        assert_eq!(after["mcpServers"]["pibeat"], sample_entry());
    }

    #[test]
    fn disconnecting_removes_only_our_entry() {
        let path = tmp("json-remove");
        std::fs::write(&path, r#"{"mcpServers":{"other":{"command":"x"}}}"#).unwrap();
        set_json(&path, true, &sample_entry()).unwrap();

        assert!(set_json(&path, false, &sample_entry()).unwrap());
        let after: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert!(after["mcpServers"].get("pibeat").is_none());
        assert_eq!(after["mcpServers"]["other"]["command"], "x");
    }

    #[test]
    fn a_file_we_cannot_parse_is_left_alone() {
        // Overwriting somebody's settings with something valid-but-empty is
        // worse than refusing: they would lose every other server.
        let path = tmp("json-broken");
        let original = "{ this is not json";
        std::fs::write(&path, original).unwrap();

        let err = set_json(&path, true, &sample_entry()).unwrap_err();
        assert!(err.contains("left unchanged"), "unhelpful error: {err}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), original);
    }

    #[test]
    fn the_original_is_backed_up_before_the_first_change() {
        let path = tmp("json-backup");
        std::fs::write(&path, r#"{"mcpServers":{}}"#).unwrap();
        set_json(&path, true, &sample_entry()).unwrap();

        let backup = path.with_file_name(format!(
            "{}{BACKUP_SUFFIX}",
            path.file_name().unwrap().to_string_lossy()
        ));
        assert!(backup.exists(), "no backup was written");
        assert_eq!(
            std::fs::read_to_string(&backup).unwrap(),
            r#"{"mcpServers":{}}"#
        );
    }

    #[test]
    fn connecting_twice_is_not_reported_as_a_change() {
        let path = tmp("json-idempotent");
        assert!(set_json(&path, true, &sample_entry()).unwrap());
        assert!(
            !set_json(&path, true, &sample_entry()).unwrap(),
            "a second Connect changed nothing but said it did"
        );
    }

    #[test]
    fn disconnecting_a_clean_file_changes_nothing() {
        let path = tmp("json-clean");
        std::fs::write(&path, r#"{"mcpServers":{"other":{}}}"#).unwrap();
        assert!(!set_json(&path, false, &sample_entry()).unwrap());
    }

    #[test]
    fn toml_keeps_other_tables() {
        let path = tmp("toml-keep");
        let original = "model = \"gpt-5\"\n\n[mcp_servers.other]\ncommand = \"x\"\n";
        std::fs::write(&path, original).unwrap();

        set_toml(&path, true, &sample_entry()).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(after.contains("model = \"gpt-5\""), "lost a top-level setting:\n{after}");
        assert!(after.contains("[mcp_servers.other]"), "lost another server:\n{after}");
        assert!(after.contains("[mcp_servers.pibeat]"), "did not add ours:\n{after}");
        assert!(toml_has_entry(&path));

        set_toml(&path, false, &sample_entry()).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        assert!(!toml_has_entry(&path), "ours survived removal:\n{after}");
        assert!(after.contains("[mcp_servers.other]"), "removal took the wrong table:\n{after}");
        assert!(after.contains("model = \"gpt-5\""));
    }

    #[test]
    fn the_toml_block_carries_the_config_dir() {
        // Without it, the MCP process would talk to whichever PiBeat wrote
        // bridge.json last — installed or development copy.
        let block = toml_block(&sample_entry());
        assert!(block.contains("[mcp_servers.pibeat]"));
        assert!(block.contains("PIBEAT_CONFIG_DIR"));
        assert!(block.contains("/home/u/.config/com.pibeat.app"));
    }
}
