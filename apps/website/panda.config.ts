import { defineConfig } from '@pandacss/dev';

// Panda's footprint here is intentionally small. The visible site is rendered
// inside a WebGL canvas (uikit), so Panda only styles the document shell and the
// prerendered SEO/accessibility DOM layer. The warm-neutral palette lives in
// src/brand/tokens.ts so both the canvas UI and this shell read one source.
export default defineConfig({
  preflight: true,
  include: ['./src/**/*.{ts,tsx}'],
  exclude: [],
  outdir: 'styled-system',
  jsxFramework: 'react',
  theme: {
    extend: {},
  },
});
