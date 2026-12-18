import { useDevice } from '../../services/device';
import { useState, type MouseEvent } from 'react';
import { css } from '../../styled-system/css';
import type { DashboardStatus } from '../../domain';
import { useNavigationStore } from '../../store/navigationStore';
import { peerAgentKind, remoteCell, remoteFollowingUp } from '../../store/peerNavigation';
import { answerRemote, changeRemote } from '../../store/peerSessionEdits';
import { useLongPress } from '../../hooks/useLongPress';
import { NavContextMenu, type NavMenuModel } from '../nav/NavContextMenu';
import { remoteSessionActions } from '../nav/remoteSessionActions';
import { SessionCard } from './SessionCard';
import { ApprovalButtons } from '../session/ApprovalActions';
import { placeLabel, type RemoteItem } from './remoteSessions';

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

export function RemoteCard({
  item,
  tone,
  prominent,
}: {
  item: RemoteItem;
  tone: DashboardStatus;
  prominent: boolean;
}) {
  const { tree, session } = item;
  const { touch } = useDevice();
  const open = useNavigationStore(s => s.openRemote);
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
        touch={touch}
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
        onOpen={() =>
          open({ deviceId: tree.device.id, topicId: session.topicId, sessionId: session.id })
        }
      />
      {menu.sheet}
    </div>
  );
}

const holdClass = css({ display: 'grid', minWidth: 0, WebkitTouchCallout: 'none' });
