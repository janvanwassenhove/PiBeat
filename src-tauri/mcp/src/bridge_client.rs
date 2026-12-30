//! Talking to a running PiBeat.
//!
//! The app writes its port and token to `bridge.json` in its config dir when
//! an AI app is connected. We read that file on every call rather than caching
//! it: PiBeat may be started, stopped and started again on a different port
//! while this process stays alive for the whole AI session.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Where PiBeat keeps `bridge.json`, matching Tauri's `app_config_dir` for
/// identifier `com.pibeat.app`.
pub fn config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|p| PathBuf::from(p).join("com.pibeat.app"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME").map(|p| {
            PathBuf::from(p)
                .join("Library/Application Support")
                .join("com.pibeat.app")
        })
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|p| PathBuf::from(p).join(".config")))
            .map(|p| p.join("com.pibeat.app"))
    }
}

#[derive(Debug, Deserialize)]
struct Endpoint {
    port: u16,
    token: String,
}

/// The one error an AI app sees when PiBeat is not up.
///
/// Worth being explicit rather than returning a connection error: "start
/// PiBeat" is something the user can act on, "connection refused" is not.
pub const NOT_RUNNING: &str =
    "PiBeat is not running, or no AI app is connected in its Settings. \
     Start PiBeat and connect this app under Settings > AI apps, then retry.";

fn read_endpoint() -> Result<Endpoint, String> {
    // PIBEAT_CONFIG_DIR lets a development copy be driven instead of the
    // installed app, which is how the Connect button distinguishes the two.
    let dir = std::env::var_os("PIBEAT_CONFIG_DIR")
        .map(PathBuf::from)
        .or_else(config_dir)
        .ok_or_else(|| NOT_RUNNING.to_string())?;
    let raw = std::fs::read_to_string(dir.join("bridge.json")).map_err(|_| NOT_RUNNING.to_string())?;
    serde_json::from_str(&raw).map_err(|e| format!("unreadable bridge.json: {e}"))
}

/// Send one request to the running app.
pub fn call<T: Serialize>(request: &T) -> Result<serde_json::Value, String> {
    let endpoint = read_endpoint()?;
    let url = format!("http://127.0.0.1:{}/", endpoint.port);
    let body = serde_json::to_string(request).map_err(|e| e.to_string())?;

    let response = ureq::post(&url)
        .header("X-PiBeat-Token", &endpoint.token)
        .header("Content-Type", "application/json")
        .send(body.as_bytes());

    let mut response = match response {
        Ok(r) => r,
        // A stale bridge.json after PiBeat quit is the common case, and it
        // reads as a connection failure.
        Err(ureq::Error::StatusCode(code)) => {
            return Err(format!("PiBeat refused the request (HTTP {code})"))
        }
        Err(_) => return Err(NOT_RUNNING.to_string()),
    };

    let text = response
        .body_mut()
        .read_to_string()
        .map_err(|e| format!("unreadable reply: {e}"))?;
    let value: serde_json::Value =
        serde_json::from_str(&text).map_err(|e| format!("unreadable reply: {e}"))?;
    if let Some(error) = value.get("error").and_then(|e| e.as_str()) {
        return Err(error.to_string());
    }
    Ok(value)
}
