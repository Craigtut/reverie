import { useDevice } from '../../services/device';
import type { ComponentProps } from 'react';
import { reconcileBrowse } from '../../store/viewerNavigation';
import { useLayoutEffect } from 'react';
import { useViewerBack } from '../../hooks/useViewerBack';
import { TouchTypography } from '../primitives/Typography';
import { Waiting } from '../primitives/Waiting';
import { usePeerState } from '../../hooks/usePeerState';
import { useLayoutSize } from '../../hooks/useLayoutSize';
import { useVisualViewport } from '../../hooks/useVisualViewport';
import { ConfirmDialog, ToastStack } from '../overlays';
import { FirstLaunch, PhoneLayout, TabletLayout } from '../viewer';
import { css, cx } from '../../styled-system/css';
import { appShellClass, appPaletteClass } from '../../themes/appShell';

// Layout size and touch targets follow the window and input capability.
// Local workspace services supply the resizable grid, drop zones and native
// chrome. Without them the paired workspace fills the safe viewport.
export function WorkspaceFrame({ children, ...frame }: ComponentProps<'main'>) {
  const layout = useLayoutSize();
  const { touch } = useDevice();
  const visible = useVisualViewport();
  const keyboard = touch && visible?.keyboard;
  return (
    <TouchTypography.Provider value={touch}>
      <main
        {...frame}
        className={children ? appShellClass : cx(appPaletteClass, edgeFrame)}
        data-layout={layout}
        data-touch-ui={touch ? '' : undefined}
        data-keyboard={keyboard || undefined}
        data-testid="reverie-app-shell"
        style={keyboard ? { top: visible.top, bottom: 'auto', height: visible.height } : undefined}
      >
        {children ?? <PairedWorkspace layout={layout} />}
        <ConfirmDialog />
        <ToastStack />
      </main>
    </TouchTypography.Provider>
  );
}

function PairedWorkspace({ layout }: { layout: ReturnType<typeof useLayoutSize> }) {
  const { state, error, unavailable } = usePeerState();
  useViewerBack(!!state?.devices.length);
  useLayoutEffect(() => {
    if (state && !state.loadFailed) reconcileBrowse(state.devices);
  }, [state]);
  if (!state && !error)
    return (
      <div className={css({ display: 'grid', placeItems: 'center' })}>
        <Waiting>
          {unavailable ? 'Couldn’t check devices. Retrying…' : 'Checking paired devices…'}
        </Waiting>
      </div>
    );
  if (!state || state.loadFailed || state.devices.length === 0) return <FirstLaunch />;
  return layout === 'compact' ? <PhoneLayout /> : <TabletLayout medium={layout === 'medium'} />;
}

const edgeFrame = css({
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
