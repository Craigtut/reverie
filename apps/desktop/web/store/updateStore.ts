import { create } from 'zustand';

import type { UpdaterStatus } from '../services/updateApi';

// Rust owns the staged update. Preferences stay local to this installation.
export type UpdatePhase =
  | 'idle' // not yet checked, or updates disabled (dev channel / browser)
  | 'checking'
  | 'uptodate'
  | 'available' // a newer version exists but is not downloaded yet
  | 'downloading'
  | 'ready' // downloaded and staged; a relaunch applies it
  | 'installing'
  | 'error';

const AUTO_CHECK_KEY = 'reverie.update.autoCheck';
const AUTO_DOWNLOAD_KEY = 'reverie.update.autoDownload';

function readBool(key: string, fallback: boolean): boolean {
  try {
    const raw = window.localStorage.getItem(key);
    return raw === null ? fallback : raw === 'true';
  } catch {
    return fallback;
  }
}

function writeBool(key: string, value: boolean) {
  try {
    window.localStorage.setItem(key, value ? 'true' : 'false');
  } catch {
    // Private mode or a denied store: the preference just won't persist.
  }
}

interface UpdateState {
  // Whether this build can update at all (production desktop channel only).
  enabled: boolean;
  currentVersion: string | null;
  phase: UpdatePhase;
  availableVersion: string | null;
  notes: string | null;
  error: string | null;
  lastCheckedAt: number | null;
  // 0..1 while downloading, else null.
  downloadProgress: number | null;
  autoCheck: boolean;
  autoDownload: boolean;

  setEnvironment: (status: UpdaterStatus) => void;
  setInstalling: () => void;
  setInstallError: (message: string, readyVersion: string | null) => void;
  setChecking: () => void;
  setUpToDate: () => void;
  setFound: (input: { version: string; notes: string | null }) => void;
  setDownloading: () => void;
  setDownloadProgress: (fraction: number) => void;
  setReady: () => void;
  setError: (message: string) => void;
  setAutoCheck: (value: boolean) => void;
  setAutoDownload: (value: boolean) => void;
}

export const useUpdateStore = create<UpdateState>(set => ({
  enabled: false,
  currentVersion: null,
  phase: 'idle',
  availableVersion: null,
  notes: null,
  error: null,
  lastCheckedAt: null,
  downloadProgress: null,
  autoCheck: readBool(AUTO_CHECK_KEY, true),
  autoDownload: readBool(AUTO_DOWNLOAD_KEY, true),

  setEnvironment: ({ enabled, version, readyVersion }) =>
    set({
      enabled,
      currentVersion: version,
      availableVersion: readyVersion,
      phase: readyVersion ? 'ready' : 'idle',
      downloadProgress: readyVersion ? 1 : null,
      error: null,
    }),
  setInstalling: () => set({ phase: 'installing', error: null }),
  setInstallError: (error, readyVersion) =>
    set({
      error,
      availableVersion: readyVersion,
      phase: readyVersion ? 'ready' : 'error',
      downloadProgress: readyVersion ? 1 : null,
    }),
  setChecking: () => set({ phase: 'checking', error: null }),
  setUpToDate: () =>
    set({
      phase: 'uptodate',
      availableVersion: null,
      notes: null,
      error: null,
      downloadProgress: null,
      lastCheckedAt: Date.now(),
    }),
  setFound: ({ version, notes }) =>
    set({
      phase: 'available',
      availableVersion: version,
      notes,
      error: null,
      downloadProgress: null,
      lastCheckedAt: Date.now(),
    }),
  setDownloading: () => set({ phase: 'downloading', downloadProgress: 0, error: null }),
  setDownloadProgress: fraction =>
    set(state =>
      state.phase === 'downloading'
        ? { downloadProgress: Math.max(0, Math.min(1, fraction)) }
        : state,
    ),
  setReady: () => set({ phase: 'ready', downloadProgress: 1 }),
  setError: message => set({ phase: 'error', error: message }),
  setAutoCheck: value => {
    writeBool(AUTO_CHECK_KEY, value);
    set({ autoCheck: value });
  },
  setAutoDownload: value => {
    writeBool(AUTO_DOWNLOAD_KEY, value);
    set({ autoDownload: value });
  },
}));
