import { css } from '../../styled-system/css';

export const modal = css({
  position: 'fixed',
  inset: 0,
  margin: 'auto',
  padding: 0,
  border: 'none',
  overflow: 'visible',
  background: 'transparent',
  width: 'min(440px, calc(100vw - 40px))',
  '&::backdrop': {
    background: 'rgba(0,0,0,0.42)',
    backdropFilter: 'blur(4px)',
  },
});
export const card = css({
  display: 'grid',
  gap: '14px',
  padding: '26px',
  maxHeight: 'calc(100vh - 48px)',
  overflowWrap: 'anywhere',
  '&:not(:empty)': { overflowY: 'auto' },
});
export const body = css({
  display: 'grid',
  gap: '9px',
  minWidth: 0,
  '&:empty': { display: 'none' },
});
export const label = css({ display: 'grid', gap: '6px', marginTop: '10px' });
export const input = css({
  height: '40px',
  padding: '0 12px',
  width: '100%',
  minWidth: 0,
  borderRadius: '10px',
  background: 'var(--surface-2)',
  border: '1px solid var(--line-strong)',
  _focusVisible: { outline: '1px solid var(--text-3)' },
});
export const digits = css({
  fontVariantNumeric: 'tabular-nums',
  letterSpacing: '0.16em',
  paddingBlock: '10px',
});
export const actions = css({
  display: 'flex',
  justifyContent: 'flex-end',
  alignItems: 'center',
  gap: '8px',
  marginTop: '10px',
  flexWrap: 'wrap',
});
