import type { ReactNode } from 'react';

import { css, cx } from '../../../styled-system/css';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../../primitives/buttons';
import { Typography } from '../../primitives/Typography';
import { GlassBackButton } from '../chrome';

// One full-screen step of pairing on a phone or tablet: the desktop dialog's
// phases as screens. It covers the tab bar and keeps clear of the safe areas
// itself, so it can open from first launch or from Settings. On a tablet the
// content keeps a phone-width column in the middle.
export function PairScreen({
  title,
  onBack,
  children,
  actions,
}: {
  title: string;
  onBack: () => void;
  children?: ReactNode;
  actions?: ReactNode;
}) {
  return (
    <section className={screenClass} aria-label={title}>
      <div className={columnClass}>
        <header className={headerClass}>
          <GlassBackButton label="Back" onBack={onBack} />
        </header>
        <Typography as="h1" variant="title2">
          {title}
        </Typography>
        {children}
        {actions ? <div className={actionsClass}>{actions}</div> : null}
      </div>
    </section>
  );
}

export const bigButton = cx(primaryComposerButtonClass, css({ height: '52px', width: '100%' }));
export const bigLineButton = cx(
  secondaryComposerButtonClass,
  css({ height: '52px', width: '100%' }),
);

// A waiting line with the shared racing ring.
export function Waiting({ children }: { children: ReactNode }) {
  return (
    <div className={waitingClass} role="status">
      <svg className={spinnerClass} viewBox="0 0 24 24" fill="none" aria-hidden="true">
        <circle cx="12" cy="12" r="9" stroke="var(--line-strong)" strokeWidth="2.5" />
        <path
          d="M12 3a9 9 0 0 1 9 9"
          stroke="var(--text-2)"
          strokeWidth="2.5"
          strokeLinecap="round"
        />
      </svg>
      <Typography variant="body" tone="muted">
        {children}
      </Typography>
    </div>
  );
}

const screenClass = css({
  position: 'fixed',
  inset: 0,
  zIndex: 50,
  overflowY: 'auto',
  overscrollBehavior: 'contain',
  background: 'var(--bg)',
  padding:
    'env(safe-area-inset-top) calc(env(safe-area-inset-right) + 20px) env(safe-area-inset-bottom) calc(env(safe-area-inset-left) + 20px)',
});
const columnClass = css({
  display: 'flex',
  flexDirection: 'column',
  gap: '14px',
  minHeight: '100%',
  maxWidth: '440px',
  margin: '0 auto',
  // A tablet keeps the step and its buttons together in the middle, rather
  // than a phone's thumb-height buttons a screen away from the text.
  '@media (min-width: 640px)': { justifyContent: 'center', paddingBlock: '40px' },
});
const headerClass = css({
  display: 'flex',
  alignItems: 'center',
  minHeight: '60px',
  paddingTop: '8px',
  marginLeft: '-4px',
});
const actionsClass = css({
  marginTop: 'auto',
  paddingTop: '20px',
  paddingBottom: '28px',
  display: 'flex',
  flexDirection: 'column',
  gap: '10px',
  '@media (min-width: 640px)': { marginTop: '12px', paddingBottom: 0 },
});
const waitingClass = css({ display: 'flex', alignItems: 'center', gap: '12px' });
const spinnerClass = css({
  width: '18px',
  height: '18px',
  flex: 'none',
  animation: 'reverieSpin 0.8s linear infinite',
});
