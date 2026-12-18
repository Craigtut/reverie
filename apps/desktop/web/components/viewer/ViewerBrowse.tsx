import { SavedWorkspace } from '../nav/SavedWorkspace';
import { DeviceHeading } from '../nav/DeviceConnection';
import { CaretRight, Folder, Plus, Tray } from '@phosphor-icons/react';
import type { ReactNode } from 'react';

import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import type { DeviceTree, RemoteTopic } from '../../store/peerNavigation';
import { remoteCell } from '../../store/peerNavigation';
import { useViewerNavigation, type BrowseRoute } from '../../store/viewerNavigation';
import { RemoteRow } from '../nav/DeviceProjects';
import { TopicDot } from '../nav/FocusRow';
import { primaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import { ViewerScreen, listClass } from './chrome';

// Projects on a phone: the sidebar's tree, one level per screen. Computers and
// their projects, then a project's topics, then a topic's sessions. Each level
// carries the creation action the desktop shows on hover, as a real button.
export function ViewerBrowse() {
  const trees = useDeviceTrees();
  const browse = useViewerNavigation(s => s.browse);
  const route = browse[browse.length - 1];
  const tree = route && trees.find(t => t.device.id === route.deviceId);
  if (!route || !tree) return <AllDevices trees={trees} />;
  if (tree.device.phase !== 'online') return <SavedBrowse tree={tree} route={route} />;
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
    <ViewerScreen title="Projects" back={back}>
      {trees.map(tree => {
        const { device } = tree;
        const online = !!tree.control;
        if (device.phase !== 'online') return <SavedBrowse key={device.id} tree={tree} />;
        return (
          <section key={device.id} className={sectionClass} aria-label={device.name}>
            <DeviceHeading name={device.name} />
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
                      icon={<Folder size={22} />}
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
                No projects yet.
              </Typography>
            )}
          </section>
        );
      })}
    </ViewerScreen>
  );
}

// Use the same routes as live browsing so the first fresh snapshot can
// replace the current level in place. A saved session is never a command.
function SavedBrowse({ tree, route }: { tree: DeviceTree; route?: BrowseRoute }) {
  const { device } = tree;
  const push = useViewerNavigation(s => s.push);
  const back = useBack();
  const preview = device.preview;
  const selected =
    route?.kind === 'topic' ? preview?.topics.find(t => t.id === route.topicId) : undefined;
  const projectId = route?.kind === 'project' ? route.projectId : selected?.projectId;
  const project = preview?.projects.find(p => p.id === projectId);
  const topics = preview?.topics.filter(t => t.projectId === (project?.id ?? null)) ?? [];
  const projects = project ? [] : (preview?.projects ?? []);
  const content = (
    <section className={sectionClass}>
      <SavedWorkspace
        device={device}
        mode={selected ? 'topic' : 'projects'}
        topicId={selected?.id}
      />
      {!selected && (topics.length > 0 || projects.length > 0) && (
        <div className={listClass}>
          {topics.map(t => (
            <DrillRow
              key={t.id}
              icon={t.projectId ? <Folder size={20} /> : <Tray size={22} />}
              label={t.title}
              attention={0}
              onOpen={() => push({ kind: 'topic', deviceId: device.id, topicId: t.id })}
            />
          ))}
          {projects.map(p => (
            <DrillRow
              key={p.id}
              icon={<Folder size={22} />}
              label={p.name}
              attention={0}
              onOpen={() => push({ kind: 'project', deviceId: device.id, projectId: p.id })}
            />
          ))}
        </div>
      )}
    </section>
  );
  if (!route) return content;
  return (
    <ViewerScreen
      title={selected?.title ?? project?.name ?? 'Projects'}
      path={
        selected || project
          ? [device.name, selected && project?.name].filter(Boolean).join('\n')
          : undefined
      }
      back={back}
    >
      {content}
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
    <ViewerScreen
      title={project.name}
      path={tree.device.name}
      back={back}
      trailing={
        tree.control && (
          <AddButton
            label="New topic"
            onClick={() => open({ deviceId: tree.device.id, newTopicProjectId: project.id })}
          />
        )
      }
    >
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
    <ViewerScreen
      title={topic.title}
      path={[tree.device.name, tree.projects.find(project => project.id === topic.projectId)?.name]
        .filter(Boolean)
        .join('\n')}
      back={back}
      trailing={
        online &&
        topic.canCreate && <AddButton label="New session" onClick={() => open(selection)} />
      }
    >
      {topic.sessions.length ? (
        <div className={listClass}>
          {topic.sessions.map(session => (
            <RemoteRow
              fullWidth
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
      icon={
        topic.projectId == null ? (
          <Tray size={22} />
        ) : (
          <TopicDot live={live} attention={attention} />
        )
      }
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
  count?: number;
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
      {count != null && (
        <Typography variant="caption" tone="muted">
          {count}
        </Typography>
      )}
      <CaretRight size={14} className={drillCaretClass} />
    </button>
  );
}

function AddButton({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <button type="button" className={`${primaryComposerButtonClass} ${addClass}`} onClick={onClick}>
      <Plus size={14} weight="bold" />
      <Typography variant="caption" tone="inherit">
        {label}
      </Typography>
    </button>
  );
}

function attentionIn(sessions: DeviceTree['general'][number]['sessions']) {
  return sessions.filter(s => ['attention', 'error'].includes(remoteCell(s))).length;
}

const sectionClass = css({ display: 'flex', flexDirection: 'column', gap: '8px' });
const drillRowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  minHeight: '64px',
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
  width: '24px',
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
const addClass = css({ minHeight: '44px', paddingInline: '12px', flexShrink: 0 });
