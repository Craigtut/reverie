import { defineConfig } from 'vite';
import { tanstackStart } from '@tanstack/react-start/plugin/vite';
import viteReact from '@vitejs/plugin-react';
import { content } from './content/plugin';

// TanStack Start in static-prerender (SSG) mode. The whole site is a single
// route, so prerendering produces one static index.html (the SEO + ARIA text
// layer + <head>); the WebGL canvas hydrates on top at runtime. crawlLinks is
// on so any future sub-routes get prerendered when linked.
export default defineConfig({
  server: {
    port: 3000,
  },
  build: {
    // @react-three/uikit registers its components with R3F via
    // extend({ ['Vanilla' + Component.name]: Component }) and renders the tag
    // 'vanilla' + Component.name, both computed from the class name AT
    // RUNTIME. Minification renames every uikit class to the same short id
    // (class e), so Container/Content/Svg all collide on one catalog key and
    // the last registration wins: every uikit element instantiates Svg and the
    // whole canvas crashes ("the svg component can not have any children"),
    // but only in production builds, since dev keeps class names. keepNames
    // preserves function/class .name through minification.
    rolldownOptions: {
      output: {
        keepNames: true,
      },
    },
  },
  resolve: {
    tsconfigPaths: true,
    // R3F runs its own reconciler that touches React internals; a second React
    // copy (ESM vs pre-bundled CJS) makes hooks read from a null dispatcher.
    // Force one React across the graph.
    dedupe: ['react', 'react-dom'],
  },
  optimizeDeps: {
    include: [
      'react',
      'react-dom',
      'react/jsx-runtime',
      'three',
      '@react-three/fiber',
      '@react-three/drei',
      '@react-three/uikit',
      'zustand',
    ],
  },
  ssr: {
    // Bundle the 3D stack into the SSR graph so it shares the same React.
    noExternal: [/@react-three\//, 'three'],
  },
  plugins: [
    content(),
    tanstackStart({
      prerender: {
        enabled: true,
        crawlLinks: true,
      },
    }),
    // React's Vite plugin must come after Start's plugin.
    viteReact(),
  ],
});
