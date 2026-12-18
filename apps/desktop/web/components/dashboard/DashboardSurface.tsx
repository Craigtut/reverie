import { useDeviceTrees } from '../../hooks/usePeerState';
import { useMinuteClock } from '../../hooks/useMinuteClock';
import { useLayoutSize } from '../../hooks/useLayoutSize';
import { SavedWorkspace } from '../nav/SavedWorkspace';
import { groupRemoteSessions } from './remoteSessions';
import { motion } from 'motion/react';
import { CheckCircle, Plus } from '@phosphor-icons/react';

import type { LaunchPolicy } from '../../domain';
import { css } from '../../styled-system/css';
import { activeWorkspaceSessions, groupSessionsByState } from '../../domain';
import type {
  ActivityState,
  SessionStateTimeline,
  SessionTerminalBinding,
  ShellSession,
  WorkspaceShellSnapshot,
} from '../../domain';
import { EmptyState } from '../onboarding';
import { Typography } from '../primitives/Typography';
import { DashboardCountPills } from './DashboardCountPills';
import { DashboardStateRails, type SessionCardActions } from './DashboardStateRails';
import { DASHBOARD_SECTIONS } from './sections';

interface LocalHome {
  shell: WorkspaceShellSnapshot;
  sessionTerminalBindings: Record<string, SessionTerminalBinding>;
  cortexActivity: Record<string, ActivityState>;
  sessionTimelines: Record<string, SessionStateTimeline>;
  sessionActions: SessionCardActions;
  onOpenSession: (session: ShellSession) => void;
  onCreateProject: () => void;
  onCreateGeneralSession: () => void;
  onSetWorkspaceDefaultLaunchPolicy: (next: LaunchPolicy) => void;
  keepAwakeEnabled: boolean;
  onSetKeepAwakeEnabled: (next: boolean) => void;
}

const homeSections = DASHBOARD_SECTIONS.filter(section => section.home);

// One Home for every window. Local work is an optional source and each
// command stays with the source that offered it.
export function DashboardSurface(props: LocalHome | { shell?: never }) {
  const local = props.shell ? props : null;
  const trees = useDeviceTrees();
  const compact = useLayoutSize() === 'compact';
  const now = useMinuteClock();
  const remote = groupRemoteSessions(trees, now);
  const offline = trees.filter(tree => tree.device.phase !== 'online');
  const online = trees.some(tree => tree.device.phase === 'online');
  const groups = local
    ? groupSessionsByState(
        activeWorkspaceSessions(local.shell),
        local.sessionTerminalBindings,
        local.cortexActivity,
      )
    : undefined;
  const hasHomeContent = homeSections.some(({ key }) => groups?.[key].length || remote[key].length);
  if (local && !local.shell.sessions.length && !trees.length) {
    const {
      shell,
      onCreateProject,
      onCreateGeneralSession,
      onSetWorkspaceDefaultLaunchPolicy,
      keepAwakeEnabled,
      onSetKeepAwakeEnabled,
    } = local;
    return (
      <EmptyState
        createProject={onCreateProject}
        createGeneralSession={onCreateGeneralSession}
        workspaceDefaultLaunchPolicy={shell.workspace.defaultLaunchPolicy}
        onSetWorkspaceDefaultLaunchPolicy={onSetWorkspaceDefaultLaunchPolicy}
        keepAwakeEnabled={keepAwakeEnabled}
        onSetKeepAwakeEnabled={onSetKeepAwakeEnabled}
      />
    );
  }

  if (local && !hasHomeContent && !offline.length) {
    return (
      <div className={caughtUpClass} data-testid="dashboard-caught-up">
        <motion.div
          className={caughtUpCenterClass}
          initial={{ opacity: 0, y: 8 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.3 }}
        >
          <CheckCircle size={26} weight="duotone" />
          <Typography as="h1" variant="subtitle" tone="default">
            You're all caught up
          </Typography>
          <Typography as="p" variant="smallBody" tone="faint" align="center">
            Nothing needs you right now. Find past sessions in Recent or browse your projects.
          </Typography>
          <button
            type="button"
            className={caughtUpActionClass}
            data-testid="caught-up-new-session-button"
            onClick={local.onCreateGeneralSession}
          >
            <Plus size={14} />
            <Typography as="span" variant="smallBody" tone="inherit">
              New session
            </Typography>
          </button>
        </motion.div>
      </div>
    );
  }

  return (
    <div className={dashboardSurfaceClass} data-testid="dashboard-surface">
      <motion.div
        className={dashboardContentClass}
        initial={{ opacity: 0, y: 8 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.32, ease: [0.22, 1, 0.36, 1] }}
      >
        <header className={dashboardHeaderClass}>
          {local ? (
            <div>
              <Typography
                as="p"
                variant="tiny"
                tone="faint"
                uppercase
                style={{ letterSpacing: '0.12em' }}
              >
                Workspace
              </Typography>
              <Typography as="h1" variant="subtitle" className={dashboardTitleClass}>
                {local.shell.workspace.name}
              </Typography>
            </div>
          ) : (
            <Typography as="h1" variant="title2">
              Home
            </Typography>
          )}
          {(hasHomeContent || online) && (
            <DashboardCountPills
              compact={compact}
              groups={groups ?? remote}
              paired={groups ? remote : undefined}
            />
          )}
        </header>
        {local && groups ? (
          <DashboardStateRails
            groups={groups}
            shell={local.shell}
            bindings={local.sessionTerminalBindings}
            cortexActivity={local.cortexActivity}
            sessionTimelines={local.sessionTimelines}
            sessionActions={local.sessionActions}
            onOpenSession={local.onOpenSession}
            sections={homeSections}
            remote={remote}
          />
        ) : (
          <DashboardStateRails remote={remote} sections={homeSections} />
        )}
        {!hasHomeContent && !offline.length && (
          <Typography variant="smallBody" tone="faint" align="center">
            Nothing needs you right now.
          </Typography>
        )}
        {offline.map(({ device }) => (
          <SavedWorkspace key={device.id} device={device} mode="home" />
        ))}
      </motion.div>
    </div>
  );
}

const dashboardSurfaceClass = css({
  position: 'relative',
  // height (not flex: 1): the parent canvas stage is a block, not a flex
  // container, so flex: 1 collapses to auto/content height and the inner
  // overflowY: auto never gets a bounded height to scroll within. A definite
  // 100% height fills the stage and lets the content rail scroll on overflow.
  height: '100%',
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  overflow: 'hidden',
  background: 'transparent',
});

const dashboardContentClass = css({
  position: 'relative',
  zIndex: 2,
  flex: 1,
  minHeight: 0,
  overflowY: 'auto',
  padding: '28px 32px var(--viewer-bottom-space, 40px)',
  '@media (max-width: 639px)': {
    padding: '20px 16px var(--viewer-bottom-space, 40px)',
    gap: '22px',
  },
  display: 'flex',
  flexDirection: 'column',
  gap: '28px',
});

const dashboardHeaderClass = css({
  display: 'flex',
  alignItems: 'flex-end',
  '@media (max-width: 639px)': { flexDirection: 'column', alignItems: 'stretch', gap: '22px' },
  justifyContent: 'space-between',
  gap: '16px',
  flexWrap: 'wrap',
});

// Layout only; the title's size + color come from the Typography variant + tone.
const dashboardTitleClass = css({
  margin: '4px 0 0',
});

const caughtUpClass = css({
  position: 'relative',
  // height (not flex: 1): see dashboardSurfaceClass. The parent stage is a block,
  // so a definite height is needed to fill it and center the panel in the stage.
  height: '100%',
  minHeight: 0,
  display: 'grid',
  placeItems: 'center',
  overflow: 'hidden',
  background: 'transparent',
});

const caughtUpCenterClass = css({
  position: 'relative',
  zIndex: 2,
  display: 'grid',
  justifyItems: 'center',
  gap: '12px',
  width: 'min(400px, calc(100vw - 360px))',
  textAlign: 'center',
  color: 'var(--text-3)',
  '& > svg': { color: 'var(--good)' },
  '& p': { margin: 0 },
});

const caughtUpActionClass = css({
  marginTop: '6px',
  height: '34px',
  display: 'inline-flex',
  alignItems: 'center',
  gap: '7px',
  padding: '0 14px',
  borderRadius: '999px',
  border: '1px solid var(--line-strong)',
  color: 'var(--text)',
  background: 'var(--surface-3)',
  boxShadow: 'var(--shadow)',
  cursor: 'pointer',
  transition: 'background 140ms ease',
  _hover: { background: 'var(--surface-hi)' },
});
