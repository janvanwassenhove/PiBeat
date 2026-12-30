/**
 * The editor's side of the MCP bridge.
 *
 * Rust answers an AI app's read-only questions by itself, but it has no
 * buffers of its own — the editor owns those — and it deliberately does not
 * start playback behind the editor's back. So two things happen here:
 *
 *  * buffers are mirrored into Rust whenever they change, so `list_buffers`
 *    shows what the user is actually looking at;
 *  * `set_buffer`, `run` and `stop` arrive as an `mcp-apply` event and are
 *    carried out through the same store actions the buttons use, which keeps
 *    the playing-buffer marker, line highlighting and timeline in step.
 *
 * See src-tauri/src/bridge.rs for the other half.
 */
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { useStore } from './store';

interface McpApply {
  action: 'set_buffer' | 'run' | 'stop';
  id?: number | null;
  name?: string | null;
  code?: string | null;
}

/** Push the current buffers into Rust. Cheap, and only on actual change. */
function syncBuffers(): void {
  const { buffers, activeBufferId } = useStore.getState();
  invoke('sync_buffers', {
    buffers: buffers.map((b) => ({ id: b.id, name: b.name, code: b.code })),
    activeId: activeBufferId ?? null,
  }).catch(() => {
    // No Tauri bridge (browser/test), or the command is not registered yet.
  });
}

function applyMcpCommand(payload: McpApply): void {
  const state = useStore.getState();
  switch (payload.action) {
    case 'set_buffer': {
      const code = payload.code ?? '';
      const target =
        payload.id != null
          ? state.buffers.find((b) => b.id === payload.id)
          : undefined;
      if (target) {
        state.updateBufferCode(target.id, code);
        state.setActiveBuffer(target.id);
      } else {
        // An unknown id means "make me a new one" rather than an error: the
        // AI app cannot know the editor's ids before it has listed them.
        state.addBuffer();
        const after = useStore.getState().buffers;
        const created = after.length > 0 ? after[after.length - 1] : undefined;
        if (created) {
          state.updateBufferCode(created.id, code);
          state.setActiveBuffer(created.id);
        }
      }
      syncBuffers();
      break;
    }
    case 'run': {
      if (payload.code) {
        // Code sent straight to run still lands in the editor first, so the
        // user can see and keep what was played.
        applyMcpCommand({ action: 'set_buffer', id: state.activeBufferId, code: payload.code });
      }
      void useStore.getState().runCode();
      break;
    }
    case 'stop':
      void state.stopAudio();
      break;
  }
}

/**
 * Start mirroring and listening. Returns a teardown function.
 */
export function startMcpBridge(): () => void {
  let unlisten: (() => void) | undefined;
  let cancelled = false;

  listen<McpApply>('mcp-apply', (event) => {
    if (!cancelled) applyMcpCommand(event.payload);
  })
    .then((fn) => {
      if (cancelled) fn();
      else unlisten = fn;
    })
    .catch(() => {
      // Not running under Tauri; nothing can reach us anyway.
    });

  syncBuffers();

  // Mirror on change rather than on a timer: an AI app reading a buffer
  // mid-keystroke should see the keystroke, and an idle editor should cost
  // nothing.
  let previous = '';
  const unsubscribe = useStore.subscribe((state) => {
    const signature = JSON.stringify({
      a: state.activeBufferId,
      b: state.buffers.map((x) => [x.id, x.name, x.code.length, x.code]),
    });
    if (signature !== previous) {
      previous = signature;
      syncBuffers();
    }
  });

  return () => {
    cancelled = true;
    unsubscribe();
    try {
      unlisten?.();
    } catch {
      // The event bridge may already be gone while the window closes.
    }
  };
}
