import { DeviceConnection } from './DeviceConnection';
import { useState, type MouseEvent } from 'react';
import { Warning, WarningOctagon, BookmarkSimple } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import type { SessionState } from '../../domain';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useMinuteClock } from '../../hooks/useMinuteClock';
import { useNavigationStore } from '../../store/navigationStore';
import { peerAgentKind, remoteCell, remoteFollowingUp } from '../../store/peerNavigation';
import { answerRemote, changeRemote } from '../../store/peerSessionEdits';
import { useLongPress } from '../../hooks/useLongPress';
import { NavContextMenu, type NavMenuModel } from '../nav/NavContextMenu';
import { remoteSessionActions } from '../nav/remoteSessionActions';
import { DASHBOARD_SECTIONS, RailFrame, SessionCard } from '../dashboard';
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
// paired computer. Show the project and topic before the computer name.
export function ViewerHome() {
  const trees = useDeviceTrees();
  useMinuteClock();
  const groups = groupRemoteSessions(trees);
  const open = useNavigationStore(s => s.openRemote);
  const openItem = ({ tree, session }: RemoteItem) =>
    open({ deviceId: tree.device.id, topicId: session.topicId, sessionId: session.id });
  const online = trees.some(tree => tree.device.phase === 'online');
  const unavailable = trees.filter(tree => tree.device.phase !== 'online');
  const any = SECTIONS.some(section => groups[section.key].length);

  return (
    <ViewerScreen title="Home">
      {online && <HomeCounts groups={groups} />}
      {unavailable
        .filter(tree => !online || tree.device.searching || tree.device.phase === 'connecting')
        .map(({ device }) => (
          <DeviceConnection key={device.id} device={device} />
        ))}
      {any ? (
        SECTIONS.map(section => {
          const items = groups[section.key];
          if (!items.length) return null;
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
              {items.map(item => (
                <RemoteCard
                  key={JSON.stringify([item.tree.device.id, item.session.id])}
                  item={item}
                  tone={section.tone}
                  prominent={section.variant === 'prominent'}
                  onOpen={() => openItem(item)}
                />
              ))}
            </RailFrame>
          );
        })
      ) : online && unavailable.length === 0 ? (
        <Typography variant="smallBody" tone="faint" className={emptyClass}>
          Nothing needs you right now.
        </Typography>
      ) : null}
      {online &&
        unavailable
          .filter(tree => !tree.device.searching && tree.device.phase !== 'connecting')
          .map(({ device }) => <DeviceConnection key={device.id} device={device} />)}
    </ViewerScreen>
  );
}

function HomeCounts({ groups }: { groups: ReturnType<typeof groupRemoteSessions> }) {
  const counts = [
    [groups.active.length, 'Working', 'good'],
    [groups.errored.length + groups.blocked.length, 'Attention', 'warn'],
    [groups.finished.length, 'Ready', 'muted'],
  ] as const;
  return (
    <div className={countsClass}>
      {counts.map(([count, label, tone]) => (
        <div key={label}>
          <Typography variant="bodyAlt" tone={count ? tone : 'faint'}>
            {count}
          </Typography>
          <Typography variant="caption" tone="muted">
            {label}
          </Typography>
        </div>
      ))}
    </div>
  );
}

const countsClass = css({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  maxWidth: '420px',
  fontVariantNumeric: 'tabular-nums',
  whiteSpace: 'nowrap',
  gap: '10px',
  overflowX: 'auto',
  '& > div': { display: 'flex', alignItems: 'center', gap: '6px' },
});

// Right-click or press and hold opens the session menu.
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
        touch
        sessionId={session.id}
        agentKind={peerAgentKind(session.agent)}
        context={placeLabel(item)}
        contextDetail={tree.device.name}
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

const holdClass = css({ display: 'grid', minWidth: 0, WebkitTouchCallout: 'none' });
const emptyClass = css({ padding: '40px 0', textAlign: 'center' });
