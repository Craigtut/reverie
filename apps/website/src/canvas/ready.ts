// The canvas handoff.
//
// The problem: the static HTML (components/Fallback.tsx) paints instantly,
// while the canvas needs to download a ~2 MB chunk, build a WebGL context,
// compile shaders, and lay out uikit text. For that second or two the visitor
// saw the plain HTML page, which then vanished under the canvas, a jarring
// swap between two completely different-looking sites.
//
// The fix is a curtain, not a hidden fallback. An opaque black panel covers the
// page while the canvas gets ready, then fades once the CRT has actually put a
// frame on screen (which begins with its own black power-on, so the two meet at
// the same color and the seam is invisible).
//
// Why occlude rather than hide: the fallback must keep its real geometry and
// stay in the accessibility tree, and CSS that hides page text (opacity:0,
// off-screen, clipped) is the pattern search engines treat as hidden-text
// abuse. An opaque element painted on top is the same thing the canvas itself
// does a moment later, and it costs the fallback nothing.

/** Set once the CRT has composited a frame to the default framebuffer. */
let signalled = false;

export function signalCanvasLive() {
  if (signalled) return;
  signalled = true;
  document.documentElement.classList.add('canvas-live');
}

export function resetCanvasLive() {
  signalled = false;
  document.documentElement.classList.remove('canvas-live');
}

/**
 * How long to wait for that first frame before giving up and handing the
 * visitor the HTML page instead. Generous, because the alternative to waiting
 * is throwing away the real site on a slow connection, but bounded, because a
 * black screen forever is the worst outcome of all. `onGiveUp` tears down the
 * canvas path entirely rather than just lifting the curtain: with `canvas-on`
 * still set the fallback is fixed and clipped, so revealing it would show one
 * frozen, unscrollable viewport.
 */
// Measured: on a 1.5 Mbps / 4x-CPU-throttled profile the chunk had not reached
// first frame at 10s, and cutting there threw away a canvas that was genuinely
// on its way. 20s only ever fires when something is actually broken.
export const CANVAS_READY_TIMEOUT_MS = 20_000;

export function watchForCanvas(onGiveUp: () => void): () => void {
  const id = window.setTimeout(() => {
    if (!signalled) onGiveUp();
  }, CANVAS_READY_TIMEOUT_MS);
  return () => window.clearTimeout(id);
}
