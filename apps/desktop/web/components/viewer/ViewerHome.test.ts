import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { deviceTree } from '../../store/peerNavigation';
import type { PeerDevice } from '../../store/peerDevices';
import { ViewerHome } from './ViewerHome';
import { ViewerRecent } from './ViewerRecent';
import { ViewerBrowse } from './ViewerBrowse';

vi.mock('../../services/runtime', () => ({ appRuntimeMode: () => 'browser-fixture' }));
vi.mock('../../hooks/usePeerState', () => ({
  useDeviceTrees: vi.fn(),
  usePeerState: () => ({ busy: false, run: vi.fn() }),
}));

function show(...devices: PeerDevice[]) {
  vi.mocked(useDeviceTrees).mockReturnValue(devices.map(device => deviceTree(device)));
}

const laptop = { id: 'laptop', name: 'Laptop' } as const;
describe('mobile workspace availability', () => {
  it.each([
    [{ phase: 'connecting' }, 'Connecting…'],
    [{ phase: 'offline', searching: true }, 'Looking for device…'],
    [{ phase: 'offline', retryScheduled: true }, 'Retrying automatically'],
    [{ phase: 'blocked', error: 'Access suspended' }, 'Access suspended'],
    [{ phase: 'incompatible', error: 'Different versions' }, 'Different versions'],
  ] as const)('keeps %s distinct from an empty workspace across tabs', (status, label) => {
    show({ ...laptop, ...status });
    for (const Screen of [ViewerHome, ViewerRecent, ViewerBrowse]) {
      const page = renderToStaticMarkup(createElement(Screen));
      expect(page).toContain(label);
      expect(page).not.toMatch(/Nothing needs|No projects|No recent|>Working</);
      expect(page.includes('>Retry<')).toBe('retryScheduled' in status);
    }
  });

  it('shows live work during another connection and leaves idle sessions off Home', () => {
    show(
      { ...laptop, phase: 'connecting' },
      {
        id: 'desktop',
        name: 'Desktop',
        phase: 'online',
        workspace: {
          machineId: 'owner',
          projects: [],
          topics: [{ id: 'g', projectId: null, title: 'General' }],
          sessions: [
            { id: 'old', topicId: 'g', title: 'Old work', agent: 'Codex CLI', status: 'Exited' },
            {
              id: 'live',
              topicId: 'g',
              title: 'Live work',
              agent: 'Claude Code',
              status: 'Running',
              activity: 'working',
            },
          ],
        },
      },
    );
    const page = renderToStaticMarkup(createElement(ViewerHome));
    expect(page).toContain('Connecting…');
    expect(page).toContain('Live work');
    expect(page).not.toMatch(/Old work|dashboard-rail-idle/);
  });
});
