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
  // A universal build compiles each architecture separately, and each of
  // those compilations resolves externalBin against its OWN triple — the
  // build script fails with "resource path binaries/pibeat-mcp-
  // aarch64-apple-darwin doesn't exist" if only the lipo'd file is there.
  // So write all three: one per architecture for the per-arch builds, and
  // the universal one for the bundling step.
  const arches = ['aarch64-apple-darwin', 'x86_64-apple-darwin'];
  const built = arches.map((arch) => {
    const path = buildFor(arch);
    const staged = join(outDir, `pibeat-mcp-${arch}`);
    copyFileSync(path, staged);
    console.log(`sidecar: ${staged}`);
    return path;
  });
  const dest = join(outDir, 'pibeat-mcp-universal-apple-darwin');
  run('lipo', ['-create', '-output', dest, ...built]);
  console.log(`sidecar: ${dest} (universal)`);
} else {
  const built = buildFor(target);
  const suffix = target.includes('windows') ? '.exe' : '';
  const dest = join(outDir, `pibeat-mcp-${target}${suffix}`);
  copyFileSync(built, dest);
  console.log(`sidecar: ${dest}`);
}

// Fail here rather than three minutes into a Rust build with a message about
// a missing resource path.
const expected =
  target === 'universal-apple-darwin'
    ? [
        'pibeat-mcp-aarch64-apple-darwin',
        'pibeat-mcp-x86_64-apple-darwin',
        'pibeat-mcp-universal-apple-darwin',
      ]
    : [`pibeat-mcp-${target}${target.includes('windows') ? '.exe' : ''}`];
for (const name of expected) {
  if (!existsSync(join(outDir, name))) {
    throw new Error(`sidecar ${name} was not produced`);
  }
}
