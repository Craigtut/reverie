import { useEffect, useRef } from 'react';

import { activityForSession, errorMessage } from '../domain';
import type { ShellSession } from '../domain';
import { invoke, listen, type UnlistenFn } from '../services/runtime';
import { confirmQuit } from '../services/terminalApi';
import { useActivityStore, useOverlayStore } from '../store';
import { collectBusySessions } from './busyGuard';

interface QuitRequest {
  requestId: number;
  busy: boolean;
}

// The owner uses the acknowledgment to decide whether to show a native
// fallback. Both replies must belong to the request the user actually saw.
export async function handleQuitRequest(request: QuitRequest, writeLog: (line: string) => void) {
  const { requestId } = request;
  try {
    const accepted = await invoke<boolean | null>('acknowledge_quit', { requestId });
    if (accepted === false) return;
  } catch (error) {
    writeLog(`Quit acknowledgment failed: ${errorMessage(error)}`);
    return;
  }

  const finalizeQuit = () => {
    // Rust verifies the stop before applying any staged update.
    void confirmQuit(requestId).catch(error => {
      const message = `Quit failed: ${errorMessage(error)}`;
      writeLog(message);
      useOverlayStore.getState().pushToast({ message });
    });
  };

  const busy = collectBusySessions();
  if (!request.busy && busy.length === 0) {
    finalizeQuit();
    return;
  }
  // Native activity may already be live while the shell is still restoring
  // its bindings. The generic copy covers that gap.
  const cortexActivity = useActivityStore.getState().cortexActivity;
  useOverlayStore.getState().requestConfirm({
    ...quitConfirmCopy(busy, cortexActivity),
    confirmLabel: 'Quit and stop agents',
    cancelLabel: 'Keep Reverie open',
    danger: true,
    onConfirm: finalizeQuit,
  });
}

export function useAppQuit(writeLog: (line: string) => void) {
  // Keep the latest logger reachable without resubscribing the event listener.
  const writeLogRef = useRef(writeLog);
  writeLogRef.current = writeLog;

  useEffect(() => {
    let cancelled = false;
    let unlisten: UnlistenFn | null = null;

    void (async () => {
      try {
        const fn = await listen<QuitRequest>('app_quit_requested', event => {
          if (!cancelled) void handleQuitRequest(event.payload, writeLogRef.current);
        });
        if (cancelled) {
          fn();
          return;
        }
        unlisten = fn;
      } catch {
        // The browser harness has no Tauri event bus; nothing to quit.
      }
    })();

    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);
}

function quitConfirmCopy(
  busy: ShellSession[],
  cortexActivity: Parameters<typeof activityForSession>[1],
): { title: string; body: string } {
  if (busy.length === 1) {
    const only = busy[0];
    const status = activityForSession(only, cortexActivity)?.status;
    if (status === 'awaiting_permission' || status === 'awaiting_response') {
      return {
        title: `“${only.title}” is waiting for you`,
        body: 'If you quit now it stops without finishing. You can resume the conversation later.',
      };
    }
    return {
      title: `“${only.title}” is still working`,
      body: 'Quitting now will stop it. The conversation is saved and you can resume it later, but the current step won’t finish.',
    };
  }
  return {
    title: 'Some agents are still working',
    body: 'Quitting Reverie will stop them. Your conversations are saved, so you can pick up where you left off, but anything in progress right now won’t finish.',
  };
}
