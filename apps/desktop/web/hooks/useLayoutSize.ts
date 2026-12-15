import { useSyncExternalStore } from 'react';

// The viewer's layout follows the window's width, never the device type, so an
// iPad in split view gets the phone layout and a tablet in landscape gets the
// desktop one. Breakpoints are in CSS px. See docs/technical/mobile-apps.md (M3).
export type LayoutSize = 'compact' | 'medium' | 'expanded';

const MEDIUM_MIN = 640;
const EXPANDED_MIN = 1024;

const queries =
  typeof window === 'undefined'
    ? null
    : {
        medium: window.matchMedia(`(min-width: ${MEDIUM_MIN}px)`),
        expanded: window.matchMedia(`(min-width: ${EXPANDED_MIN}px)`),
      };

function read(): LayoutSize {
  if (!queries) return 'expanded';
  if (queries.expanded.matches) return 'expanded';
  return queries.medium.matches ? 'medium' : 'compact';
}

function subscribe(onChange: () => void) {
  if (!queries) return () => {};
  queries.medium.addEventListener('change', onChange);
  queries.expanded.addEventListener('change', onChange);
  return () => {
    queries.medium.removeEventListener('change', onChange);
    queries.expanded.removeEventListener('change', onChange);
  };
}

export function useLayoutSize(): LayoutSize {
  return useSyncExternalStore(subscribe, read, () => 'expanded');
}
