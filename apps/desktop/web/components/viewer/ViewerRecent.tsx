import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import { remoteNowRuns } from '../../store/peerNavigation';
import { DeviceGroup } from '../nav/DeviceProjects';
import { RemoteRecent } from '../nav/SidebarViews';
import { ViewerScreen } from './chrome';

// Recent on a phone: the sidebar's Recent view for each paired computer.
export function ViewerRecent() {
  const trees = useDeviceTrees();
  const open = useNavigationStore(s => s.openRemote);
  return (
    <ViewerScreen title="Recent">
      <div className={listClass}>
        {trees.map(tree => (
          <DeviceGroup key={tree.device.id} name={tree.device.name} phase={tree.device.phase}>
            <RemoteRecent
              tree={tree}
              runs={remoteNowRuns(tree)}
              earlierRuns={remoteNowRuns(tree, 'earlier')}
              open={open}
            />
          </DeviceGroup>
        ))}
      </div>
    </ViewerScreen>
  );
}

const listClass = css({ display: 'flex', flexDirection: 'column' });
