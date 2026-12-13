import { motion } from 'motion/react';
import { Plus } from '@phosphor-icons/react';

import { useDevice } from '../../services/device';
import type { LaunchPolicy } from '../../domain';
import { css } from '../../styled-system/css';
import { ReverieGlyph } from '../brand';
import { LaunchPolicyFields } from '../primitives/LaunchPolicyFields';
import { Switch } from '../primitives/Switch';
import { Typography } from '../primitives/Typography';

// First-run panel, shown only when the workspace has no sessions yet. Two
// actions and one quiet panel of defaults; everything else lives in Settings
// (reachable from the sidebar), so this screen stays a calm starting point.
export function EmptyState({
  createProject,
  createGeneralSession,
  workspaceDefaultLaunchPolicy,
  onSetWorkspaceDefaultLaunchPolicy,
  keepAwakeEnabled,
  onSetKeepAwakeEnabled,
}: {
  createProject: () => void;
  createGeneralSession: () => void;
  workspaceDefaultLaunchPolicy: LaunchPolicy;
  onSetWorkspaceDefaultLaunchPolicy: (next: LaunchPolicy) => void;
  // Keep-awake primary opt-in (the screen-on sub-toggle lives in Settings only).
  // On keeps the Mac awake while sessions run so a walk-away task survives.
  keepAwakeEnabled: boolean;
  onSetKeepAwakeEnabled: (next: boolean) => void;
}) {
  const { keepAwake } = useDevice();
  return (
    <div className={emptyStateClass} data-testid="onboarding-panel">
      <motion.div
        className={emptyCenterClass}
        initial={{ opacity: 0, y: 10 }}
        animate={{ opacity: 1, y: 0 }}
        transition={{ duration: 0.28 }}
      >
        <div className={heroClass}>
          <ReverieGlyph />
          <Typography
            as="span"
            variant="caption"
            tone="faint"
            uppercase
            style={{ letterSpacing: '0.22em' }}
          >
            Agent orchestrator
          </Typography>
        </div>

        <div className={actionsClass}>
          <button
            type="button"
            className="primary"
            data-testid="empty-create-session-button"
            onClick={createGeneralSession}
          >
            <Plus size={14} />{' '}
            <Typography as="span" variant="smallBody" tone="inherit">
              New session
            </Typography>
          </button>
          <button type="button" data-testid="empty-create-project-button" onClick={createProject}>
            <Plus size={14} />{' '}
            <Typography as="span" variant="smallBody" tone="inherit">
              Create project
            </Typography>
          </button>
        </div>

        <div className={defaultsClass}>
          <div className={rowClass} data-testid="onboarding-safety-step">
            <Typography as="span" variant="caption" tone="muted">
              New sessions
            </Typography>
            <LaunchPolicyFields
              layout="inline"
              value={workspaceDefaultLaunchPolicy ?? {}}
              onChange={onSetWorkspaceDefaultLaunchPolicy}
            />
          </div>
          {keepAwake ? (
            <div
              className={rowClass}
              data-testid="onboarding-keep-awake-step"
              title="Closing the lid on battery still sleeps."
            >
              <Typography as="span" variant="caption" tone="muted">
                Keep Mac awake while sessions run
              </Typography>
              <Switch
                checked={keepAwakeEnabled}
                onChange={onSetKeepAwakeEnabled}
                ariaLabel="Keep Mac awake while sessions run"
                testId="onboarding-keep-awake-toggle"
              />
            </div>
          ) : null}
        </div>
      </motion.div>
    </div>
  );
}

const emptyStateClass = css({
  position: 'relative',
  minHeight: 0,
  height: '100%',
  display: 'grid',
  placeItems: 'center',
  overflow: 'hidden',
  background: 'transparent',
});

const emptyCenterClass = css({
  position: 'relative',
  zIndex: 1,
  display: 'grid',
  justifyItems: 'center',
  gap: '24px',
  width: 'min(460px, calc(100vw - 360px))',
  color: 'var(--text-2)',
  '& p': { margin: 0 },
});

const heroClass = css({
  display: 'grid',
  justifyItems: 'center',
  gap: '16px',
  marginBottom: '2px',
});

const actionsClass = css({
  display: 'flex',
  gap: '10px',
  flexWrap: 'wrap',
  justifyContent: 'center',
  '& button': {
    height: '34px',
    display: 'inline-flex',
    alignItems: 'center',
    gap: '7px',
    padding: '0 14px',
    borderRadius: '999px',
    border: '1px solid var(--line)',
    color: 'var(--text-2)',
    background: 'var(--surface-1)',
    boxShadow: 'var(--shadow)',
    cursor: 'pointer',
    transition: 'background 140ms ease, color 140ms ease, border-color 140ms ease',
    _hover: { color: 'var(--text)', background: 'var(--surface-2)' },
  },
  '& button.primary': {
    borderColor: 'var(--line-strong)',
    background: 'var(--surface-3)',
    color: 'var(--text)',
    _hover: { background: 'var(--surface-hi)' },
  },
});

const defaultsClass = css({
  width: '100%',
  marginTop: '10px',
  borderRadius: '14px',
  border: '1px solid var(--line)',
  background: 'color-mix(in srgb, var(--surface-1) 70%, transparent)',
});

const rowClass = css({
  minHeight: '48px',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  gap: '16px',
  padding: '8px 14px 8px 16px',
  '& + &': { borderTop: '1px solid var(--line)' },
});
