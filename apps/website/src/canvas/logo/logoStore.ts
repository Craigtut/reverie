import { create } from 'zustand';

// Live-tunable parameters for the logo mark's motion, so the debug panel can
// dial them without a reload. LogoMark reads these each frame.
interface LogoState {
  goo: number; // smooth-union radius (fuses the blocks)
  amp: number; // compression amplitude (how far blocks ease toward the spine)
  speed: number; // breathing speed (rad/s)
  set: (p: Partial<Pick<LogoState, 'goo' | 'amp' | 'speed'>>) => void;
}

// Defaults hand-tuned in the dev panel (Craig, 2026-07-22).
export const useLogoStore = create<LogoState>(set => ({
  goo: 0.09,
  amp: 0.105,
  speed: 0.4,
  set: p => set(p),
}));
