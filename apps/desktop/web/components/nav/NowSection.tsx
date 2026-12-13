import { useState, type ReactNode } from 'react';
import { CaretRight } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import { nowRunLabel, type NowRun } from '../../domain';
import type { ShellSession } from '../../domain';
import { Typography } from '../primitives/Typography';
import { caretIconClass } from './navStyles';

import type { mixedNow, RemoteSelection } from '../../store/peerNavigation';
import { RemoteRow } from './DeviceProjects';

export interface LocalNow {
  runs: NowRun[];
  earlierRuns: NowRun[];
  generalLabel: string;
  renderRow: (session: ShellSession) => ReactNode;
  renderEarlierRow: (session: ShellSession) => ReactNode;
  lastTurn: (session: ShellSession) => number | null;
}

export function NowSection({
  runs,
  earlierRuns,
  generalLabel,
  renderRow,
  renderEarlierRow,
  mixed,
  open,
  showProjects,
  localName,
}: LocalNow & {
  mixed: ReturnType<typeof mixedNow> | null;
  open: (selection: RemoteSelection) => void;
  showProjects: () => void;
  localName: string;
}) {
  const [earlierOpen, setEarlierOpen] = useState(false);
  const earlierCount = earlierRuns.reduce((sum, run) => sum + run.sessions.length, 0);

  return (
    <section className={sectionClass} aria-label="Now" data-testid="now-section">
      {!(mixed ?? runs).length && (
        <div className={emptyClass}>
          <Typography variant="smallBody" tone="muted">
            No sessions in play
          </Typography>
          <button type="button" className={browseClass} onClick={showProjects}>
            <Typography variant="caption" tone="inherit">
              Browse projects
            </Typography>
          </button>
        </div>
      )}
      {mixed
        ? mixed.map(entry => (
            <div className={runClass} key={entry.key}>
              <Typography
                variant="tiny"
                tone="faint"
                className={runLabelClass}
                title={entry.label}
                data-testid="now-run-label"
              >
                {entry.label}
              </Typography>
              {entry.kind === 'local' ? (
                renderRow(entry.session)
              ) : (
                <RemoteRow
                  deviceId={entry.deviceId}
                  session={entry.session}
                  online
                  onOpen={() =>
                    open({
                      deviceId: entry.deviceId,
                      topicId: entry.session.topicId,
                      sessionId: entry.session.id,
                    })
                  }
                />
              )}
            </div>
          ))
        : runs.map(run => (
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
            <Typography as="span" variant="caption" tone="inherit" truncate>
              {mixed ? `Earlier on ${localName}` : 'Earlier'}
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

const emptyClass = css({ display: 'grid', justifyItems: 'center', gap: '8px', padding: '24px 0' });
const browseClass = css({
  cursor: 'pointer',
  padding: '4px 9px',
  borderRadius: '8px',
  background: 'var(--surface-2)',
  _hover: { background: 'var(--surface-3)' },
});
const sectionClass = css({
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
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
