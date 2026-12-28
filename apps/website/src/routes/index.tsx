import { createFileRoute } from '@tanstack/react-router';
import { lazy, Suspense, useEffect, useState } from 'react';
import { abs, jsonLd } from '../brand/site';
import { Fallback } from '../components/Fallback';
import { ErrorOverlay } from '../components/ErrorOverlay';
import { useSmoothScroll } from '../canvas/useSmoothScroll';
import { watchForCanvas, resetCanvasLive } from '../canvas/ready';
import { totalVh } from '../sections/registry';
import { useViewportWidth, useViewportSync } from '../canvas/useViewport';

export const Route = createFileRoute('/')({
  head: () => ({
    meta: [{ property: 'og:url', content: abs('/') }],
    links: [{ rel: 'canonical', href: abs('/') }],
    scripts: [{ type: 'application/ld+json', children: jsonLd() }],
  }),
  component: Home,
});

// The whole WebGL stage is lazy + client-only. R3F/three/drei have no server
// renderer (and drei pulls in CommonJS-only deps that break SSR), so we keep the
// entire 3D graph out of the prerender: the static HTML is the full Fallback
// page, and the canvas hydrates on top after mount.
const Stage = lazy(() => import('../canvas/Stage').then(m => ({ default: m.Stage })));

// The real capability check, as opposed to the cheap constructor sniff the
// inline head script does. A browser can expose WebGL2RenderingContext and
// still refuse a context (blocklisted GPU, software rendering disabled, too
// many live contexts). Actually asking for one is the only reliable answer.
function canRenderCanvas(): boolean {
  try {
    const probe = document.createElement('canvas');
    return !!probe.getContext('webgl2');
  } catch {
    return false;
  }
}

// The canvas bundle is ~2 MB. On a metered or barely-there connection that is
// a bad trade: the visitor waits behind a black curtain for something they may
// never reach, when a complete, readable version of the page is already in the
// document. Decide that up front instead of discovering it via the timeout.
function connectionTooSlow(): boolean {
  const conn = (navigator as { connection?: { saveData?: boolean; effectiveType?: string } })
    .connection;
  if (!conn) return false;
  return conn.saveData === true || conn.effectiveType === 'slow-2g' || conn.effectiveType === '2g';
}

function Home() {
  const [canvas, setCanvas] = useState<boolean | null>(null);

  // Keep the viewport store current for the whole page (canvas Roots read it to
  // lay themselves out, and the scroll spacer below reads it for its height).
  // One rAF-coalesced resize listener, mounted here so it tracks in both the
  // canvas and fallback states.
  useViewportSync();
  const viewportW = useViewportWidth();

  useEffect(() => {
    const ok = canRenderCanvas() && !connectionTooSlow();
    // Keep the class in sync with the real answer. Removing it hands the page
    // back to the fallback: it returns to normal flow and becomes the site,
    // rather than leaving the visitor on a black screen.
    document.documentElement.classList.toggle('canvas-on', ok);
    setCanvas(ok);
    if (!ok) return;

    // Failsafe: if the chunk never arrives or WebGL dies after the context
    // probe succeeded, drop the whole canvas path and let the HTML page be the
    // site. Better a plain page than a black rectangle.
    return watchForCanvas(() => {
      document.documentElement.classList.remove('canvas-on');
      resetCanvasLive();
      setCanvas(false);
    });
  }, []);

  // Smooth (Lenis) scrolling over the tall spacer below. The canvas reads the
  // smoothed window scroll; the effect is a no-op on the server. Off when
  // there's no canvas: Lenis would hold the boot scroll lock forever (only the
  // Director releases it) and the fallback page could never scroll.
  useSmoothScroll(canvas === true);

  return (
    <>
      {/* The prerendered page. Visible and in flow by default; CSS moves it
          behind the canvas only once html.canvas-on is set. */}
      <div className="fb-frame">
        <Fallback />
      </div>

      {/* The scroll spacer: gives the document its full height so the fixed
          canvas has something to scroll over. One source of truth for height is
          the section registry (TOTAL_VH). Collapsed by CSS when there is no
          canvas, so the fallback's own height governs instead. */}
      <div
        className="reverie-scroll-spacer"
        aria-hidden
        style={{ height: `${totalVh(viewportW) * 100}vh`, pointerEvents: 'none' }}
      />

      {/* Covers the fallback from first paint until the CRT is on screen. In
          the static HTML from the very start (not mounted by an effect), so
          there is no frame in which the HTML page is uncovered. */}
      <div className="boot-curtain" aria-hidden>
        <svg className="boot-curtain-mark" viewBox="0 0 32 32" fill="none" aria-hidden="true">
          <path
            d="M20 7C20 8.10457 20.8954 9 22 9H26C27.1046 9 28 9.89543 28 11V15C28 16.1046 27.1046 17 26 17H22C20.8954 17 20 17.8954 20 19C20 20.1046 20.8954 21 22 21H26C27.1046 21 28 21.8954 28 23V27C28 28.1046 27.1046 29 26 29H22C20.8954 29 20 28.1046 20 27V25C20 23.8954 19.1046 23 18 23H10C8.89543 23 8 22.1046 8 21V17C8 15.8954 8.89543 15 10 15H18C19.1046 15 20 14.1046 20 13C20 11.8954 19.1046 11 18 11H6C4.89543 11 4 10.1046 4 9V5C4 3.89543 4.89543 3 6 3H18C19.1046 3 20 3.89543 20 5V7Z"
            fill="currentColor"
          />
        </svg>
      </div>

      {canvas ? (
        <Suspense fallback={null}>
          <Stage />
        </Suspense>
      ) : null}
      {canvas && import.meta.env.DEV ? <ErrorOverlay /> : null}
    </>
  );
}
