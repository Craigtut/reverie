import { useEffect } from 'react';

import { errorMessage } from '../domain';
import {
  checkForUpdate,
  downloadPendingUpdate,
  fetchUpdaterStatus,
  installUpdateAndRelaunch,
} from '../services/updateApi';
import { useOverlayStore, useUpdateStore } from '../store';

// How long after boot the first auto-check runs, and the steady-state re-check
// interval. The first check waits for the workspace to seed so it never competes
// with cold start; updates are never urgent.
const FIRST_CHECK_DELAY_MS = 8_000;
const RECHECK_INTERVAL_MS = 6 * 60 * 60 * 1_000; // 6 hours

// Drive a check -> (auto)download cycle. `manual` adds user-facing feedback (the
// "up to date" / "check failed" toasts) that the silent background checks omit.
export async function runUpdateCheck(opts?: { manual?: boolean }): Promise<void> {
  const store = useUpdateStore.getState();
  if (!store.enabled) return;
  // A staged update belongs to the runtime until installation. Never replace
  // it with a periodic check, including the first check after a reload.
  if (
    store.phase === 'ready' ||
    store.phase === 'installing' ||
    store.phase === 'checking' ||
    store.phase === 'downloading'
  )
    return;

  store.setChecking();
  try {
    const result = await checkForUpdate();
    if (!result) {
      useUpdateStore.getState().setUpToDate();
      if (opts?.manual) {
        useOverlayStore.getState().pushToast({ message: 'Reverie is up to date.' });
      }
      return;
    }
    useUpdateStore.getState().setFound(result);
    if (useUpdateStore.getState().autoDownload) {
      await downloadStagedUpdate();
    }
  } catch (error) {
    useUpdateStore.getState().setError(errorMessage(error));
    if (opts?.manual) {
      useOverlayStore.getState().pushToast({ message: 'Could not check for updates.' });
    }
  }
}

// Download the staged update and, once ready, surface the informational toast.
// The toast only informs; the persistent sidebar affordance is the place to act.
async function downloadStagedUpdate(installNow = false): Promise<void> {
  useUpdateStore.getState().setDownloading();
  try {
    await downloadPendingUpdate(fraction =>
      useUpdateStore.getState().setDownloadProgress(fraction),
    );
    useUpdateStore.getState().setReady();
    if (installNow) return;
    const version = useUpdateStore.getState().availableVersion;
    useOverlayStore.getState().pushToast({
      message: version
        ? `Reverie ${version} is ready. It installs when you quit, or relaunch now from the sidebar.`
        : 'An update is ready. It installs when you quit, or relaunch now from the sidebar.',
      durationMs: 10_000,
    });
  } catch (error) {
    useUpdateStore.getState().setError(errorMessage(error));
    if (installNow) {
      useOverlayStore
        .getState()
        .pushToast({ message: 'Could not download the update. Try again in Settings.' });
    }
  }
}

// Only the native owner can decide whether the next release can reconnect
// to the running hosts. A deferred update may still be staged for retry.
export async function relaunchToUpdate(): Promise<void> {
  const store = useUpdateStore.getState();
  if (!store.enabled) return;
  if (store.phase === 'available') await downloadStagedUpdate(true);
  await installStagedUpdate();
}

async function installStagedUpdate(requestId?: string): Promise<void> {
  const store = useUpdateStore.getState();
  if (store.phase !== 'ready') return;
  store.setInstalling();
  try {
    const prompt = await installUpdateAndRelaunch(requestId);
    if (!prompt) return;

    // The staged download stays ready on Cancel, Escape or a background click.
    // Only the primary action carries consent back to the owner.
    store.setReady();
    const { requestId: pending, ...copy } = prompt;
    useOverlayStore.getState().requestConfirm({
      ...copy,
      cancelLabel: 'Cancel',
      danger: true,
      onConfirm: () => void installStagedUpdate(pending),
    });
  } catch (error) {
    const message = `Reverie couldn't install the update. ${errorMessage(error)}`;
    useOverlayStore.getState().pushToast({ message, durationMs: 10_000 });
    const { readyVersion } = await fetchUpdaterStatus();
    store.setInstallError(message, readyVersion);
  }
}

// Lifecycle: learn the build's update environment, then (production channel
// only) run a delayed first check and a periodic re-check while the app runs.
// Mounted once at the shell root. A no-op in the browser harness and dev channel
// because `fetchUpdaterStatus` reports `enabled: false` there.
export function useAutoUpdate() {
  useEffect(() => {
    let cancelled = false;
    let firstCheckTimer: number | undefined;
    let recheckTimer: number | undefined;

    void (async () => {
      const status = await fetchUpdaterStatus();
      if (cancelled) return;
      useUpdateStore.getState().setEnvironment(status);
      if (!status.enabled) return;

      firstCheckTimer = window.setTimeout(() => {
        if (useUpdateStore.getState().autoCheck) void runUpdateCheck();
      }, FIRST_CHECK_DELAY_MS);

      recheckTimer = window.setInterval(() => {
        if (useUpdateStore.getState().autoCheck) void runUpdateCheck();
      }, RECHECK_INTERVAL_MS);
    })();

    return () => {
      cancelled = true;
      window.clearTimeout(firstCheckTimer);
      window.clearInterval(recheckTimer);
    };
  }, []);
}
