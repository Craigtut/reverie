import { useEffect, useState } from 'react';
import { useStore } from 'zustand';

import { invoke } from '../../../services/runtime';
import { createPanel } from '../../settings/links/controller';

// The same pairing controller the desktop's Devices panel uses, over the same
// native command. One per screen that shows pairing state; it polls while
// mounted and cancels an unfinished invitation when it goes away.
export function usePairingPanel() {
  const [panel] = useState(() =>
    createPanel(request => invoke('device_link_action', { request }), 'viewer'),
  );
  useEffect(() => panel.watch(), [panel]);
  const view = useStore(panel.state);
  return { panel, view };
}
