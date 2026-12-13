import { AnimatePresence, motion, useReducedMotion } from 'motion/react';
import { type ReactNode, useEffect, useLayoutEffect, useRef, useState } from 'react';

// The left nav's motion vocabulary. Everything is short and front-loaded (a
// fast ease-out, done in about 200ms) so the rail feels quick, and the motion
// only says where the eye should go next. One-shot only: nothing here runs while
// the rail is idle, and per-frame work stays on transform, opacity and clip,
// except a group's height while it opens or closes.

// Snappy ease-out: most of the travel happens in the first third.
export const NAV_EASE = [0.22, 1, 0.36, 1] as const;
const NAV_EASE_CSS = 'cubic-bezier(0.22, 1, 0.36, 1)';

export function prefersReducedMotion(): boolean {
  return (
    typeof window !== 'undefined' &&
    typeof window.matchMedia === 'function' &&
    window.matchMedia('(prefers-reduced-motion: reduce)').matches
  );
}

// Fade rows in from a few pixels above, one after another, so a newly opened
// group reads top to bottom. The stagger is capped so a long group still lands
// within ~250ms; rows past the cap arrive with the last step.
export function cascadeRows(rows: Iterable<Element>, { lift = 4, step = 16, cap = 10 } = {}) {
  if (prefersReducedMotion()) return;
  let index = 0;
  for (const row of rows) {
    if (!(row instanceof HTMLElement) || typeof row.animate !== 'function') continue;
    row.animate(
      [
        { opacity: 0, transform: `translateY(${-lift}px)` },
        { opacity: 1, transform: 'none' },
      ],
      {
        duration: 200,
        delay: Math.min(index, cap) * step,
        easing: NAV_EASE_CSS,
        fill: 'backwards',
      },
    );
    index += 1;
  }
}

// A group's children (a project's topics, a topic's sessions, a device's
// projects). Opening grows the height while the rows cascade in; closing folds
// it away a little faster. Groups that are already open when the rail first
// renders appear as-is: only a change of `open` animates.
export function NavReveal({
  open,
  className,
  children,
  topic,
}: {
  open: boolean;
  className?: string;
  children: ReactNode;
  // Passed through as data-topic for the container's own styling.
  topic?: boolean;
}) {
  const reduce = useReducedMotion();
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
  }, []);
  return (
    <AnimatePresence initial={false}>
      {open ? (
        <RevealBody
          key="reveal"
          className={className}
          topic={topic}
          cascade={mounted.current}
          reduce={Boolean(reduce)}
        >
          {children}
        </RevealBody>
      ) : null}
    </AnimatePresence>
  );
}

function RevealBody({
  className,
  topic,
  cascade,
  reduce,
  children,
}: {
  className?: string;
  topic?: boolean;
  cascade: boolean;
  reduce: boolean;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement | null>(null);
  // Captured once: a group that was open at first render never cascades, even
  // when a later render would otherwise say it can.
  const [shouldCascade] = useState(cascade);
  useLayoutEffect(() => {
    if (!shouldCascade || !ref.current) return;
    // Every ranked row primary marks a row; animate its shell.
    const rows = [...ref.current.querySelectorAll('[data-rank]')]
      .map(primary => primary.parentElement)
      .filter((row): row is HTMLElement => row !== null);
    cascadeRows(rows);
  }, [shouldCascade]);
  // Clip only while the height is moving: at rest the group must not clip,
  // so dragged topics, focus rings and the live halo can overhang it.
  const clip = (on: boolean) => {
    if (ref.current) ref.current.style.overflow = on ? 'hidden' : '';
  };
  return (
    <motion.div
      ref={ref}
      className={className}
      data-topic={topic ? 'true' : undefined}
      initial={{ height: 0, opacity: 0 }}
      animate={{ height: 'auto', opacity: 1 }}
      exit={{ height: 0, opacity: 0 }}
      transition={
        reduce
          ? { duration: 0 }
          : {
              height: { duration: 0.22, ease: NAV_EASE },
              opacity: { duration: 0.16, ease: 'easeOut' },
            }
      }
      onAnimationStart={() => clip(true)}
      onAnimationComplete={() => clip(false)}
    >
      {children}
    </motion.div>
  );
}

// The selection accent: grows from its center when a row becomes active, so the
// eye lands on the newly selected row.
export function RowAccent({ className }: { className: string }) {
  const ref = useRef<HTMLSpanElement | null>(null);
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || prefersReducedMotion() || typeof el.animate !== 'function') return;
    el.animate(
      [
        { transform: 'scaleY(0.2)', opacity: 0 },
        { transform: 'scaleY(1)', opacity: 1 },
      ],
      { duration: 220, easing: NAV_EASE_CSS },
    );
  }, []);
  return <span ref={ref} className={className} aria-hidden="true" />;
}

// Slide a panel in from the side its tab sits on: +1 from the right, -1 from
// the left.
export function slidePanelIn(panel: HTMLElement | null, direction: 1 | -1) {
  if (!panel || prefersReducedMotion() || typeof panel.animate !== 'function') return;
  panel.animate(
    [
      { opacity: 0, transform: `translateX(${direction * 12}px)` },
      { opacity: 1, transform: 'none' },
    ],
    { duration: 200, easing: NAV_EASE_CSS },
  );
}

// Unfold a context menu from the point that opened it: a clip that grows from
// the cursor's corner toward the opposite one, a slight scale from the same
// origin, then the items fading in just behind the wipe. `originX/Y` are the
// cursor's offset inside the menu (a menu flipped near a screen edge unfolds
// from its far corner).
export function unfoldMenu(menu: HTMLElement, originX: number, originY: number) {
  if (prefersReducedMotion() || typeof menu.animate !== 'function') return;
  const { width, height } = menu.getBoundingClientRect();
  const x = Math.max(0, Math.min(originX, width));
  const y = Math.max(0, Math.min(originY, height));
  const closed = `inset(${y}px ${width - x}px ${height - y}px ${x}px round 12px)`;
  menu.animate(
    [
      {
        clipPath: closed,
        opacity: 0.4,
        transform: 'scale(0.96)',
        transformOrigin: `${x}px ${y}px`,
      },
      {
        clipPath: 'inset(0px 0px 0px 0px round 12px)',
        opacity: 1,
        transform: 'none',
        transformOrigin: `${x}px ${y}px`,
      },
    ],
    { duration: 220, easing: NAV_EASE_CSS },
  );
  const items = menu.querySelectorAll('[role="menuitem"]');
  // Order the items by distance from the origin, so the fade follows the wipe.
  const fromTop = y < height / 2;
  cascadeRows(fromTop ? items : [...items].reverse(), { lift: fromTop ? 3 : -3, step: 18, cap: 8 });
}
