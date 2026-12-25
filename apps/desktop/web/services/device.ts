import { createContext, useContext } from 'react';

import { appRuntimeMode, invoke } from './runtime';

// A window displays local controls according to the device hosting that view.
// These flags never change the preferences stored with the workspace.
interface DeviceCapabilities {
  platform: string;
  // An owner runs a local workspace and agents. A viewer (phone or tablet)
  // only browses paired computers and controls their sessions.
  role: 'owner' | 'viewer';
  touch: boolean;
  voice: boolean;
  keepAwake: boolean;
  powerStatus: boolean;
  modifierTap: boolean;
  macWindowControls: boolean;
}

const textOnly: DeviceCapabilities = {
  platform: 'unknown',
  role: 'owner',
  touch: false,
  voice: false,
  keepAwake: false,
  powerStatus: false,
  modifierTap: false,
  macWindowControls: false,
};

export const DeviceContext = createContext(textOnly);

export function useDevice() {
  return useContext(DeviceContext);
}

export async function loadDeviceCapabilities(): Promise<DeviceCapabilities> {
  if (appRuntimeMode() !== 'tauri') {
    // The browser harness defaults to its existing Mac fixture. Preview
    // either window with ?device=windows without changing host settings.
    // ?device=phone or ?device=tablet previews the viewer app.
    const preview = new URLSearchParams(window.location.search).get('device');
    if (preview === 'windows') {
      return { ...textOnly, platform: 'windows', voice: true };
    }
    if (preview === 'phone' || preview === 'tablet') {
      return {
        ...textOnly,
        platform: preview === 'phone' ? 'android' : 'ios',
        role: 'viewer',
        touch: true,
        voice: true,
      };
    }
    return {
      platform: 'macos',
      role: 'owner',
      touch: false,
      voice: true,
      keepAwake: true,
      powerStatus: false,
      modifierTap: true,
      macWindowControls: true,
    };
  }
  try {
    // Desktop builds that predate the role field are owners.
    const reported = await invoke<Partial<DeviceCapabilities>>('device_capabilities');
    return { ...textOnly, ...reported };
  } catch (error) {
    console.warn('[reverie] Device capabilities unavailable', error);
    return textOnly;
  }
}
