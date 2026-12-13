import { createContext, useContext } from 'react';

import { appRuntimeMode, invoke } from './runtime';

// A window displays local controls according to the device hosting that view.
// These flags never change the preferences stored with the workspace.
interface DeviceCapabilities {
  platform: string;
  voice: boolean;
  keepAwake: boolean;
  powerStatus: boolean;
  modifierTap: boolean;
  macWindowControls: boolean;
}

const textOnly: DeviceCapabilities = {
  platform: 'unknown',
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
    if (new URLSearchParams(window.location.search).get('device') === 'windows') {
      return { ...textOnly, platform: 'windows' };
    }
    return {
      platform: 'macos',
      voice: true,
      keepAwake: true,
      powerStatus: false,
      modifierTap: true,
      macWindowControls: true,
    };
  }
  try {
    return await invoke<DeviceCapabilities>('device_capabilities');
  } catch (error) {
    console.warn('[reverie] Device capabilities unavailable', error);
    return textOnly;
  }
}
