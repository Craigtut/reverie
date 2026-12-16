import { useBackLayer } from '../../hooks/useViewerBack';
import { useEffect, useRef, useState, type PointerEvent, type ReactNode } from 'react';

import { css } from '../../styled-system/css';
import { useLongPress } from '../../hooks/useLongPress';
import { Typography } from '../primitives/Typography';

export interface SwipeAction {
  id: string;
  label: string;
  icon: ReactNode;
  danger?: boolean;
  onSelect: () => void;
}

const ACTION_WIDTH = 76;
const LOCK_PX = 8;

// Only one row stays open at a time: opening one closes the last.
let closeOpenRow: (() => void) | null = null;

// A row's touch gestures, owned in one place: swipe left to reveal its common
// actions, press and hold for its full menu. A vertical drag is left to the
// page so lists still scroll. Mouse and pen pass straight through.
export function SwipeRow({
  actions,
  onHold,
  children,
}: {
  actions: SwipeAction[];
  onHold?: (point: { x: number; y: number }) => void;
  children: ReactNode;
}) {
  const contentRef = useRef<HTMLDivElement | null>(null);
  const actionsRef = useRef<HTMLDivElement | null>(null);
  const drag = useRef<{ x: number; y: number; base: number; mode: 'idle' | 'swipe' | 'scroll' }>({
    x: 0,
    y: 0,
    base: 0,
    mode: 'idle',
  });
  const offset = useRef(0);
  const swallowClick = useRef(false);
  const hold = useLongPress(point => onHold?.(point));
  const width = actions.length * ACTION_WIDTH;
  const [revealed, setRevealed] = useState(false);

  function place(x: number, animate: boolean) {
    offset.current = x;
    const el = contentRef.current;
    if (!el) return;
    el.style.transition = animate ? 'transform 220ms cubic-bezier(0.22, 1, 0.36, 1)' : 'none';
    el.style.transform = x ? `translateX(${x}px)` : '';
    // Opaque only while moved, so a row at rest keeps its panel's background
    // and the actions stay hidden behind it.
    el.style.background = x ? 'var(--bg)' : '';
    if (actionsRef.current) actionsRef.current.style.visibility = x ? 'visible' : 'hidden';
  }
  // Stable, so the one-open-row register can recognise it. It only touches refs.
  const [close] = useState(
    () =>
      function close() {
        setRevealed(false);
        place(0, true);
        if (closeOpenRow === close) closeOpenRow = null;
      },
  );
  useBackLayer(revealed ? close : null);
  useEffect(
    () => () => {
      if (closeOpenRow === close) closeOpenRow = null;
    },
    [close],
  );

  function onPointerDown(event: PointerEvent<HTMLDivElement>) {
    if (event.pointerType !== 'touch') return;
    hold.onPointerDown(event);
    if (actions.length === 0) return;
    drag.current = { x: event.clientX, y: event.clientY, base: offset.current, mode: 'idle' };
  }
  function onPointerMove(event: PointerEvent<HTMLDivElement>) {
    hold.onPointerMove(event);
    const d = drag.current;
    if (event.pointerType !== 'touch' || d.mode === 'scroll' || actions.length === 0) return;
    const dx = event.clientX - d.x;
    const dy = event.clientY - d.y;
    if (d.mode === 'idle') {
      if (Math.abs(dy) > LOCK_PX && Math.abs(dy) > Math.abs(dx)) {
        d.mode = 'scroll';
        return;
      }
      if (Math.abs(dx) <= LOCK_PX) return;
      d.mode = 'swipe';
      hold.onPointerCancel();
      event.currentTarget.setPointerCapture(event.pointerId);
      if (closeOpenRow && closeOpenRow !== close) closeOpenRow();
    }
    // Rubber-band past the actions, never right of rest.
    let x = Math.min(0, d.base + dx);
    if (x < -width) x = -width - (-width - x) * 0.25;
    place(x, false);
  }
  function onPointerUp(event: PointerEvent<HTMLDivElement>) {
    hold.onPointerUp();
    if (drag.current.mode !== 'swipe') return;
    drag.current.mode = 'idle';
    swallowClick.current = true;
    event.currentTarget.releasePointerCapture?.(event.pointerId);
    if (offset.current < -width / 2) {
      place(-width, true);
      setRevealed(true);
      closeOpenRow = close;
    } else close();
  }

  return (
    <div className={rootClass}>
      <div ref={actionsRef} className={actionsClass} style={{ width, visibility: 'hidden' }}>
        {actions.map(action => (
          <button
            key={action.id}
            type="button"
            className={actionClass}
            data-danger={action.danger || undefined}
            tabIndex={-1}
            onClick={() => {
              close();
              action.onSelect();
            }}
          >
            {action.icon}
            <Typography as="span" variant="tiny" tone="inherit">
              {action.label}
            </Typography>
          </button>
        ))}
      </div>
      <div
        ref={contentRef}
        className={contentClass}
        onPointerDown={onPointerDown}
        onPointerMove={onPointerMove}
        onPointerUp={onPointerUp}
        onPointerCancel={event => {
          hold.onPointerCancel();
          if (drag.current.mode === 'swipe') onPointerUp(event);
        }}
        onClickCapture={event => {
          hold.onClickCapture(event);
          // A tap on an open row closes it instead of opening the session.
          if (swallowClick.current || offset.current !== 0) {
            swallowClick.current = false;
            event.preventDefault();
            event.stopPropagation();
            if (offset.current !== 0) close();
          }
        }}
        onContextMenuCapture={hold.onContextMenuCapture}
      >
        {children}
      </div>
    </div>
  );
}

const rootClass = css({
  position: 'relative',
  overflow: 'hidden',
  borderRadius: 'var(--swipe-radius, 9px)',
});
const actionsClass = css({
  position: 'absolute',
  top: 0,
  right: 0,
  bottom: 0,
  display: 'flex',
});
const actionClass = css({
  flex: 1,
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  gap: '3px',
  border: 0,
  color: 'var(--text)',
  background: 'var(--surface-3)',
  cursor: 'pointer',
  '&[data-danger]': { background: 'color-mix(in srgb, var(--bad) 70%, var(--surface-2))' },
  '& svg': { width: '18px', height: '18px' },
});
const contentClass = css({
  position: 'relative',
  // Horizontal moves reach the row; vertical ones still scroll the list.
  touchAction: 'pan-y',
  WebkitTouchCallout: 'none',
});
