//! MCP server for PiBeat.
//!
//! Started by the AI app the user already subscribes to — Claude Desktop,
//! Claude Code, ChatGPT/Codex or Antigravity — which does the thinking and
//! calls these tools. No provider API key is involved.
//!
//!     pibeat-mcp                  run (stdio, started by the AI app)
//!     pibeat-mcp --print-config   show how to connect each AI app
//!
//! Modelled on mITyStudio's `app/mcp_server.py`, with one deliberate
//! difference. That server works on project files and so runs whether the
//! studio is open or not. PiBeat keeps its buffers in the editor and its
//! verbs — run, stop, read the log — need the audio engine, so every tool
//! here goes through the running app and says so plainly when it is shut.
//!
//! See docs/MCP.md.

mod bridge_client;
mod connect;

use rmcp::handler::server::tool::ToolRouter;
use rmcp::handler::server::wrapper::Parameters;
use rmcp::model::{ServerCapabilities, ServerConfig};
use rmcp::{tool, tool_handler, tool_router, ErrorData, ServerHandler};
use serde::{Deserialize, Serialize};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetBufferArgs {
    /// Which buffer to write. Omit to create a new one.
    pub id: Option<i64>,
    /// Name for a new buffer. Ignored when `id` names an existing buffer.
    pub name: Option<String>,
    /// The complete Sonic Pi code for the buffer. Replaces what was there.
    pub code: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct CodeArgs {
    /// Sonic Pi code to check.
    pub code: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RunArgs {
    /// Code to play. Omit to play the buffer the editor has in front.
    pub code: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct LogsArgs {
    /// How many of the most recent lines to return. Default 50.
    pub limit: Option<usize>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct AssetsArgs {
    /// Filter on name, e.g. "kick" or "bass". Omit for everything.
    pub query: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
enum Request {
    Status,
    ListBuffers,
    SetBuffer {
        id: Option<i64>,
        name: Option<String>,
        code: String,
    },
    Validate {
        code: String,
    },
    Run {
        code: Option<String>,
    },
    Stop,
    Logs {
        limit: Option<usize>,
    },
    Assets {
        query: Option<String>,
    },
}

fn send(request: Request) -> Result<rmcp::model::CallToolResult, ErrorData> {
    match bridge_client::call(&request) {
        Ok(value) => Ok(rmcp::model::CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(
                serde_json::to_string_pretty(&value).unwrap_or_else(|_| value.to_string()),
            ),
        ])),
        Err(message) => Err(ErrorData::internal_error(message, None)),
    }
}

#[derive(Clone)]
pub struct PiBeat {
    tool_router: ToolRouter<Self>,
}

#[tool_router]
impl PiBeat {
    pub fn new() -> Self {
        Self {
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "The Sonic Pi dialect PiBeat actually supports, what it does differently, \
                       and how to write code it will play. Read this once before writing code."
    )]
    fn get_pibeat_guide(&self) -> Result<rmcp::model::CallToolResult, ErrorData> {
        // Static, so it answers even with PiBeat shut — it is the one thing
        // that needs no running app, and it is what stops an AI app inventing
        // syntax PiBeat cannot parse.
        Ok(rmcp::model::CallToolResult::success(vec![
            rmcp::model::ContentBlock::text(GUIDE),
        ]))
    }

    #[tool(description = "Whether PiBeat is running, what it is playing, and which buffer is in front.")]
    fn get_status(&self) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Status)
    }

    #[tool(description = "Every code buffer open in the editor, with its code.")]
    fn list_buffers(&self) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::ListBuffers)
    }

    #[tool(
        description = "Replace a buffer's code, or create a new buffer. The editor shows the \
                       change immediately. Does not play anything — call run_code for that."
    )]
    fn set_buffer(
        &self,
        Parameters(args): Parameters<SetBufferArgs>,
    ) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::SetBuffer {
            id: args.id,
            name: args.name,
            code: args.code,
        })
    }

    #[tool(
        description = "Parse code and report errors, warnings and which Sonic Pi features are \
                       unsupported — without playing it. Use this before run_code."
    )]
    fn validate_code(
        &self,
        Parameters(args): Parameters<CodeArgs>,
    ) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Validate { code: args.code })
    }

    #[tool(description = "Play code through PiBeat's audio engine. This makes sound on the user's speakers.")]
    fn run_code(
        &self,
        Parameters(args): Parameters<RunArgs>,
    ) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Run { code: args.code })
    }

    #[tool(description = "Stop playback.")]
    fn stop_playback(&self) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Stop)
    }

    #[tool(description = "Recent log lines, including parse warnings and engine errors.")]
    fn get_logs(
        &self,
        Parameters(args): Parameters<LogsArgs>,
    ) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Logs { limit: args.limit })
    }

    #[tool(description = "Built-in samples and synths a piece can use. Never invent names that are not in this list.")]
    fn search_assets(
        &self,
        Parameters(args): Parameters<AssetsArgs>,
    ) -> Result<rmcp::model::CallToolResult, ErrorData> {
        send(Request::Assets { query: args.query })
    }
}

#[tool_handler]
impl ServerHandler for PiBeat {
    fn get_info(&self) -> ServerConfig {
        // ServerConfig is non-exhaustive, so build from Default and set the
        // two fields we care about rather than a struct literal.
        let mut config = ServerConfig::default();
        config.instructions = Some(
            "Write and play Sonic Pi code in PiBeat, a live-coding music app running on \
             this computer. Call get_pibeat_guide once before writing code — PiBeat \
             supports a subset of Sonic Pi and the guide says which. Then validate_code \
             before run_code, and never invent sample or synth names that search_assets \
             does not return. run_code makes sound on the user's speakers."
                .into(),
        );
        config.capabilities = ServerCapabilities::builder().enable_tools().build();
        // Default takes the crate's build env, which names the SDK rather
        // than this server. The AI app shows this name to the user.
        config.server_info.name = "pibeat".into();
        config.server_info.title = Some("PiBeat".into());
        config.server_info.version = env!("CARGO_PKG_VERSION").into();
        config
    }
}

const GUIDE: &str = include_str!("guide.md");

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|a| a == "--print-config") {
        print!("{}", connect::connection_config());
        return Ok(());
    }

    use rmcp::transport::stdio;
    use rmcp::ServiceExt;
    let service = PiBeat::new().serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
