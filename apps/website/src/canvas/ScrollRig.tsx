import { useFrame, useThree } from '@react-three/fiber';
import { scroll, clamp01 } from './scroll';
import { scrollRangePx } from '../sections/registry';

// The in-canvas half of the scroll system. Each frame it copies the live
// viewport height and the smoothed document scroll position (Lenis drives the
// real window scroll) into the `scroll` singleton, and derives 0..1 progress.
// While the boot sequence holds the page locked, scroll stays pinned at 0.
export function ScrollRig() {
  const size = useThree(s => s.size);
  useFrame(() => {
    scroll.viewportH = size.height;
    scroll.viewportW = size.width;
    if (scroll.locked) {
      scroll.px = 0;
      scroll.progress = 0;
      return;
    }
    scroll.px = typeof window !== 'undefined' ? window.scrollY : 0;
    scroll.progress = clamp01(scroll.px / scrollRangePx(size.height, size.width));
  });
  return null;
}
