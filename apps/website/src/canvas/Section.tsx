import { useFrame } from '@react-three/fiber';
import { useRef, type ReactNode } from 'react';
import type * as THREE from 'three';
import { scroll } from './scroll';
import { sectionCenterLocalY, sectionReveal, type SectionId } from '../sections/registry';

// Positions a section's content at its layout slot inside the <World> group, so
// that scrolling the page to center this section lands the content at world
// origin (the viewport center). Recomputed each frame because the slot depends
// on the live viewport height. Children author at origin (0,0) as if centered.
// A section also rises the last ~28px into its slot as it approaches center, so
// arriving somewhere feels like the content settling into place rather than
// scenery sliding past.
export function Section({ id, children }: { id: SectionId; children: ReactNode }) {
  const ref = useRef<THREE.Group>(null);
  useFrame(() => {
    if (!ref.current) return;
    const reveal = sectionReveal(id, scroll.px, scroll.viewportH, scroll.viewportW);
    ref.current.position.y =
      sectionCenterLocalY(id, scroll.viewportH, scroll.viewportW) - (1 - reveal) * 28;
  });
  return <group ref={ref}>{children}</group>;
}
