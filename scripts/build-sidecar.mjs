/**
 * Build the pibeat-mcp sidecar and put it where Tauri's bundler expects it.
 *
 * Tauri ships an externalBin as `<name>-<target-triple>` and installs it next
 * to the app binary with the triple stripped, which is exactly where
 * ai_connect::mcp_executable() looks for it.
 *
 * Without this the Connect button would be in every release and find nothing
 * to connect to.
 *
 * Set SIDECAR_TARGET to cross-build; `universal-apple-darwin` builds both Mac
 * architectures and lipos them, which is what the release workflow asks for.
 */
import { execFileSync } from 'node:child_process';
import { mkdirSync, copyFileSync, existsSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const root = join(dirname(fileURLToPath(import.meta.url)), '..');
const manifest = join(root, 'src-tauri', 'mcp', 'Cargo.toml');
const outDir = join(root, 'src-tauri', 'binaries');

const run = (cmd, args) =>
  execFileSync(cmd, args, { stdio: 'inherit', cwd: root });

function hostTriple() {
  const out = execFileSync('rustc', ['-vV'], { encoding: 'utf8' });
  const line = out.split('\n').find((l) => l.startsWith('host:'));
  if (!line) throw new Error('could not read the host triple from rustc -vV');
  return line.slice('host:'.length).trim();
}

function buildFor(triple) {
  run('cargo', ['build', '--release', '--manifest-path', manifest, '--target', triple]);
  const exe = triple.includes('windows') ? 'pibeat-mcp.exe' : 'pibeat-mcp';
  return join(root, 'src-tauri', 'mcp', 'target', triple, 'release', exe);
}

const target = process.env.SIDECAR_TARGET || hostTriple();
mkdirSync(outDir, { recursive: true });

if (target === 'universal-apple-darwin') {
  const arm = buildFor('aarch64-apple-darwin');
  const intel = buildFor('x86_64-apple-darwin');
  const dest = join(outDir, 'pibeat-mcp-universal-apple-darwin');
  run('lipo', ['-create', '-output', dest, arm, intel]);
  console.log(`sidecar: ${dest} (universal)`);
} else {
  const built = buildFor(target);
  const suffix = target.includes('windows') ? '.exe' : '';
  const dest = join(outDir, `pibeat-mcp-${target}${suffix}`);
  copyFileSync(built, dest);
  console.log(`sidecar: ${dest}`);
}

if (!existsSync(outDir)) throw new Error('sidecar was not produced');
