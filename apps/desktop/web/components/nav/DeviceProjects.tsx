import { CaretRight, Desktop, Folder, FolderOpen, Laptop, Plus } from '@phosphor-icons/react';
import { useEffect, useState, type ReactNode } from 'react';
import { css } from '../../styled-system/css';
import type { PeerDevice } from '../../hooks/usePeerState';
import { Typography } from '../primitives/Typography';
import { isInPlayState } from '../../domain';
import { archiveRemote, changeRemote, stopRemote } from '../../store/peerSessionEdits';
import { SessionRow } from './SessionRow';
import { buildSessionMenuItems } from './sessionMenu';
import { NavContextMenu, type NavMenuModel } from './NavContextMenu';
import { useNavigationStore } from '../../store/navigationStore';
import {
  peerAgentKind,
  remoteCell,
  remoteFollowingUp,
  remoteState,
} from '../../store/peerNavigation';
import { ProjectGroup } from './ProjectGroup';
import { caretIconClass, rowAddClass, rowLabelClass } from './navStyles';
import type {
  DeviceTree,
  RemoteRoute,
  RemoteSession,
  RemoteTopic,
} from '../../store/peerNavigation';

type OpenRemote = (selection: RemoteRoute) => void;

export function DeviceGroup({
  name,
  phase,
  children,
}: {
  name: string;
  phase?: PeerDevice['phase'];
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(true);
  return (
    <section aria-label={name} className={group}>
      <button
        type="button"
        className={heading}
        aria-expanded={expanded}
        onClick={() => setExpanded(!expanded)}
      >
        <span className={caretIconClass(expanded)}>
          <CaretRight size={10} weight="bold" />
        </span>
        {phase ? <Desktop size={15} /> : <Laptop size={15} />}
        <Typography variant="smallBodyAlt" truncate title={name} className={rowLabelClass}>
          {name}
        </Typography>
        <Typography variant="tiny" tone={phase === 'online' ? 'good' : 'faint'}>
          {phase ? phase[0].toUpperCase() + phase.slice(1) : 'This device'}
        </Typography>
      </button>
      {expanded && children}
    </section>
  );
}

export function RemoteProjects({ tree, open }: { tree: DeviceTree; open: OpenRemote }) {
  const { device, projects, general, control } = tree;
  const online = !!control;
  const selected = useNavigationStore(s => s.remoteSelection);
  const projectId =
    selected?.deviceId === device.id
      ? (selected.newTopicProjectId ?? tree.topics.get(selected.topicId)?.projectId)
      : undefined;
  function addTopic(projectId: string) {
    open({ deviceId: device.id, newTopicProjectId: projectId });
  }
  function topicRow(topic: RemoteTopic) {
    return <Topic key={topic.id} topic={topic} device={device} open={open} />;
  }
  return (
    <DeviceGroup name={device.name} phase={device.phase}>
      {general.map(topicRow)}
      {projects.map(project => (
        <RemoteProject
          key={project.id}
          project={project}
          selected={project.id === projectId}
          online={online}
          onAdd={() => addTopic(project.id)}
        >
          {project.topics.map(topicRow)}
        </RemoteProject>
      ))}
      {!projects.length && !general.length && (
        <Typography as="p" variant="caption" tone="faint" className={hint}>
          {device.error ||
            (device.workspace
              ? 'No projects yet.'
              : device.phase === 'connecting'
                ? 'Connecting…'
                : 'Workspace unavailable.')}
        </Typography>
      )}
    </DeviceGroup>
  );
}

function RemoteProject({
  project,
  selected,
  onAdd,
  online,
  children,
}: {
  project: DeviceTree['projects'][number];
  selected: boolean;
  onAdd: () => void;
  online: boolean;
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(selected);
  useEffect(() => {
    if (selected) setExpanded(true);
  }, [selected]);
  const sessions = project.topics.flatMap(t => t.sessions);
  return (
    <ProjectGroup
      title={project.name}
      onAdd={
        online
          ? () => {
              setExpanded(true);
              onAdd();
            }
          : undefined
      }
      addTitle={`New topic in ${project.name}`}
      addTestId="remote-add-topic"
      expanded={expanded}
      icon={expanded ? <FolderOpen size={15} /> : <Folder size={15} />}
      count={sessions.length}
      live={online && sessions.some(s => remoteCell(s) === 'active')}
      attention={
        online ? sessions.filter(s => ['attention', 'error'].includes(remoteCell(s))).length : 0
      }
      onToggle={() => setExpanded(!expanded)}
    >
      {project.topics.length ? (
        children
      ) : online ? (
        <button type="button" className={rowAddClass} onClick={onAdd}>
          <Plus size={13} />
          <Typography variant="smallBody" tone="inherit">
            New topic
          </Typography>
        </button>
      ) : (
        <Typography variant="caption" tone="faint" className={hint}>
          No topics yet.
        </Typography>
      )}
    </ProjectGroup>
  );
}

function Topic({
  topic,
  device,
  open,
}: {
  topic: RemoteTopic;
  device: PeerDevice;
  open: OpenRemote;
}) {
  const selected = useNavigationStore(
    s => s.remoteSelection?.deviceId === device.id && s.remoteSelection.topicId === topic.id,
  );
  const [expanded, setExpanded] = useState(selected);
  useEffect(() => {
    if (selected) setExpanded(true);
  }, [selected]);
  const selection = { deviceId: device.id, topicId: topic.id };
  const online = device.phase === 'online' && !!device.workspace?.control;
  const create = () => {
    setExpanded(true);
    open(selection);
  };
  return (
    <ProjectGroup
      title={topic.title}
      expanded={expanded}
      count={topic.sessions.length}
      onToggle={() => setExpanded(!expanded)}
      onAdd={online ? create : undefined}
      addTitle={`New session in ${topic.title}`}
      addTestId="remote-add-session"
    >
      {topic.sessions.map(session => (
        <RemoteRow
          key={session.id}
          deviceId={device.id}
          session={session}
          online={device.phase === 'online'}
          onOpen={() => open({ ...selection, sessionId: session.id })}
        />
      ))}
      {!topic.sessions.length &&
        (online ? (
          <button type="button" className={rowAddClass} onClick={create}>
            <Plus size={12} />
            <Typography variant="smallBody" tone="inherit">
              New session
            </Typography>
          </button>
        ) : (
          <Typography variant="caption" tone="faint" className={hint}>
            No sessions yet.
          </Typography>
        ))}
    </ProjectGroup>
  );
}

export function RemoteRow({
  inNow = false,
  deviceId,
  session,
  online,
  onOpen,
}: {
  deviceId: string;
  session: RemoteSession;
  online: boolean;
  onOpen: () => void;
  inNow?: boolean;
}) {
  const state = online ? remoteCell(session) : 'idle';
  const agent = peerAgentKind(session.agent);
  const active = useNavigationStore(
    s => s.remoteSelection?.deviceId === deviceId && s.remoteSelection.sessionId === session.id,
  );
  const permission =
    online &&
    (session.approval ||
      (session.status === 'Running' && session.activity === 'awaiting_permission'));
  const status = permission ? 'Needs permission' : online ? session.status : 'Offline';
  const [renaming, setRenaming] = useState(false);
  const [menu, setMenu] = useState<NavMenuModel | null>(null);
  const followingUp = remoteFollowingUp(session);
  const inPlay = isInPlayState(remoteState(session));
  const label = {
    id: session.id,
    title: session.title,
    customTitle: session.customTitle ? session.title : undefined,
    agentKind: agent,
  };
  const rename = (title: string) => {
    setRenaming(false);
    changeRemote(deviceId, session, { kind: 'rename', title });
  };
  const archive = () => archiveRemote(deviceId, session);
  const aside = () => changeRemote(deviceId, session, { kind: 'setAside' });
  return (
    <>
      <SessionRow
        testId="remote-session-row"
        session={label}
        active={active}
        statusTitle={`${session.agent} · ${status}`}
        cellState={state}
        followUp={followingUp}
        readOnly={!online}
        renaming={online && renaming}
        onOpen={onOpen}
        onClose={archive}
        onSetAside={inNow && inPlay ? aside : undefined}
        onStartRename={() => setRenaming(true)}
        onCommitRename={rename}
        onCancelRename={() => setRenaming(false)}
        onContextMenu={event => {
          event.preventDefault();
          event.stopPropagation();
          setMenu({
            x: event.clientX,
            y: event.clientY,
            items: buildSessionMenuItems(
              label,
              { followingUp, inPlay },
              {
                onRename: () => setRenaming(true),
                onUseAutomaticName: () => rename(''),
                onToggleFollowUp: () =>
                  changeRemote(deviceId, session, { kind: 'followUp', marked: !followingUp }),
                onSetAside: aside,
                onStop: session.terminalId ? () => stopRemote(deviceId, session) : undefined,
                onArchive: archive,
              },
            ),
          });
        }}
      />
      {online && menu && <NavContextMenu model={menu} onClose={() => setMenu(null)} />}
    </>
  );
}

const heading = css({
  display: 'flex',
  alignItems: 'center',
  gap: '7px',
  width: '100%',
  padding: '7px 9px',
  cursor: 'pointer',
  borderRadius: '9px',
  textAlign: 'left',
  '& svg': { flexShrink: 0, color: 'var(--text-3)' },
  _hover: { background: 'var(--surface-2)' },
});
const hint = css({ display: 'block', padding: '6px 10px', overflowWrap: 'anywhere' });
const group = css({
  paddingTop: '4px',
  '& + &': { marginTop: '10px', paddingTop: '10px', borderTop: '1px solid var(--line)' },
});
