import { css } from '../../styled-system/css';
import { useHomeIndicator } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import { useViewerNavigation } from '../../store/viewerNavigation';
import { ViewerBrowse } from './ViewerBrowse';
import { DashboardSurface } from '../dashboard/DashboardSurface';
import { ViewerRecent } from './ViewerRecent';
import { ViewerSessionScreen } from './ViewerSessionScreen';
import { ViewerSettings } from './ViewerSettings';
import { ViewerTabBar } from './ViewerTabBar';

// The compact layout: one screen at a time. A selected remote session (or a
// new topic or session form) takes the whole screen; otherwise the current tab
// shows under the floating tab bar.
export function PhoneLayout() {
  const selection = useNavigationStore(s =>
    s.surfaceMode === 'remote' ? s.remoteSelection : null,
  );
  const tab = useViewerNavigation(s => s.tab);
  const { attention } = useHomeIndicator();
  if (selection) return <ViewerSessionScreen selection={selection} />;
  return (
    <div className={layoutClass}>
      {tab === 'home' ? (
        <DashboardSurface />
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
