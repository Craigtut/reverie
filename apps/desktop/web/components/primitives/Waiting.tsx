import type { ReactNode } from 'react';
import { css } from '../../styled-system/css';
import { Typography } from './Typography';

// A waiting line with the shared racing ring.
export function Waiting({ children }: { children: ReactNode }) {
  return (
    <div className={waitingClass} role="status">
      <Spinner />
      <Typography variant="body" tone="muted">
        {children}
      </Typography>
    </div>
  );
}

const waitingClass = css({ display: 'flex', alignItems: 'center', gap: '12px' });
const spinnerClass = css({
  width: '18px',
  height: '18px',
  flex: 'none',
  animation: 'reverieSpin 0.8s linear infinite',
  '@media (prefers-reduced-motion: reduce)': { animation: 'none' },
});

export function Spinner() {
  return (
    <svg className={spinnerClass} viewBox="0 0 24 24" fill="none" aria-hidden="true">
      <circle cx="12" cy="12" r="9" stroke="var(--line-strong)" strokeWidth="2.5" />
      <path
        d="M12 3a9 9 0 0 1 9 9"
        stroke="var(--text-2)"
        strokeWidth="2.5"
        strokeLinecap="round"
      />
    </svg>
  );
}
