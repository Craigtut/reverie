import { useState, type MouseEvent } from 'react';
import { Warning, WarningOctagon, BookmarkSimple } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import type { SessionState } from '../../domain';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useMinuteClock } from '../../hooks/useMinuteClock';
import { useNavigationStore } from '../../store/navigationStore';
import { peerAgentKind, remoteCell, remoteFollowingUp } from '../../store/peerNavigation';
import { answerRemote, changeRemote } from '../../store/peerSessionEdits';
import { useDevice } from '../../services/device';
import { useLongPress } from '../../hooks/useLongPress';
import { NavContextMenu, type NavMenuModel } from '../nav/NavContextMenu';
import { remoteSessionActions } from '../nav/remoteSessionActions';
import { SwipeRow } from '../nav/SwipeRow';
import {
  DASHBOARD_SECTIONS,
  DashboardCountPills,
  RailFrame,
  RailRow,
  SessionCard,
} from '../dashboard';
import { ApprovalButtons } from '../session/ApprovalActions';
import { Typography } from '../primitives/Typography';
import { ViewerScreen } from './chrome';
import { groupRemoteSessions, placeLabel, type RemoteItem } from './remoteSessions';

const SECTIONS = DASHBOARD_SECTIONS.filter(section => section.home);

function sectionIcon(key: SessionState) {
  if (key === 'errored') return <WarningOctagon size={13} weight="fill" />;
  if (key === 'blocked') return <Warning size={13} weight="fill" />;
  if (key === 'followup') return <BookmarkSimple size={12} weight="fill" />;
  return undefined;
}

// Home on a phone or tablet: the desktop's attention router, fed by every
// paired computer. Same sections, same cards and rows, with the computer's
// name leading each card's context.
export function ViewerHome() {
  const trees = useDeviceTrees();
  useMinuteClock();
  const groups = groupRemoteSessions(trees);
  const open = useNavigationStore(s => s.openRemote);
  const openItem = ({ tree, session }: RemoteItem) =>
    open({ deviceId: tree.device.id, topicId: session.topicId, sessionId: session.id });
  const any = SECTIONS.some(section => groups[section.key].length);

  return (
    <ViewerScreen title="Home">
      <DashboardCountPills groups={groups} />
      {any ? (
        SECTIONS.map(section => {
          const items = groups[section.key];
          if (!items.length) return null;
          const rows = section.variant === 'strip' || section.variant === 'compact';
          return (
            <RailFrame
              key={section.key}
              sectionKey={section.key}
              title={section.title}
              icon={sectionIcon(section.key)}
              tone={section.tone}
              variant={section.variant}
              collapsible={section.collapsible}
              defaultCollapsed={section.defaultCollapsed}
              count={items.length}
            >
              {items.map(item =>
                rows ? (
                  <RemoteRailRow
                    key={item.session.id}
                    item={item}
                    tone={section.tone}
                    showStatus={section.variant === 'strip'}
                    onOpen={() => openItem(item)}
                  />
                ) : (
                  <RemoteCard
                    key={item.session.id}
                    item={item}
                    tone={section.tone}
                    prominent={section.variant === 'prominent'}
                    onOpen={() => openItem(item)}
                  />
                ),
              )}
            </RailFrame>
          );
        })
      ) : (
        <Typography variant="smallBody" tone="faint" className={emptyClass}>
          Nothing needs you right now.
        </Typography>
      )}
    </ViewerScreen>
  );
}

// Both Home item kinds share the session's actions: right-click or press and
// hold opens its menu, and a row also swipes.
function useItemMenu(item: RemoteItem) {
  const [renaming, setRenaming] = useState(false);
  const [menu, setMenu] = useState<NavMenuModel | null>(null);
  const { tree, session } = item;
  const online = tree.device.phase === 'online';
  const actions = remoteSessionActions(tree.device.id, session, {
    inNow: true,
    onRename: () => setRenaming(true),
  });
  const open = (x: number, y: number) =>
    setMenu({ x, y, title: session.title, items: actions.menu });
  return {
    actions,
    renaming: online && renaming,
    rename: {
      onCommitRename: (title: string) => {
        setRenaming(false);
        changeRemote(tree.device.id, session, { kind: 'rename', title });
      },
      onCancelRename: () => setRenaming(false),
    },
    open,
    onContextMenu: (event: MouseEvent<HTMLElement>) => {
      event.preventDefault();
      event.stopPropagation();
      open(event.clientX, event.clientY);
    },
    sheet: online && menu ? <NavContextMenu model={menu} onClose={() => setMenu(null)} /> : null,
  };
}

function RemoteRailRow({
  item,
  tone,
  showStatus,
  onOpen,
}: {
  item: RemoteItem;
  tone: (typeof SECTIONS)[number]['tone'];
  showStatus: boolean;
  onOpen: () => void;
}) {
  const { touch } = useDevice();
  const menu = useItemMenu(item);
  const row = (
    <RailRow
      sessionId={item.session.id}
      agentKind={peerAgentKind(item.session.agent)}
      title={item.session.title}
      context={`${item.tree.device.name} · ${placeLabel(item)}`}
      status={showStatus ? 'Working' : null}
      followingUp={remoteFollowingUp(item.session)}
      tone={tone}
      renaming={menu.renaming}
      onOpen={onOpen}
      onContextMenu={menu.onContextMenu}
      {...menu.rename}
    />
  );
  return (
    <>
      {touch ? (
        <SwipeRow actions={menu.actions.swipe} onHold={point => menu.open(point.x, point.y)}>
          {row}
        </SwipeRow>
      ) : (
        row
      )}
      {menu.sheet}
    </>
  );
}

function RemoteCard({
  item,
  tone,
  prominent,
  onOpen,
}: {
  item: RemoteItem;
  tone: (typeof SECTIONS)[number]['tone'];
  prominent: boolean;
  onOpen: () => void;
}) {
  const { tree, session } = item;
  const menu = useItemMenu(item);
  const hold = useLongPress(point => menu.open(point.x, point.y));
  const [sending, setSending] = useState<'allow' | 'deny' | null>(null);
  const approval = session.approval;
  const waitingInTerminal =
    !approval && session.status === 'Running' && session.activity === 'awaiting_permission';
  return (
    <div
      className={holdClass}
      onPointerDown={hold.onPointerDown}
      onPointerMove={hold.onPointerMove}
      onPointerUp={hold.onPointerUp}
      onPointerCancel={hold.onPointerCancel}
      onClickCapture={hold.onClickCapture}
      onContextMenuCapture={hold.onContextMenuCapture}
    >
      <SessionCard
        sessionId={session.id}
        agentKind={peerAgentKind(session.agent)}
        context={tree.device.name}
        contextDetail={placeLabel(item)}
        title={session.title}
        cellState={remoteCell(session)}
        tone={tone}
        prominent={prominent}
        followingUp={remoteFollowingUp(session)}
        activityStatus={session.activity}
        caption={waitingInTerminal ? 'Respond in the terminal.' : null}
        permission={
          approval
            ? {
                summary: approval.displaySummary,
                actions: (
                  <ApprovalButtons
                    sending={sending}
                    decide={(event, decision) => {
                      event.stopPropagation();
                      if (sending) return;
                      setSending(decision);
                      void answerRemote(
                        tree.device.id,
                        session,
                        approval,
                        decision === 'allow',
                      ).finally(() => setSending(null));
                    }}
                  />
                ),
              }
            : null
        }
        renaming={menu.renaming}
        onContextMenu={menu.onContextMenu}
        {...menu.rename}
        onOpen={onOpen}
      />
      {menu.sheet}
    </div>
  );
}

const holdClass = css({ display: 'grid', WebkitTouchCallout: 'none' });
const emptyClass = css({ padding: '40px 0', textAlign: 'center' });
