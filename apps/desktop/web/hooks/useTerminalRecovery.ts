import { useEffect, useState } from 'react';

import { errorMessage, type ShellSession } from '../domain';
import { listen } from '../services/runtime';
import { attachTerminal, listTerminalSessions } from '../services/terminalApi';
import { useNavigationStore, useOverlayStore, useShellStore, useTerminalStore } from '../store';

interface RecoveryOptions {
  hasSubscription: (sessionId: string) => boolean;
  subscribe: (
    terminalId: string,
    session: ShellSession,
    recovering: boolean,
  ) => Promise<{ cleanup: () => void; onFrame: unknown }>;
  activate: (session: ShellSession) => boolean;
  detach: (sessionId: string) => void;
  resetView: (sessionId: string) => void;
}

// Install all live bindings before waiting for any individual frame channel.
// A dashboard needs background status and exits even if no canvas is mounted.
export function createTerminalRecovery(options: RecoveryOptions) {
  let pending: Promise<Set<string>> | null = null;
  let refreshAgain = false;

  async function bind(session: ShellSession, terminalId: string) {
    const store = useTerminalStore.getState();
    const existing = store.sessionTerminalBindings[session.id];
    if (existing && options.hasSubscription(session.id)) return;
    // Reattaching the same terminal can replace an earlier, still-pending
    // subscription. Only the original unarmed binding belongs to this attempt.
    const binding = { terminalId, inputArmed: false };
    const current = () =>
      useTerminalStore.getState().sessionTerminalBindings[session.id] === binding;
    try {
      options.resetView(session.id);
      store.clearSessionTerminalContentReady(session.id);
      store.setSessionTerminalBindings(bindings => ({
        ...bindings,
        [session.id]: binding,
      }));
      const stream = await options.subscribe(terminalId, session, true);
      if (!current()) {
        stream.cleanup();
        return;
      }
      const nav = useNavigationStore.getState();
      if (
        nav.selectedSessionId === session.id &&
        nav.surfaceMode === 'terminal' &&
        !nav.creationMode
      ) {
        options.activate(session);
      }

      await attachTerminal(terminalId, stream.onFrame);
    } catch (error) {
      if (!current()) return;
      options.detach(session.id);
      // Never turn a failed attachment into a launch. A fresh inventory on
      // retry distinguishes a transient disconnect from a confirmed exit.
      useOverlayStore.getState().pushToast({
        message: `Couldn't reconnect to ${session.title}: ${errorMessage(error)}`,
        actionLabel: 'Retry',
        onAction: refresh,
      });
    }
  }

  function discover() {
    if (!pending) {
      pending = listTerminalSessions()
        .then(records => {
          const live = new Set<string>();
          const sessions = new Map(useShellStore.getState().shell.sessions.map(s => [s.id, s]));
          // Retire only a confirmed exit for this exact run. An absent record
          // can be a new launch whose command has not reached the runtime yet.
          for (const { sessionId, terminalId, status } of records) {
            if (
              sessionId &&
              (status === 'exited' || status === 'failed') &&
              useTerminalStore.getState().sessionTerminalBindings[sessionId]?.terminalId ===
                terminalId
            ) {
              options.detach(sessionId);
            }
          }
          for (const record of records) {
            if (!record.sessionId || (record.status !== 'running' && record.status !== 'starting'))
              continue;
            live.add(record.sessionId);
            const session = sessions.get(record.sessionId);
            if (session && !session.archived) void bind(session, record.terminalId);
          }
          return live;
        })
        .finally(() => {
          pending = null;
          if (refreshAgain) {
            refreshAgain = false;
            refresh();
          }
        });
    }
    return pending;
  }

  function refresh() {
    // A host may have joined after the in-flight snapshot was taken.
    if (pending) {
      refreshAgain = true;
      return;
    }
    void discover().catch(error => {
      useOverlayStore.getState().pushToast({
        message: `Couldn't check running terminals: ${errorMessage(error)}`,
        actionLabel: 'Retry',
        onAction: refresh,
      });
    });
  }

  return { discover, refresh };
}

export function useTerminalRecovery(desktop: boolean, options: RecoveryOptions) {
  // A peer can start a terminal before its session reaches our shell. Bind
  // after the new row arrives, even if this window already had other tabs.
  const sessionCount = useShellStore(s => s.shell.sessions.length);
  const [recovery] = useState(() => createTerminalRecovery(options));
  useEffect(() => {
    if (!desktop || !sessionCount) return;
    let cancelled = false;
    const subscription = listen('terminal_inventory_changed', () => {
      if (!cancelled) recovery.refresh();
    });
    recovery.refresh();
    void subscription
      .then(() => {
        // Cover an adoption between the first inventory and listener setup.
        if (!cancelled) recovery.refresh();
      })
      .catch(() => {});
    window.addEventListener('focus', recovery.refresh);
    return () => {
      cancelled = true;
      window.removeEventListener('focus', recovery.refresh);
      void subscription.then(unlisten => unlisten()).catch(() => {});
    };
  }, [desktop, sessionCount, recovery]);
  return recovery.discover;
}
