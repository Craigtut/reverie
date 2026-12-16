import { useViewerBack } from './hooks/useViewerBack';
import { TouchTypography } from './components/primitives/Typography';
import { Waiting } from './components/primitives/Waiting';
import { usePeerState } from './hooks/usePeerState';
import { useLayoutSize } from './hooks/useLayoutSize';
import { useVisualViewport } from './hooks/useVisualViewport';
import { ConfirmDialog, ToastStack } from './components/overlays';
import { FirstLaunch, PhoneLayout, TabletLayout } from './components/viewer';
import { css, cx } from './styled-system/css';
import { appPaletteClass } from './themes/appShell';

// The viewer shell: what a phone or tablet runs in place of WorkspaceShell. A
// viewer has no local workspace. It browses paired computers through the peer
// stores and controls their sessions with the same components the desktop uses
// for remote devices. Until a computer is paired, the first-launch screen is
// the whole app. See docs/technical/mobile-apps.md.
export function ViewerShell() {
  const { state, error, unavailable } = usePeerState();
  const layout = useLayoutSize();
  const visible = useVisualViewport();
  useViewerBack(!!state?.devices.length);

  return (
    <TouchTypography.Provider value>
      <div
        className={cx(appPaletteClass, viewerFrameClass)}
        data-viewer=""
        data-layout={layout}
        data-keyboard={visible?.keyboard || undefined}
        // While the soft keyboard is up, fit the visible area above it.
        style={
          visible?.keyboard
            ? { top: visible.top, bottom: 'auto', height: visible.height }
            : undefined
        }
      >
        {!state && !error ? (
          <main className={css({ display: 'grid', placeItems: 'center' })}>
            <Waiting>
              {unavailable ? 'Couldn’t check devices. Retrying…' : 'Checking paired devices…'}
            </Waiting>
          </main>
        ) : !state || state.loadFailed || state.devices.length === 0 ? (
          <FirstLaunch />
        ) : layout === 'compact' ? (
          <PhoneLayout />
        ) : (
          <TabletLayout medium={layout === 'medium'} />
        )}
        <ConfirmDialog />
        <ToastStack />
      </div>
    </TouchTypography.Provider>
  );
}

const viewerFrameClass = css({
  '&[data-viewer]': {
    '--viewer-panel': 'var(--surface-3)',
    '--text-3': '#A49A8E',
    '--text-4': '#91877C',
  },
  '&[data-viewer][data-theme="light"]': {
    '--viewer-panel': 'var(--surface-1)',
    '--text-3': '#70675D',
    '--text-4': '#796F64',
  },
  position: 'fixed',
  inset: 0,
  display: 'grid',
  gridTemplateRows: 'minmax(0, 1fr)',
  overflow: 'hidden',
  // The stage's floating banners offset from this. The viewer's stage never
  // bleeds past a shell padding the way the desktop's does.
  '--reverie-shell-pad': '0px',
  // While the camera scans an invitation it shows through a see-through page:
  // everything hides except the scan screen, which opts back in.
  'html[data-scanning] &': { visibility: 'hidden', background: 'transparent' },
  // Edge to edge on both platforms: content keeps clear of the notch, status
  // bar and home indicator through the safe-area insets.
  paddingTop: 'env(safe-area-inset-top)',
  paddingRight: 'env(safe-area-inset-right)',
  paddingBottom: 'env(safe-area-inset-bottom)',
  // The keyboard covers the home indicator, so its inset no longer applies.
  '&[data-keyboard]': { paddingBottom: 0 },
  paddingLeft: 'env(safe-area-inset-left)',
  backgroundColor: 'var(--bg)',
  backgroundImage:
    'radial-gradient(circle at 18% 10%, var(--surface-2), transparent 30%), linear-gradient(135deg, var(--bg), var(--bg-deep))',
});
