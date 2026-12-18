import { makeWorkingSetFixtureSnapshot } from '../../services/fixtureWorkingSet';
import { useLayoutSize } from '../../hooks/useLayoutSize';
import { SavedWorkspace } from '../nav/SavedWorkspace';
import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { useDeviceTrees } from '../../hooks/usePeerState';
import { deviceTree } from '../../store/peerNavigation';
import type { PeerDevice } from '../../store/peerDevices';
import { DashboardSurface } from '../dashboard/DashboardSurface';
import { ViewerRecent } from './ViewerRecent';
import { ViewerBrowse } from './ViewerBrowse';

vi.mock('../../hooks/useLayoutSize', () => ({
  useLayoutSize: vi.fn(() => 'compact'),
}));
vi.mock('../../services/runtime', () => ({
  appRuntimeMode: () => 'browser-fixture',
}));
vi.mock('../../hooks/usePeerState', () => ({
  useDeviceTrees: vi.fn(),
  usePeerState: () => ({ busy: false, run: vi.fn() }),
}));

function show(...devices: PeerDevice[]) {
  vi.mocked(useDeviceTrees).mockReturnValue(devices.map(device => deviceTree(device)));
}

const laptop = { id: 'laptop', name: 'Laptop' } as const;
describe('paired workspace availability', () => {
  it.each([
    [{ phase: 'connecting' }, 'Connecting…'],
    [{ phase: 'offline', searching: true }, 'Looking for device…'],
    [{ phase: 'offline', retryScheduled: true }, 'Retrying automatically'],
    [{ phase: 'blocked', error: 'Access suspended' }, 'Access suspended'],
    [{ phase: 'incompatible', error: 'Different versions' }, 'Different versions'],
  ] as const)('keeps %s distinct from an empty workspace across tabs', (status, label) => {
    show({ ...laptop, ...status });
    for (const Screen of [DashboardSurface, ViewerRecent, ViewerBrowse]) {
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
            {
              id: 'old',
              topicId: 'g',
              title: 'Old work',
              agent: 'Codex CLI',
              status: 'Exited',
            },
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
    const page = renderToStaticMarkup(createElement(DashboardSurface));
    expect(page).toContain('Connecting…');
    expect(page).toContain('Live work');
    expect(page).not.toMatch(/Old work|dashboard-rail-idle/);
  });
});

describe('saved workspace', () => {
  const preview = {
    savedAt: 100,
    projects: [{ id: 'p', name: 'Harbor' }],
    topics: [{ id: 't', projectId: 'p', title: 'Auth' }],
    sessions: [{ id: 's', topicId: 't', title: 'Saved work', agent: 'Codex CLI' }],
  };
  it.each(['connecting', 'offline'] as const)('shows read-only names while %s', phase => {
    show({ ...laptop, phase, preview });
    for (const Screen of [DashboardSurface, ViewerRecent, ViewerBrowse]) {
      const page = renderToStaticMarkup(createElement(Screen));
      expect(page).toContain('Read only');
      expect(page).toContain('Harbor');
      if (Screen !== ViewerBrowse) expect(page).toContain('Saved work');
      expect(page).not.toMatch(
        /Working|Attention|Ready|Idle|Your turn|Approve|New topic|remote-session-row|data-session-state/,
      );
    }
  });

  it('uses the same saved list in an expanded paired window', () => {
    vi.mocked(useLayoutSize).mockReturnValueOnce('expanded');
    show({ ...laptop, phase: 'offline', preview });
    const html = renderToStaticMarkup(createElement(DashboardSurface));
    expect(html).toContain('Saved work');
    expect(html).not.toContain('dashboard-live-count');
  });

  it('counts local and online work once on desktop while showing saved names', () => {
    vi.mocked(useLayoutSize).mockReturnValueOnce('expanded');
    const shell = makeWorkingSetFixtureSnapshot(
      {
        id: 'local',
        name: 'Local',
        generalLabel: 'General',
        defaultLaunchPolicy: { permission: 'auto' },
        theme: 'dark',
        defaultAgentKind: 'cortex_code',
        terminalFontSize: 14,
        sidebarWidth: 288,
      },
      {
        id: 'general',
        projectId: null,
        title: 'General',
        description: null,
        sortOrder: 0,
        archived: false,
      },
    );
    const blocked = shell.sessions.find(
      session => session.latestActivity?.status === 'awaiting_permission',
    );
    if (!blocked?.latestActivity) throw new Error('Missing blocked session');
    shell.sessions = [blocked];
    show(
      { ...laptop, phase: 'offline', preview },
      {
        id: 'peer',
        name: 'Other',
        phase: 'online',
        workspace: {
          machineId: 'peer',
          projects: preview.projects,
          topics: preview.topics,
          sessions: [
            {
              ...preview.sessions[0],
              title: 'Remote request',
              status: 'Running',
              activity: 'awaiting_permission',
            },
            {
              ...preview.sessions[0],
              id: 'second',
              title: 'Remote worker',
              status: 'Running',
              activity: 'working',
            },
          ],
        },
      },
    );
    const local = {
      shell,
      sessionTerminalBindings: {
        [blocked.id]: { terminalId: 'terminal', inputArmed: false },
      },
      cortexActivity: { [blocked.latestActivity.sessionId]: blocked.latestActivity },
      sessionTimelines: {},
      sessionActions: {
        onRename: vi.fn(),
        onUseAutomaticName: vi.fn(),
        onToggleFollowUp: vi.fn(),
        onSetAside: vi.fn(),
        onArchive: vi.fn(),
      },
      onOpenSession: vi.fn(),
      onCreateProject: vi.fn(),
      onCreateGeneralSession: vi.fn(),
      onSetWorkspaceDefaultLaunchPolicy: vi.fn(),
      keepAwakeEnabled: false,
      onSetKeepAwakeEnabled: vi.fn(),
    };
    const page = renderToStaticMarkup(createElement(DashboardSurface, local));
    expect(page).toContain(blocked.title);
    expect(page).toContain('Remote request');
    expect(page).toContain('Saved work');
    expect(page).toContain('2 need attention');
    expect(page).toContain('1 working');

    show({ ...laptop, phase: 'connecting', preview });
    vi.mocked(useLayoutSize).mockReturnValueOnce('expanded');
    const savedOnly = renderToStaticMarkup(
      createElement(DashboardSurface, { ...local, shell: { ...shell, sessions: [] } }),
    );
    expect(savedOnly).toContain('Saved work');
    expect(savedOnly).not.toContain('dashboard-live-count');
  });

  it('keeps empty tablet projects visible and defers collapsed sessions', () => {
    const device: PeerDevice = {
      ...laptop,
      phase: 'offline',
      preview: {
        ...preview,
        projects: [...preview.projects, { id: 'empty', name: 'Empty project' }],
      },
    };
    const page = renderToStaticMarkup(createElement(SavedWorkspace, { mode: 'sidebar', device }));
    expect(page).toContain('Harbor / Auth');
    expect(page).toContain('Empty project');
    expect(page).not.toContain('Saved work');
  });

  it('keeps live counts independent and drops a deleted session on the first fresh view', () => {
    const workspace = {
      machineId: 'other',
      projects: preview.projects,
      topics: preview.topics,
      sessions: [{ ...preview.sessions[0], title: 'Different work', status: 'Running' }],
    };
    show(
      { ...laptop, phase: 'connecting', preview },
      { id: 'desktop', name: 'Second', phase: 'online', workspace },
    );
    const page = renderToStaticMarkup(createElement(DashboardSurface));
    expect(page).toContain('Different work');
    expect(page).toContain('Saved work');
    expect(page).toMatch(/>1<.*>Working</);
    show({
      ...laptop,
      phase: 'online',
      workspace: { ...workspace, sessions: [] },
    });
    const fresh = renderToStaticMarkup(createElement(DashboardSurface));
    expect(fresh).not.toMatch(/Read only|Saved work/);
    expect(fresh).toContain('Nothing needs you');
  });
});
