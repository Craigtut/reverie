import { activeWorkspaceSessions, activityForSession } from '../domain';
import type { ShellSession } from '../domain';
import { useActivityStore, useShellStore, useTerminalStore } from '../store';

// Quitting stops agents. Only warn about in-flight work on live sessions.
// An update relaunch preserves those sessions and skips this confirmation.
export function collectBusySessions(): ShellSession[] {
  const sessions = activeWorkspaceSessions(useShellStore.getState().shell);
  const bindings = useTerminalStore.getState().sessionTerminalBindings;
  const cortexActivity = useActivityStore.getState().cortexActivity;
  return sessions.filter(session => {
    if (!bindings[session.id]) return false;
    const status = activityForSession(session, cortexActivity)?.status;
    return (
      status === 'working' || status === 'awaiting_permission' || status === 'awaiting_response'
    );
  });
}
