import { expect, it, vi } from 'vitest';
import { defaultTerminalSurface } from '../terminalScrollback';

it('starts remote tabs with the viewer’s scaled baseline before a local terminal opens', async () => {
  vi.stubGlobal('window', { devicePixelRatio: 2 });
  try {
    const { useTerminalStore } = await import('./terminalStore');
    const surface = useTerminalStore.getInitialState().terminalSurface;
    expect(surface).toEqual(defaultTerminalSurface(2));
    expect(surface.baseline).toBeGreaterThan(defaultTerminalSurface(1).baseline);
  } finally {
    vi.unstubAllGlobals();
  }
});
