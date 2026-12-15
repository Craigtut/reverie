import { Archive, CheckCircle } from '@phosphor-icons/react';

import { isInPlayState } from '../../domain';
import { remoteFollowingUp, remoteState, peerAgentKind } from '../../store/peerNavigation';
import type { RemoteSession } from '../../store/peerNavigation';
import { archiveRemote, changeRemote, stopRemote } from '../../store/peerSessionEdits';
import type { NavMenuItem } from './NavContextMenu';
import type { SwipeAction } from './SwipeRow';
import { buildSessionMenuItems } from './sessionMenu';

// Everything a viewer can do to one remote session from outside it, in one
// place: the right-click or press-and-hold menu, and the swipe actions. The
// sidebar rows and the Home cards all read from here.
export function remoteSessionActions(
  deviceId: string,
  session: RemoteSession,
  {
    inNow = false,
    onRename,
  }: {
    // Done for now only applies where in-play work is listed (Recent, Home).
    inNow?: boolean;
    onRename: () => void;
  },
) {
  const followingUp = remoteFollowingUp(session);
  const inPlay = isInPlayState(remoteState(session));
  const archive = () => archiveRemote(deviceId, session);
  const aside =
    inNow && inPlay ? () => changeRemote(deviceId, session, { kind: 'setAside' }) : undefined;
  const label = {
    id: session.id,
    title: session.title,
    customTitle: session.customTitle ? session.title : undefined,
    agentKind: peerAgentKind(session.agent),
  };
  const menu: NavMenuItem[] = buildSessionMenuItems(
    label,
    { followingUp, inPlay },
    {
      onRename,
      onUseAutomaticName: () => changeRemote(deviceId, session, { kind: 'rename', title: '' }),
      onToggleFollowUp: () =>
        changeRemote(deviceId, session, { kind: 'followUp', marked: !followingUp }),
      onSetAside: aside ?? (() => changeRemote(deviceId, session, { kind: 'setAside' })),
      onStop: session.terminalId ? () => stopRemote(deviceId, session) : undefined,
      onArchive: archive,
    },
  );
  const swipe: SwipeAction[] = [
    ...(aside ? [{ id: 'set-aside', label: 'Done', icon: <CheckCircle />, onSelect: aside }] : []),
    { id: 'archive', label: 'Archive', icon: <Archive />, danger: true, onSelect: archive },
  ];
  return { label, followingUp, inPlay, archive, aside, menu, swipe };
}
