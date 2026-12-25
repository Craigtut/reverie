import { useCallback, useEffect, useRef, useState } from 'react';
import { useDevice } from '../services/device';
import {
  speechAuthorizeMicrophone,
  speechCancelCapture,
  speechMicPermissionStatus,
  speechStartCapture,
  speechStopCapture,
} from '../services/speechApi';
import { useSpeechEngineStore } from '../store';

export type SpeechCapture = ReturnType<typeof useSpeechCapture>;

// Levels, previews and interruptions arrive through a channel unique to one attempt.
// An old permission reply or event cannot affect the next recording.
export function useSpeechCapture(onError: (message: string) => void) {
  const { role } = useDevice();
  const [authorizing, setAuthorizing] = useState(false);
  const error = useRef(onError);
  error.current = onError;
  const active = useRef<{ id?: string } | null>(null);
  const [capturing, setCapturing] = useState(false);
  const [level, setLevel] = useState(0);
  const [preview, setPreview] = useState('');

  const release = useCallback(() => {
    const current = active.current;
    active.current = null;
    setAuthorizing(false);
    setCapturing(false);
    setLevel(0);
    setPreview('');
    return current?.id;
  }, []);
  const cancel = useCallback(async () => {
    const id = release();
    if (id) await speechCancelCapture(id).catch(() => {});
  }, [release]);

  const start = useCallback(
    async ({ livePreview = false } = {}) => {
      if (active.current) return;
      const attempt: { id?: string } = {};
      active.current = attempt;
      try {
        if (role === 'viewer') {
          setAuthorizing(true);
          await speechAuthorizeMicrophone();
          if (active.current !== attempt) return;
          setAuthorizing(false);
          if (document.hidden) throw new Error('Return to Reverie to start recording.');
        }
        const id = await speechStartCapture(signal => {
          if (active.current !== attempt) return;
          if (signal.kind === 'level') setLevel(signal.rms);
          else if (signal.kind === 'preview') setPreview(signal.text);
          else {
            release();
            error.current(signal.message);
          }
        }, livePreview);
        if (active.current !== attempt) {
          await speechCancelCapture(id);
          return;
        }
        attempt.id = id;
        setCapturing(true);
      } catch (cause) {
        if (active.current !== attempt) return;
        release();
        error.current(String(cause));
      } finally {
        void speechMicPermissionStatus()
          .then(p => useSpeechEngineStore.getState().setMicPermission(p))
          .catch(() => {});
      }
    },
    [release, role],
  );

  const stop = useCallback(async () => {
    const id = release();
    if (!id) return null;
    return speechStopCapture(id).catch(() => null);
  }, [release]);
  const isActive = useCallback(() => Boolean(active.current?.id), []);
  const isStarting = useCallback(() => Boolean(active.current && !active.current.id), []);
  useEffect(
    () => () => {
      void cancel();
    },
    [cancel],
  );
  return { capturing, authorizing, level, preview, start, stop, cancel, isActive, isStarting };
}
