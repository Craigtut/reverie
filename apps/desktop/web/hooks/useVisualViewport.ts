import { useSyncExternalStore } from 'react';

// The part of the layout viewport the user can actually see. On iOS the soft
// keyboard shrinks the visual viewport (and may scroll it) without resizing the
// page, so a full-screen shell follows this to stay above the keyboard.
// `keyboard` is true when the visible height has lost more than a toolbar's
// worth, which only the soft keyboard does.
export interface VisibleViewport {
  top: number;
  height: number;
  keyboard: boolean;
}

const KEYBOARD_MIN_PX = 120;
let snapshot: VisibleViewport | null = null;

function read(): VisibleViewport | null {
  const viewport = typeof window === 'undefined' ? null : window.visualViewport;
  if (!viewport) return null;
  const top = Math.max(0, Math.round(viewport.offsetTop));
  const height = Math.round(viewport.height);
  const keyboard = window.innerHeight - height > KEYBOARD_MIN_PX;
  if (snapshot && snapshot.top === top && snapshot.height === height) return snapshot;
  snapshot = { top, height, keyboard };
  return snapshot;
}

function subscribe(onChange: () => void) {
  const viewport = window.visualViewport;
  if (!viewport) return () => {};
  viewport.addEventListener('resize', onChange);
  viewport.addEventListener('scroll', onChange);
  return () => {
    viewport.removeEventListener('resize', onChange);
    viewport.removeEventListener('scroll', onChange);
  };
}

export function useVisualViewport() {
  return useSyncExternalStore(subscribe, read, () => null);
}
