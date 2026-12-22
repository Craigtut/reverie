import { useEffect } from 'react';
import Lenis from 'lenis';
import { scroll } from './scroll';

// The DOM half of the scroll system. The canvas reads window.scrollY of the tall
// spacer the route renders; this hook decides what drives that scroll.
//
// Touch devices scroll NATIVELY: Lenis's synthetic touch scrolling (syncTouch)
// felt laggy and fought the finger on phones, so on a coarse-pointer device we
// skip Lenis entirely and let the browser scroll the document, the canvas reads
// window.scrollY either way. (The stage's CSS uses touch-action: pan-y so those
// native vertical drags aren't swallowed by the fixed canvas.) We still honour
// the boot lock by pinning to the top until the Director releases it.
//
// Pointer devices keep Lenis, which smooths the wheel.
//
// `enabled` must be false when the canvas isn't running: the boot lock is only
// ever released by the Director, which lives inside the canvas, so without one
// this would pin the fallback page at the top and it could never be scrolled.
export function useSmoothScroll(enabled = true) {
  useEffect(() => {
    if (!enabled) return;

    const touch =
      typeof window !== 'undefined' &&
      typeof window.matchMedia === 'function' &&
      window.matchMedia('(pointer: coarse)').matches;

    // Touch: native scroll. Only job here is to hold the page at the top through
    // the boot sequence; once the Director releases the lock, native scroll owns
    // everything and this rAF stops.
    if (touch) {
      let raf = 0;
      const loop = () => {
        if (scroll.locked) {
          window.scrollTo(0, 0);
          raf = requestAnimationFrame(loop);
        }
        // Unlocked: stop pinning and let the browser scroll natively.
      };
      raf = requestAnimationFrame(loop);
      return () => cancelAnimationFrame(raf);
    }

    // Pointer devices: Lenis smooths the wheel.
    const lenis = new Lenis({
      duration: 1.1,
      smoothWheel: true,
    });

    let raf = 0;
    let started = false;
    const loop = (time: number) => {
      // Honour the boot lock: hold at the top until the Director releases it.
      if (scroll.locked) {
        if (started) {
          lenis.stop();
          started = false;
        }
        window.scrollTo(0, 0);
      } else if (!started) {
        lenis.start();
        started = true;
      }
      lenis.raf(time);
      raf = requestAnimationFrame(loop);
    };
    lenis.stop();
    raf = requestAnimationFrame(loop);

    return () => {
      cancelAnimationFrame(raf);
      lenis.destroy();
    };
  }, [enabled]);
}
