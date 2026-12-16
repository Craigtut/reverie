import { useEffect, useLayoutEffect, useRef } from 'react';
import { onBackButtonPress } from '@tauri-apps/api/app';
import { create } from 'zustand';
import { useDevice } from '../services/device';
import { appRuntimeMode } from '../services/runtime';
import { useNavigationStore } from '../store/navigationStore';
import { useOverlayStore } from '../store/overlayStore';
import { useViewerNavigation } from '../store/viewerNavigation';

// Transient surfaces own their cancellation semantics (including declining a
// pairing). Keep their lifetimes separate from the durable tab and browse stack.
type Back = () => void;
const useLayers = create<Back[]>(() => []);

export function useBackLayer(close: Back | null) {
  const latest = useRef(close);
  const enabled = !!close;
  useLayoutEffect(() => {
    latest.current = close;
  });
  useLayoutEffect(() => {
    if (!enabled) return;
    const dismiss = () => latest.current?.();
    useLayers.setState(stack => [...stack, dismiss], true);
    return () => useLayers.setState(stack => stack.filter(fn => fn !== dismiss), true);
  }, [enabled]);
}

export function viewerBack() {
  const overlay = useOverlayStore.getState();
  if (overlay.confirm) return overlay.dismissConfirm();
  const dismiss = useLayers.getState().at(-1);
  if (dismiss) return dismiss();
  const nav = useNavigationStore.getState();
  if (nav.surfaceMode === 'remote') {
    const selection = nav.remoteSelection;
    const previous = selection && 'backTo' in selection ? selection.backTo : undefined;
    if (previous) return nav.openRemote(previous);
    return nav.setSurfaceMode('dashboard');
  }
  const viewer = useViewerNavigation.getState();
  if (viewer.tab === 'projects' && viewer.browse.length) return viewer.pop();
  viewer.previousTab();
}

// Tauri hands Back to Android (including its predictive animation) when the
// last listener leaves. Subscribe only while there is somewhere to go.
export function useViewerBack(paired: boolean) {
  const { platform } = useDevice();
  const confirm = useOverlayStore(s => !!s.confirm);
  const layer = useLayers(stack => stack.length > 0);
  const remote = useNavigationStore(s => s.surfaceMode === 'remote');
  const tab = useViewerNavigation(s => s.tab);
  const enabled = confirm || layer || (paired && (remote || tab !== 'home'));
  useEffect(() => {
    if (!enabled || platform !== 'android' || appRuntimeMode() !== 'tauri') return;
    let active = true;
    const listener = onBackButtonPress(() => {
      if (active) viewerBack();
    });
    return () => {
      active = false;
      void listener.then(sub => sub.unregister());
    };
  }, [enabled, platform]);
}
