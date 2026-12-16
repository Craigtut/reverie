import { CaretDown, CaretRight, Tray } from '@phosphor-icons/react';
import { useState } from 'react';
import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useMinuteClock } from '../../hooks/useMinuteClock';
import { useNavigationStore } from '../../store/navigationStore';
import { remoteNowRuns, type DeviceTree } from '../../store/peerNavigation';
import { RemoteRow } from '../nav/DeviceProjects';
import { Typography } from '../primitives/Typography';
import { ViewerScreen, listClass } from './chrome';
import { DeviceConnection, DeviceHeading } from './DeviceConnection';

export function ViewerRecent() {
  const trees = useDeviceTrees();
  useMinuteClock();
  return (
    <ViewerScreen title="Recent">
      {trees.map(tree =>
        tree.device.phase === 'online' ? (
          <RecentDevice key={tree.device.id} tree={tree} />
        ) : (
          <DeviceConnection key={tree.device.id} device={tree.device} />
        ),
      )}
    </ViewerScreen>
  );
}

function RecentDevice({ tree }: { tree: DeviceTree }) {
  const [expanded, setExpanded] = useState(false);
  const open = useNavigationStore(s => s.openRemote);
  const now = remoteNowRuns(tree);
  const earlier = remoteNowRuns(tree, 'earlier');
  const count = earlier.reduce((total, run) => total + run.sessions.length, 0);
  function groups(runs: typeof now, inNow: boolean) {
    return runs.map(run => (
      <div key={run.key} className={group}>
        <Typography variant="caption" tone="muted" className={heading}>
          {!run.projectName && <Tray size={18} />}
          {run.projectName
            ? [run.projectName, run.topicTitle].filter(Boolean).join(' / ')
            : (tree.general[0]?.title ?? 'General')}
        </Typography>
        <div className={listClass}>
          {run.sessions.map(session => (
            <RemoteRow
              key={session.id}
              phone
              online
              inNow={inNow}
              session={session}
              deviceId={tree.device.id}
              onOpen={() =>
                open({ deviceId: tree.device.id, topicId: session.topicId, sessionId: session.id })
              }
            />
          ))}
        </div>
      </div>
    ));
  }
  return (
    <section aria-label={tree.device.name} className={section}>
      <DeviceHeading name={tree.device.name} />
      {!now.length && !count && (
        <Typography variant="body" tone="muted">
          No recent sessions.
        </Typography>
      )}
      {groups(now, true)}
      {count > 0 && (
        <button
          type="button"
          className={toggle}
          onClick={() => setExpanded(value => !value)}
          aria-expanded={expanded}
          data-testid="now-earlier-toggle"
        >
          {expanded ? <CaretDown size={16} /> : <CaretRight size={16} />}
          <Typography variant="body">Earlier</Typography>
          <Typography variant="caption" tone="muted">
            {count}
          </Typography>
        </button>
      )}
      {expanded && groups(earlier, false)}
    </section>
  );
}

const section = css({ display: 'grid', gridTemplateColumns: 'minmax(0,1fr)', gap: '16px' });
const group = css({ display: 'grid', gridTemplateColumns: 'minmax(0,1fr)', gap: '8px' });
const heading = css({
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  paddingInline: '4px',
  overflowWrap: 'anywhere',
});
const toggle = css({
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  minHeight: '48px',
  paddingInline: '8px',
  cursor: 'pointer',
});
