import { create } from 'zustand';

import type { EngineState, MicPermission } from '../domain';
import { readBool, writeBool } from './localPreferences';
import { preserveStoreAcrossHmr } from './hmr';

const SHOW_SESSION_MIC = 'reverie.voice.showSessionMic';

// Live state of the on-device speech engine, fed by the `speech_engine_state`
// event (see hooks/useSpeechEngine). Kept out of the shell store so engine churn
// (provisioning -> ready) never re-renders the workspace tree. Future voice
// features read engine readiness and mic permission from here.

interface SpeechEngineStore {
  engine: EngineState;
  micPermission: MicPermission;
  showSessionMic: boolean;
  setShowSessionMic: (show: boolean) => void;
  setEngine: (engine: EngineState) => void;
  setMicPermission: (permission: MicPermission) => void;
}

export const useSpeechEngineStore = create<SpeechEngineStore>(set => ({
  // Default until the backend reports in. Unavailable is the safe assumption (the
  // browser harness and non-Apple-Silicon builds never leave it).
  engine: { kind: 'unavailable', reason: 'speech engine not yet reported' },
  micPermission: 'undetermined',
  showSessionMic: readBool(SHOW_SESSION_MIC, true),
  setShowSessionMic: showSessionMic => {
    writeBool(SHOW_SESSION_MIC, showSessionMic);
    set({ showSessionMic });
  },
  setEngine: engine => set({ engine }),
  setMicPermission: micPermission => set({ micPermission }),
}));

preserveStoreAcrossHmr(useSpeechEngineStore, import.meta.hot, s => ({
  engine: s.engine,
  micPermission: s.micPermission,
  showSessionMic: s.showSessionMic,
}));
