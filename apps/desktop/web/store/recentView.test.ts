import { createElement, type ComponentProps } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';

import type { NowRun, ShellSession } from '../domain';
import type { PeerDevice } from './peerDevices';
import { deviceTree } from './peerNavigation';
import { SidebarViews } from '../components/nav/SidebarViews';

const studio: PeerDevice = {
  id: 'studio',
  name: 'Studio',
  phase: 'online',
  workspace: {
    machineId: 'studio',
    projects: [{ id: 'p', name: 'Garden' }],
    topics: [
      { id: 't', projectId: 'p', title: 'Herbs' },
      { id: 'u', projectId: 'p', title: 'Roses' },
      { id: 'g', projectId: null, title: 'General' },
    ],
    sessions: [
      { id: 'a', topicId: 't', agent: 'Codex CLI', title: 'Plan beds', status: 'Running' },
      { id: 'b', topicId: 'u', agent: 'Codex CLI', title: 'Prune', status: 'Running' },
      { id: 'c', topicId: 'g', agent: 'Claude Code', title: 'Chat', status: 'Running' },
    ],
    control: {
      connection: 'epoch',
      targets: [],
      runs: [
        { sessionId: 'a', terminalId: 'ta' },
        { sessionId: 'b', terminalId: 'tb' },
        { sessionId: 'c', terminalId: 'tc' },
      ],
      resumes: [],
      approvals: [],
    },
  },
};
const office: PeerDevice = { ...studio, id: 'office', name: 'Office', phase: 'offline' };

vi.mock('../services/runtime', () => ({
  listen: vi.fn(),
  invoke: vi.fn(),
  appRuntimeMode: () => 'tauri',
}));
vi.mock('../hooks/usePeerState', () => ({
  usePeerState: () => ({
    native: true,
    state: { localName: 'Laptop', devices: [studio, office], loadFailed: false },
  }),
  useDeviceTrees: () => [deviceTree(studio), deviceTree(office)],
}));

describe('Recent view', () => {
  it('groups work under each machine, then project, without repeating the project', () => {
    const local: NowRun = {
      key: 'general',
      projectId: null,
      projectName: null,
      topicTitle: null,
      sessions: [{ id: 'mine', title: 'Local work', agentKind: 'claude_code' } as ShellSession],
    };
    const page = renderToStaticMarkup(
      createElement(
        SidebarViews,
        {
          runs: [local],
          earlierRuns: [],
          generalLabel: 'General',
          renderRow: (session: ShellSession) =>
            createElement('i', { key: session.id }, session.title),
          attention: 0,
        } as Omit<ComponentProps<typeof SidebarViews>, 'children'> as ComponentProps<
          typeof SidebarViews
        >,
        null,
      ),
    );
    const markup = page.slice(0, page.indexOf('id="sidebar-panel-projects"'));
    const order = [
      'Laptop',
      'Local work',
      'Studio',
      'Chat',
      'Garden',
      'Herbs',
      'Plan beds',
      'Roses',
      'Prune',
      'Office',
      'Offline.',
    ];
    const positions = order.map(text => markup.indexOf(text));
    expect(positions.every(position => position >= 0)).toBe(true);
    expect(positions).toEqual([...positions].sort((a, b) => a - b));
    expect(markup.match(/>Garden</g)?.length).toBe(1);
  });
});
