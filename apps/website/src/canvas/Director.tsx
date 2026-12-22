import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import { intro, tickIntro } from './intro';
import { useCrtStore, BOOT_PRESET, GLASS_PRESET } from './crt/crtStore';
import { scroll } from './scroll';

// Drives the intro timeline each frame and hands the CRT from the cranked boot
// look to the calm always-on glass as the hero settles in. Reads/writes plain
// singletons so it never re-renders the tree. Also releases the page scroll
// lock once the hero has settled, so the boot can't be scrolled through.
// Dev only: ?bootT=0.42 pins the intro clock at that second, so the power-on can
// be inspected one moment at a time instead of chased at 60fps. Absent or
// unparseable means "run normally" (note Number(null) is 0, so the null check
// has to come first or every page load freezes at zero).
function frozenClock(): number | null {
  if (!import.meta.env.DEV || typeof window === 'undefined') return null;
  const raw = new URLSearchParams(window.location.search).get('bootT');
  if (raw === null || raw.trim() === '') return null;
  const v = Number(raw);
  return Number.isFinite(v) ? v : null;
}

export function Director() {
  const startRef = useRef<number | null>(null);
  const phaseRef = useRef<'pre' | 'boot' | 'hero'>('pre');
  const releasedRef = useRef(false);
  const frozen = useMemo(frozenClock, []);

  useFrame(state => {
    if (startRef.current === null) startRef.current = state.clock.elapsedTime;
    const t = frozen ?? state.clock.elapsedTime - startRef.current + intro.skip;
    tickIntro(t);

    // Power on into the boot look immediately, then settle to glass as the hero
    // takes over. The handoff is gated on real content load now (intro.stage
    // leaves 'boot' only once the content chunk has landed and the reveal
    // begins), not a fixed timestamp. Set each target once on the phase edge.
    if (phaseRef.current === 'pre') {
      useCrtStore.getState().setPreset(BOOT_PRESET, 3.2);
      phaseRef.current = 'boot';
    } else if (phaseRef.current === 'boot' && intro.stage !== 'boot') {
      // Approach matched to the (now shorter) transition, so the calm glass look
      // lands with the hero instead of trailing it by a second.
      useCrtStore.getState().setPreset(GLASS_PRESET, 2.6);
      phaseRef.current = 'hero';
    }

    // Unlock the page once the hero copy has fully risen in.
    if (!releasedRef.current && intro.heroReveal > 0.98) {
      scroll.locked = false;
      releasedRef.current = true;
      // Lets the site header fade in over the settled hero instead of sitting
      // on top of the power-on.
      document.documentElement.classList.add('hero-ready');
    }
  });

  return null;
}
