#!/usr/bin/env node
// Node owns Vite and the Panda watcher on both macOS and Windows. Start
// the dev-channel desktop only after the configured Vite port is listening.
import { execFileSync, spawn } from 'node:child_process';
import { once } from 'node:events';
import { createServer } from 'vite';

const [mode, ...args] = process.argv.slice(2);
if (mode === 'desktop') {
  execFileSync(process.execPath, ['scripts/stage-bridge.mjs'], { stdio: 'inherit' });
}
const server = await createServer();
await server.listen();
server.printUrls();

const watcher = spawn(process.execPath, ['node_modules/@pandacss/dev/bin.js', '--watch'], {
  stdio: 'inherit',
});
const desktop =
  mode === 'desktop'
    ? spawn(
        process.execPath,
        [
          'scripts/tauri-channel.mjs',
          'dev',
          'node',
          'scripts/run-with-zig.mjs',
          'cargo',
          'run',
          '--manifest-path',
          'apps/desktop/src-tauri/Cargo.toml',
          ...args,
        ],
        { stdio: 'inherit' },
      )
    : null;

const processes = desktop ? [watcher, desktop] : [watcher];
try {
  const [code] = await Promise.race([
    ...processes.map(child => once(child, 'exit')),
    once(process, 'SIGINT'),
    once(process, 'SIGTERM'),
  ]);
  process.exitCode = typeof code === 'number' ? code : 0;
} finally {
  for (const child of processes) {
    if (child.exitCode === null && !child.signalCode) child.kill();
  }
  await server.close();
}
