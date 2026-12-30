# Use your own AI subscription (MCP)

PiBeat can be driven by the AI app you already pay for. That app does the
thinking and calls PiBeat's tools, so there is no API key and no per-provider
model setup.

| Subscription | App to use |
|---|---|
| Claude | Claude desktop app or Claude Code |
| ChatGPT | ChatGPT desktop app or Codex |
| Google AI | Antigravity |

This is separate from the Agent Chat inside PiBeat, which talks to OpenAI,
Anthropic or Gemini with an API key. Here you chat in the AI app, and it
changes what is in your editor.

## Connect

In PiBeat, click the **robot icon** in the toolbar to open the Agent panel,
then the **gear** for AI Settings. **Use your own AI subscription** is at the
top, above the API keys. Press **Connect** next to your AI app, quit that app
completely, start it again, and it is ready.

The same panel is in **About** (click the PiBeat logo) if you prefer it there.

The button adds one `pibeat` entry to that app's own settings file and keeps a
backup next to it (`*.pibeat-backup`). Disconnect removes the entry. A settings
file PiBeat cannot parse is left alone, with an error saying so — overwriting
someone's other MCP servers with something valid-but-empty would be worse than
refusing.

To do it by hand, run `pibeat-mcp --print-config`.

Then ask, for example: *"In PiBeat, write me a four-on-the-floor techno loop
with a tb303 bassline at 128 bpm and play it."*

## Tools

| Tool | Does |
|---|---|
| `get_pibeat_guide` | the Sonic Pi subset PiBeat supports, and what bites |
| `get_status` | is PiBeat up, is it playing, which buffer is in front |
| `list_buffers` | every buffer with its code |
| `set_buffer` | write a buffer, or make a new one |
| `validate_code` | parse and parity-check **without** playing |
| `run_code` | play it — this makes sound on the user's speakers |
| `stop_playback` | stop |
| `get_logs` | what the engine said, including parse warnings |
| `search_assets` | the samples and synths that exist |

There is no tool to read API keys, change settings or delete anything.

`get_pibeat_guide` answers even with PiBeat closed — it is what stops an AI app
inventing Sonic Pi syntax PiBeat cannot parse. Everything else needs PiBeat
running and says so plainly when it is not.

## How it works

```
AI app  ──stdio/MCP──>  pibeat-mcp  ──HTTP/localhost──>  PiBeat
```

- `pibeat-mcp` is a separate process the AI app starts. It ships next to
  PiBeat (`src-tauri/mcp/`, its own crate).
- PiBeat opens a loopback-only port when you connect an app, and writes the
  port and a per-run token to `bridge.json` in its config folder. Every request
  carries that token, so other software on the machine cannot drive your
  studio or read your code.
- Reads (status, logs, assets, validate) are answered by PiBeat's Rust side
  directly. Writes and playback are handed to the editor, which carries them
  out through the same actions the buttons use — so the playing-buffer marker,
  line highlighting and timeline stay in step.
- Changes appear in the editor immediately, and Ctrl+Z undoes them.

### Why this is live rather than file-based

mITyStudio's MCP server works on project files, so it runs whether the studio
is open or not. PiBeat keeps its buffers in the editor, and its interesting
verbs — run, stop, read the log — need the audio engine. A file-based server
could write code but never play it, which is most of the point of PiBeat.

The cost is that PiBeat has to be running. A tool called while it is shut
returns *"PiBeat is not running, or no AI app is connected in its Settings"*,
which is something you can act on.

## When a connected app says PiBeat is not running

PiBeat reopens the bridge at launch whenever an AI app is connected, so
connecting once is enough — you do not have to press Connect again after a
restart. If a tool still reports PiBeat as shut while it is open:

1. **Restart the AI app completely.** Claude Desktop in particular keeps
   running in the tray or menu bar; quitting the window is not enough. The AI
   app only reads its MCP config at startup.
2. **Check Settings > About** — if the button next to your app says *Connect*
   rather than *Disconnect*, the entry is not there.
3. **Check you connected in the same PiBeat** you are running. A development
   build and an installed build keep separate config folders.

## Development copy

The Connect button records which PiBeat you pressed it in
(`PIBEAT_CONFIG_DIR`), so a development build and an installed build do not
fight over one `bridge.json`. Press Connect in the one you want to drive.

Build the helper with:

```
cargo build --release -p pibeat-mcp
```

## What an AI app can and cannot do

**Can:** read all your buffers, replace their contents, create buffers, play
and stop audio, read the log.

**Cannot:** read your API keys or settings, delete buffers or files, reach
anything outside PiBeat, or do any of the above while PiBeat is closed or no
app is connected.

## How it ships

`pibeat-mcp` is a Tauri `externalBin`, so the bundler installs it next to the
PiBeat executable — which is where `ai_connect::mcp_executable()` looks. The
sidecar is built by `scripts/build-sidecar.mjs`, which `beforeBuildCommand`
runs, so a normal `npm run tauri build` produces it. On macOS the app is
universal, so the sidecar is lipo'd from both architectures.

If you build the Rust side alone and the Connect buttons stay disabled, run
`npm run build:sidecar` once.
