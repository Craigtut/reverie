import {
  ArrowDown,
  ArrowElbowDownLeft,
  ArrowLeft,
  ArrowRight,
  ArrowUp,
  CaretDoubleDown,
  Keyboard,
} from '@phosphor-icons/react';
import type { ReactNode } from 'react';

import type { SelectionAction, TouchSelection } from '../../terminal/interaction/touchInteraction';
import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';

// Terminal shortcuts stay available even with the keyboard closed. Ctrl
// is held for the next key, the way a phone's shift key works. The last key
// shows or hides the keyboard. Taps never move focus off the terminal's input,
// so the keyboard stays up while you use the bar.
export function TerminalKeyBar({
  selection,
  onSelectionAction,
  ctrl,
  keyboardOpen,
  onKey,
  onCtrl,
  onKeyboard,
}: {
  selection: TouchSelection | null;
  onSelectionAction: (action: SelectionAction) => void;
  ctrl: boolean;
  keyboardOpen: boolean;
  onKey: (key: string) => void;
  onCtrl: () => void;
  onKeyboard: () => void;
}) {
  return (
    <div
      className={barClass}
      role="toolbar"
      aria-label="Terminal keys"
      data-testid="terminal-key-bar"
      // Keep focus (and so the soft keyboard) on the terminal's input.
      onMouseDown={event => event.preventDefault()}
    >
      {selection ? (
        <>
          <Key label="Copy" onPress={() => onSelectionAction('copy')} />
          {selection.href && (
            <>
              <Key label="Open" onPress={() => onSelectionAction('open')} />
              <Key label="Copy link" onPress={() => onSelectionAction('copyLink')} />
            </>
          )}
          <span className={spacerClass} />
          <Key label="Done" onPress={() => onSelectionAction('dismiss')} />
        </>
      ) : (
        <>
          <div className={keyStrip}>
            <Key label="Escape" onPress={() => onKey('Escape')}>
              <Typography as="span" variant="caption" tone="inherit">
                esc
              </Typography>
            </Key>
            <Key label="Tab" onPress={() => onKey('Tab')}>
              <Typography as="span" variant="caption" tone="inherit">
                tab
              </Typography>
            </Key>
            <Key label="Control" pressed={ctrl} onPress={onCtrl}>
              <Typography as="span" variant="caption" tone="inherit">
                ctrl
              </Typography>
            </Key>
            <Key label="Left" onPress={() => onKey('ArrowLeft')}>
              <ArrowLeft size={16} />
            </Key>
            <Key label="Up" onPress={() => onKey('ArrowUp')}>
              <ArrowUp size={16} />
            </Key>
            <Key label="Down" onPress={() => onKey('ArrowDown')}>
              <ArrowDown size={16} />
            </Key>
            <Key label="Right" onPress={() => onKey('ArrowRight')}>
              <ArrowRight size={16} />
            </Key>
          </div>
          <Key label="Enter" onPress={() => onKey('Enter')}>
            <ArrowElbowDownLeft size={19} weight="bold" />
          </Key>
          <Key label={keyboardOpen ? 'Hide keyboard' : 'Show keyboard'} onPress={onKeyboard}>
            {keyboardOpen ? <CaretDoubleDown size={18} /> : <Keyboard size={18} />}
          </Key>
        </>
      )}
    </div>
  );
}

function Key({
  label,
  pressed,
  onPress,
  children,
}: {
  label: string;
  pressed?: boolean;
  onPress: () => void;
  children?: ReactNode;
}) {
  return (
    <button
      type="button"
      className={keyClass}
      aria-label={label}
      aria-pressed={pressed}
      tabIndex={-1}
      onClick={onPress}
    >
      {children ?? (
        <Typography as="span" variant="caption" tone="inherit">
          {label}
        </Typography>
      )}
    </button>
  );
}

const barClass = css({
  flexShrink: 0,
  display: 'flex',
  alignItems: 'center',
  gap: '5px',
  padding: '6px 8px',
  '@media (max-width: 410px)': { paddingInline: '2px', gap: '2px' },
  overflowX: 'auto',
  scrollbarWidth: 'none',
  '&::-webkit-scrollbar': { display: 'none' },
  borderTop: '1px solid var(--line-faint)',
  background: 'color-mix(in srgb, var(--surface-1) 92%, transparent)',
});
const keyStrip = css({
  flex: 1,
  minWidth: 0,
  display: 'flex',
  gap: '5px',
  '@media (max-width: 454px)': {
    gap: '2px',
    '& > button': { flex: '1 1 44px', minWidth: '34px', paddingInline: '2px' },
  },
  overflowX: 'auto',
  scrollbarWidth: 'none',
  '&::-webkit-scrollbar': { display: 'none' },
});
const keyClass = css({
  flexShrink: 0,
  minWidth: '44px',
  height: '44px',
  whiteSpace: 'nowrap',
  padding: '0 8px',
  '@media (max-width: 410px)': { paddingInline: '4px' },
  display: 'grid',
  placeItems: 'center',
  borderRadius: '10px',
  border: '1px solid var(--line)',
  background: 'var(--surface-2)',
  color: 'var(--text-2)',
  cursor: 'pointer',
  fontFamily: 'ui-monospace, SFMono-Regular, Menlo, monospace',
  _active: { background: 'var(--surface-3)', color: 'var(--text)' },
  '&[aria-pressed="true"]': {
    background: 'var(--text)',
    borderColor: 'var(--text)',
    color: 'var(--bg)',
  },
});
const spacerClass = css({ flex: 1, minWidth: '6px' });
