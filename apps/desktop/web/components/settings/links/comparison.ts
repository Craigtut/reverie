import { useEffect, useRef } from 'react';
import type { Display, Panel } from './controller';

// Asking for the comparison number again after a failed status check, per attempt.
const TRIES = 3;

// Once the other device claims the invitation, fetches the number to compare,
// so neither screen needs a step between the invitation and the number. A
// failed status check drops the number, so this asks again a few times at most.
// Returns whether it gave up, so the screen can offer a manual retry.
export function useComparison(panel: Panel, view: Display) {
  const { pending, busy, unavailable } = view;
  const operation = pending?.operation;
  const waiting = pending?.phase === 'reviewing' && !pending.review;
  const tries = useRef({ operation: '', count: 0 });
  useEffect(() => {
    if (!operation || !waiting || busy || unavailable) return;
    if (tries.current.operation !== operation) tries.current = { operation, count: 0 };
    if (tries.current.count >= TRIES) return;
    tries.current.count += 1;
    void panel.run({ action: 'review', operation });
  }, [operation, waiting, busy, unavailable, panel]);
  return waiting && !busy && tries.current.operation === operation && tries.current.count >= TRIES;
}

// The six digits as both screens show them: "346 044".
export function groupNumber(number: string) {
  return `${number.slice(0, 3)} ${number.slice(3)}`;
}
