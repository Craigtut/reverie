import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { expect, it, vi } from 'vitest';

import type { EngineState } from '../../domain/speech';
import { VoiceSettings } from './VoiceSettings';
import { VoiceSetupDialog } from './VoiceSetupDialog';

vi.mock('../../services/runtime', () => ({ appRuntimeMode: () => 'browser-fixture' }));

// Server rendering reads Zustand's initial snapshot. Supply the native event
// snapshot directly for each render.
let snapshot: { engine: EngineState; showSessionMic: boolean };
vi.mock('../../store', () => ({
  useSpeechEngineStore: (select: (state: typeof snapshot) => unknown) => select(snapshot),
}));

function render(engine: EngineState, showSessionMic = true) {
  snapshot = { engine, showSessionMic };
  return renderToStaticMarkup(createElement(VoiceSettings));
}

it('keeps the shortcut available independently of button visibility and setup', () => {
  const hidden = render({ kind: 'needsSetup', bytes: 527797280 }, false);
  expect(hidden).toMatch(/aria-checked="false" aria-label="Show microphone in sessions"/);
  expect(hidden).toContain('Start or stop dictation');
  expect(hidden).toContain('Ctrl Shift M');
  expect(hidden).toContain('Download now');
  expect(render({ kind: 'ready' })).toMatch(
    /aria-checked="true" aria-label="Show microphone in sessions"/,
  );
});

it('offers setup and retry without needing a workspace or a session', () => {
  const missing = render({ kind: 'needsSetup', bytes: 527797280 });
  expect(missing).toContain('Download now');
  expect(missing).toContain('528 MB');
  expect(missing).not.toContain('Test dictation');
  expect(render({ kind: 'error', message: 'Offline' })).toContain('Retry setup');
  expect(render({ kind: 'ready' })).toContain('Test dictation');
});

it('shows actual download progress and only offers cancellation while downloading', () => {
  const downloading = render({
    kind: 'provisioning',
    phase: 'downloading',
    progress: { received: 125000000, total: 500000000, automatic: true },
  });
  expect(downloading).toContain('25%');
  expect(downloading).toContain('125 of 500 MB');
  expect(downloading).toContain('Cancel download');
  const preparing = render({ kind: 'provisioning', phase: 'optimizing' });
  expect(preparing).not.toContain('Cancel download');
  expect(preparing).not.toContain('Test dictation');
  expect(preparing).toContain('Preparing speech model…');
});

it('keeps setup and permission to start recording separate', () => {
  const start = vi.fn();
  const dialog = (engine: EngineState) =>
    renderToStaticMarkup(createElement(VoiceSetupDialog, { engine, start, close: vi.fn() }));
  expect(dialog({ kind: 'needsSetup', bytes: 454448193 })).toContain('455 MB');
  const pending = dialog({
    kind: 'provisioning',
    phase: 'downloading',
    progress: { received: 1e6, total: 2e6, automatic: true },
  });
  expect(pending).toContain('Continue in background');
  expect(pending).not.toContain('Start dictation');
  expect(dialog({ kind: 'error', message: 'Offline' })).toContain('Retry setup');
  expect(dialog({ kind: 'ready' })).toContain('Start dictation');
  expect(start).not.toHaveBeenCalled();
});
