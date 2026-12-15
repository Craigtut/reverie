import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

import { defineConfig } from 'vite';
import react from '@vitejs/plugin-react';

// The app version, read from the root package.json at build time so the About
// footer always reflects the bundled build (package.json is the version source
// of truth that set-version.mjs keeps in sync across every manifest).
const appVersion = JSON.parse(
  readFileSync(fileURLToPath(new URL('./package.json', import.meta.url)), 'utf8'),
).version as string;

const devHost = process.env.TAURI_DEV_HOST || undefined;
const devPort = Number(process.env.REVERIE_WEB_PORT) || 1420;

export default defineConfig({
  root: 'apps/desktop/web',
  plugins: [react()],
  define: {
    __APP_VERSION__: JSON.stringify(appVersion),
  },
  // Desktop dev serves loopback on 1420. Mobile dev sets REVERIE_WEB_PORT so it
  // never collides with a running desktop dev server, and the Tauri CLI sets
  // TAURI_DEV_HOST when a physical iOS device must reach the server.
  server: {
    host: devHost ?? '127.0.0.1',
    port: devPort,
    strictPort: true,
    hmr: devHost ? { protocol: 'ws', host: devHost, port: devPort + 1 } : undefined,
    watch: { ignored: ['**/src-tauri/**', '**/gen/**'] },
  },
  clearScreen: false,
  build: {
    outDir: 'dist',
    emptyOutDir: true,
  },
});
