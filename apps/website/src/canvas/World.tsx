import { useFrame } from '@react-three/fiber';
import { useRef, type ReactNode } from 'react';
import type * as THREE from 'three';
import { scroll } from './scroll';

// The scrolling world. Everything that should move with the page (the hero copy
// and every section below it) lives inside this group; the group is translated
// up by the smoothed scroll position each frame. The dot field and the CRT post
// stay OUTSIDE it, so they are a fixed backdrop the world scrolls under.
export function World({ children }: { children: ReactNode }) {
  const ref = useRef<THREE.Group>(null);
  useFrame(() => {
    if (ref.current) ref.current.position.y = scroll.px;
  });
  return <group ref={ref}>{children}</group>;
}
