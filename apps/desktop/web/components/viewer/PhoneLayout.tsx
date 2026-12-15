import { css } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import { useViewerNavigation } from '../../store/viewerNavigation';
import { ViewerBrowse } from './ViewerBrowse';
import { ViewerHome } from './ViewerHome';
import { ViewerRecent } from './ViewerRecent';
import { ViewerSessionScreen } from './ViewerSessionScreen';
import { ViewerSettings } from './ViewerSettings';
import { ViewerTabBar } from './ViewerTabBar';
import { groupRemoteSessions } from './remoteSessions';

// The compact layout: one screen at a time. A selected remote session (or a
// new topic or session form) takes the whole screen; otherwise the current tab
// shows under the floating tab bar.
export function PhoneLayout() {
  const selection = useNavigationStore(s =>
    s.surfaceMode === 'remote' ? s.remoteSelection : null,
  );
  const tab = useViewerNavigation(s => s.tab);
  const trees = useDeviceTrees();
  if (selection) return <ViewerSessionScreen selection={selection} />;
  const groups = groupRemoteSessions(trees);
  const attention = groups.errored.length + groups.blocked.length;
  return (
    <div className={layoutClass}>
      {tab === 'home' ? (
        <ViewerHome />
      ) : tab === 'recent' ? (
        <ViewerRecent />
      ) : tab === 'projects' ? (
        <ViewerBrowse />
      ) : (
        <ViewerSettings />
      )}
      <ViewerTabBar attention={attention} />
    </div>
  );
}

const layoutClass = css({
  position: 'relative',
  height: '100%',
  minHeight: 0,
  '--viewer-bottom-space': '112px',
});
