import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { css } from '../../styled-system/css';
import { useDeviceTrees, usePeerState } from '../../hooks/usePeerState';
import { AddDeviceDialog } from '../settings/AddDeviceDialog';
import { Typography } from '../primitives/Typography';
import { OverlayScrollbar } from '../primitives/OverlayScrollbar';
import { DeviceGroup, RemoteProjects } from './DeviceProjects';
import { NowSection, type LocalNow } from './NowSection';
import { retainPeerViews } from '../../store/peerViews';
import { mixedNow } from '../../store/peerNavigation';
import { useNavigationStore } from '../../store/navigationStore';

const tabs = ['Now', 'Projects'] as const;
type Tab = (typeof tabs)[number];

// Both lists navigate the same stage. Only the local tree accepts workspace drops.
export function SidebarViews({ children, ...local }: LocalNow & { children: ReactNode }) {
  const peers = usePeerState();
  const trees = useDeviceTrees();
  const roster =
    peers.state && !peers.state.loadFailed
      ? JSON.stringify(peers.state.devices.map(device => device.id).sort())
      : null;
  useEffect(() => {
    if (roster) retainPeerViews(JSON.parse(roster));
  }, [roster]);
  const localName = peers.state?.localName || 'This computer';
  const mixed = trees.length
    ? mixedNow(local.runs, local.generalLabel, localName, local.lastTurn, trees)
    : null;
  const mixedEarlier = trees.length
    ? mixedNow(local.earlierRuns, local.generalLabel, localName, local.lastTurn, trees, 'earlier')
    : null;
  const count = mixed?.length ?? local.runs.reduce((n, run) => n + run.sessions.length, 0);
  // Wait for the first device snapshot before fixing the default. An
  // explicit choice always wins, including during that first read.
  const [choice, setTab] = useState<Tab | null>(null);
  const tab = choice ?? (count ? 'Now' : 'Projects');
  useLayoutEffect(() => {
    if (!choice && (!peers.native || peers.state || peers.unavailable)) setTab(tab);
  }, [choice, peers.native, peers.state, peers.unavailable, tab]);
  const open = useNavigationStore(s => s.openRemote);
  const navScrollRef = useRef<HTMLDivElement>(null);
  const scroll = useRef({ Now: 0, Projects: 0 });
  useLayoutEffect(() => {
    if (navScrollRef.current) navScrollRef.current.scrollTop = scroll.current[tab];
  }, [tab]);
  function select(next: Tab) {
    if (choice === next) return;
    scroll.current[tab] = navScrollRef.current?.scrollTop ?? 0;
    setTab(next);
  }
  return (
    <>
      {peers.state?.pairing?.incoming && (
        <AddDeviceDialog
          pairing={peers.state.pairing}
          error={peers.error}
          busy={peers.busy}
          run={peers.run}
        />
      )}
      <div className={tabBar} role="tablist" aria-label="Workspace">
        {tabs.map(name => (
          <button
            key={name}
            type="button"
            id={`sidebar-${name}`}
            role="tab"
            aria-selected={tab === name}
            aria-controls={`panel-${name}`}
            tabIndex={tab === name ? 0 : -1}
            className={tabButton}
            onClick={() => select(name)}
            onKeyDown={event => {
              if (!['ArrowLeft', 'ArrowRight', 'Home', 'End'].includes(event.key)) return;
              event.preventDefault();
              const next =
                event.key === 'Home'
                  ? 'Now'
                  : event.key === 'End'
                    ? 'Projects'
                    : tab === 'Now'
                      ? 'Projects'
                      : 'Now';
              select(next);
              document.getElementById(`sidebar-${next}`)?.focus();
            }}
          >
            <Typography variant="caption" tone={tab === name ? 'default' : 'faint'}>
              {name}
            </Typography>
            {name === 'Now' && count > 0 && (
              <Typography variant="tiny" tone="faint" aria-hidden>
                {count}
              </Typography>
            )}
          </button>
        ))}
      </div>
      <nav className={navViewportClass} data-testid="workspace-nav">
        <div className={navClass} ref={navScrollRef}>
          <div>
            <div
              role="tabpanel"
              id="panel-Now"
              aria-labelledby="sidebar-Now"
              hidden={tab !== 'Now'}
            >
              <NowSection
                {...local}
                mixed={mixed}
                mixedEarlier={mixedEarlier}
                open={open}
                showProjects={() => select('Projects')}
              />
            </div>
            <div
              role="tabpanel"
              id="panel-Projects"
              aria-labelledby="sidebar-Projects"
              hidden={tab !== 'Projects'}
            >
              {trees.length ? <DeviceGroup name={localName}>{children}</DeviceGroup> : children}
              {trees.map(tree => (
                <RemoteProjects key={tree.device.id} tree={tree} open={open} />
              ))}
            </div>
          </div>
        </div>
        <OverlayScrollbar scrollRef={navScrollRef} />
      </nav>
    </>
  );
}

const tabBar = css({
  display: 'flex',
  gap: '3px',
  padding: '3px',
  margin: '10px 14px 4px',
  borderRadius: '10px',
  background: 'var(--surface-2)',
  position: 'relative',
  zIndex: 2,
});
const tabButton = css({
  flex: 1,
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  gap: '6px',
  cursor: 'pointer',
  padding: '5px 0',
  border: '1px solid transparent',
  borderRadius: '8px',
  _hover: { background: 'var(--surface-3)' },
  '&[aria-selected="true"]': {
    background: 'var(--surface-1)',
    borderColor: 'var(--line)',
    boxShadow: '0 1px 3px rgb(0 0 0 / 0.08)',
  },
});

// The scroll viewport: a flex row holding the nav list and the auto-hiding
// OverlayScrollbar's reserved gutter beside it. Owns the flex-grow and stacking
// the nav used to carry, so the bar pins to the panel viewport (it never scrolls
// away with the content).
const navViewportClass = css({
  flex: 1,
  minHeight: 0,
  display: 'flex',
  position: 'relative',
  zIndex: 2,
});

const navClass = css({
  flex: 1,
  minWidth: 0,
  overflowY: 'auto',
  padding: '4px 8px 12px',
  position: 'relative',
  // The native scrollbar is hidden; the OverlayScrollbar sibling reflects position
  // in its own gutter and auto-hides like the terminal's custom bar.
  scrollbarWidth: 'none',
  '&::-webkit-scrollbar': { width: 0, height: 0 },
});
