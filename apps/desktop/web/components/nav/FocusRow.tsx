import type { MouseEvent, ReactNode } from 'react';
import { CaretRight, Plus } from '@phosphor-icons/react';

import { css, cx } from '../../styled-system/css';
import type { SessionRollup, ShellFocus } from '../../domain';
import { liveHaloClass } from '../glyphs';
import { Typography } from '../primitives/Typography';
import { InlineRename } from './InlineRename';
import {
  caretIconClass,
  type LiveMarkState,
  liveMarkState,
  rowAccentClass,
  rowActionClass,
  rowAttentionBadgeClass,
  rowCaretButtonClass,
  rowLabelClass,
  rowMetaClass,
  rowPrimaryClass,
  rowReadyBadgeClass,
  rowShellClass,
  rowTrailingCapClass,
  rowTrailingClass,
} from './navStyles';
import { NavReveal, RowAccent } from './navMotion';

// A focus in the left nav, rendered as an accordion. The caret toggles its
// nested sessions; the row body opens the focus dashboard. The leading dot is the
// topic's rollup mark, matching the project folder and Home house: a steady amber
// while a session inside needs you, and once nothing does, a slow breathing green
// halo while an agent is still working, otherwise ambient. The trailing slot
// counts the demands (a warn "needs you" badge, a neutral "ready" badge) plus the
// total, all crossfading on hover to a plus that adds a session to this topic.
// When the focus is the active surface a short accent lights its left gutter,
// clear of the caret.
export function FocusRow({
  focus,
  rollup,
  active,
  expanded,
  renaming,
  onToggle,
  onOpen,
  onAddSession,
  onStartRename,
  onCommitRename,
  onCancelRename,
  onContextMenu,
  children,
}: {
  focus: ShellFocus;
  rollup: SessionRollup;
  active: boolean;
  expanded: boolean;
  renaming: boolean;
  onToggle: () => void;
  onOpen: () => void;
  onAddSession: (event: MouseEvent<HTMLElement>) => void;
  onStartRename: () => void;
  onCommitRename: (value: string) => void;
  onCancelRename: () => void;
  onContextMenu: (event: MouseEvent<HTMLElement>) => void;
  children: ReactNode;
}) {
  return (
    <div className={focusGroupClass} data-expanded={expanded ? 'true' : 'false'}>
      {/* biome-ignore lint/a11y/noStaticElementInteractions: right-click opens the nav context menu; the row's real targets are its inner buttons */}
      <div
        className={rowShellClass}
        data-row-kind="topic"
        data-active={active ? 'true' : 'false'}
        onContextMenu={onContextMenu}
      >
        {active ? <RowAccent className={rowAccentClass} /> : null}
        <button
          className={rowCaretButtonClass}
          type="button"
          onClick={onToggle}
          aria-expanded={expanded}
          title={expanded ? `Collapse ${focus.title}` : `Expand ${focus.title}`}
          data-testid="focus-toggle-button"
          data-row-caret="true"
          data-expanded={expanded ? 'true' : 'false'}
        >
          <span className={caretIconClass(expanded)}>
            <CaretRight size={10} weight="bold" />
          </span>
        </button>
        {renaming ? (
          <div className={rowPrimaryClass} data-rank="topic">
            <TopicDot live={rollup.active > 0} attention={rollup.attention} />
            <InlineRename
              initialValue={focus.title}
              ariaLabel={`Rename topic ${focus.title}`}
              onCommit={onCommitRename}
              onCancel={onCancelRename}
            />
          </div>
        ) : (
          <button
            className={rowPrimaryClass}
            data-rank="topic"
            type="button"
            onClick={onOpen}
            onDoubleClick={onStartRename}
            data-testid="nav-focus-open"
            data-focus-title={focus.title}
          >
            <TopicDot live={rollup.active > 0} attention={rollup.attention} />
            <Typography as="span" variant="smallBody" tone="inherit" className={rowLabelClass}>
              {focus.title}
            </Typography>
          </button>
        )}
        <div className={rowTrailingClass}>
          {rollup.attention > 0 ? (
            <Typography
              as="span"
              variant="caption"
              tone="warn"
              className={rowAttentionBadgeClass}
              data-row-meta="true"
              title={`${rollup.attention} need${rollup.attention === 1 ? 's' : ''} you`}
            >
              {rollup.attention}
            </Typography>
          ) : null}
          {rollup.finished > 0 ? (
            <Typography
              as="span"
              variant="caption"
              tone="muted"
              className={rowReadyBadgeClass}
              data-row-meta="true"
              title={`${rollup.finished} ready for you`}
            >
              {rollup.finished}
            </Typography>
          ) : null}
          <span className={rowTrailingCapClass} data-add-slot="">
            {!expanded && rollup.total ? (
              <Typography
                as="span"
                variant="caption"
                tone="ghost"
                className={rowMetaClass}
                data-row-meta="true"
                title={`${rollup.total} session${rollup.total === 1 ? '' : 's'}`}
              >
                {rollup.total}
              </Typography>
            ) : null}
            <button
              className={rowActionClass}
              type="button"
              onClick={onAddSession}
              title={`New session in ${focus.title}`}
              aria-label={`New session in ${focus.title}`}
              data-testid="focus-add-session-button"
              data-row-action="true"
            >
              <Plus size={13} weight="bold" />
            </button>
          </span>
        </div>
      </div>
      <NavReveal open={expanded} className={focusChildrenClass}>
        {children}
      </NavReveal>
    </div>
  );
}

const focusGroupClass = css({
  display: 'grid',
  // See ProjectGroup: a shrinkable single column so long titles truncate inside
  // the row rather than widening the track past the rail.
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
});

// No indent: a session's glyph already sits centered under the topic's dot
// through its empty caret column (see rowCaretButtonClass in navStyles).
const focusChildrenClass = css({
  // A little air after the last session, so an open topic reads as one group.
  // Inside the revealed body, so it grows and folds with the sessions and the
  // header itself never moves.
  paddingBottom: '6px',
  display: 'grid',
  gridTemplateColumns: 'minmax(0, 1fr)',
  gap: '1px',
});

// A topic's icon and rollup mark (also used by a paired device's topics).
export function TopicDot({ live, attention }: { live: boolean; attention: number }) {
  const state = liveMarkState(live, attention);
  return (
    <span
      className={cx(topicDotClass, liveHaloClass)}
      data-live={state === 'live' ? 'true' : undefined}
      style={topicDotStyle(state)}
      aria-hidden="true"
    />
  );
}

const topicDotClass = css({
  width: '6px',
  height: '6px',
  borderRadius: '50%',
  flexShrink: 0,
  transition: 'background 160ms ease, box-shadow 160ms ease',
});

function topicDotStyle(state: LiveMarkState): { background: string; boxShadow: string } {
  if (state === 'attention') {
    return { background: 'var(--warn)', boxShadow: '0 0 0 3px rgba(229,162,78,0.13)' };
  }
  if (state === 'live') {
    // Solid green, no ring: liveHaloClass's ::after owns the ring band while
    // live, including the static low point it settles to under reduced motion.
    return { background: 'var(--good)', boxShadow: 'none' };
  }
  return { background: 'var(--dot-ambient)', boxShadow: 'none' };
}
