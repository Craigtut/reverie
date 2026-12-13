import { beforeEach, describe, expect, it, vi } from 'vitest';

import { handleQuitRequest } from '../hooks/useAppQuit';
import { relaunchToUpdate, runUpdateCheck } from '../hooks/useAutoUpdate';
import { invoke } from '../services/runtime';
import { fetchUpdaterStatus } from '../services/updateApi';
import { useOverlayStore, useUpdateStore } from './index';

vi.mock('../services/runtime', () => ({
  appRuntimeMode: () => 'tauri',
  invoke: vi.fn(),
}));
vi.mock('@tauri-apps/api/core', () => ({
  Channel: class {
    onmessage?: (value: number) => void;
  },
}));

const status = { enabled: true, version: '1.0.0', readyVersion: null };
const staged = { ...status, readyVersion: '1.1.0' };
const commands = vi.mocked(invoke);

beforeEach(() => {
  commands.mockReset().mockResolvedValue(undefined);
  useOverlayStore.setState(useOverlayStore.getInitialState());
  useUpdateStore.setState(useUpdateStore.getInitialState());
  useUpdateStore.getState().setEnvironment(status);
});

describe('desktop updates', () => {
  it('streams native progress and ignores late messages after staging', async () => {
    const store = useUpdateStore.getState;
    commands.mockResolvedValueOnce({ version: '1.1.0', notes: 'Release notes' });
    commands.mockImplementationOnce(async (_command, args) => {
      const channel = args?.onProgress as { onmessage: (value: number) => void };
      channel.onmessage(0.5);
      expect(store().downloadProgress).toBe(0.5);
    });
    await runUpdateCheck();
    expect(commands.mock.calls.map(([command]) => command)).toEqual([
      'check_update',
      'download_update',
    ]);
    expect(store()).toMatchObject({
      phase: 'ready',
      availableVersion: '1.1.0',
      notes: 'Release notes',
    });
    store().setDownloadProgress(0.9);
    expect(store().phase).toBe('ready');
  });

  it('restores a staged version and preserves it across a deferred install without rechecking', async () => {
    commands
      .mockResolvedValueOnce(staged)
      .mockRejectedValueOnce('Finish the existing session first.')
      .mockResolvedValueOnce(staged);
    useUpdateStore.getState().setEnvironment(await fetchUpdaterStatus());
    await runUpdateCheck();
    await Promise.all([relaunchToUpdate(), relaunchToUpdate()]);
    expect(commands.mock.calls.map(([command]) => command)).toEqual([
      'updater_status',
      'install_update_and_relaunch',
      'updater_status',
    ]);
    expect(useUpdateStore.getState()).toMatchObject({ phase: 'ready', availableVersion: '1.1.0' });
    expect(useOverlayStore.getState().toasts[0].message).toContain(
      'Finish the existing session first.',
    );
  });

  it('downloads on demand when automatic downloads are disabled', async () => {
    useUpdateStore.setState({ autoDownload: false });
    commands.mockResolvedValueOnce({ version: '1.1.0', notes: null });
    await runUpdateCheck();
    expect(useUpdateStore.getState().phase).toBe('available');
    expect(commands).toHaveBeenCalledOnce();
    await relaunchToUpdate();
    expect(commands.mock.calls.map(([command]) => command)).toEqual([
      'check_update',
      'download_update',
      'install_update_and_relaunch',
    ]);
  });
});

describe('desktop quit', () => {
  it('acknowledges immediately and waits for confirmation when only Rust sees busy work', async () => {
    const handling = handleQuitRequest({ requestId: 7, busy: true }, vi.fn());
    expect(commands).toHaveBeenCalledExactlyOnceWith('acknowledge_quit', { requestId: 7 });
    await handling;
    expect(commands).toHaveBeenCalledOnce();
    useOverlayStore.getState().confirm?.onConfirm();
    expect(commands).toHaveBeenLastCalledWith('confirm_quit', { requestId: 7 });
  });

  it('leaves installation on quit to the native owner', async () => {
    useUpdateStore.getState().setEnvironment(staged);
    await handleQuitRequest({ requestId: 8, busy: false }, vi.fn());
    expect(commands.mock.calls).toEqual([
      ['acknowledge_quit', { requestId: 8 }],
      ['confirm_quit', { requestId: 8 }],
    ]);
  });

  it('never confirms a stale request after the native fallback took over', async () => {
    commands.mockResolvedValueOnce(false);
    await handleQuitRequest({ requestId: 9, busy: false }, vi.fn());
    expect(commands).toHaveBeenCalledOnce();
    expect(useOverlayStore.getState().confirm).toBeNull();
  });
});
