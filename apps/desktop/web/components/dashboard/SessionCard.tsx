import type { MouseEvent, ReactNode } from 'react';
import { BookmarkSimple } from '@phosphor-icons/react';

import { css } from '../../styled-system/css';
import type { CellSessionState, DashboardStatus } from '../../domain';
import { AgentGlyph, StateCell } from '../glyphs';
import { InlineRename } from '../nav/InlineRename';
import { Typography } from '../primitives/Typography';

export interface SessionCardPermission {
  summary: string;
  actions: ReactNode;
}

// The dashboard's session card, as pure presentation. The local dashboard
// (SessionDashboardCard) and the viewer's remote Home derive these props from
// their own session models, so a session reads the same on every device.
//
// The session reads first: its title leads (with the agent glyph inline, so the
// wrapping title forms a clean column beside it) and the live StateCell anchors
// the top-right corner. Project · topic sits right beneath as the cross-project
// key. The only status text is what the rail and the cell can't say: a working
// session's live activity, a permission request, or what a finished session
// needs from you next.
export function SessionCard({
  sessionId,
  agentKind,
  context,
  contextDetail,
  title,
  cellState,
  tone,
  prominent = false,
  touch = false,
  followingUp,
  activityStatus,
  caption,
  permission,
  note,
  chip,
  renaming = false,
  onOpen,
  onContextMenu,
  onCommitRename,
  onCancelRename,
}: {
  sessionId: string;
  agentKind: string;
  // Where the session lives: the project (or topic), then the rest of the path.
  context: string;
  contextDetail?: string | null;
  title: string;
  cellState: CellSessionState;
  tone: DashboardStatus;
  // The "act now" tiers (errored / blocked) render heavier: wider columns, more
  // padding, and the home for the inline approve/deny actions.
  prominent?: boolean;
  touch?: boolean;
  followingUp: boolean;
  activityStatus?: string;
  caption?: string | null;
  permission?: SessionCardPermission | null;
  note?: { text: string; ask: boolean } | null;
  chip?: ReactNode;
  renaming?: boolean;
  onOpen: () => void;
  onContextMenu?: (event: MouseEvent<HTMLElement>) => void;
  onCommitRename?: (value: string) => void;
  onCancelRename?: () => void;
}) {
  const glyph = (
    <span className={eyebrowGlyphClass}>
      <AgentGlyph kind={agentKind} state={cellState} />
    </span>
  );
  // The card is a `role="button"` div rather than a native `<button>` so nested
  // controls (the connection chip, approval buttons) stay valid HTML with
  // unambiguous keyboard semantics.
  return (
    <div
      role="button"
      tabIndex={0}
      className={dashboardCardClass}
      data-touch={touch || undefined}
      data-tone={tone}
      data-prominent={prominent ? 'true' : undefined}
      data-activity-status={activityStatus ?? 'none'}
      data-testid="dashboard-session-card"
      data-session-id={sessionId}
      onClick={renaming ? undefined : onOpen}
      onContextMenu={onContextMenu}
      onKeyDown={event => {
        // While the inline editor is open it owns the keyboard (it stops its own
        // keys from bubbling); the card only opens on Enter/Space at rest.
        if (renaming || event.currentTarget !== event.target) return;
        if (event.key === 'Enter' || event.key === ' ') {
          event.preventDefault();
          onOpen();
        }
      }}
    >
      <div className={cardTopClass}>
        {touch && glyph}
        <div className={cardMainClass}>
          <div className={cardEyebrowClass} data-testid="dashboard-card-context">
            {!touch && glyph}
            <span className={metaContextClass}>
              <Typography as="span" variant="caption" tone="muted">
                {context}
              </Typography>
              {contextDetail ? (
                <Typography as="span" variant="caption" tone="faint">
                  {` · ${contextDetail}`}
                </Typography>
              ) : null}
            </span>
            {chip}
          </div>
          {renaming && onCommitRename && onCancelRename ? (
            <InlineRename
              initialValue={title}
              ariaLabel={`Rename ${title}`}
              onCommit={onCommitRename}
              onCancel={onCancelRename}
            />
          ) : (
            <Typography
              as="div"
              variant={touch ? 'bodyAlt' : 'smallBody'}
              tone="default"
              className={dashboardCardTitleClass}
            >
              {title}
            </Typography>
          )}
        </div>
        <div className={cardTrailingClass}>
          {followingUp ? (
            <BookmarkSimple
              size={14}
              weight="fill"
              className={cardFollowUpMarkClass}
              aria-label="Following up"
            />
          ) : null}
          <StateCell state={cellState} size={32} />
        </div>
      </div>

      {caption ? (
        <Typography as="div" variant="caption" tone="faint" className={dashboardCardStatusClass}>
          {caption}
        </Typography>
      ) : null}

      {permission ? (
        <div className={dashboardCardPermissionClass} data-testid="dashboard-card-permission">
          <Typography
            as="div"
            variant="caption"
            tone="warn"
            selectable
            className={permissionSummaryTextClass}
            style={{
              fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
            }}
            data-testid="dashboard-card-permission-summary"
          >
            {permission.summary}
          </Typography>
          {permission.actions}
        </div>
      ) : null}

      {note ? (
        <Typography
          as="div"
          variant="caption"
          tone={note.ask ? 'warn' : 'muted'}
          className={dashboardCardReentryClass}
          data-testid="dashboard-card-reentry"
        >
          {note.text}
        </Typography>
      ) : null}
    </div>
  );
}

const dashboardCardClass = css({
  '&[data-touch]': {
    background: 'var(--list-surface)',
    borderColor: 'var(--line-strong)',
    borderRadius: '16px',
    padding: '15px',
    '&[data-tone="attention"]': {
      borderColor: 'color-mix(in srgb, var(--warn) 48%, var(--line))',
    },
    _active: { background: 'var(--surface-hi)' },
  },
  position: 'relative',
  display: 'flex',
  flexDirection: 'column',
  gap: '10px',
  padding: '13px 14px',
  borderRadius: '14px',
  border: '1px solid var(--line)',
  background: 'color-mix(in srgb, var(--surface-1) 78%, transparent)',
  color: 'var(--text-2)',
  textAlign: 'left',
  cursor: 'pointer',
  overflow: 'hidden',
  transition:
    'border-color 140ms ease, transform 140ms cubic-bezier(0.22, 1, 0.36, 1), background 140ms ease',
  _hover: {
    borderColor: 'var(--line-strong)',
    transform: 'translateY(-1px)',
    background: 'color-mix(in srgb, var(--surface-2) 78%, transparent)',
    color: 'var(--text)',
  },
  '&[data-tone="attention"]': {
    borderColor: 'color-mix(in srgb, var(--warn) 35%, var(--line) 65%)',
  },
  // The act-now tiers read heavier: more padding and a warmer surface so they
  // sit above the quieter cards.
  '&[data-prominent="true"]:not([data-touch])': {
    gap: '12px',
    padding: '16px 17px',
    borderRadius: '15px',
    background: 'color-mix(in srgb, var(--surface-1) 88%, transparent)',
  },
  '&[data-prominent="true"][data-tone="attention"]:not([data-touch])': {
    background: 'color-mix(in srgb, var(--warn) 6%, var(--surface-1) 86%)',
  },
});

// The content stacks in a left column (context eyebrow, then the session title);
// the status cell anchors its own column on the far right, top-aligned with the
// eyebrow so it never crowds the text.
const cardTopClass = css({
  display: 'flex',
  alignItems: 'flex-start',
  gap: '10px',
});

// The trailing cluster: the follow-up bookmark (when flagged) sits just left of
// the live state cell, top-aligned with it. The bookmark is a quiet monochrome
// marker, not a status hue, so it never competes with the cell or the rail.
const cardTrailingClass = css({
  flexShrink: 0,
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
});

const cardFollowUpMarkClass = css({
  flexShrink: 0,
  color: 'var(--text-3)',
});

const cardMainClass = css({
  '[data-touch] &': { flexDirection: 'column-reverse' },
  flex: 1,
  minWidth: 0,
  display: 'flex',
  flexDirection: 'column',
  gap: '5px',
});

// The eyebrow row: the CLI glyph leads, then project · focus, then the (usually
// absent) connection chip. The glyph centers on the caption line.
const cardEyebrowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '7px',
});

const eyebrowGlyphClass = css({
  '[data-touch] &': { marginTop: '1px', '& > span': { width: '22px', height: '22px' } },
  flexShrink: 0,
  display: 'inline-flex',
});

// Layout only; size/weight/color come from the Typography variant + tone. The
// card is the full title's home: it wraps to as many lines as the title needs
// (the rail only ever truncates). overflowWrap keeps a pathologically long
// unbroken token from spilling the card.
const dashboardCardTitleClass = css({
  width: '100%',
  overflowWrap: 'anywhere',
});

// Project leads (muted); the topic trails in a fainter tone. One nowrap line that
// ellipsizes from the end so the project survives.
const metaContextClass = css({
  flex: 1,
  minWidth: 0,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
  '[data-touch] &': { whiteSpace: 'normal', overflowWrap: 'anywhere', lineClamp: 2 },
});

const dashboardCardStatusClass = css({
  width: '100%',
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
});

const dashboardCardPermissionClass = css({
  width: '100%',
  display: 'flex',
  flexDirection: 'column',
  gap: '8px',
  padding: '8px 9px',
  background: 'color-mix(in srgb, var(--warn) 10%, transparent)',
  border: '1px solid color-mix(in srgb, var(--warn) 28%, transparent)',
  borderRadius: '8px',
  overflow: 'hidden',
});

// The command/patch summary inside the permission box. Clamped to two lines so a
// longer command stays readable for the decision without unbounding the card.
const permissionSummaryTextClass = css({
  width: '100%',
  lineClamp: 2,
  overflow: 'hidden',
  overflowWrap: 'anywhere',
});

// The "what does this agent need from you next" line on a finished card. Clamped
// to two lines so a short question reads in full while a longer one stays bounded;
// the complete four-line catch-up lives in the re-entry header on open.
const dashboardCardReentryClass = css({
  width: '100%',
  lineClamp: 2,
  overflow: 'hidden',
});
