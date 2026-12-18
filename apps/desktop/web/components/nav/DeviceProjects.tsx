import { TouchSessionRow } from './TouchSessionRow';
import { agentTabLabel } from '../../domain';
import { CaretRight, Desktop, Folder, FolderOpen, Laptop, Plus, Tray } from '@phosphor-icons/react';
import { useEffect, useState, type MouseEvent, type ReactNode } from 'react';
import { css } from '../../styled-system/css';
import type { PeerDevice } from '../../hooks/usePeerState';
import { Typography } from '../primitives/Typography';
import { changeRemote } from '../../store/peerSessionEdits';
import { useDevice } from '../../services/device';
import { remoteSessionActions } from './remoteSessionActions';
import { SwipeRow } from './SwipeRow';
import { SessionRow } from './SessionRow';
import { NavContextMenu, type NavMenuModel } from './NavContextMenu';
import { useNavigationStore } from '../../store/navigationStore';
import { remoteCell } from '../../store/peerNavigation';
import { TopicDot } from './FocusRow';
import { ProjectGroup } from './ProjectGroup';
import { NavReveal } from './navMotion';
import { caretIconClass, rowAddClass, rowLabelClass } from './navStyles';
import type {
  DeviceTree,
  RemoteRoute,
  RemoteSession,
  RemoteTopic,
} from '../../store/peerNavigation';

type OpenRemote = (selection: RemoteRoute) => void;

// A machine's section in the rail (shown once a device is paired). A flat
// header rather than another tree level: its rows are not indented under it, and
// its caret only appears on hover. The status dot carries online/offline; the
// text only appears when it adds something ("Offline", "Connecting").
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
  // Your own machine needs no tag (it is the one you are on); a paired one
  // says so only when it is not simply online.
  const status = phase && phase !== 'online' ? phase[0].toUpperCase() + phase.slice(1) : null;
  return (
    <section aria-label={name} className={group}>
      <button
        type="button"
        className={heading}
        aria-expanded={expanded}
        title={expanded ? `Collapse ${name}` : `Expand ${name}`}
        onClick={() => setExpanded(!expanded)}
      >
        {phase ? <Desktop size={13} /> : <Laptop size={13} />}
        <Typography variant="caption" tone="muted" truncate title={name} className={rowLabelClass}>
          {name}
        </Typography>
        {phase ? <span className={statusDot} data-phase={phase} aria-hidden="true" /> : null}
        {status ? (
          <Typography variant="tiny" tone="faint">
            {status}
          </Typography>
        ) : null}
        <span className={headingCaret} data-expanded={expanded ? 'true' : 'false'}>
          <span className={caretIconClass(expanded)}>
            <CaretRight size={9} weight="bold" />
          </span>
        </span>
      </button>
      <NavReveal open={expanded}>{children}</NavReveal>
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
      icon={expanded ? <FolderOpen size={16} /> : <Folder size={16} />}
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
  const live = online && topic.sessions.some(s => remoteCell(s) === 'active');
  const attention = online
    ? topic.sessions.filter(s => ['attention', 'error'].includes(remoteCell(s))).length
    : 0;
  return (
    <ProjectGroup
      topic
      icon={
        topic.projectId == null ? (
          <Tray size={16} />
        ) : (
          <TopicDot live={live} attention={attention} />
        )
      }
      attention={attention}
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
  fullWidth = false,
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
  fullWidth?: boolean;
}) {
  const state = online ? remoteCell(session) : 'idle';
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
  const { touch } = useDevice();
  const actions = remoteSessionActions(deviceId, session, {
    inNow,
    onRename: () => setRenaming(true),
  });
  const { label, followingUp, archive, aside } = actions;
  const rename = (title: string) => {
    setRenaming(false);
    changeRemote(deviceId, session, { kind: 'rename', title });
  };
  const openMenu = (x: number, y: number) =>
    setMenu({ x, y, title: session.title, items: actions.menu });
  const showMenu = (event: MouseEvent) => {
    event.preventDefault();
    event.stopPropagation();
    openMenu(event.clientX, event.clientY);
  };
  const row =
    fullWidth && online ? (
      <TouchSessionRow
        id={session.id}
        title={agentTabLabel(label)}
        agent={session.agent}
        kind={label.agentKind}
        state={state}
        permission={!!permission}
        followingUp={followingUp}
        renaming={renaming}
        onOpen={onOpen}
        onRename={rename}
        onCancel={() => setRenaming(false)}
        onContextMenu={showMenu}
      />
    ) : (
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
        onSetAside={aside}
        onStartRename={() => setRenaming(true)}
        onCommitRename={rename}
        onCancelRename={() => setRenaming(false)}
        onContextMenu={showMenu}
      />
    );
  return (
    <>
      {touch && online ? (
        <SwipeRow actions={actions.swipe} onHold={point => openMenu(point.x, point.y)}>
          {row}
        </SwipeRow>
      ) : (
        row
      )}
      {online && menu && <NavContextMenu model={menu} onClose={() => setMenu(null)} />}
    </>
  );
}

const heading = css({
  '@media (pointer: coarse)': { minHeight: '48px' },
  display: 'flex',
  alignItems: 'center',
  gap: '7px',
  width: '100%',
  padding: '5px 8px 5px 10px',
  marginBottom: '2px',
  cursor: 'pointer',
  borderRadius: '8px',
  textAlign: 'left',
  '& svg': { flexShrink: 0, color: 'var(--text-3)' },
  _hover: { background: 'var(--surface-2)' },
});
// The collapse caret sits at the end of the header and shows only on hover or
// keyboard focus, or while the section is collapsed so it is still findable.
const headingCaret = css({
  display: 'grid',
  placeItems: 'center',
  width: '14px',
  flexShrink: 0,
  opacity: 0,
  transition: 'opacity 120ms ease',
  'button:hover > &, button:focus-visible > &': { opacity: 1 },
  '&[data-expanded="false"]': { opacity: 1 },
});
const statusDot = css({
  width: '6px',
  height: '6px',
  borderRadius: '50%',
  flexShrink: 0,
  background: 'var(--text-3)',
  opacity: 0.6,
  '&[data-phase="online"]': { background: 'var(--good)', opacity: 1 },
  '&[data-phase="connecting"]': { background: 'var(--warn)', opacity: 0.8 },
});
const hint = css({ display: 'block', padding: '6px 10px', overflowWrap: 'anywhere' });
const group = css({
  paddingTop: '2px',
  '& + &': { marginTop: '10px', paddingTop: '8px', borderTop: '1px solid var(--line-faint)' },
});
