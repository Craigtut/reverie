import { CaretLeft } from '@phosphor-icons/react';
import type { ReactNode } from 'react';

import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';

// The viewer's shared screen chrome. Glass is the one new material: floating
// controls (the tab bar, the back button) sit over scrolling content and blur
// it, so they read as above the page without hiding where you are.
export const glassClass = css({
  background: 'color-mix(in srgb, var(--surface-2) 58%, transparent)',
  backdropFilter: 'blur(20px) saturate(150%)',
  border: '1px solid var(--line-strong)',
  boxShadow: 'var(--shadow), inset 0 1px 0 color-mix(in srgb, var(--text) 10%, transparent)',
});

// A full-height scrolling page under the tab bar.
export function ViewerScreen({
  title,
  back,
  trailing,
  children,
}: {
  title: string;
  back?: { label: string; onBack: () => void };
  trailing?: ReactNode;
  children: ReactNode;
}) {
  return (
    <section className={screenClass} aria-label={title}>
      <header className={headerClass}>
        {back ? <GlassBackButton label={back.label} onBack={back.onBack} /> : null}
        <Typography as="h1" variant="title3" truncate className={titleClass}>
          {title}
        </Typography>
        {trailing}
      </header>
      <div className={bodyClass}>{children}</div>
    </section>
  );
}

export function GlassBackButton({ label, onBack }: { label: string; onBack: () => void }) {
  return (
    <button
      type="button"
      className={`${glassClass} ${backClass}`}
      aria-label={label}
      onClick={onBack}
    >
      <CaretLeft size={20} />
    </button>
  );
}

const screenClass = css({
  height: '100%',
  overflowY: 'auto',
  overscrollBehavior: 'contain',
  WebkitOverflowScrolling: 'touch',
  // The phone layout sets --viewer-bottom-space to clear its floating tab bar.
  padding: '0 16px var(--viewer-bottom-space, 32px)',
});
const headerClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  minHeight: '60px',
  paddingTop: '8px',
});
const titleClass = css({ flex: 1, minWidth: 0 });
const bodyClass = css({ display: 'flex', flexDirection: 'column', gap: '22px' });
const backClass = css({
  width: '44px',
  height: '44px',
  flex: 'none',
  borderRadius: '999px',
  display: 'grid',
  placeItems: 'center',
  color: 'var(--text)',
  cursor: 'pointer',
});
