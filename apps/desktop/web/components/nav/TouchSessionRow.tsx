import { BookmarkSimple } from '@phosphor-icons/react';
import type { MouseEvent } from 'react';
import type { CellSessionState } from '../../domain';
import { useDevice } from '../../services/device';
import { css } from '../../styled-system/css';
import { AgentGlyph, StateCell } from '../glyphs';
import { Typography } from '../primitives/Typography';
import { InlineRename } from './InlineRename';

const status: Record<CellSessionState, string> = {
  active: 'Working',
  attention: 'Needs input',
  error: 'Errored',
  finished: 'Ready for you',
  yourturn: 'Your turn',
  fresh: 'Not started',
  idle: 'Idle',
};

// A single full-width button, including the trailing status cell. Secondary
// actions belong to the enclosing swipe row and long-press sheet.
export function TouchSessionRow({
  id,
  title,
  agent,
  kind,
  state,
  permission,
  followingUp,
  renaming,
  onOpen,
  onContextMenu,
  onRename,
  onCancel,
}: {
  id: string;
  title: string;
  agent: string;
  kind: string;
  state: CellSessionState;
  permission: boolean;
  followingUp: boolean;
  renaming: boolean;
  onOpen: () => void;
  onContextMenu: (event: MouseEvent) => void;
  onRename: (title: string) => void;
  onCancel: () => void;
}) {
  const glyph = <AgentGlyph kind={kind} state={state} />;
  if (renaming)
    return (
      <div className={row}>
        {glyph}
        <InlineRename
          initialValue={title}
          ariaLabel={`Rename ${title}`}
          onCommit={onRename}
          onCancel={onCancel}
        />
      </div>
    );
  return (
    <button
      type="button"
      className={row}
      onClick={onOpen}
      onContextMenu={onContextMenu}
      data-testid="remote-session-row"
      data-session-id={id}
      data-session-state={state}
    >
      {glyph}
      <span className={text}>
        <Typography variant="bodyAlt" className={label}>
          {title}
        </Typography>
        <Typography variant="caption" tone="muted">
          {agent} ·{' '}
          {permission
            ? 'Needs permission'
            : followingUp && state === 'yourturn'
              ? 'Follow up'
              : status[state]}
        </Typography>
      </span>
      {followingUp && <BookmarkSimple size={16} weight="fill" aria-label="Following up" />}
      <StateCell state={state} size={30} />
    </button>
  );
}

const row = css({
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  padding: '12px 12px 12px 16px',
  textAlign: 'left',
  width: '100%',
  minHeight: '74px',
  cursor: 'pointer',
  background: 'transparent',
  '&:not([data-preview]):active': { background: 'var(--surface-hi)' },
  '&[data-preview]': { cursor: 'default' },
  '& > span:first-child': { width: '24px', height: '24px', flexShrink: 0, color: 'var(--text-2)' },
  '& > svg': { color: 'var(--text-2)', flexShrink: 0 },
});
const text = css({ flex: 1, minWidth: 0, display: 'grid', gap: '3px' });
const label = css({ lineClamp: 2, overflowWrap: 'anywhere' });

// Preview rows have no click, long-press, swipe or keyboard action.
export function PreviewRow({
  title,
  kind,
  detail,
  indicator,
}: {
  title: string;
  kind: string;
  detail: string;
  indicator: React.ReactNode;
}) {
  const { touch } = useDevice();
  return (
    <div className={touch ? row : desktopPreview} data-preview="">
      <AgentGlyph kind={kind} state="unknown" />
      <span className={touch ? text : desktopText}>
        <Typography
          variant={touch ? 'bodyAlt' : 'smallBody'}
          className={touch ? label : undefined}
          truncate={!touch}
          title={title}
        >
          {title}
        </Typography>
        <Typography
          variant="caption"
          tone="muted"
          className={touch ? label : undefined}
          truncate={!touch}
          title={detail}
        >
          {detail}
        </Typography>
      </span>
      {indicator}
    </div>
  );
}

const desktopPreview = css({
  display: 'flex',
  alignItems: 'center',
  gap: '8px',
  padding: '4px 10px',
  '& > svg, & > span:first-child': { flexShrink: 0, color: 'var(--text-3)' },
});
const desktopText = css({ flex: 1, minWidth: 0 });
