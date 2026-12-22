import { create } from 'zustand';
import { DARK, LIGHT, type Palette, type ThemeMode } from './tokens';

// The active theme. Light and dark are first-class equals (docs/design-vision.md);
// dark is the default. uikit components read the palette via usePalette(); the
// DOM theme toggle flips this store. Theme changes are rare, so a normal store
// subscription (which re-renders the affected components) is fine here, this is
// not per-frame state.
interface ThemeState {
  mode: ThemeMode;
  palette: Palette;
  setMode: (mode: ThemeMode) => void;
  toggle: () => void;
}

const paletteFor = (mode: ThemeMode): Palette => (mode === 'dark' ? DARK : LIGHT);

export const useTheme = create<ThemeState>(set => ({
  mode: 'dark',
  palette: DARK,
  setMode: mode => set({ mode, palette: paletteFor(mode) }),
  toggle: () =>
    set(s => {
      const mode: ThemeMode = s.mode === 'dark' ? 'light' : 'dark';
      return { mode, palette: paletteFor(mode) };
    }),
}));

// Convenience selector for the components that only need the colors.
export const usePalette = () => useTheme(s => s.palette);
