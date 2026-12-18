import { useBackLayer } from '../../hooks/useViewerBack';
import { ShieldWarning } from '@phosphor-icons/react';
import { useRef, useState } from 'react';
import { inheritLaunchPolicy, PERMISSION_LABELS } from '../../domain';
import type { LaunchPolicy } from '../../domain';
import { css } from '../../styled-system/css';
import { LaunchPolicyFields } from '../primitives/LaunchPolicyFields';
import { Typography } from '../primitives/Typography';

export function SessionLaunchPolicy({
  value,
  inherited,
  live,
  locked,
  onApply,
}: {
  value: LaunchPolicy;
  inherited: LaunchPolicy;
  live: boolean;
  locked: boolean;
  onApply: (policy: LaunchPolicy) => void;
}) {
  const detailsRef = useRef<HTMLDetailsElement>(null);
  const summaryRef = useRef<HTMLElement>(null);
  const [expanded, setExpanded] = useState(false);
  const [draft, setDraft] = useState(value);
  const effective = inheritLaunchPolicy(value, inherited);
  const label = PERMISSION_LABELS[effective.permission ?? 'ask'];
  const warn = effective.permission === 'bypass' || effective.sandbox === 'off';
  const changed = draft.permission !== value.permission || draft.sandbox !== value.sandbox;

  function close() {
    if (detailsRef.current) detailsRef.current.open = false;
    summaryRef.current?.focus();
  }

  useBackLayer(expanded ? close : null);
  return (
    <details
      className={detailsClass}
      ref={detailsRef}
      onToggle={event => {
        setExpanded(event.currentTarget.open);
        if (event.currentTarget.open) setDraft(value);
      }}
      onBlur={event => {
        if (event.relatedTarget && !event.currentTarget.contains(event.relatedTarget)) {
          event.currentTarget.open = false;
        }
      }}
      onKeyDown={event => {
        if (event.key === 'Escape' && detailsRef.current?.open) {
          event.stopPropagation();
          close();
        }
      }}
    >
      <summary
        className={summaryClass}
        ref={summaryRef}
        data-testid="session-launch-settings"
        data-warn={warn}
        aria-label={`Session launch settings (${label})`}
      >
        <ShieldWarning size={14} weight={warn ? 'fill' : 'regular'} />
        <Typography variant="caption" tone="inherit">
          {label}
        </Typography>
      </summary>
      <div className={panelClass}>
        <LaunchPolicyFields
          value={draft}
          inherited={inherited}
          onChange={setDraft}
          disabled={locked}
        />
        <Typography variant="caption" tone="faint">
          {locked
            ? 'Wait for the agent to finish.'
            : live
              ? 'Applying changes restarts this session.'
              : 'Applies on the next launch.'}
        </Typography>
        <button
          className={applyClass}
          type="button"
          disabled={locked || !changed}
          onClick={() => {
            close();
            onApply(draft);
          }}
        >
          <Typography variant="caption" tone="inherit">
            Apply
          </Typography>
        </button>
      </div>
    </details>
  );
}

const detailsClass = css({
  position: 'relative',
});

const summaryClass = css({
  '[data-touch-ui] &': { minHeight: '44px' },
  listStyle: 'none',
  '&::-webkit-details-marker': { display: 'none' },
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  height: '28px',
  padding: '0 10px',
  border: '1px solid var(--line)',
  borderRadius: '999px',
  background: 'var(--surface-1)',
  color: 'var(--text-2)',
  cursor: 'pointer',
  '&[data-warn="true"]': {
    color: 'var(--warn)',
    borderColor: 'color-mix(in srgb, var(--warn) 45%, transparent)',
  },
});

const panelClass = css({
  '[data-touch-ui] &': {
    width: 'min(320px,calc(100vw - 32px))',
    maxHeight: 'calc(100dvh - 120px)',
    overflowY: 'auto',
  },
  position: 'absolute',
  top: 'calc(100% + 6px)',
  right: 0,
  display: 'grid',
  gap: '8px',
  width: 'max-content',
  padding: '10px',
  border: '1px solid var(--line)',
  borderRadius: '12px',
  background: 'var(--surface-1)',
  boxShadow: 'var(--shadow)',
});

const applyClass = css({
  '[data-touch-ui] &': { minHeight: '44px', minWidth: '88px' },
  justifySelf: 'end',
  padding: '3px 9px',
  border: '1px solid var(--line)',
  borderRadius: '6px',
  background: 'var(--surface-2)',
  color: 'var(--text)',
  cursor: 'pointer',
  _disabled: { opacity: 0.55, cursor: 'not-allowed' },
});
