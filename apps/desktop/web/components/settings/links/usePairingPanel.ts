import { useDevice } from '../../../services/device';
import { useOverlayStore } from '../../../store/overlayStore';
import { viewerRemoved } from '../../../store/peerDevices';
import { useEffect, useState } from 'react';
import { useStore } from 'zustand';

import { invoke } from '../../../services/runtime';
import { createPanel, removalWarning, type Send } from './controller';

// The same pairing controller the desktop's Devices panel uses, over the same
// native command. One per screen that shows pairing state; it polls while
// mounted and cancels an unfinished invitation when it goes away.
export function usePairingPanel() {
  const { role } = useDevice();
  const [panel] = useState(() =>
    createPanel(async request => {
      const result = await invoke<Awaited<ReturnType<Send>>>('device_link_action', { request });
      if (request.action === 'remove' && result.result === 'removed') {
        viewerRemoved(request.pairing, result.durable === 'committed');
        // Removing the last computer closes Settings along with its message.
        const message = removalWarning(result);
        if (message) useOverlayStore.getState().pushToast({ message });
      }
      return result;
    }, role),
  );
  useEffect(() => panel.watch(), [panel]);
  const view = useStore(panel.state);
  return { panel, view };
}
