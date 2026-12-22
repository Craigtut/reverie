// The Reverie brand palette, lifted from the desktop app's
// apps/desktop/web/themes/appShell.ts so the marketing site matches the product.
// Warm-neutral monochrome: a single ramp from near-black to near-cream, with
// status colors as the only real hue (used sparingly). Both themes are
// first-class per docs/design-vision.md.
//
// One deliberate divergence: the DARK text ramp runs brighter than the
// product's, because on this site every glyph passes through the CRT glass
// (vignette + grain + scanlines) which eats a step of contrast. Same hue
// family, one notch lighter per step.
//
// One source, two consumers: the WebGL/uikit canvas reads these as numbers/hex,
// and the DOM shell reads them as CSS strings. Keep this module framework-free.

export type ThemeMode = 'dark' | 'light';

export interface Palette {
  bg: string;
  bgDeep: string;
  surface1: string;
  surface2: string;
  surface3: string;
  surfaceHi: string;
  lineFaint: string;
  line: string;
  lineStrong: string;
  text: string;
  text2: string;
  text3: string;
  text4: string;
  dotBg: string;
  dotAmbient: string;
  dotBright: string;
  rim1: string;
  rim2: string;
  glow: string;
  good: string;
  warn: string;
  bad: string;
  selection: string;
  terminalBg: string;
}

export const DARK: Palette = {
  bg: '#0B0A09',
  bgDeep: '#060605',
  surface1: '#131210',
  surface2: '#1A1816',
  surface3: '#221F1C',
  surfaceHi: '#2A2622',
  lineFaint: 'rgba(245, 235, 220, 0.05)',
  line: 'rgba(245, 235, 220, 0.09)',
  lineStrong: 'rgba(245, 235, 220, 0.16)',
  text: '#F6F1E9',
  text2: '#C7BFB2',
  text3: '#968D81',
  text4: '#6B6259',
  dotBg: 'rgba(239, 233, 223, 0.08)',
  dotAmbient: 'rgba(239, 233, 223, 0.55)',
  dotBright: 'rgba(239, 233, 223, 0.95)',
  rim1: 'rgba(255, 250, 240, 0.55)',
  rim2: 'rgba(255, 250, 240, 0.04)',
  glow: 'rgba(255, 243, 224, 0.06)',
  good: '#6FB87A',
  warn: '#E5A24E',
  bad: '#D96B5C',
  selection: 'rgba(231, 222, 206, 0.22)',
  terminalBg: '#0B0A09',
};

export const LIGHT: Palette = {
  bg: '#F4F1EB',
  bgDeep: '#ECE7DD',
  surface1: '#FAF7F0',
  surface2: '#F1ECE2',
  surface3: '#E8E2D5',
  surfaceHi: '#DDD6C7',
  lineFaint: 'rgba(40, 28, 14, 0.05)',
  line: 'rgba(40, 28, 14, 0.09)',
  lineStrong: 'rgba(40, 28, 14, 0.18)',
  text: '#1B1814',
  text2: '#524A40',
  text3: '#877E72',
  text4: '#ADA395',
  dotBg: 'rgba(40, 28, 14, 0.08)',
  dotAmbient: 'rgba(40, 28, 14, 0.50)',
  dotBright: 'rgba(20, 14, 6, 0.90)',
  rim1: 'rgba(255, 255, 255, 0.95)',
  rim2: 'rgba(255, 255, 255, 0.15)',
  glow: 'rgba(255, 255, 255, 0.30)',
  good: '#4A8F58',
  warn: '#B07A1E',
  bad: '#B14738',
  selection: 'rgba(40, 28, 14, 0.14)',
  terminalBg: '#F4F1EB',
};

export const PALETTES: Record<ThemeMode, Palette> = { dark: DARK, light: LIGHT };

// Typography (mirrors docs/design-vision.md): Inter for UI, JetBrains Mono for
// terminal/mono accents, tight tracking.
export const TYPE = {
  ui: "'Inter', system-ui, -apple-system, sans-serif",
  mono: "'JetBrains Mono', ui-monospace, monospace",
  letterSpacing: '-0.005em',
} as const;

// Parse a hex string ('#RRGGBB') to normalized [r,g,b] in 0..1 for shader
// uniforms. Used by the canvas layer to feed the palette into GLSL.
export function hexToRgb01(hex: string): [number, number, number] {
  let h = hex.replace('#', '');
  if (h.length === 3) {
    h = h
      .split('')
      .map(c => c + c)
      .join('');
  }
  const n = parseInt(h, 16);
  return [((n >> 16) & 0xff) / 255, ((n >> 8) & 0xff) / 255, (n & 0xff) / 255];
}
