import { DeviceConnection } from './DeviceConnection';
import { useBackLayer } from '../../hooks/useViewerBack';
import { GearSix, House, SidebarSimple } from '@phosphor-icons/react';
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';

import { css, cx } from '../../styled-system/css';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { useNavigationStore } from '../../store/navigationStore';
import type { RemoteRoute } from '../../store/peerNavigation';
import { useViewerNavigation } from '../../store/viewerNavigation';
import { rimLitPanelClass } from '../../themes/surfaces';
import { ReverieMark } from '../chrome';
import { liveIconAttrs, liveStatusIconClass } from '../nav/navStyles';
import { SidebarViews } from '../nav/SidebarViews';
import { Typography } from '../primitives/Typography';
import { PeerWorkspaceStage } from '../session/PeerWorkspaceStage';
import { ViewerHome } from './ViewerHome';
import { ViewerSettings } from './ViewerSettings';
import { groupRemoteSessions } from './remoteSessions';

type Surface = 'home' | 'settings' | 'session';

// The tablet layouts: the desktop's arrangement, a sidebar with Recent and
// Projects for every paired computer beside a stage that shows Home, Settings
// or the open session with its tab band. Expanded (landscape) keeps the sidebar
// open. Medium (portrait) gives the stage the width: a slim rail stays, and the
// sidebar slides over the stage as a sheet when asked for.
export function TabletLayout({ medium }: { medium: boolean }) {
  const selection = useNavigationStore(s =>
    s.surfaceMode === 'remote' ? s.remoteSelection : null,
  );
  const setSurfaceMode = useNavigationStore(s => s.setSurfaceMode);
  const tab = useViewerNavigation(s => s.tab);
  const setTab = useViewerNavigation(s => s.setTab);
  const groups = groupRemoteSessions(useDeviceTrees());
  const attention = groups.errored.length + groups.blocked.length;
  const surface: Surface = selection ? 'session' : tab === 'settings' ? 'settings' : 'home';
  const [sheetOpen, setSheetOpen] = useState(false);
  const show = (next: 'home' | 'settings') => {
    setSurfaceMode('dashboard');
    setTab(next);
    setSheetOpen(false);
  };
  useBackLayer(medium && sheetOpen ? () => setSheetOpen(false) : null);
  // Opening something from the sheet closes it.
  useEffect(() => {
    if (selection) setSheetOpen(false);
  }, [selection]);

  const home = (
    <span
      className={liveStatusIconClass}
      {...liveIconAttrs(groups.active.length > 0, attention)}
      aria-hidden="true"
    >
      <House size={18} weight={surface === 'home' ? 'fill' : 'regular'} />
    </span>
  );
  const stage = (
    <main className={stageClass}>
      {selection ? (
        <SessionStage selection={selection} />
      ) : surface === 'settings' ? (
        <ViewerSettings />
      ) : (
        <ViewerHome />
      )}
    </main>
  );

  if (!medium) {
    return (
      <div className={cx(layoutClass, expandedClass)}>
        <Sidebar
          header={
            <>
              <ReverieMark />
              <IconButton label="Home" active={surface === 'home'} onClick={() => show('home')}>
                {home}
              </IconButton>
            </>
          }
          settingsActive={surface === 'settings'}
          onSettings={() => show('settings')}
        />
        {stage}
      </div>
    );
  }

  return (
    <div className={cx(layoutClass, mediumClass)}>
      <nav className={cx(rimLitPanelClass, railClass)} aria-label="Main">
        <IconButton label="Home" active={surface === 'home'} onClick={() => show('home')}>
          {home}
        </IconButton>
        <IconButton
          label="Sidebar"
          active={sheetOpen}
          expanded={sheetOpen}
          onClick={() => setSheetOpen(open => !open)}
        >
          <SidebarSimple size={18} />
        </IconButton>
        <div className={spacerClass} />
        <IconButton
          label="Settings"
          active={surface === 'settings'}
          onClick={() => show('settings')}
        >
          <GearSix size={18} weight={surface === 'settings' ? 'fill' : 'regular'} />
        </IconButton>
      </nav>
      {stage}
      {sheetOpen ? <SidebarSheet onClose={() => setSheetOpen(false)} /> : null}
    </div>
  );
}

// A session on a tablet: the desktop's stage, tab band and all.
function SessionStage({ selection }: { selection: RemoteRoute }) {
  return (
    <div
      className={surfaceClass}
      data-testid={selection.sessionId ? 'terminal-stage' : 'peer-creation'}
    >
      <PeerWorkspaceStage
        selection={selection}
        key={JSON.stringify([
          selection.deviceId,
          selection.topicId,
          selection.sessionId,
          selection.terminalId,
        ])}
      />
    </div>
  );
}

function Sidebar({
  header,
  settingsActive,
  onSettings,
  className,
}: {
  header?: ReactNode;
  settingsActive?: boolean;
  onSettings?: () => void;
  className?: string;
}) {
  return (
    <aside className={cx(rimLitPanelClass, sidebarClass, className)} aria-label="Sidebar">
      {header ? <div className={headerClass}>{header}</div> : <div className={sheetTopClass} />}
      <SidebarViews disconnected={device => <DeviceConnection key={device.id} device={device} />} />
      {onSettings ? (
        <div className={footerClass}>
          <button
            type="button"
            className={settingsClass}
            data-active={settingsActive}
            onClick={onSettings}
          >
            <GearSix size={16} weight={settingsActive ? 'fill' : 'regular'} />
            <Typography as="span" variant="smallBody" tone="inherit">
              Settings
            </Typography>
          </button>
        </div>
      ) : null}
    </aside>
  );
}

function SidebarSheet({ onClose }: { onClose: () => void }) {
  const ref = useRef<HTMLDivElement | null>(null);
  useLayoutEffect(() => {
    ref.current?.animate(
      [
        { transform: 'translateX(-24px)', opacity: 0 },
        { transform: 'none', opacity: 1 },
      ],
      { duration: 220, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
    );
  }, []);
  return (
    <>
      <button
        type="button"
        className={scrimClass}
        aria-label="Close sidebar"
        tabIndex={-1}
        onClick={onClose}
      />
      <div ref={ref} className={sheetClass}>
        <Sidebar />
      </div>
    </>
  );
}

function IconButton({
  label,
  active,
  expanded,
  onClick,
  children,
}: {
  label: string;
  active: boolean;
  expanded?: boolean;
  onClick: () => void;
  children: ReactNode;
}) {
  return (
    <button
      type="button"
      className={iconButtonClass}
      data-active={active}
      aria-label={label}
      aria-expanded={expanded}
      onClick={onClick}
    >
      {children}
    </button>
  );
}

const layoutClass = css({
  position: 'relative',
  height: '100%',
  minHeight: 0,
  display: 'grid',
  gap: '12px',
  padding: '12px',
});
const expandedClass = css({ gridTemplateColumns: '300px minmax(0, 1fr)' });
const mediumClass = css({ gridTemplateColumns: '64px minmax(0, 1fr)' });
const railClass = css({
  zIndex: 3,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  gap: '6px',
  padding: '10px 0',
  borderRadius: '20px',
});
const spacerClass = css({ flex: 1 });
const sidebarClass = css({
  zIndex: 3,
  display: 'flex',
  flexDirection: 'column',
  minHeight: 0,
  borderRadius: '20px',
});
const headerClass = css({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  padding: '14px 14px 4px 18px',
});
const sheetTopClass = css({ height: '6px' });
const iconButtonClass = css({
  width: '44px',
  height: '44px',
  flexShrink: 0,
  borderRadius: '12px',
  display: 'grid',
  placeItems: 'center',
  border: '1px solid transparent',
  background: 'transparent',
  color: 'var(--text-3)',
  cursor: 'pointer',
  '&[data-active="true"]': {
    background: 'var(--surface-3)',
    borderColor: 'var(--line)',
    color: 'var(--text)',
  },
});
const footerClass = css({
  padding: '8px',
  borderTop: '1px solid var(--line-faint)',
});
const settingsClass = css({
  width: '100%',
  minHeight: '44px',
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  padding: '0 12px',
  borderRadius: '10px',
  border: 0,
  background: 'transparent',
  color: 'var(--text-2)',
  cursor: 'pointer',
  '&[data-active="true"]': { background: 'var(--surface-3)', color: 'var(--text)' },
});
const stageClass = css({ minHeight: 0, minWidth: 0, position: 'relative' });
// Matches the desktop's remote surface, so the stage lays out the same.
const surfaceClass = css({
  position: 'relative',
  height: '100%',
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  overflow: 'hidden',
});
const scrimClass = css({
  position: 'absolute',
  inset: 0,
  left: '88px',
  zIndex: 30,
  border: 0,
  background: 'rgba(6, 6, 5, 0.55)',
  cursor: 'default',
});
const sheetClass = css({
  position: 'absolute',
  top: '12px',
  bottom: '12px',
  left: '88px',
  width: '320px',
  zIndex: 31,
  display: 'flex',
  '& > aside': { flex: 1, background: 'var(--surface-1)' },
});
