import { create } from 'zustand';
import { useEffect } from 'react';
import type { DesktopPlatform } from './links';

// Which desktop build to offer first. The prerendered HTML (and the first client
// render, so hydration matches) always says Mac; a mount effect then corrects it
// from the browser. Windows is the only switch: every other system, including
// phones and Linux, keeps Mac as the lead with Windows offered beside it.
interface PlatformState {
  platform: DesktopPlatform;
  set: (platform: DesktopPlatform) => void;
}

export const usePlatformStore = create<PlatformState>(set => ({
  platform: 'mac',
  set: platform => set({ platform }),
}));

export function detectPlatform(): DesktopPlatform {
  if (typeof navigator === 'undefined') return 'mac';
  const data = (navigator as { userAgentData?: { platform?: string } }).userAgentData;
  const hint = `${data?.platform ?? ''} ${navigator.platform ?? ''} ${navigator.userAgent}`;
  return /win/i.test(hint) ? 'windows' : 'mac';
}

/** Detect once per page, after hydration. */
export function usePlatformSync() {
  useEffect(() => {
    usePlatformStore.getState().set(detectPlatform());
  }, []);
}

export const usePlatform = () => usePlatformStore(s => s.platform);

export const otherPlatform = (p: DesktopPlatform): DesktopPlatform =>
  p === 'mac' ? 'windows' : 'mac';
