import { CaretRight, Desktop, Folder, Plus } from '@phosphor-icons/react';
import type { ReactNode } from 'react';

import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import type { DeviceTree, RemoteTopic } from '../../store/peerNavigation';
import { remoteCell } from '../../store/peerNavigation';
import { useViewerNavigation, type BrowseRoute } from '../../store/viewerNavigation';
import { RemoteRow } from '../nav/DeviceProjects';
import { TopicDot } from '../nav/FocusRow';
import { secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import { ViewerScreen } from './chrome';

// Projects on a phone: the sidebar's tree, one level per screen. Computers and
// their projects, then a project's topics, then a topic's sessions. Each level
// carries the creation action the desktop shows on hover, as a real button.
export function ViewerBrowse() {
  const trees = useDeviceTrees();
  const browse = useViewerNavigation(s => s.browse);
  const route = browse[browse.length - 1];
  const tree = route && trees.find(t => t.device.id === route.deviceId);
  if (!route || !tree) return <AllDevices trees={trees} />;
  if (route.kind === 'project') return <ProjectScreen tree={tree} projectId={route.projectId} />;
  if (route.kind === 'topic') return <TopicScreen tree={tree} topicId={route.topicId} />;
  return <AllDevices trees={[tree]} />;
}

function useBack() {
  const browse = useViewerNavigation(s => s.browse);
  const pop = useViewerNavigation(s => s.pop);
  return browse.length ? { label: 'Back', onBack: pop } : undefined;
}

function AllDevices({ trees }: { trees: DeviceTree[] }) {
  const push = useViewerNavigation(s => s.push);
  const back = useBack();
  return (
    <ViewerScreen title={trees.length === 1 ? trees[0].device.name : 'Projects'} back={back}>
      {trees.map(tree => {
        const { device } = tree;
        const online = !!tree.control;
        const status = device.phase === 'online' ? null : capitalize(device.phase);
        return (
          <section key={device.id} className={sectionClass} aria-label={device.name}>
            <div className={deviceHeadClass}>
              <Desktop size={14} />
              <Typography variant="caption" tone="muted" truncate>
                {device.name}
              </Typography>
              <span className={statusDotClass} data-phase={device.phase} aria-hidden="true" />
              {status ? (
                <Typography variant="tiny" tone="faint">
                  {status}
                </Typography>
              ) : null}
            </div>
            {tree.general.length || tree.projects.length ? (
              <div className={listClass}>
                {tree.general.map(topic => (
                  <TopicRow key={topic.id} tree={tree} topic={topic} push={push} />
                ))}
                {tree.projects.map(project => {
                  const sessions = project.topics.flatMap(topic => topic.sessions);
                  return (
                    <DrillRow
                      key={project.id}
                      icon={<Folder size={18} />}
                      label={project.name}
                      count={sessions.length}
                      attention={online ? attentionIn(sessions) : 0}
                      onOpen={() =>
                        push({ kind: 'project', deviceId: device.id, projectId: project.id })
                      }
                    />
                  );
                })}
              </div>
            ) : (
              <Typography variant="smallBody" tone="faint" className={hintClass}>
                {device.error ||
                  (device.workspace
                    ? 'No projects yet.'
                    : device.phase === 'connecting'
                      ? 'Connecting…'
                      : 'Workspace unavailable while offline.')}
              </Typography>
            )}
          </section>
        );
      })}
    </ViewerScreen>
  );
}

function ProjectScreen({ tree, projectId }: { tree: DeviceTree; projectId: string }) {
  const push = useViewerNavigation(s => s.push);
  const open = useNavigationStore(s => s.openRemote);
  const back = useBack();
  const project = tree.projects.find(p => p.id === projectId);
  if (!project) return <AllDevices trees={[tree]} />;
  return (
    <ViewerScreen title={project.name} back={back}>
      <Typography variant="caption" tone="faint">
        {tree.device.name}
      </Typography>
      {project.topics.length ? (
        <div className={listClass}>
          {project.topics.map(topic => (
            <TopicRow key={topic.id} tree={tree} topic={topic} push={push} />
          ))}
        </div>
      ) : (
        <Typography variant="smallBody" tone="faint" className={hintClass}>
          No topics yet.
        </Typography>
      )}
      {tree.control ? (
        <AddButton
          label="New topic"
          onClick={() => open({ deviceId: tree.device.id, newTopicProjectId: project.id })}
        />
      ) : null}
    </ViewerScreen>
  );
}

function TopicScreen({ tree, topicId }: { tree: DeviceTree; topicId: string }) {
  const open = useNavigationStore(s => s.openRemote);
  const back = useBack();
  const topic = tree.topics.get(topicId);
  if (!topic) return <AllDevices trees={[tree]} />;
  const online = tree.device.phase === 'online';
  const selection = { deviceId: tree.device.id, topicId: topic.id };
  return (
    <ViewerScreen title={topic.title} back={back}>
      <Typography variant="caption" tone="faint">
        {tree.device.name}
        {topic.projectId ? ` · ${topic.label.split(' / ')[0]}` : ''}
      </Typography>
      {topic.sessions.length ? (
        <div className={rowsClass}>
          {topic.sessions.map(session => (
            <RemoteRow
              key={session.id}
              deviceId={tree.device.id}
              session={session}
              online={online}
              onOpen={() => open({ ...selection, sessionId: session.id })}
            />
          ))}
        </div>
      ) : (
        <Typography variant="smallBody" tone="faint" className={hintClass}>
          No sessions yet.
        </Typography>
      )}
      {online && topic.canCreate ? (
        <AddButton label="New session" onClick={() => open(selection)} />
      ) : null}
    </ViewerScreen>
  );
}

function TopicRow({
  tree,
  topic,
  push,
}: {
  tree: DeviceTree;
  topic: RemoteTopic;
  push: (route: BrowseRoute) => void;
}) {
  const online = !!tree.control;
  const attention = online ? attentionIn(topic.sessions) : 0;
  const live = online && topic.sessions.some(s => remoteCell(s) === 'active');
  return (
    <DrillRow
      icon={<TopicDot live={live} attention={attention} />}
      label={topic.title}
      count={topic.sessions.length}
      attention={attention}
      onOpen={() => push({ kind: 'topic', deviceId: tree.device.id, topicId: topic.id })}
    />
  );
}

function DrillRow({
  icon,
  label,
  count,
  attention,
  onOpen,
}: {
  icon: ReactNode;
  label: string;
  count: number;
  attention: number;
  onOpen: () => void;
}) {
  return (
    <button type="button" className={drillRowClass} onClick={onOpen}>
      <span className={drillIconClass}>{icon}</span>
      <Typography variant="body" truncate className={drillLabelClass}>
        {label}
      </Typography>
      {attention ? (
        <span className={attentionDotClass} role="img" aria-label={`${attention} need you`} />
      ) : null}
      <Typography variant="caption" tone="faint">
        {count}
      </Typography>
      <CaretRight size={14} className={drillCaretClass} />
    </button>
  );
}

function AddButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button
      type="button"
      className={`${secondaryComposerButtonClass} ${addClass}`}
      onClick={onClick}
    >
      <Plus size={14} weight="bold" />
      <Typography variant="smallBodyAlt" tone="inherit">
        {label}
      </Typography>
    </button>
  );
}

function attentionIn(sessions: DeviceTree['general'][number]['sessions']) {
  return sessions.filter(s => ['attention', 'error'].includes(remoteCell(s))).length;
}

function capitalize(text: string) {
  return text[0].toUpperCase() + text.slice(1);
}

const sectionClass = css({ display: 'flex', flexDirection: 'column', gap: '8px' });
const deviceHeadClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '7px',
  padding: '0 4px',
  '& svg': { color: 'var(--text-3)', flexShrink: 0 },
});
const statusDotClass = css({
  width: '6px',
  height: '6px',
  borderRadius: '50%',
  flexShrink: 0,
  background: 'var(--text-3)',
  opacity: 0.6,
  '&[data-phase="online"]': { background: 'var(--good)', opacity: 1 },
  '&[data-phase="connecting"]': { background: 'var(--warn)', opacity: 0.8 },
});
// A grouped list: rows share one rounded panel, divided by hairlines.
const listClass = css({
  display: 'flex',
  flexDirection: 'column',
  borderRadius: '14px',
  border: '1px solid var(--line)',
  background: 'color-mix(in srgb, var(--surface-1) 78%, transparent)',
  overflow: 'hidden',
  '& > * + *': { borderTop: '1px solid var(--line-faint)' },
});
const rowsClass = css({ display: 'flex', flexDirection: 'column', gap: '2px' });
const drillRowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  minHeight: '56px',
  padding: '0 14px',
  background: 'transparent',
  border: 0,
  color: 'var(--text)',
  textAlign: 'left',
  cursor: 'pointer',
  transition: 'background 130ms ease',
  _active: { background: 'var(--surface-2)' },
});
const drillIconClass = css({
  display: 'grid',
  placeItems: 'center',
  width: '20px',
  flexShrink: 0,
  '& svg': { color: 'var(--text-2)' },
});
const drillLabelClass = css({ flex: 1, minWidth: 0 });
const drillCaretClass = css({ color: 'var(--text-4)', flexShrink: 0 });
const attentionDotClass = css({
  width: '6px',
  height: '6px',
  borderRadius: '50%',
  background: 'var(--warn)',
  flexShrink: 0,
});
const hintClass = css({ padding: '4px 4px' });
const addClass = css({ alignSelf: 'flex-start', height: '44px', padding: '0 18px' });
