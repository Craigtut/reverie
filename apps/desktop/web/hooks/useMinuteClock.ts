import { useEffect, useState } from 'react';

// The wall clock, refreshed once a minute. For derivations that move with time
// alone (a session ageing out of the Now set, a row's "3h" age label) and so
// would otherwise only update on the next unrelated re-render. A minute is fine
// grained enough for labels that bottom out at minutes.
export function useMinuteClock(): number {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = window.setInterval(() => setNow(Date.now()), 60_000);
    return () => window.clearInterval(timer);
  }, []);
  return now;
}
