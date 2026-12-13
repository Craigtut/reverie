import { CaretRight, Desktop, Folder, FolderOpen, Laptop, Plus } from '@phosphor-icons/react';
import { useState, type ReactNode } from 'react';
import { css } from '../../styled-system/css';
import type { PeerDevice } from '../../hooks/usePeerState';
import { Typography } from '../primitives/Typography';
import { AgentGlyph, StateCell } from '../glyphs';
import type { CellSessionState } from '../../domain';
import { ProjectGroup } from './ProjectGroup';
import {
  caretIconClass,
  rowAddClass,
  rowLabelClass,
  rowPrimaryClass,
  rowShellClass,
} from './navStyles';
import type {
  DeviceTree,
  RemoteSelection,
  RemoteSession,
  RemoteTopic,
} from '../../store/peerNavigation';

type OpenRemote = (selection: RemoteSelection) => void;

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
  const { device, projects, general } = tree;
  function topicRow(topic: RemoteTopic) {
    return <Topic key={topic.id} topic={topic} device={device} open={open} />;
  }
  return (
    <DeviceGroup name={device.name} phase={device.phase}>
      {general.map(topicRow)}
      {projects.map(project => (
        <RemoteProject key={project.id} project={project} online={device.phase === 'online'}>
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
  online,
  children,
}: {
  project: DeviceTree['projects'][number];
  online: boolean;
  children: ReactNode;
}) {
  const [expanded, setExpanded] = useState(false);
  const sessions = project.topics.flatMap(t => t.sessions);
  return (
    <ProjectGroup
      title={project.name}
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
  const [expanded, setExpanded] = useState(false);
  const selection = { deviceId: device.id, topicId: topic.id };
  const create = () => open(selection);
  return (
    <ProjectGroup
      title={topic.title}
      expanded={expanded}
      count={topic.sessions.length}
      onToggle={() => setExpanded(!expanded)}
      onAdd={topic.canCreate && topic.sessions.length ? create : undefined}
      addTitle={`New session in ${topic.title}`}
      addTestId="remote-add-session"
    >
      {topic.sessions.map(session => (
        <RemoteRow
          key={session.id}
          session={session}
          online={device.phase === 'online'}
          onOpen={() => open({ ...selection, sessionId: session.id })}
        />
      ))}
      {!topic.sessions.length &&
        (topic.canCreate ? (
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

// A remote snapshot has no local read marker, so a completed turn
// indicates that the agent is ready for input, without an unseen badge.
function remoteCell(session: RemoteSession): CellSessionState {
  if (session.status === 'Not started') return 'fresh';
  if (session.status === 'Restore failed') return 'error';
  if (session.status !== 'Running') return 'idle';
  if (session.approval) return 'attention';
  switch (session.activity) {
    case 'error':
      return 'error';
    case 'awaiting_response':
    case 'awaiting_permission':
      return 'attention';
    case 'done':
    case 'idle':
    case 'awaiting_input':
      return 'yourturn';
    default:
      return 'active';
  }
}

export function RemoteRow({
  session,
  online,
  onOpen,
}: {
  session: RemoteSession;
  online: boolean;
  onOpen: () => void;
}) {
  const state = online ? remoteCell(session) : 'idle';
  const agent =
    session.agent === 'Claude Code'
      ? 'claude_code'
      : session.agent === 'Codex CLI'
        ? 'codex_cli'
        : 'cortex_code';
  const permission =
    online &&
    (session.approval ||
      (session.status === 'Running' && session.activity === 'awaiting_permission'));
  const status = permission ? 'Needs permission' : online ? session.status : 'Offline';
  return (
    <div className={rowShellClass}>
      <button
        type="button"
        className={rowPrimaryClass}
        onClick={onOpen}
        data-testid="remote-session-row"
        aria-haspopup="dialog"
        title={`${session.agent} · ${status}`}
      >
        <AgentGlyph kind={agent} state={state} />
        <Typography variant="smallBody" tone="inherit" className={rowLabelClass}>
          {session.title}
        </Typography>
        {permission && (
          <Typography variant="tiny" tone="warn">
            Permission
          </Typography>
        )}
        <StateCell state={state} size={24} />
      </button>
    </div>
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
