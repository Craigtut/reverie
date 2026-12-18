import { useState, type ReactNode } from 'react';
import { listClass as surface } from '../viewer/chrome';
import { CaretRight, Tray } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import { groupNowRunsByProject, type NowProjectGroup, type NowRun } from '../../domain';
import { Typography } from '../primitives/Typography';
import { caretIconClass } from './navStyles';
import { NavReveal } from './navMotion';

export type RecentListKind = 'now' | 'earlier';

// One machine's Recent sessions: what is in play, grouped by project, with a
// collapsed "Earlier" list of what went dormant in the past week. A project with
// one topic in the list gets a single "project / topic" heading; a project with
// several gets the project heading once and a quieter line per topic, so the
// same project never repeats down the list. Rows come from the caller, so local
// and paired-device sessions share this layout.
export function RecentList<S extends { id: string }>({
  runs,
  earlierRuns,
  generalLabel,
  renderRow,
  emptyHint,
  fullWidth = false,
}: {
  runs: NowRun<S>[];
  earlierRuns: NowRun<S>[];
  generalLabel: string;
  renderRow: (session: S, list: RecentListKind) => ReactNode;
  // Shown when nothing on this machine is in play (and there is no Earlier).
  emptyHint?: ReactNode;
  fullWidth?: boolean;
}) {
  const [earlierOpen, setEarlierOpen] = useState(false);
  const earlierCount = earlierRuns.reduce((sum, run) => sum + run.sessions.length, 0);
  return (
    <div className={listClass} data-wide={fullWidth || undefined}>
      {runs.length === 0 && earlierCount === 0 ? emptyHint : null}
      <Groups
        fullWidth={fullWidth}
        groups={groupNowRunsByProject(runs)}
        generalLabel={generalLabel}
        render={session => renderRow(session, 'now')}
      />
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
              Earlier
            </Typography>
            <Typography as="span" variant="caption" tone="ghost" className={countClass}>
              {earlierCount}
            </Typography>
          </button>
          <NavReveal open={earlierOpen}>
            <Groups
              fullWidth={fullWidth}
              groups={groupNowRunsByProject(earlierRuns)}
              generalLabel={generalLabel}
              render={session => renderRow(session, 'earlier')}
            />
          </NavReveal>
        </>
      ) : null}
    </div>
  );
}

function Groups<S extends { id: string }>({
  groups,
  generalLabel,
  render,
  fullWidth,
}: {
  groups: NowProjectGroup<S>[];
  generalLabel: string;
  render: (session: S) => ReactNode;
  fullWidth: boolean;
}) {
  function rows(run: NowRun<S>) {
    return fullWidth ? (
      <div className={surface}>{run.sessions.map(render)}</div>
    ) : (
      run.sessions.map(render)
    );
  }
  return groups.map(group => {
    const name = group.projectName ?? generalLabel;
    const single = group.runs.length === 1 ? group.runs[0] : null;
    const heading = single?.topicTitle ? `${name} / ${single.topicTitle}` : name;
    return (
      <div className={groupClass} key={group.key}>
        <Label text={heading} wide={fullWidth} general={group.projectName == null} />
        {single
          ? rows(single)
          : group.runs.map(run => (
              <div className={topicClass} key={run.key}>
                {run.topicTitle ? <Label text={run.topicTitle} wide={fullWidth} topic /> : null}
                {rows(run)}
              </div>
            ))}
      </div>
    );
  });
}

function Label({
  text,
  topic = false,
  wide,
  general,
}: {
  text: string;
  topic?: boolean;
  wide: boolean;
  general?: boolean;
}) {
  if (wide)
    return (
      <Typography variant="caption" tone="muted" className={headingClass}>
        {general && <Tray size={18} />}
        {text}
      </Typography>
    );

  return (
    <Typography
      as="span"
      variant="tiny"
      tone={topic ? 'ghost' : 'faint'}
      className={topic ? topicLabelClass : labelClass}
      title={text}
      data-testid="now-run-label"
    >
      {text}
    </Typography>
  );
}

const headingClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  paddingInline: '4px',
  overflowWrap: 'anywhere',
});
const listClass = css({
  '&[data-wide]': { gap: '12px' },
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
});

const groupClass = css({
  '[data-wide] &': { gap: '8px' },
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
  // A little air between groups so each heading reads as the start of its rows,
  // not a trailing caption of the group above.
  '& + &': { marginTop: '6px' },
});

const topicClass = css({
  '[data-wide] &': { gap: '8px' },
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
});

// Indented to sit over the row titles (past the agent glyph's column), so the
// label reads as context for the rows rather than a row of its own.
const labelClass = css({
  display: 'block',
  padding: '5px 8px 1px 12px',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  userSelect: 'none',
});

// A topic under a multi-topic project: one step further in and quieter, so the
// project heading above stays the anchor. Its text starts on the agent-glyph
// column of the rows below (a row's 6px pad + 20px empty caret column).
const topicLabelClass = css({
  display: 'block',
  padding: '3px 8px 0 26px',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  userSelect: 'none',
});

const earlierToggleClass = css({
  '[data-touch-ui] &': { minHeight: '48px' },
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  width: '100%',
  marginTop: '6px',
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
