import React, { useCallback, useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';

/**
 * Connect PiBeat to the AI app the user already pays for.
 *
 * Ported from mITyStudio's Settings > Connect. One button per app; pressing it
 * adds a single `pibeat` entry to that app's own settings file (backed up
 * first) and starts the local bridge, so the AI can read and play the buffers
 * the user is looking at. Disconnect removes exactly that entry.
 */

type AiApp = 'claude' | 'claude_code' | 'codex' | 'antigravity';

interface AppRow {
  app: AiApp;
  label: string;
  /** Whether we found that app on this computer. */
  installed: boolean;
  connected: boolean;
}

interface Status {
  apps: AppRow[];
  bridge_running: boolean;
  /** Whether the pibeat-mcp executable is where we expect it. */
  mcp_available: boolean;
}

const AiAppsPanel: React.FC = () => {
  const [status, setStatus] = useState<Status | null>(null);
  const [busy, setBusy] = useState<AiApp | null>(null);
  const [error, setError] = useState('');

  const refresh = useCallback(async () => {
    try {
      setStatus(await invoke<Status>('ai_app_status'));
    } catch (e) {
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  const toggle = useCallback(
    async (row: AppRow) => {
      setBusy(row.app);
      setError('');
      try {
        await invoke('set_ai_app_connected', {
          appKind: row.app,
          connected: !row.connected,
        });
        await refresh();
      } catch (e) {
        setError(String(e));
      } finally {
        setBusy(null);
      }
    },
    [refresh],
  );

  if (!status) {
    return <div className="ai-apps-panel"><p className="ai-apps-hint">Checking…</p></div>;
  }

  return (
    <div className="ai-apps-panel">
      <p className="ai-apps-hint">
        Drive PiBeat from the AI app you already pay for — it writes and plays
        code here, and no API key is used. Quit and restart that app after
        connecting.
      </p>

      {!status.mcp_available && (
        <p className="ai-apps-warning">
          The <code>pibeat-mcp</code> helper was not found next to PiBeat, so
          connecting would point the AI app at nothing. Reinstall PiBeat, or
          build it with <code>cargo build --release -p pibeat-mcp</code>.
        </p>
      )}

      <ul className="ai-apps-list">
        {status.apps.map((row) => (
          <li key={row.app} className="ai-apps-row">
            <span className="ai-apps-name">
              {row.label}
              {!row.installed && <span className="ai-apps-missing"> — not found</span>}
            </span>
            <button
              className={`ai-apps-btn${row.connected ? ' ai-apps-btn--on' : ''}`}
              disabled={busy !== null || !row.installed || !status.mcp_available}
              onClick={() => void toggle(row)}
            >
              {busy === row.app ? '…' : row.connected ? 'Disconnect' : 'Connect'}
            </button>
          </li>
        ))}
      </ul>

      {error && <p className="ai-apps-error">{error}</p>}

      <p className="ai-apps-hint ai-apps-foot">
        {status.bridge_running
          ? 'PiBeat is reachable by a connected AI app.'
          : 'The bridge starts when you connect an app.'}{' '}
        An AI app can read and change your buffers and make sound; it cannot
        read your API keys or delete anything.
      </p>
    </div>
  );
};

export default AiAppsPanel;
