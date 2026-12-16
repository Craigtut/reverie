import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { ClockCounterClockwise, SquaresFour } from '@phosphor-icons/react';
import { css } from '../../styled-system/css';
import { useDeviceTrees, usePeerState } from '../../hooks/usePeerState';
import type { NowRun, ShellSession } from '../../domain';
import { SegmentedTabs } from '../primitives/SegmentedTabs';
import { Typography } from '../primitives/Typography';
import { OverlayScrollbar } from '../primitives/OverlayScrollbar';
import { DeviceGroup, RemoteProjects, RemoteRow } from './DeviceProjects';
import { RecentList, type RecentListKind } from './RecentList';
import { slidePanelIn } from './navMotion';
import { retainPeerViews } from '../../store/peerViews';
import { remoteCell, remoteNowRuns, type DeviceTree } from '../../store/peerNavigation';
import { useNavigationStore } from '../../store/navigationStore';

type Tab = 'recent' | 'projects';

export interface LocalRecent {
  runs: NowRun[];
  earlierRuns: NowRun[];
  generalLabel: string;
  renderRow: (session: ShellSession, list: RecentListKind) => ReactNode;
  // Local sessions in play that need you (a blocking ask or a hard failure).
  attention: number;
}

// The rail's two views of the same work: Recent (what is in play, per machine)
// and Projects (the whole tree). Both navigate the same stage. Only the local
// tree accepts workspace drops. A viewer (phone or tablet) has no local
// workspace: it passes no `local` and shows paired computers only.
export function SidebarViews({
  children,
  local,
  disconnected,
}: {
  local?: LocalRecent;
  children?: ReactNode;
  disconnected?: (device: DeviceTree['device']) => ReactNode;
}) {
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
  const open = useNavigationStore(s => s.openRemote);

  const remote = trees.map(tree => ({
    tree,
    runs: remoteNowRuns(tree),
    earlierRuns: remoteNowRuns(tree, 'earlier'),
  }));
  const sessionsIn = (runs: NowRun<unknown>[]) =>
    runs.reduce((n, run) => n + run.sessions.length, 0);
  const count =
    sessionsIn(local?.runs ?? []) + remote.reduce((n, device) => n + sessionsIn(device.runs), 0);
  const attention =
    (local?.attention ?? 0) +
    remote.reduce(
      (n, device) =>
        n +
        device.runs
          .flatMap(run => run.sessions)
          .filter(session => ['attention', 'error'].includes(remoteCell(session))).length,
      0,
    );

  // Wait for the first device snapshot before fixing the default. An
  // explicit choice always wins, including during that first read.
  const [choice, setTab] = useState<Tab | null>(null);
  const tab = choice ?? (count ? 'recent' : 'projects');
  useLayoutEffect(() => {
    if (!choice && (!peers.native || peers.state || peers.unavailable)) setTab(tab);
  }, [choice, peers.native, peers.state, peers.unavailable, tab]);
  const navScrollRef = useRef<HTMLDivElement>(null);
  const scroll = useRef<Record<Tab, number>>({ recent: 0, projects: 0 });
  const panels = useRef<Record<Tab, HTMLDivElement | null>>({ recent: null, projects: null });
  // Set only by a user's switch, so the first render and the default settling
  // in never slide.
  const switched = useRef(false);
  useLayoutEffect(() => {
    if (navScrollRef.current) navScrollRef.current.scrollTop = scroll.current[tab];
    if (switched.current) {
      switched.current = false;
      // The panel arrives from the side its tab sits on: Projects from the
      // right, Recent from the left, so the content moves with the pill.
      slidePanelIn(panels.current[tab], tab === 'projects' ? 1 : -1);
    }
  }, [tab]);
  function select(next: Tab) {
    if (tab === next) return;
    scroll.current[tab] = navScrollRef.current?.scrollTop ?? 0;
    switched.current = true;
    setTab(next);
  }

  const localRecent = local && (
    <RecentList
      runs={local.runs}
      earlierRuns={local.earlierRuns}
      generalLabel={local.generalLabel}
      renderRow={local.renderRow}
      emptyHint={
        trees.length ? (
          <Typography as="p" variant="caption" tone="faint" className={hintClass}>
            Nothing in play.
          </Typography>
        ) : null
      }
    />
  );

  return (
    <>
      <div className={tabBarClass}>
        <SegmentedTabs
          ariaLabel="Workspace"
          idBase="sidebar"
          stretch
          value={tab}
          onChange={select}
          tabs={[
            {
              id: 'recent',
              label: 'Recent',
              icon: <ClockCounterClockwise size={13} />,
              badge: <RecentBadge count={count} attention={attention} />,
            },
            { id: 'projects', label: 'Projects', icon: <SquaresFour size={13} /> },
          ]}
        />
      </div>
      <nav className={navViewportClass} data-testid="workspace-nav">
        <div className={navClass} ref={navScrollRef}>
          <div>
            <div
              role="tabpanel"
              id="sidebar-panel-recent"
              ref={el => {
                panels.current.recent = el;
              }}
              aria-labelledby="sidebar-tab-recent"
              hidden={tab !== 'recent'}
            >
              <section aria-label="Recent" data-testid="now-section">
                {count === 0 && !trees.length && !local?.earlierRuns.length ? (
                  <div className={emptyClass}>
                    <Typography variant="smallBody" tone="muted">
                      No sessions in play
                    </Typography>
                    <button
                      type="button"
                      className={browseClass}
                      onClick={() => select('projects')}
                    >
                      <Typography variant="caption" tone="inherit">
                        Browse projects
                      </Typography>
                    </button>
                  </div>
                ) : null}
                {trees.length ? (
                  <>
                    {local ? <DeviceGroup name={localName}>{localRecent}</DeviceGroup> : null}
                    {remote.map(device =>
                      disconnected && device.tree.device.phase !== 'online' ? (
                        disconnected(device.tree.device)
                      ) : (
                        <DeviceGroup
                          key={device.tree.device.id}
                          name={device.tree.device.name}
                          phase={device.tree.device.phase}
                        >
                          <RemoteRecent {...device} open={open} />
                        </DeviceGroup>
                      ),
                    )}
                  </>
                ) : (
                  localRecent
                )}
              </section>
            </div>
            <div
              role="tabpanel"
              id="sidebar-panel-projects"
              ref={el => {
                panels.current.projects = el;
              }}
              aria-labelledby="sidebar-tab-projects"
              hidden={tab !== 'projects'}
            >
              {!local ? null : trees.length ? (
                <DeviceGroup name={localName}>{children}</DeviceGroup>
              ) : (
                children
              )}
              {trees.map(tree =>
                disconnected && tree.device.phase !== 'online' ? (
                  disconnected(tree.device)
                ) : (
                  <RemoteProjects key={tree.device.id} tree={tree} open={open} />
                ),
              )}
            </div>
          </div>
        </div>
        <OverlayScrollbar scrollRef={navScrollRef} />
      </nav>
    </>
  );
}

// The Recent tab's trailing mark: an amber dot while anything in play needs you
// (so it still calls from the Projects tab), then the count of what is in play.
function RecentBadge({ count, attention }: { count: number; attention: number }) {
  if (!count) return null;
  return (
    <span className={badgeClass} title={attention ? `${attention} need you` : undefined}>
      {attention ? <span className={attentionDotClass} aria-hidden="true" /> : null}
      <Typography as="span" variant="tiny" tone="inherit" className={badgeCountClass}>
        {count}
      </Typography>
    </span>
  );
}

export function RemoteRecent({
  tree,
  runs,
  earlierRuns,
  open,
}: {
  tree: DeviceTree;
  runs: ReturnType<typeof remoteNowRuns>;
  earlierRuns: ReturnType<typeof remoteNowRuns>;
  open: ReturnType<typeof useNavigationStore.getState>['openRemote'];
}) {
  const { device } = tree;
  const online = device.phase === 'online';
  return (
    <RecentList
      runs={runs}
      earlierRuns={earlierRuns}
      generalLabel={tree.general[0]?.title ?? 'General'}
      emptyHint={
        <Typography as="p" variant="caption" tone="faint" className={hintClass}>
          {online ? 'Nothing in play.' : device.phase === 'connecting' ? 'Connecting…' : 'Offline.'}
        </Typography>
      }
      renderRow={(session, list) => (
        <RemoteRow
          key={session.id}
          deviceId={device.id}
          session={session}
          online={online}
          inNow={list === 'now'}
          onOpen={() =>
            open({ deviceId: device.id, topicId: session.topicId, sessionId: session.id })
          }
        />
      )}
    />
  );
}

const tabBarClass = css({
  margin: '10px 14px 6px',
  position: 'relative',
  zIndex: 2,
});

const badgeClass = css({
  display: 'inline-flex',
  alignItems: 'center',
  gap: '4px',
  marginLeft: '1px',
});

const badgeCountClass = css({
  fontVariantNumeric: 'tabular-nums',
  opacity: 0.7,
});

const attentionDotClass = css({
  width: '5px',
  height: '5px',
  borderRadius: '50%',
  background: 'var(--warn)',
});

const hintClass = css({ display: 'block', padding: '4px 12px 6px' });

const emptyClass = css({
  display: 'grid',
  justifyItems: 'center',
  gap: '8px',
  padding: '24px 0',
});

const browseClass = css({
  cursor: 'pointer',
  padding: '4px 9px',
  borderRadius: '8px',
  background: 'var(--surface-2)',
  _hover: { background: 'var(--surface-3)' },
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
