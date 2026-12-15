import { useRef, type PointerEvent } from 'react';

const HOLD_MS = 450;
const SLOP_PX = 10;

// Press and hold for touch: the touch equivalent of a right-click. Fires once
// the finger has stayed put for HOLD_MS, then swallows the click that follows
// the lift so the row doesn't also open. Mouse and pen are ignored: they have
// a real context menu. iOS never sends contextmenu for a long press, so this
// is the only way to reach the menu there.
export function useLongPress(onHold: (point: { x: number; y: number }) => void) {
  const timer = useRef<number | null>(null);
  const start = useRef({ x: 0, y: 0 });
  const fired = useRef(false);

  const cancel = () => {
    if (timer.current != null) window.clearTimeout(timer.current);
    timer.current = null;
  };

  return {
    onPointerDown(event: PointerEvent<HTMLElement>) {
      if (event.pointerType !== 'touch') return;
      fired.current = false;
      start.current = { x: event.clientX, y: event.clientY };
      cancel();
      const point = { x: event.clientX, y: event.clientY };
      timer.current = window.setTimeout(() => {
        timer.current = null;
        fired.current = true;
        onHold(point);
      }, HOLD_MS);
    },
    onPointerMove(event: PointerEvent<HTMLElement>) {
      if (timer.current == null) return;
      const dx = event.clientX - start.current.x;
      const dy = event.clientY - start.current.y;
      if (dx * dx + dy * dy > SLOP_PX * SLOP_PX) cancel();
    },
    onPointerUp: cancel,
    onPointerCancel: cancel,
    onClickCapture(event: React.MouseEvent<HTMLElement>) {
      if (!fired.current) return;
      fired.current = false;
      event.preventDefault();
      event.stopPropagation();
    },
    // Android sends its own contextmenu for a long press; the hold already
    // opened the menu, so drop the duplicate.
    onContextMenuCapture(event: React.MouseEvent<HTMLElement>) {
      if (!fired.current) return;
      event.preventDefault();
      event.stopPropagation();
    },
  };
}
