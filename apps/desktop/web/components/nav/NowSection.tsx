import { useState, type ReactNode } from 'react';
import { CaretRight } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import { nowRunLabel, type NowRun } from '../../domain';
import type { ShellSession } from '../../domain';
import { Typography } from '../primitives/Typography';
import { caretIconClass } from './navStyles';

// The sidebar's working set: every session that is live, needs you, or is still
// in play, pinned above the project tree so the handful of agents you are
// bouncing between never get buried in it. Rows keep the tree's order and carry
// a small "project / topic" label per run, so a session reads in the same place
// and context it has in the tree. Below it, a collapsed "Earlier" list holds
// sessions that left Now in the past week (aged out, or marked done for now),
// which is also the way back to one you set aside by mistake.
//
// No heading: the section is set off by the header hairline above it and its own
// hairline below, so it reads as a distinct block without a label. When nothing
// is in play it renders nothing at all, not an empty state (Earlier included: it
// only makes sense under a live working set).
//
// Layout only: the Sidebar owns state derivation, menus, and rename, and hands
// each row back through `renderRow`.
export function NowSection({
  runs,
  earlierRuns,
  generalLabel,
  renderRow,
  renderEarlierRow,
}: {
  runs: NowRun[];
  earlierRuns: NowRun[];
  generalLabel: string;
  renderRow: (session: ShellSession) => ReactNode;
  renderEarlierRow: (session: ShellSession) => ReactNode;
}) {
  const [earlierOpen, setEarlierOpen] = useState(false);
  const earlierCount = earlierRuns.reduce((sum, run) => sum + run.sessions.length, 0);

  if (runs.length === 0) return null;

  return (
    <section className={sectionClass} aria-label="Now" data-testid="now-section">
      {runs.map(run => (
        <Run key={run.key} run={run} generalLabel={generalLabel} render={renderRow} />
      ))}

      {earlierCount > 0 ? (
        <>
          <button
            type="button"
            className={earlierToggleClass}
            onClick={() => setEarlierOpen(open => !open)}
            aria-expanded={earlierOpen}
            data-testid="now-earlier-toggle"
          >
            <span className={caretIconClass(earlierOpen)}>
              <CaretRight size={9} weight="bold" />
            </span>
            <Typography as="span" variant="caption" tone="inherit">
              Earlier
            </Typography>
            <Typography as="span" variant="caption" tone="ghost" className={countClass}>
              {earlierCount}
            </Typography>
          </button>
          {earlierOpen
            ? earlierRuns.map(run => (
                <Run
                  key={run.key}
                  run={run}
                  generalLabel={generalLabel}
                  render={renderEarlierRow}
                />
              ))
            : null}
        </>
      ) : null}
    </section>
  );
}

function Run({
  run,
  generalLabel,
  render,
}: {
  run: NowRun;
  generalLabel: string;
  render: (session: ShellSession) => ReactNode;
}) {
  const label = nowRunLabel(run, generalLabel);
  return (
    <div className={runClass}>
      <Typography
        as="span"
        variant="tiny"
        tone="faint"
        className={runLabelClass}
        title={label}
        data-testid="now-run-label"
      >
        {label}
      </Typography>
      {run.sessions.map(render)}
    </div>
  );
}

// Closed off from the tree below by a hairline matching the header's, with
// enough air on both sides that the two blocks never run together. The negative
// side margins carry the line out to the nav list's inset edges, the same width
// as the header hairline above.
const sectionClass = css({
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
  margin: '0 -2px 16px',
  padding: '8px 2px 16px',
  borderBottom: '1px solid var(--line-faint)',
});

const runClass = css({
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
  // A little air between runs so each label reads as a heading for the rows
  // under it, not as a trailing caption of the run above.
  '& + &': { marginTop: '4px' },
});

// Indented to sit over the row titles (past the agent glyph's column), so the
// label reads as context for the rows rather than a row of its own.
const runLabelClass = css({
  padding: '4px 8px 1px 12px',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  userSelect: 'none',
});

const earlierToggleClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  width: '100%',
  marginTop: '4px',
  padding: '4px 10px',
  borderRadius: '8px',
  border: 0,
  background: 'transparent',
  color: 'var(--text-3)',
  cursor: 'pointer',
  textAlign: 'left',
  transition: 'background 130ms ease, color 130ms ease',
  _hover: { background: 'var(--surface-2)', color: 'var(--text-2)' },
});

const countClass = css({
  fontVariantNumeric: 'tabular-nums',
});
