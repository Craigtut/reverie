import { useBackLayer } from '../../hooks/useViewerBack';
import { useEffect, useLayoutEffect, useRef } from 'react';

import { css, cx } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';
import type { NavMenuModel } from './NavContextMenu';

// The nav menu on a touchscreen: the same items as the right-click menu, in a
// sheet that rises from the bottom edge with finger-sized rows. A tap on the
// scrim or Cancel closes it.
export function NavMenuSheet({ model, onClose }: { model: NavMenuModel; onClose: () => void }) {
  useBackLayer(onClose);
  const sheetRef = useRef<HTMLDivElement | null>(null);
  // The sheet opens under a finger that is still down. Its lift must not count
  // as a tap on the scrim, so only a tap that starts on the scrim closes it.
  const armed = useRef(false);

  useLayoutEffect(() => {
    sheetRef.current?.animate([{ transform: 'translateY(100%)' }, { transform: 'translateY(0)' }], {
      duration: 260,
      easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
    });
  }, []);

  useEffect(() => {
    function onKey(event: KeyboardEvent) {
      if (event.key === 'Escape') onClose();
    }
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, [onClose]);

  return (
    <div className={rootClass} data-testid="nav-menu-sheet">
      <button
        type="button"
        className={scrimClass}
        aria-label="Close menu"
        tabIndex={-1}
        onPointerDown={() => {
          armed.current = true;
        }}
        onClick={() => {
          if (armed.current) onClose();
        }}
      />
      <div ref={sheetRef} className={sheetClass} role="menu" aria-label={model.title}>
        {model.title ? (
          <Typography variant="caption" tone="faint" truncate className={titleClass}>
            {model.title}
          </Typography>
        ) : null}
        <div className={groupClass}>
          {model.items.map(item => (
            <button
              key={item.id}
              type="button"
              role="menuitem"
              className={cx(itemClass, item.dividerBefore && dividedClass)}
              data-testid={`nav-menu-item-${item.id}`}
              onClick={() => {
                onClose();
                item.onSelect();
              }}
            >
              {item.icon ? (
                <span className={iconClass} data-danger={item.danger || undefined} aria-hidden>
                  {item.icon}
                </span>
              ) : null}
              <Typography variant="body" tone={item.danger ? 'bad' : 'default'}>
                {item.label}
              </Typography>
            </button>
          ))}
        </div>
        <button type="button" className={cx(groupClass, cancelClass)} onClick={onClose}>
          <Typography variant="bodyAlt">Cancel</Typography>
        </button>
      </div>
    </div>
  );
}

const rootClass = css({ position: 'fixed', inset: 0, zIndex: 60 });
const scrimClass = css({
  position: 'absolute',
  inset: 0,
  border: 0,
  background: 'rgba(0, 0, 0, 0.42)',
  cursor: 'default',
});
const sheetClass = css({
  position: 'absolute',
  left: '8px',
  right: '8px',
  bottom: 'calc(env(safe-area-inset-bottom) + 8px)',
  maxWidth: '520px',
  marginInline: 'auto',
  display: 'flex',
  flexDirection: 'column',
  gap: '8px',
});
const titleClass = css({ padding: '0 14px 2px' });
const groupClass = css({
  display: 'flex',
  flexDirection: 'column',
  borderRadius: '16px',
  overflow: 'hidden',
  background: 'color-mix(in srgb, var(--surface-1) 97%, transparent)',
  border: '1px solid var(--line-strong)',
  boxShadow: '0 24px 60px -18px rgba(0,0,0,0.5)',
});
const itemClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '14px',
  minHeight: '52px',
  padding: '0 18px',
  border: 0,
  background: 'transparent',
  textAlign: 'left',
  cursor: 'pointer',
  '& + &': { borderTop: '1px solid var(--line-faint)' },
  _active: { background: 'var(--surface-3)' },
});
const dividedClass = css({ '&&': { borderTop: '1px solid var(--line-strong)' } });
const iconClass = css({
  display: 'inline-flex',
  color: 'var(--text-2)',
  '&[data-danger]': { color: 'var(--bad)' },
  '& svg': { width: '18px', height: '18px' },
});
const cancelClass = css({
  minHeight: '52px',
  alignItems: 'center',
  justifyContent: 'center',
  cursor: 'pointer',
  _active: { background: 'var(--surface-3)' },
});
