import { createElement, type ContextType } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { DispatchOverlay } from '../components/dispatch/DispatchOverlay';
import { EmptyState } from '../components/onboarding/EmptyState';
import { SettingsSurface } from '../components/settings/SettingsSurface';
import { ShortcutsPanel } from '../components/settings/ShortcutsPanel';
import { DeviceContext, loadDeviceCapabilities } from '../services/device';
import { appRuntimeMode } from '../services/runtime';

// SSR renders the controls without loading a browser fixture or a native IPC bus.
vi.mock('../services/runtime', () => ({ appRuntimeMode: vi.fn(() => 'tauri'), invoke: vi.fn() }));

const windows = {
  platform: 'windows',
  role: 'owner' as const,
  touch: false,
  voice: false,
  keepAwake: false,
  powerStatus: false,
  modifierTap: false,
  macWindowControls: false,
};

function render(device: ContextType<typeof DeviceContext>) {
  vi.stubGlobal('__APP_VERSION__', 'test');
  const noop = vi.fn();
  return renderToStaticMarkup(
    createElement(
      DeviceContext.Provider,
      { value: device },
      createElement(DispatchOverlay),
      createElement(ShortcutsPanel),
      createElement(SettingsSurface, {
        theme: 'dark',
        onSetTheme: noop,
        defaultAgentKind: 'claude_code',
        onSetDefaultAgentKind: noop,
        defaultLaunchPolicy: {},
        onSetDefaultLaunchPolicy: noop,
        keepAwakeEnabled: true,
        keepDisplayAwake: true,
        onSetKeepAwake: noop,
        terminalFontSize: 14,
        onSetTerminalFontSize: noop,
        crtEnabled: false,
        onSetCrtEnabled: noop,
        fullscreenAgentKinds: [],
        onSetAgentFullscreenEnabled: noop,
        dispatchShortcut: 'tap:ControlRight',
        dispatchDefaultVoice: true,
        dispatchWindowX: null,
        dispatchWindowY: null,
        onSetDispatchSettings: noop,
        onDeleteProject: noop,
      }),
      createElement(EmptyState, {
        createProject: noop,
        createGeneralSession: noop,
        workspaceDefaultLaunchPolicy: {},
        onSetWorkspaceDefaultLaunchPolicy: noop,
        keepAwakeEnabled: true,
        onSetKeepAwakeEnabled: noop,
      }),
    ),
  );
}

describe('local device capabilities', () => {
  afterEach(() => {
    vi.unstubAllGlobals();
  });

  it('keeps text dispatch and the fallback shortcut without exposing unsupported controls', () => {
    const markup = render(windows);
    expect(markup).toContain('Describe a task…');
    expect(markup).toContain('Send to agent');
    expect(markup).toContain('Ctrl Shift Space');
    expect(markup).toContain('Ctrl Shift C');
    expect(markup).not.toContain('aria-label="Ctrl C"');
    expect(markup).not.toMatch(/voice|microphone|keep-awake|tap a single modifier|⌘/i);
  });

  it.each(['windows', 'phone', 'tablet'])('exposes voice on the %s preview', async device => {
    vi.stubGlobal('window', { location: { search: `?device=${device}` } });
    vi.mocked(appRuntimeMode).mockReturnValueOnce('browser-fixture');
    const capabilities = await loadDeviceCapabilities();
    vi.unstubAllGlobals();
    expect(capabilities.voice).toBe(true);
    if (device === 'windows') {
      const markup = render(capabilities);
      expect(markup).toContain('settings-voice-label');
      expect(markup).toContain('Ctrl Shift M');
      expect(markup).not.toContain('settings-keep-display-awake-toggle');
    }
  });

  it('honors capabilities independently of the platform label', () => {
    const markup = render({ ...windows, keepAwake: true, voice: true });
    expect(markup).toContain('settings-voice-label');
    expect(markup).toContain('settings-dispatch-voice-toggle');
    expect(markup).toContain('settings-keep-display-awake-toggle');
    expect(markup).toContain('onboarding-keep-awake-step');
    expect(markup).not.toContain('tap a single modifier');
  });
});
