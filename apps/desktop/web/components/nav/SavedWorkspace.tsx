import { useState } from 'react';
import { CaretRight, CaretDown, Clock, Folder, Tray } from '@phosphor-icons/react';
import type { PeerDevice, WorkspacePreview } from '../../store/peerDevices';
import { peerAgentKind } from '../../store/peerNavigation';
import { css } from '../../styled-system/css';
import { PreviewRow } from './TouchSessionRow';
import { Typography } from '../primitives/Typography';
import { Spinner } from '../primitives/Waiting';
import { DeviceConnection } from './DeviceConnection';
import { listClass } from '../viewer/chrome';

type Session = WorkspacePreview['sessions'][number];

function savedTime(seconds: number) {
  return new Date(seconds * 1000).toLocaleString(undefined, {
    month: 'short',
    day: 'numeric',
    hour: 'numeric',
    minute: '2-digit',
  });
}

// Keep saved rows out of the live device tree. No status grouping, selection,
// launch intent or approval can be reconstructed from a preview.
export function SavedWorkspace({
  device,
  mode,
  topicId,
}: {
  device: PeerDevice;
  mode: 'home' | 'recent' | 'projects' | 'topic' | 'sidebar';
  topicId?: string;
}) {
  const [expanded, setExpanded] = useState<string | null>(null);
  const [limit, setLimit] = useState(30);
  const preview = device.preview;
  if (!preview) return <DeviceConnection device={device} />;
  const { sessions, topics, projects } = preview;
  const names = new Map(projects.map(p => [p.id, p.name]));
  const labels = new Map(
    topics.map(t => [
      t.id,
      [t.projectId && names.get(t.projectId), t.title].filter(Boolean).join(' / '),
    ]),
  );
  const waiting = device.phase === 'connecting' || device.searching;
  function rows(list: Session[], context = true) {
    if (!list.length) return null;
    return (
      <div className={listClass}>
        {list.slice(0, limit).map(s => (
          <PreviewRow
            key={s.id}
            kind={peerAgentKind(s.agent)}
            title={s.title}
            detail={(context && labels.get(s.topicId)) || s.agent}
            indicator={waiting ? <Spinner /> : <Clock size={18} aria-hidden="true" />}
          />
        ))}
        {list.length > limit && (
          <button type="button" className={more} onClick={() => setLimit(n => n + 30)}>
            <Typography variant="smallBody">Show more</Typography>
          </button>
        )}
      </div>
    );
  }
  const emptyProjects = new Map(names);
  const byTopic = new Map<string, Session[]>();
  if (mode === 'sidebar') {
    for (const topic of topics) {
      if (topic.projectId) emptyProjects.delete(topic.projectId);
    }
    for (const session of sessions) {
      const group = byTopic.get(session.topicId) ?? [];
      group.push(session);
      byTopic.set(session.topicId, group);
    }
  }
  const recent = mode === 'home' ? sessions.slice(0, 4) : sessions;
  return (
    <section className={section} aria-label={device.name}>
      <DeviceConnection device={device} />
      <Typography variant="caption" tone="muted" className={stamp}>
        Saved {savedTime(preview.savedAt)} · Read only
      </Typography>
      {mode === 'topic' &&
        rows(
          sessions.filter(s => s.topicId === topicId),
          false,
        )}
      {(mode === 'home' || mode === 'recent') && rows(recent)}
      {mode === 'sidebar' && (
        <>
          {topics.map(t => {
            const group = byTopic.get(t.id);
            const label = (
              <>
                {t.projectId ? <Folder size={18} /> : <Tray size={18} />}
                <Typography variant="smallBody" className={name}>
                  {labels.get(t.id)}
                </Typography>
              </>
            );
            if (!group)
              return (
                <div key={t.id} className={entry}>
                  {label}
                </div>
              );
            return (
              <div key={t.id}>
                <button
                  type="button"
                  className={entry}
                  aria-expanded={expanded === t.id}
                  onClick={() => setExpanded(expanded === t.id ? null : t.id)}
                >
                  {label}
                  {expanded === t.id ? <CaretDown size={14} /> : <CaretRight size={14} />}
                </button>
                {expanded === t.id && rows(group, false)}
              </div>
            );
          })}
          {Array.from(emptyProjects, ([id, title]) => (
            <div key={id} className={entry}>
              <Folder size={18} />
              <Typography variant="smallBody" className={name}>
                {title}
              </Typography>
            </div>
          ))}
        </>
      )}
    </section>
  );
}

const section = css({ display: 'grid', gridTemplateColumns: 'minmax(0,1fr)', gap: '12px' });
const stamp = css({ paddingInline: '4px' });
const name = css({ flex: 1, overflowWrap: 'anywhere' });
const more = css({ minHeight: '48px', cursor: 'pointer' });
const entry = css({
  width: '100%',
  textAlign: 'left',
  display: 'flex',
  alignItems: 'center',
  gap: '8px',
  minHeight: '44px',
  paddingInline: '6px',
  '&[aria-expanded]': { cursor: 'pointer' },
  '& svg': { color: 'var(--text-2)', flexShrink: 0 },
});
