import { useEffect } from 'react';
import { create } from 'zustand';

// The viewport size, as a React store the uikit tree reads to lay itself out.
// This is the RE-RENDER half of the responsive system: resizing is rare, so a
// normal store subscription (which re-renders the sections and re-runs uikit
// layout) is the right tool. It is deliberately separate from the per-frame
// `scroll` singleton (canvas/scroll.ts): that one owns scroll POSITION and is
// read in useFrame without re-rendering; this one owns viewport SIZE and drives
// layout. Both track the same window, updated on resize.
//
// Why the canvas needs this at all: every uikit mockup is authored at pixelSize
// 1 (1 uikit px = 1 CSS px), so a Root must be told the viewport width to fill
// it. uikit's own responsive breakpoints (sm/md/lg…) then evaluate against that
// Root width, which is why MockupRoot spans the FULL viewport rather than the
// section's design width, otherwise a narrow-design section's Root would never
// cross a breakpoint and could never reflow to its wide arrangement.

// uikit's built-in breakpoints, mirrored here so section code can reference the
// same numbers uikit lays out against (docs: sm 640, md 768, lg 1024, xl 1280).
export const BP = { sm: 640, md: 768, lg: 1024, xl: 1280 } as const;

// One boundary drives both the horizontal reflow and the vertical height table:
// below MD the mockups stack (uikit `md={{…}}` overrides don't fire) and the
// section slots use their taller mobile heights. Keeping them on the same number
// means the two never disagree at some in-between width.
export type Tier = 'mobile' | 'wide';
export const tierFor = (width: number): Tier => (width < BP.md ? 'mobile' : 'wide');

interface ViewportState {
  width: number;
  height: number;
  tier: Tier;
}

// SSR-safe default. The store is created with this on BOTH the server (prerender)
// and the client's first render, so hydration matches; useViewportSync() then
// corrects it to the real viewport in a mount effect, after hydration. Reading
// window.innerWidth at module load instead would risk a hydration mismatch on the
// scroll spacer (whose height is derived from the tier) and could leave it stuck.
const DEFAULT: ViewportState = { width: 1280, height: 900, tier: tierFor(1280) };

const read = (): ViewportState => {
  if (typeof window === 'undefined') return DEFAULT;
  const width = window.innerWidth;
  const height = window.innerHeight;
  return { width, height, tier: tierFor(width) };
};

export const useViewportStore = create<ViewportState>(() => DEFAULT);

// Convenience selectors, matching the usePalette() shape in brand/theme.ts.
export const useViewport = () => useViewportStore(s => s);
export const useViewportWidth = () => useViewportStore(s => s.width);
export const useTier = () => useViewportStore(s => s.tier);

// Install a single rAF-coalesced resize listener for the whole canvas. Mount it
// once high in the tree (Stage). Coalescing means a drag-resize fires one store
// update per frame instead of one per resize event, so uikit re-lays-out at most
// once a frame.
export function useViewportSync() {
  useEffect(() => {
    let raf = 0;
    const apply = () => {
      raf = 0;
      const next = read();
      const cur = useViewportStore.getState();
      if (next.width !== cur.width || next.height !== cur.height) {
        useViewportStore.setState(next);
      }
    };
    const onResize = () => {
      if (!raf) raf = requestAnimationFrame(apply);
    };
    // Sync once on mount in case innerWidth changed between store init and here.
    apply();
    window.addEventListener('resize', onResize);
    return () => {
      window.removeEventListener('resize', onResize);
      if (raf) cancelAnimationFrame(raf);
    };
  }, []);
}
