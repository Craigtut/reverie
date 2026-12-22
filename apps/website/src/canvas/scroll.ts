// The scroll state, as one mutable singleton the canvas reads each frame (the
// same pattern as intro.ts) so scrolling drives the world without re-rendering
// the React tree. The DOM side (useSmoothScroll) writes `px`; the in-canvas
// ScrollRig reads window scroll into it and derives `progress`; Section and
// World read it to lay out and translate.

export interface ScrollState {
  // Smoothed document scroll position in CSS px (window.scrollY under Lenis).
  px: number;
  // Current viewport height in CSS px. World/section layout scales off this.
  viewportH: number;
  // Current viewport width in CSS px. The section-height tier (mobile vs wide)
  // is derived from this each frame, so the per-frame layout math stays free of
  // React state. See useViewport.ts for the re-render counterpart.
  viewportW: number;
  // 0..1 across the whole scrollable page.
  progress: number;
  // True while the boot sequence runs; the page is pinned at the top until the
  // hero settles, then the Director releases it.
  locked: boolean;
}

export const scroll: ScrollState = {
  px: 0,
  viewportH: typeof window !== 'undefined' ? window.innerHeight : 900,
  viewportW: typeof window !== 'undefined' ? window.innerWidth : 1280,
  progress: 0,
  locked: true,
};

export const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
