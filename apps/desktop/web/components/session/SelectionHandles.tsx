import { useRef } from 'react';
import { css } from '../../styled-system/css';
import type { SelectionEnd, TouchSelection } from '../../terminal/interaction/touchInteraction';

type Point = { clientX: number; clientY: number };

export function SelectionHandles({
  selection,
  move,
}: {
  selection: TouchSelection;
  move: (side: SelectionEnd, point: Point) => void;
}) {
  const offset = useRef<Point | null>(null);
  return (
    <div className={layer} aria-hidden="true">
      {(['start', 'end'] as const).map(side => {
        const endpoint = selection[side];
        if (!endpoint) return null;
        const { x, y } = endpoint;
        const start = side === 'start';
        return (
          <button
            type="button"
            tabIndex={-1}
            key={side}
            data-side={side}
            data-testid={`selection-${side}`}
            className={handle}
            style={{
              left: x,
              top: y,
              transform: start ? 'translate(-50%, -75%)' : 'translate(-50%, -25%)',
            }}
            onPointerDown={event => {
              event.preventDefault();
              if (!event.isPrimary) return;
              event.currentTarget.setPointerCapture(event.pointerId);
              const rect = event.currentTarget.parentElement?.getBoundingClientRect();
              if (!rect) return;
              // Preserve the finger's offset from the stem and aim just inside
              // the inclusive cell, even if the grab starts on the knob.
              offset.current = {
                clientX: rect.left + x - event.clientX + (start ? 2 : -2),
                clientY: rect.top + y - event.clientY + (start ? 4 : -4),
              };
            }}
            onPointerMove={event => {
              if (!offset.current || !event.currentTarget.hasPointerCapture(event.pointerId))
                return;
              move(side, {
                clientX: event.clientX + offset.current.clientX,
                clientY: event.clientY + offset.current.clientY,
              });
            }}
            onLostPointerCapture={() => {
              offset.current = null;
            }}
            onContextMenu={event => event.preventDefault()}
          >
            <span className={knob} />
          </button>
        );
      })}
    </div>
  );
}

const layer = css({
  position: 'absolute',
  inset: 0,
  zIndex: 5,
  pointerEvents: 'none',
  overflow: 'hidden',
});
const handle = css({
  position: 'absolute',
  background: 'transparent',
  border: 0,
  padding: 0,
  width: '44px',
  height: '44px',
  display: 'grid',
  placeItems: 'center',
  pointerEvents: 'auto',
  touchAction: 'none',
  userSelect: 'none',
  WebkitTouchCallout: 'none',
  _before: {
    content: '""',
    position: 'absolute',
    width: '2px',
    height: '10px',
    left: '21px',
    background: 'var(--text)',
  },
  '&[data-side="start"]::before': { top: '26px' },
  '&[data-side="end"]::before': { bottom: '26px' },
});
const knob = css({
  width: '15px',
  height: '15px',
  borderRadius: '50%',
  background: 'var(--text)',
  border: '1px solid var(--bg)',
  boxShadow: '0 1px 4px rgba(0,0,0,.25)',
});
