//! `--print-config`: how to connect each AI app by hand.
//!
//! The Connect button in PiBeat's Settings does this for you; this output is
//! for when that fails, for an unusual install, or for someone who would
//! rather see what is being written to their config than trust a button.
//!
//! The file-writing itself lives in the app (`src-tauri/src/ai_connect.rs`),
//! which knows where it is installed and owns the backup/rollback rules.

use serde_json::json;

pub const NAME: &str = "pibeat";

/// This executable, as an AI app would have to spell it.
fn exe() -> String {
    std::env::current_exe()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|_| "pibeat-mcp".to_string())
}

pub fn connection_config() -> String {
    let exe = exe();
    let entry = json!({ "command": exe, "args": [] });
    let as_json =
        serde_json::to_string_pretty(&json!({ "mcpServers": { NAME: entry } })).unwrap_or_default();

    format!(
        "\
Claude desktop app
  Easiest: PiBeat > Settings > AI apps > Connect. By hand: merge this into
  claude_desktop_config.json and restart Claude.

{as_json}

Claude Code
  Run in a terminal:

claude mcp add {NAME} --scope user -- \"{exe}\"

ChatGPT desktop app and Codex
  Add to .codex/config.toml in your user folder, then restart:

[mcp_servers.{NAME}]
command = {exe_quoted}
args = []
startup_timeout_sec = 60
tool_timeout_sec = 120

Google Antigravity
  Merge the same JSON as for the Claude desktop app into
  .gemini/config/mcp_config.json in your user folder.

PiBeat itself must be running, with an AI app connected in Settings, before
these tools can do anything.
",
        exe_quoted = serde_json::to_string(&exe).unwrap_or_default()
    )
}
