import { css } from '../../styled-system/css';

// The floating amber banner over the terminal that says this session needs you:
// a permission request, or the agent's own attention request. Shared so the two
// read as one family and never stack (the permission banner wins).
export const sessionBannerClass = css({
  position: 'absolute',
  top: 'calc(var(--reverie-shell-pad) + 54px)',
  left: '50%',
  transform: 'translateX(-50%)',
  width: 'min(760px, calc(100% - 32px))',
  // Above the canvas (2), the edge fades (3) and the jump button (4); level with
  // the tab band (5), which it clears vertically.
  zIndex: 5,
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  minWidth: 0,
  padding: '9px 12px 10px 13px',
  borderRadius: '12px',
  borderWidth: '1px',
  borderStyle: 'solid',
  borderLeftWidth: '3px',
  background: 'color-mix(in srgb, var(--warn) 15%, var(--surface-1))',
  borderColor: 'color-mix(in srgb, var(--warn) 38%, var(--line))',
  borderLeftColor: 'var(--warn)',
  boxShadow: '0 12px 32px color-mix(in srgb, black 38%, transparent)',
  backdropFilter: 'blur(14px)',
  '& > svg': { color: 'var(--warn)', flexShrink: 0 },
  // A phone has no room beside the summary: the actions drop to their own row.
  '@media (max-width: 639px)': {
    top: '8px',
    flexWrap: 'wrap',
    alignItems: 'flex-start',
    '& > div:last-child': { flexBasis: '100%', display: 'flex', justifyContent: 'flex-end' },
  },
});

export const sessionBannerBodyClass = css({
  display: 'flex',
  flexDirection: 'column',
  gap: '2px',
  minWidth: 0,
  overflowWrap: 'anywhere',
  flex: 1,
});
