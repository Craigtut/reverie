import { useEffect } from 'react';

import { useDevice } from '../services/device';
import { useSpeechEngineStore } from '../store';
import {
  onSpeechEngineState,
  speechEngineStatus,
  speechMicPermissionStatus,
} from '../services/speechApi';

// App-global subscription that keeps the speech engine store in sync: seeds the
// current engine state + mic permission on mount, then follows the
// `speech_engine_state` event. Mount once near the app root (alongside
// useGitStatus) so future voice surfaces can read live readiness from the store
// without each owning a subscription. `enabled: false` drops the subscription
// (the store keeps its last state) and re-seeds when it turns back on.
export function useSpeechEngine(enabled = true): void {
  const { voice } = useDevice();
  const setEngine = useSpeechEngineStore(s => s.setEngine);
  const setMicPermission = useSpeechEngineStore(s => s.setMicPermission);

  useEffect(() => {
    if (!enabled || !voice) return;
    let active = true;
    let unlisten: (() => void) | undefined;

    void (async () => {
      let seenEvent = false;
      try {
        const off = await onSpeechEngineState(state => {
          seenEvent = true;
          if (active) setEngine(state);
        });
        if (!active) return off();
        unlisten = off;
      } catch {
        // The browser harness has no event bus.
      }
      try {
        const state = await speechEngineStatus();
        if (active && !seenEvent) setEngine(state);
      } catch {
        // Browser harness / non-desktop: leave the default Unavailable state.
      }
      try {
        const permission = await speechMicPermissionStatus();
        if (active) setMicPermission(permission);
      } catch {
        // Ignore; permission stays undetermined.
      }
    })();

    return () => {
      active = false;
      unlisten?.();
    };
  }, [enabled, voice, setEngine, setMicPermission]);
}
