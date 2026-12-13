import type { MouseEvent } from 'react';
import { Archive, BookmarkSimple, Check } from '@phosphor-icons/react';

import { css, cx } from '../../styled-system/css';
import { agentTabLabel } from '../../domain';
import type { CellSessionState, ShellSession } from '../../domain';
import { AgentGlyph, StateCell } from '../glyphs';
import { Typography } from '../primitives/Typography';
import { InlineRename } from './InlineRename';
import {
  rowAccentClass,
  rowActionClass,
  rowDangerActionClass,
  rowLabelClass,
  rowMetaClass,
  rowPrimaryClass,
  rowShellClass,
  rowTrailingCapClass,
  rowTrailingClass,
} from './navStyles';
import { RowAccent } from './navMotion';

// A single session nested under a focus (or directly under General), or one of
// the sidebar's Now rows. The row body opens the session; the live StateCell
// sits in the trailing slot and crossfades to the row's action on hover: archive
// in the tree, "done for now" in Now. A dormant session shows its age ("3d")
// in place of the cell, since a resting dot says nothing a timestamp doesn't. An accent lights the left
// gutter when this is the session on stage. Double-clicking the label (or
// right-click -> Rename) swaps the label for an inline editor.
export function SessionRow({
  session,
  statusTitle,
  readOnly = false,
  active,
  cellState,
  followUp,
  age = null,
  renaming,
  testId = 'nav-session-row',
  onOpen,
  onClose,
  onSetAside,
  onStartRename,
  onCommitRename,
  onCancelRename,
  onContextMenu,
}: {
  session: Pick<ShellSession, 'title' | 'customTitle' | 'agentKind' | 'id'>;
  statusTitle?: string;
  readOnly?: boolean;
  active: boolean;
  cellState: CellSessionState;
  // Whether the user has flagged this session for follow-up: shows a quiet
  // bookmark in the trailing slot so a held session is recognizable while
  // scanning the flat nav tree (where rows are not grouped into rails).
  followUp: boolean;
  // How long since the session's last turn ("3d"), shown in place of the state
  // cell for a dormant row. Null keeps the cell.
  age?: string | null;
  renaming: boolean;
  testId?: string;
  onOpen: () => void;
  onClose: (event: MouseEvent<HTMLElement>) => void;
  // When given, the hover action is "done for now" instead of archive (the Now
  // rows). Archive stays in the right-click menu either way.
  onSetAside?: (event: MouseEvent<HTMLElement>) => void;
  onStartRename: () => void;
  onCommitRename: (value: string) => void;
  onCancelRename: () => void;
  onContextMenu: (event: MouseEvent<HTMLElement>) => void;
}) {
  const label = agentTabLabel(session);
  return (
    // The whole row is the rename target: double-clicking anywhere on it (a
    // session has no caret to collide with) starts the inline edit, which is more
    // forgiving than aiming at the text. Right-click opens the context menu.
    // biome-ignore lint/a11y/noStaticElementInteractions: double-click renames and right-click opens the menu; the row's real targets are its inner buttons
    <div
      className={cx(rowShellClass, active && sessionShellRevealedClass)}
      data-active={active ? 'true' : 'false'}
      onContextMenu={readOnly ? undefined : onContextMenu}
      onDoubleClick={readOnly || renaming ? undefined : onStartRename}
    >
      {active ? <RowAccent className={rowAccentClass} /> : null}
      {renaming ? (
        <div className={cx(rowPrimaryClass, sessionPrimaryClass)} data-rank="session">
          <AgentGlyph kind={session.agentKind} state={cellState} />
          {/* The ghost label reserves the row's resting height (one or two lines)
              so starting a rename never collapses an on-stage, two-line row; the
              single-line field floats centered over it. */}
          <span className={renameSlotClass}>
            <span
              className={cx(active ? sessionLabelRevealedClass : rowLabelClass, renameGhostClass)}
              aria-hidden="true"
            >
              {label || ' '}
            </span>
            <InlineRename
              initialValue={label}
              ariaLabel={`Rename ${label}`}
              onCommit={onCommitRename}
              onCancel={onCancelRename}
              fill
            />
          </span>
        </div>
      ) : (
        <button
          className={cx(rowPrimaryClass, sessionPrimaryClass)}
          data-rank="session"
          type="button"
          onClick={onOpen}
          title={statusTitle}
          aria-current={active ? 'page' : undefined}
          data-testid={testId}
          data-session-id={session.id}
          data-session-state={cellState}
        >
          <AgentGlyph kind={session.agentKind} state={cellState} />
          <Typography
            as="span"
            variant="smallBody"
            tone="inherit"
            className={active ? sessionLabelRevealedClass : rowLabelClass}
          >
            {label}
          </Typography>
        </button>
      )}
      {renaming ? null : (
        <div className={rowTrailingClass}>
          {followUp ? (
            <BookmarkSimple
              size={12}
              weight="fill"
              className={followUpMarkClass}
              aria-label="Following up"
            />
          ) : null}
          <span className={rowTrailingCapClass}>
            {age ? (
              <Typography
                as="span"
                variant="caption"
                tone="ghost"
                className={rowMetaClass}
                data-row-meta={readOnly ? undefined : 'true'}
                data-testid="nav-session-age"
                title="Since its last turn"
              >
                {age}
              </Typography>
            ) : (
              <span className={cellWrapClass} data-row-meta="true">
                <StateCell state={cellState} size={24} />
              </span>
            )}
            {readOnly ? null : onSetAside ? (
              <button
                className={rowActionClass}
                type="button"
                onClick={onSetAside}
                title={`Done for now with ${label}`}
                data-testid="nav-session-set-aside-button"
                data-row-action="true"
              >
                <Check size={14} weight="bold" />
              </button>
            ) : (
              <button
                className={rowDangerActionClass}
                type="button"
                onClick={onClose}
                title={`Close ${label}`}
                data-testid="nav-session-close-button"
                data-row-action="true"
              >
                <Archive size={14} />
              </button>
            )}
          </span>
        </div>
      )}
    </div>
  );
}

// Sessions have no caret, but keep its 20px column empty (in place of the
// primary's 4px pad), so the agent glyph sits centered under the topic's dot
// (see rowCaretButtonClass in navStyles).
const sessionPrimaryClass = css({
  paddingLeft: '20px',
});

// The follow-up bookmark in the trailing slot: a quiet monochrome marker that
// stays put while the state cell / close action crossfade on hover beside it.
const followUpMarkClass = css({
  flexShrink: 0,
  display: 'inline-flex',
  alignItems: 'center',
  color: 'var(--text-3)',
});

// The session on stage reveals its full title in the rail: instead of a single
// truncated line it wraps and clamps to two lines, so a long name is legible in
// place without a hover tooltip. Every other row stays single-line (rowLabelClass).
const sessionLabelRevealedClass = css({
  flex: 1,
  minWidth: 0,
  lineClamp: 2,
  userSelect: 'none',
});

// The revealed row is taller (two lines); a little vertical padding keeps the
// title off the active background's rounded edges.
const sessionShellRevealedClass = css({
  paddingTop: '4px',
  paddingBottom: '4px',
});

// The live cell shares the trailing slot with the close action and crossfades
// out as the action fades in (the shell hover rule toggles [data-row-meta]).
const cellWrapClass = css({
  display: 'grid',
  placeItems: 'center',
  transition: 'opacity 120ms ease',
});

// The rename field's slot: a relative box the floating input centers in. It takes
// its height from the ghost label inside it, so the row keeps its resting height.
const renameSlotClass = css({
  position: 'relative',
  flex: 1,
  minWidth: 0,
  display: 'flex',
  alignItems: 'center',
});

// The height-reserving stand-in for the label while editing: laid out like the
// real label (so it wraps to the same one or two lines) but invisible and inert.
const renameGhostClass = css({
  visibility: 'hidden',
  pointerEvents: 'none',
});
