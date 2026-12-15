import type { MouseEvent } from 'react';

import {
  activeReentrySummary,
  agentTabLabel,
  cellStateFor,
  deriveSessionState,
  isFollowingUp,
  plainLanguageStatus,
  reentryNeedsLine,
  sessionContext,
  timelineForSession,
} from '../../domain';
import type {
  ActivityState,
  DashboardStatus,
  SessionStateTimeline,
  ShellSession,
  WorkspaceShellSnapshot,
} from '../../domain';
import { ConnectionChip } from '../connections';
// Imported from the file (not the ../session barrel) to avoid the dashboard <->
// session import cycle the barrel would create via SessionHistorySurface.
import { ApprovalActions } from '../session/ApprovalActions';
import { SessionCard } from './SessionCard';
import { useConnectionPanelStore } from '../../store';

// A local session's dashboard card: derives what the card shows from the
// workspace snapshot and live activity, then renders the shared SessionCard.
export function SessionDashboardCard({
  session,
  shell,
  isBound,
  activity,
  sessionTimelines,
  tone,
  prominent = false,
  renaming,
  onOpen,
  onContextMenu,
  onCommitRename,
  onCancelRename,
}: {
  session: ShellSession;
  shell: WorkspaceShellSnapshot;
  isBound: boolean;
  activity: ActivityState | null;
  sessionTimelines: Record<string, SessionStateTimeline>;
  tone: DashboardStatus;
  // The "act now" tiers (errored / blocked) render heavier: wider columns, more
  // padding, and the home for the inline approve/deny actions.
  prominent?: boolean;
  renaming: boolean;
  onOpen: () => void;
  onContextMenu: (event: MouseEvent<HTMLElement>) => void;
  onCommitRename: (value: string) => void;
  onCancelRename: () => void;
}) {
  const { project, topic } = sessionContext(session, shell);
  const followingUp = isFollowingUp(session, activity);
  const permission = activity?.awaitingPermission ?? null;
  const liveActivity =
    activity?.status === 'working' || activity?.status === 'awaiting_response'
      ? plainLanguageStatus(session, isBound, activity)
      : null;
  // For a finished ("Ready for you") card, surface what the agent needs from you
  // next, from the re-entry summary we already generated when it came to rest. It
  // is the one line the rail and cell can't say. Only on the finished tier:
  // working owns its own live caption, idle is already caught up, fresh has none.
  const reentrySummary = activeReentrySummary(
    session,
    timelineForSession(session, sessionTimelines),
  );
  const reentryLine =
    reentrySummary && deriveSessionState(session, isBound, activity) === 'finished'
      ? reentryNeedsLine(reentrySummary)
      : null;
  const openConnectionPanel = useConnectionPanelStore(s => s.openForSession);

  return (
    <SessionCard
      sessionId={session.id}
      agentKind={session.agentKind}
      context={project ?? topic}
      contextDetail={project ? topic : null}
      title={agentTabLabel(session)}
      cellState={cellStateFor(session, isBound, activity)}
      tone={tone}
      prominent={prominent}
      followingUp={followingUp}
      activityStatus={activity?.status}
      caption={liveActivity}
      permission={
        permission
          ? {
              summary: permission.displaySummary,
              actions: (
                <ApprovalActions
                  sessionId={session.id}
                  permission={permission}
                  agentKind={session.agentKind}
                />
              ),
            }
          : null
      }
      note={reentryLine ? { text: reentryLine.text, ask: reentryLine.isAsk } : null}
      chip={<ConnectionChip sessionId={session.id} onOpenPanel={openConnectionPanel} />}
      renaming={renaming}
      onOpen={onOpen}
      onContextMenu={onContextMenu}
      onCommitRename={onCommitRename}
      onCancelRename={onCancelRename}
    />
  );
}
