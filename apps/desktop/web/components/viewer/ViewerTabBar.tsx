import { ClockCounterClockwise, GearSix, House, SquaresFour } from '@phosphor-icons/react';
import type { ReactNode } from 'react';

import { css, cx } from '../../styled-system/css';
import { useViewerNavigation, type ViewerTab } from '../../store/viewerNavigation';
import { Typography } from '../primitives/Typography';
import { glassClass } from './chrome';

const TABS: { tab: ViewerTab; label: string; icon: ReactNode }[] = [
  { tab: 'home', label: 'Home', icon: <House size={22} /> },
  { tab: 'recent', label: 'Recent', icon: <ClockCounterClockwise size={22} /> },
  { tab: 'projects', label: 'Projects', icon: <SquaresFour size={22} /> },
  { tab: 'settings', label: 'Settings', icon: <GearSix size={22} /> },
];

// The phone's top level: a floating glass pill over the scrolling page. Home
// carries a warn dot while any session needs you.
export function ViewerTabBar({ attention }: { attention: number }) {
  const current = useViewerNavigation(s => s.tab);
  const setTab = useViewerNavigation(s => s.setTab);
  return (
    <nav aria-label="Main" className={cx(glassClass, barClass)}>
      {TABS.map(({ tab, label, icon }) => (
        <button
          key={tab}
          type="button"
          className={tabClass}
          aria-current={current === tab ? 'page' : undefined}
          onClick={() => setTab(tab)}
        >
          <span className={iconClass}>
            {icon}
            {tab === 'home' && attention ? (
              <span className={badgeClass} role="img" aria-label={`${attention} need you`} />
            ) : null}
          </span>
          <Typography as="span" variant="tiny" tone="inherit">
            {label}
          </Typography>
        </button>
      ))}
    </nav>
  );
}

const barClass = css({
  position: 'absolute',
  left: '20px',
  right: '20px',
  // The shell already pads the safe area, so this sits just above the home indicator.
  bottom: '6px',
  zIndex: 20,
  display: 'flex',
  gap: '2px',
  padding: '5px',
  borderRadius: '999px',
  maxWidth: '440px',
  marginInline: 'auto',
});
const tabClass = css({
  flex: 1,
  height: '56px',
  borderRadius: '999px',
  display: 'flex',
  flexDirection: 'column',
  alignItems: 'center',
  justifyContent: 'center',
  gap: '3px',
  border: 0,
  background: 'transparent',
  color: 'var(--text-2)',
  cursor: 'pointer',
  transition: 'background 140ms ease, color 140ms ease',
  '&[aria-current="page"]': {
    color: 'var(--text)',
    background: 'color-mix(in srgb, var(--text) 10%, transparent)',
    boxShadow: 'inset 0 1px 0 color-mix(in srgb, var(--text) 8%, transparent)',
  },
});
const iconClass = css({ position: 'relative', display: 'grid', placeItems: 'center' });
const badgeClass = css({
  position: 'absolute',
  top: '-1px',
  right: '-5px',
  width: '6px',
  height: '6px',
  borderRadius: '50%',
  background: 'var(--warn)',
});
