import { useState, type MouseEvent, type ReactNode } from 'react';
import { BookmarkSimple, Warning, WarningOctagon } from '@phosphor-icons/react';

import {
  activityForSession,
  deriveSessionState,
  isFollowingUp,
  isInPlayState,
  sortGroupByRecency,
} from '../../domain';
import type {
  ActivityState,
  GroupedSessions,
  SessionState,
  SessionStateTimeline,
  SessionTerminalBinding,
  ShellSession,
  WorkspaceShellSnapshot,
} from '../../domain';
import { NavContextMenu, type NavMenuModel } from '../nav/NavContextMenu';
import { buildSessionMenuItems } from '../nav/sessionMenu';
import { RemoteCard } from './RemoteCard';
import type { RemoteItem } from './remoteSessions';
import { LocalRailItems, RailFrame } from './DashboardRail';
import { DASHBOARD_SECTIONS, type DashboardSection } from './sections';

// The header glyph for a tier: errored and blocked both warn, but read as
// distinct severities (a hard stop vs a question), so they carry different marks.
function iconForSection(key: SessionState): ReactNode {
  if (key === 'errored') return <WarningOctagon size={13} weight="fill" />;
  if (key === 'blocked') return <Warning size={13} weight="fill" />;
  if (key === 'followup') return <BookmarkSimple size={12} weight="fill" />;
  return undefined;
}

// The per-session actions a dashboard card's right-click menu drives. They mirror
// the left-nav session menu so a session reads the same wherever its card lives:
// rename (commits the inline editor's value; empty resets to the automatic name),
// reset to the automatic name, and the reversible archive.
export interface SessionCardActions {
  onRename: (session: ShellSession, title: string) => void;
  onUseAutomaticName: (session: ShellSession) => void;
  onToggleFollowUp: (session: ShellSession) => void;
  onSetAside: (session: ShellSession) => void;
  onArchive: (session: ShellSession) => void;
}

// The body shared by every dashboard (Home, project, topic): one rail per
// non-empty state section, each ordered by transition recency. Pulling it out of
// the three surfaces keeps their classification and ordering identical and lets
// each surface own only its own header and empty states. It also owns the shared
// right-click menu and inline-rename cursor for the cards, so the same session
// context menu the left nav offers is available on every dashboard card.
interface LocalRails {
  groups: GroupedSessions;
  shell: WorkspaceShellSnapshot;
  bindings: Record<string, SessionTerminalBinding>;
  cortexActivity: Record<string, ActivityState>;
  sessionTimelines: Record<string, SessionStateTimeline>;
  sessionActions: SessionCardActions;
  onOpenSession: (session: ShellSession) => void;
}

type RemoteGroups = Record<SessionState, RemoteItem[]>;

export function DashboardStateRails(
  props: (LocalRails | { groups?: never; remote: RemoteGroups }) & {
    remote?: RemoteGroups;
    sections?: DashboardSection[];
  },
) {
  const { remote, sections = DASHBOARD_SECTIONS } = props;
  const local = props.groups ? props : null;
  // The right-click menu model and the id of the card whose title is being edited
  // inline. Both live here, the common parent of every card in a surface, so a
  // single floating menu and one rename cursor serve all the rails at once.
  const [menu, setMenu] = useState<NavMenuModel | null>(null);
  const [renamingSessionId, setRenamingSessionId] = useState<string | null>(null);

  function openSessionMenu(event: MouseEvent<HTMLElement>, session: ShellSession) {
    if (!local) return;
    const { bindings, cortexActivity, sessionActions } = local;
    event.preventDefault();
    const activity = activityForSession(session, cortexActivity);
    const followingUp = isFollowingUp(session, activity);
    const inPlay = isInPlayState(
      deriveSessionState(session, Boolean(bindings[session.id]), activity),
    );
    const items = buildSessionMenuItems(
      session,
      { followingUp, inPlay },
      {
        onRename: () => setRenamingSessionId(session.id),
        onUseAutomaticName: () => sessionActions.onUseAutomaticName(session),
        onToggleFollowUp: () => sessionActions.onToggleFollowUp(session),
        onSetAside: () => sessionActions.onSetAside(session),
        onArchive: () => sessionActions.onArchive(session),
      },
    );
    setMenu({ x: event.clientX, y: event.clientY, items });
  }

  function commitRename(session: ShellSession, value: string) {
    setRenamingSessionId(null);
    local?.sessionActions.onRename(session, value);
  }

  return (
    <>
      {sections.map(section => {
        const { key, title, tone, variant, collapsible, defaultCollapsed } = section;
        const paired = remote?.[key] ?? [];
        const count = (local?.groups[key].length ?? 0) + paired.length;
        if (!count) return null;
        return (
          <RailFrame
            key={key}
            sectionKey={key}
            title={title}
            icon={iconForSection(key)}
            tone={tone}
            variant={variant}
            collapsible={collapsible}
            defaultCollapsed={defaultCollapsed}
            count={count}
          >
            {local && (
              <LocalRailItems
                sectionKey={key}
                tone={tone}
                variant={variant}
                sessions={sortGroupByRecency(
                  local.groups[key],
                  key,
                  local.sessionTimelines,
                  local.cortexActivity,
                )}
                shell={local.shell}
                bindings={local.bindings}
                cortexActivity={local.cortexActivity}
                sessionTimelines={local.sessionTimelines}
                renamingSessionId={renamingSessionId}
                onOpenSession={local.onOpenSession}
                onContextMenuSession={openSessionMenu}
                onCommitRename={commitRename}
                onCancelRename={() => setRenamingSessionId(null)}
              />
            )}
            {paired.map(item => (
              <RemoteCard
                key={JSON.stringify([item.tree.device.id, item.session.id])}
                item={item}
                tone={tone}
                prominent={variant === 'prominent'}
              />
            ))}
          </RailFrame>
        );
      })}
      <NavContextMenu model={menu} onClose={() => setMenu(null)} />
    </>
  );
}
