import { css, cx } from '../../styled-system/css';
import type { SessionState } from '../../domain';
import { liveHaloClass } from '../glyphs';
import { Typography } from '../primitives/Typography';

// The header count pills shared by Home and the project dashboard: a calm tally
// of working / needs-attention / ready / idle across the surface's sessions.
// Each pill lights its dot only when its bucket is non-empty, so the row reads as
// status at a glance rather than a wall of numbers. The topic view keeps its own
// active/archived caption instead, so it does not use these.
// Only the bucket sizes matter, so local and remote sessions both fit.
export function DashboardCountPills({
  groups,
  paired,
  compact,
  showIdle = false,
}: {
  showIdle?: boolean;
  paired?: Record<SessionState, readonly unknown[]>;
  compact?: boolean;
  groups: Record<SessionState, readonly unknown[]>;
}) {
  // "Need attention" rolls the two act-now tiers (errored + blocked) into one
  // tally, matching how the nav rollup counts them, so the pill reads as a single
  // "this many need you" number.
  const count = (key: SessionState) => groups[key].length + (paired?.[key].length ?? 0);
  const attention = count('errored') + count('blocked');
  if (compact)
    return (
      <CompactCounts working={count('active')} attention={attention} ready={count('finished')} />
    );
  return (
    <div className={dashboardCountsClass}>
      <Typography
        as="span"
        variant="caption"
        tone="muted"
        data-tone={count('active') > 0 ? 'live' : 'idle'}
        data-testid="dashboard-live-count"
      >
        <i
          className={cx(liveDotClass, liveHaloClass)}
          data-live={count('active') > 0 ? 'true' : undefined}
          style={{ background: count('active') > 0 ? 'var(--good)' : 'var(--text-4)' }}
        />
        {count('active')} working
      </Typography>
      <Typography
        as="span"
        variant="caption"
        tone="muted"
        data-tone={attention > 0 ? 'attention' : 'idle'}
        data-testid="dashboard-attention-count"
      >
        <i style={{ background: attention > 0 ? 'var(--warn)' : 'var(--text-4)' }} />
        {attention} need attention
      </Typography>
      <Typography
        as="span"
        variant="caption"
        tone="muted"
        data-tone="recent"
        data-testid="dashboard-ready-count"
      >
        <i style={{ background: count('finished') > 0 ? 'var(--text-2)' : 'var(--text-4)' }} />
        {count('finished')} ready
      </Typography>
      {count('followup') > 0 ? (
        // Only when the user has held something: a calm row by default, with the
        // follow-up tally surfacing exactly when it is relevant.
        <Typography
          as="span"
          variant="caption"
          tone="muted"
          data-tone="recent"
          data-testid="dashboard-followup-count"
        >
          <i style={{ background: 'var(--text-2)' }} />
          {count('followup')} following up
        </Typography>
      ) : null}
      {showIdle && (
        <Typography
          as="span"
          variant="caption"
          tone="muted"
          data-tone="recent"
          data-testid="dashboard-recent-count"
        >
          <i style={{ background: 'var(--text-4)' }} />
          {count('idle')} idle
        </Typography>
      )}
    </div>
  );
}

const dashboardCountsClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  flexWrap: 'wrap',
  '& span': {
    display: 'inline-flex',
    alignItems: 'center',
    gap: '7px',
    padding: '5px 11px',
    background: 'color-mix(in srgb, var(--surface-1) 70%, transparent)',
    border: '1px solid var(--line)',
    borderRadius: '999px',
    fontVariantNumeric: 'tabular-nums',
  },
  '& span i': {
    width: '6px',
    height: '6px',
    borderRadius: '50%',
    display: 'inline-block',
  },
});

// The "working" pill's dot breathes the same slow green halo as the nav's
// liveness marks while any agent is working, so the surface echoes what the rail
// is already saying. The other pills' dots stay still: their counts are tallies,
// not signs of life. The breath itself comes from liveHaloClass, composed at the
// call site; this hook is only here to keep the dot a named thing.
const liveDotClass = css({
  flexShrink: 0,
});

function CompactCounts({
  working,
  attention,
  ready,
}: {
  working: number;
  attention: number;
  ready: number;
}) {
  const counts = [
    [working, 'Working', 'good'],
    [attention, 'Attention', 'warn'],
    [ready, 'Ready', 'muted'],
  ] as const;
  return (
    <div className={countsClass}>
      {counts.map(([count, label, tone]) => (
        <div key={label}>
          <Typography variant="bodyAlt" tone={count ? tone : 'faint'}>
            {count}
          </Typography>
          <Typography variant="caption" tone="muted">
            {label}
          </Typography>
        </div>
      ))}
    </div>
  );
}

const countsClass = css({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  maxWidth: '420px',
  fontVariantNumeric: 'tabular-nums',
  whiteSpace: 'nowrap',
  gap: '10px',
  overflowX: 'auto',
  '& > div': { display: 'flex', alignItems: 'center', gap: '6px' },
});
