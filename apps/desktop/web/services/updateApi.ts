import { appRuntimeMode, invoke } from './runtime';

// Rust owns the update handle and staged bytes across WebView reloads. The
// shell only needs the running version and any version ready to install.
export interface UpdaterStatus {
  version: string;
  enabled: boolean;
  readyVersion: string | null;
}

const disabled: UpdaterStatus = { version: '', enabled: false, readyVersion: null };

export async function fetchUpdaterStatus(): Promise<UpdaterStatus> {
  if (appRuntimeMode() !== 'tauri') return disabled;
  return invoke<UpdaterStatus>('updater_status').catch(() => disabled);
}

export function checkForUpdate() {
  return invoke<{ version: string; notes: string | null } | null>('check_update');
}

export async function downloadPendingUpdate(report: (fraction: number) => void) {
  const { Channel } = await import('@tauri-apps/api/core');
  const onProgress = new Channel<number>();
  onProgress.onmessage = report;
  await invoke<void>('download_update', { onProgress });
}

interface StopPrompt {
  requestId: string;
  title: string;
  body: string;
  confirmLabel: string;
}

export function installUpdateAndRelaunch(requestId?: string) {
  return invoke<StopPrompt | null>('install_update_and_relaunch', { requestId: requestId ?? null });
}
