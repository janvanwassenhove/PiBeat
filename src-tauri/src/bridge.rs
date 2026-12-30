//! Localhost control bridge: how an outside AI app reaches a running PiBeat.
//!
//! `pibeat-mcp` (see `src-tauri/mcp/`) is started by Claude, Codex or
//! Antigravity as a separate process. It speaks MCP to the AI app and HTTP to
//! this bridge, so the AI edits and plays the same PiBeat the user is looking
//! at rather than a copy of it.
//!
//! mITyStudio's MCP server works directly on project files, which lets it run
//! with the studio closed. PiBeat has no projects folder — buffers live in the
//! frontend — and its interesting verbs (run, stop, read the log) need the
//! audio engine. So the bridge is live rather than file-based, and a tool
//! called while PiBeat is shut says exactly that.
//!
//! # Why this is not simply an open port
//!
//! Anything running as this user could otherwise make PiBeat play sound,
//! overwrite the buffer being worked on, or read the code in it. So:
//!
//! * it binds `127.0.0.1` only — never a routable address;
//! * every request carries a token generated per run, which is written to a
//!   file in the app config dir that only this user can read;
//! * the port is written next to it, so the MCP process finds the bridge
//!   without a fixed port that something else might already hold.
//!
//! It is off until the user connects an AI app in Settings.

use std::io::Read;
use std::net::{Ipv4Addr, SocketAddrV4, TcpListener};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::Arc;

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};

/// A code buffer as the frontend holds it.
///
/// Rust has no buffers of its own — the editor owns them — so the frontend
/// mirrors them here whenever they change, and the bridge writes back through
/// an event the frontend applies. Without the mirror an AI app could neither
/// read what the user is working on nor change it.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CodeBuffer {
    pub id: i64,
    pub name: String,
    pub code: String,
}

/// Everything the bridge needs that is not already in `AppState`.
#[derive(Default)]
pub struct BridgeState {
    /// Mirror of the editor's buffers, newest sync wins.
    pub buffers: Mutex<Vec<CodeBuffer>>,
    /// Which buffer the editor has in front.
    pub active_buffer: Mutex<Option<i64>>,
    /// Shared secret for this run; empty until the bridge starts.
    token: Mutex<String>,
    /// Port actually bound, 0 while stopped.
    port: AtomicU16,
    running: AtomicBool,
}

impl BridgeState {
    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Relaxed)
    }

    pub fn port(&self) -> u16 {
        self.port.load(Ordering::Relaxed)
    }

    pub fn token(&self) -> String {
        self.token.lock().clone()
    }
}

/// Where the MCP process looks for the port and token.
pub fn endpoint_file(config_dir: &std::path::Path) -> PathBuf {
    config_dir.join("bridge.json")
}

/// A token with enough entropy that guessing it is not a route in.
///
/// Uses the OS clock and the allocator rather than a crypto dependency: this
/// guards a loopback port against other software on the same machine, not
/// against an attacker who can already read this user's files — at which point
/// the token file is readable anyway.
fn generate_token() -> String {
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(48);
    for _ in 0..3 {
        let mut h = RandomState::new().build_hasher();
        h.write_u64(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
        );
        h.write_usize(&out as *const String as usize);
        out.push_str(&format!("{:016x}", h.finish()));
    }
    out
}

/// What the bridge can be asked to do.
///
/// Deliberately small, and deliberately the same verbs the in-app UI has.
/// There is no tool to read API keys, change settings or delete anything —
/// the same line mITyStudio draws.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum BridgeRequest {
    /// Version, whether audio is playing, which buffer is in front.
    Status,
    /// Every buffer with its code.
    ListBuffers,
    /// Replace one buffer's code, creating it when `id` is unknown.
    SetBuffer {
        id: Option<i64>,
        name: Option<String>,
        code: String,
    },
    /// Parse and parity-check without playing anything.
    Validate { code: String },
    /// Play code — the given code, or the active buffer when omitted.
    Run { code: Option<String> },
    /// Stop playback.
    Stop,
    /// Recent log lines, including parse warnings.
    Logs { limit: Option<usize> },
    /// Built-in samples and synths that a piece can use.
    Assets { query: Option<String> },
}

/// Why a request was refused, in words the AI app can act on.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BridgeError {
    pub error: String,
}

impl BridgeError {
    pub fn new(msg: impl Into<String>) -> Self {
        Self { error: msg.into() }
    }
}

/// Decide whether a request may proceed.
///
/// Split out from the server loop so the rule is testable without opening a
/// socket: a wrong token and a missing token must be refused alike, and a
/// constant-time compare keeps the answer from leaking the prefix.
pub fn authorise(expected: &str, presented: Option<&str>) -> Result<(), BridgeError> {
    let Some(presented) = presented else {
        return Err(BridgeError::new("missing bridge token"));
    };
    if expected.is_empty() {
        return Err(BridgeError::new("bridge is not running"));
    }
    if presented.len() != expected.len() {
        return Err(BridgeError::new("invalid bridge token"));
    }
    let equal = presented
        .bytes()
        .zip(expected.bytes())
        .fold(0u8, |acc, (a, b)| acc | (a ^ b))
        == 0;
    if equal {
        Ok(())
    } else {
        Err(BridgeError::new("invalid bridge token"))
    }
}

/// Bind the first free port in a small range on loopback.
///
/// A fixed port would collide with whatever else wanted it; a random high port
/// is harder to describe in a bug report. The chosen port is written to the
/// endpoint file, so nothing has to guess.
fn bind_loopback() -> std::io::Result<TcpListener> {
    let mut last_err = None;
    for port in 48_700u16..48_720 {
        let addr = SocketAddrV4::new(Ipv4Addr::LOCALHOST, port);
        match TcpListener::bind(addr) {
            Ok(l) => return Ok(l),
            Err(e) => last_err = Some(e),
        }
    }
    // Nothing in the range is free: let the OS choose rather than give up.
    TcpListener::bind(SocketAddrV4::new(Ipv4Addr::LOCALHOST, 0)).map_err(|e| last_err.unwrap_or(e))
}

/// Read a request body with a cap, so a wedged or hostile client cannot make
/// the app allocate without bound.
const MAX_BODY: usize = 4 * 1024 * 1024;

pub fn read_body(request: &mut tiny_http::Request) -> Result<String, BridgeError> {
    let len = request.body_length().unwrap_or(0);
    if len > MAX_BODY {
        return Err(BridgeError::new("request too large"));
    }
    let mut body = String::new();
    request
        .as_reader()
        .take(MAX_BODY as u64)
        .read_to_string(&mut body)
        .map_err(|e| BridgeError::new(format!("unreadable request: {e}")))?;
    Ok(body)
}

/// Start the bridge if it is not already running.
///
/// `handle` turns a request into a JSON reply; it is supplied by `lib.rs` so
/// this module stays free of the audio engine and can be tested on its own.
pub fn start<F>(
    state: Arc<BridgeState>,
    config_dir: PathBuf,
    handle: F,
) -> Result<u16, String>
where
    F: Fn(BridgeRequest) -> Result<serde_json::Value, BridgeError> + Send + Sync + 'static,
{
    if state.is_running() {
        return Ok(state.port());
    }

    let listener = bind_loopback().map_err(|e| format!("cannot bind loopback: {e}"))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("cannot read bound port: {e}"))?
        .port();
    let server =
        tiny_http::Server::from_listener(listener, None).map_err(|e| format!("bridge: {e}"))?;

    let token = generate_token();
    *state.token.lock() = token.clone();
    state.port.store(port, Ordering::Relaxed);
    state.running.store(true, Ordering::Relaxed);

    write_endpoint_file(&config_dir, port, &token)?;

    let handle = Arc::new(handle);
    let loop_state = Arc::clone(&state);
    std::thread::Builder::new()
        .name("pibeat-bridge".to_string())
        .spawn(move || {
            for mut request in server.incoming_requests() {
                let presented = request
                    .headers()
                    .iter()
                    .find(|h| h.field.equiv("X-PiBeat-Token"))
                    .map(|h| h.value.as_str().to_string());
                let expected = loop_state.token();

                let reply = match authorise(&expected, presented.as_deref()) {
                    Err(e) => Err(e),
                    Ok(()) => match read_body(&mut request) {
                        Err(e) => Err(e),
                        Ok(body) => match serde_json::from_str::<BridgeRequest>(&body) {
                            Err(e) => Err(BridgeError::new(format!("bad request: {e}"))),
                            Ok(req) => handle(req),
                        },
                    },
                };

                let (status, payload) = match reply {
                    Ok(value) => (200, value),
                    Err(e) => (
                        if e.error.contains("token") { 401 } else { 400 },
                        serde_json::to_value(&e).unwrap_or_default(),
                    ),
                };
                let body = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
                let response = tiny_http::Response::from_string(body).with_header(
                    tiny_http::Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..])
                        .expect("static header"),
                );
                let _ = request.respond(response.with_status_code(status));
            }
            loop_state.running.store(false, Ordering::Relaxed);
        })
        .map_err(|e| format!("cannot start bridge thread: {e}"))?;

    eprintln!("[bridge] listening on 127.0.0.1:{port}");
    Ok(port)
}

/// Write where the bridge is, for the MCP process to read.
fn write_endpoint_file(config_dir: &std::path::Path, port: u16, token: &str) -> Result<(), String> {
    std::fs::create_dir_all(config_dir)
        .map_err(|e| format!("cannot create {}: {e}", config_dir.display()))?;
    let path = endpoint_file(config_dir);
    let body = serde_json::json!({ "port": port, "token": token }).to_string();
    std::fs::write(&path, body).map_err(|e| format!("cannot write {}: {e}", path.display()))?;

    // The token is the whole access control, so on Unix take the file's
    // permissions down to this user. Windows inherits the config dir's ACL,
    // which is already per-user.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(())
}

/// Remove the endpoint file, so a stale port is not advertised after a quit.
pub fn clear_endpoint_file(config_dir: &std::path::Path) {
    let _ = std::fs::remove_file(endpoint_file(config_dir));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_correct_token_is_accepted() {
        assert!(authorise("abc123", Some("abc123")).is_ok());
    }

    #[test]
    fn a_wrong_or_missing_token_is_refused() {
        // Anything running as this user could otherwise drive the app.
        assert!(authorise("abc123", Some("abc124")).is_err());
        assert!(authorise("abc123", None).is_err());
        assert!(authorise("abc123", Some("")).is_err());
        // A prefix must not pass: length is checked before the compare.
        assert!(authorise("abc123", Some("abc")).is_err());
        assert!(authorise("abc123", Some("abc1234")).is_err());
    }

    #[test]
    fn nothing_is_accepted_while_the_bridge_is_stopped() {
        // An empty expected token means "not running" — it must not mean
        // "everything matches".
        assert!(authorise("", Some("")).is_err());
        assert!(authorise("", None).is_err());
        assert!(authorise("", Some("anything")).is_err());
    }

    #[test]
    fn tokens_differ_between_runs() {
        let a = generate_token();
        let b = generate_token();
        assert_ne!(a, b, "a token reused across runs would outlive its purpose");
        assert!(a.len() >= 32, "token should be long enough not to guess");
    }

    #[test]
    fn requests_round_trip_through_json() {
        // The MCP process builds these from another crate, so the wire format
        // is a contract between the two.
        let cases = vec![
            BridgeRequest::Status,
            BridgeRequest::ListBuffers,
            BridgeRequest::SetBuffer {
                id: Some(2),
                name: None,
                code: "play :c4".into(),
            },
            BridgeRequest::Validate {
                code: "sleep 1".into(),
            },
            BridgeRequest::Run { code: None },
            BridgeRequest::Stop,
            BridgeRequest::Logs { limit: Some(20) },
            BridgeRequest::Assets {
                query: Some("kick".into()),
            },
        ];
        for case in cases {
            let json = serde_json::to_string(&case).expect("serialise");
            let back: BridgeRequest = serde_json::from_str(&json).expect("deserialise");
            assert_eq!(case, back, "round trip changed {json}");
        }
    }

    #[test]
    fn the_action_tag_is_what_the_mcp_crate_sends() {
        // Renaming a variant would silently break the other crate, which has
        // no compile-time link to this one.
        let json = serde_json::to_string(&BridgeRequest::Stop).unwrap();
        assert_eq!(json, r#"{"action":"stop"}"#);
        let json = serde_json::to_string(&BridgeRequest::Run { code: None }).unwrap();
        assert_eq!(json, r#"{"action":"run","code":null}"#);
    }

    #[test]
    fn the_endpoint_file_is_written_where_the_mcp_process_looks() {
        let dir = std::env::temp_dir().join(format!("pibeat-bridge-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        write_endpoint_file(&dir, 48_701, "tok").expect("write");

        let raw = std::fs::read_to_string(endpoint_file(&dir)).expect("read back");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("parse");
        assert_eq!(value["port"], 48_701);
        assert_eq!(value["token"], "tok");

        clear_endpoint_file(&dir);
        assert!(
            !endpoint_file(&dir).exists(),
            "a stale endpoint file would point the MCP process at a dead port"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_new_run_replaces_the_previous_runs_endpoint_file() {
        // PiBeat quitting does not remove our entry from the AI app's
        // settings, so the next time the AI app starts pibeat-mcp it reads
        // this file. If it still held the previous run's port and token, the
        // MCP process would knock on a dead port and report PiBeat as shut
        // while it is open on screen. Reopening the bridge has to overwrite
        // the file, not leave the old one standing.
        let dir = std::env::temp_dir().join(format!("pibeat-bridge-restart-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);

        write_endpoint_file(&dir, 48_700, "token-from-the-previous-run").expect("first run");
        write_endpoint_file(&dir, 48_713, "token-from-this-run").expect("second run");

        let raw = std::fs::read_to_string(endpoint_file(&dir)).expect("read back");
        let value: serde_json::Value = serde_json::from_str(&raw).expect("parse");
        assert_eq!(value["port"], 48_713, "the MCP process would use a dead port");
        assert_eq!(
            value["token"], "token-from-this-run",
            "the MCP process would present a token this run does not accept"
        );

        // And the token the previous run issued must no longer be accepted,
        // or a stale copy of it would still open the bridge.
        let state = BridgeState::default();
        *state.token.lock() = "token-from-this-run".to_string();
        state.running.store(true, Ordering::SeqCst);
        assert!(
            authorise(&state.token(), Some("token-from-the-previous-run")).is_err(),
            "a token from an earlier run was still accepted"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
