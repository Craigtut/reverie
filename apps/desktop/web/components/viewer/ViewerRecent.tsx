import { SavedWorkspace } from '../nav/SavedWorkspace';
import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useMinuteClock } from '../../hooks/useMinuteClock';
import { useNavigationStore } from '../../store/navigationStore';
import { remoteNowRuns, type DeviceTree } from '../../store/peerNavigation';
import { RemoteRecent } from '../nav/SidebarViews';
import { ViewerScreen } from './chrome';
import { DeviceHeading } from '../nav/DeviceConnection';

export function ViewerRecent() {
  const trees = useDeviceTrees();
  useMinuteClock();
  return (
    <ViewerScreen title="Recent">
      {trees.map(tree =>
        tree.device.phase === 'online' ? (
          <RecentDevice key={tree.device.id} tree={tree} />
        ) : (
          <SavedWorkspace mode="recent" key={tree.device.id} device={tree.device} />
        ),
      )}
    </ViewerScreen>
  );
}

function RecentDevice({ tree }: { tree: DeviceTree }) {
  const open = useNavigationStore(s => s.openRemote);
  return (
    <section aria-label={tree.device.name} className={section}>
      <DeviceHeading name={tree.device.name} />
      <RemoteRecent
        tree={tree}
        open={open}
        runs={remoteNowRuns(tree)}
        earlierRuns={remoteNowRuns(tree, 'earlier')}
        fullWidth
      />
    </section>
  );
}

const section = css({ display: 'grid', gridTemplateColumns: 'minmax(0,1fr)', gap: '16px' });
