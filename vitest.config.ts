import { defineConfig } from 'vitest/config';

// Isolated config for the pure-logic unit tests (domain, stores, services, terminal/frameModel
// and the logic modules beside components).
// Intentionally does not import or extend vite.config.ts: these modules have no
// DOM or Tauri coupling, so they run under a plain Node environment, no plugins.
export default defineConfig({
  test: {
    include: ['apps/desktop/web/{components,domain,services,store,terminal}/**/*.test.ts'],
    environment: 'node',
  },
});
