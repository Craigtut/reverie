import { css, cx } from '../styled-system/css';

// The shell's palette and frame. Everything below a shell reads color through
// the custom properties declared here, so this file is the single source of
// truth for the palette.
//
// The palette is declared inline on purpose: Panda's build-time extractor does
// NOT resolve a spread of an imported object (flat or nested) into css(), so the
// custom-property declarations have to live in this css() literal to be
// emitted. See [[panda-cross-file-spread]].

// The palette alone: the warm-neutral custom properties (dark by default,
// light under [data-theme="light"]) plus base text color and type. Every
// workspace uses the same palette, with stronger secondary text for touch.
export const appPaletteClass = css({
  '&[data-touch-ui]': {
    '--text-3': '#A49A8E',
    '--text-4': '#91877C',
  },
  '&[data-touch-ui][data-theme="light"]': {
    '--text-3': '#70675D',
    '--text-4': '#796F64',
  },
  '--list-surface': 'var(--surface-3)',
  '--bg': '#0B0A09',
  '--bg-deep': '#060605',
  '--surface-1': '#131210',
  '--surface-2': '#1A1816',
  '--surface-3': '#221F1C',
  '--surface-hi': '#2A2622',
  '--line-faint': 'rgba(245, 235, 220, 0.05)',
  '--line': 'rgba(245, 235, 220, 0.09)',
  '--line-strong': 'rgba(245, 235, 220, 0.16)',
  '--text': '#EFE9DF',
  '--text-2': '#B7AEA1',
  '--text-3': '#7B7268',
  '--text-4': '#4F4842',
  '--dot-bg': 'rgba(239, 233, 223, 0.08)',
  '--dot-ambient': 'rgba(239, 233, 223, 0.55)',
  '--dot-bright': 'rgba(239, 233, 223, 0.95)',
  '--rim-1': 'rgba(255, 250, 240, 0.55)',
  '--rim-2': 'rgba(255, 250, 240, 0.04)',
  // Top-left "glow" over the terminal view: a warm light that replaces the old
  // backdrop gradient. Kept very subtle; tune the alpha here.
  '--glow': 'rgba(255, 243, 224, 0.06)',
  '--good': '#6FB87A',
  '--warn': '#E5A24E',
  '--bad': '#D96B5C',
  // Text-selection highlight. A warm, translucent neutral (no hue) so it honors
  // the monochrome palette and keeps selected text readable. Consumed by the
  // global `::selection` rule in main.css; only the few `selectable` Typography
  // surfaces ever show it.
  '--selection': 'rgba(231, 222, 206, 0.22)',
  // Mirrors TERMINAL_THEME in themes/terminalTheme.ts (the canvas renderer reads
  // the colors from there, not this var); kept in sync as the surface the
  // terminal panel matches.
  '--terminal-bg': '#0B0A09',
  '--shadow': '0 30px 60px -20px rgba(0,0,0,0.55), 0 12px 32px -12px rgba(0,0,0,0.6)',
  // Non-selectable by default across the whole shell, so click-dragging never
  // highlights chrome: labels, headings, nav rows, and the status-dot canvases.
  // Genuine copyable content opts back in via Typography's `selectable` prop
  // (which sets user-select: text and overrides this), and form fields are
  // re-enabled globally in main.css. The terminal manages its own selection.
  userSelect: 'none',
  WebkitUserSelect: 'none',
  color: 'var(--text)',
  fontSize: '13px',
  lineHeight: '1.45',
  letterSpacing: '-0.005em',
  transition: 'background 0.45s ease, color 0.45s ease',
  '&[data-theme="light"]': {
    '--list-surface': 'var(--surface-1)',
    '--bg': '#F4F1EB',
    '--bg-deep': '#ECE7DD',
    '--surface-1': '#FAF7F0',
    '--surface-2': '#F1ECE2',
    '--surface-3': '#E8E2D5',
    '--surface-hi': '#DDD6C7',
    '--line-faint': 'rgba(40, 28, 14, 0.05)',
    '--line': 'rgba(40, 28, 14, 0.09)',
    '--line-strong': 'rgba(40, 28, 14, 0.18)',
    '--text': '#1B1814',
    '--text-2': '#524A40',
    '--text-3': '#877E72',
    '--text-4': '#ADA395',
    '--dot-bg': 'rgba(40, 28, 14, 0.08)',
    '--dot-ambient': 'rgba(40, 28, 14, 0.50)',
    '--dot-bright': 'rgba(20, 14, 6, 0.90)',
    '--rim-1': 'rgba(255, 255, 255, 0.95)',
    '--rim-2': 'rgba(255, 255, 255, 0.15)',
    '--glow': 'rgba(255, 255, 255, 0.30)',
    '--good': '#4A8F58',
    '--warn': '#B07A1E',
    '--bad': '#B14738',
    '--selection': 'rgba(40, 28, 14, 0.14)',
    '--terminal-bg': '#F4F1EB',
    '--shadow':
      '0 30px 60px -22px rgba(60, 40, 20, 0.18), 0 12px 28px -14px rgba(60, 40, 20, 0.18)',
  },
});

// The desktop frame: the outer grid with the sidebar column and the gradient
// backdrop. Composed with the palette as appShellClass.
const appFrameClass = css({
  position: 'fixed',
  inset: 0,
  display: 'grid',
  // The first column is the resizable left navigation panel. Its width is a CSS
  // var seeded from the persisted workspace setting (see useSidebarResize); the
  // 288px fallback is the default before the snapshot loads. The shell padding is
  // exposed as a var too so the resize handle can anchor on the panel/stage
  // boundary across breakpoints.
  '--reverie-shell-pad': '20px',
  gridTemplateColumns: 'var(--reverie-sidebar-width, 288px) minmax(0, 1fr)',
  gridTemplateRows: 'minmax(0, 1fr)',
  gap: '18px',
  padding: 'var(--reverie-shell-pad)',
  overflow: 'hidden',
  // No radius of our own: the window is natively decorated and opaque, so AppKit
  // clips the frame to the system corner radius. Rounding here as well would cut
  // a second, tighter arc inside macOS's and leave the window's own background
  // showing in the gap. Reverie used to run borderless + transparent purely to
  // paint a 28px radius itself; that cost a full-window blend on every frame and
  // gave up the native resize edges.
  // An opaque base color always sits under the gradient so the shell can never go
  // see-through. The `background` shorthand resets background-color to transparent,
  // which the opaque gradient image hides; but switching to the terminal view then
  // animates background-color from transparent to var(--bg) over the 0.45s
  // transition while the gradient image flips off at once, opening a window where
  // the bare window background shows through as a flash. (When the window was
  // transparent that flash went all the way to the desktop.) Splitting color
  // (opaque, constant) from image (the gradient) keeps the base solid through
  // every transition and theme flip.
  backgroundColor: 'var(--bg)',
  backgroundImage:
    'radial-gradient(circle at 18% 10%, var(--surface-2), transparent 30%), linear-gradient(135deg, var(--bg), var(--bg-deep))',
  // In the terminal view the backdrop is a flat solid (no gradient) so the
  // terminal panel reads seamlessly against it; the top-left lift comes from the
  // glow overlay instead. Other surfaces (dashboard, etc.) keep the gradient. The
  // base backgroundColor stays var(--bg), so dropping the image never exposes the
  // frame.
  '&[data-terminal-view="true"]': {
    backgroundImage: 'none',
    mdDown: {
      position: 'fixed',
      inset: 0,
      minHeight: 'auto',
      gridTemplateColumns: '260px minmax(0, 1fr)',
      gridTemplateRows: 'minmax(0, 1fr)',
      overflow: 'hidden',
      borderRadius: 0,
    },
  },
  lgDown: {
    // Honor the persisted/dragged rail width here too; only the fallback and the
    // shell padding shrink at this breakpoint.
    '--reverie-shell-pad': '14px',
    gridTemplateColumns: 'var(--reverie-sidebar-width, 260px) minmax(0, 1fr)',
  },
  mdDown: {
    position: 'relative',
    minHeight: '100vh',
    gridTemplateColumns: '1fr',
    overflow: 'auto',
    borderRadius: 0,
  },
});

export const appShellClass = cx(appPaletteClass, appFrameClass);
