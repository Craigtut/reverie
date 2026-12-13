import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { PeerStage, takePeerResume } from '../components/session/PeerWorkspaceStage';
import { RemoteProjects, RemoteRow } from '../components/nav/DeviceProjects';
import { deviceEntries } from '../components/palette/deviceEntries';
import { markPeerViewed, peerViews, retainPeerViews, visibleCompletion } from './peerViews';
import { filterPalette, type NowRun, type ShellSession } from '../domain';
import type { PeerDevice } from './peerDevices';
import {
  deviceTree,
  mixedNow,
  remoteCell,
  remoteState,
  remoteTerminalTarget,
} from './peerNavigation';

vi.mock('../crtLoading', () => ({ CrtLoadingCanvas: () => null }));
vi.mock('../services/runtime', () => ({ listen: vi.fn(), appRuntimeMode: () => 'tauri' }));
vi.mock('../components/session/RemoteTerminal', () => ({
  RemoteTerminal: () => createElement('canvas', { 'data-testid': 'live-terminal' }),
}));

function device(id: string, phase: PeerDevice['phase'] = 'online'): PeerDevice {
  return {
    id,
    name: id,
    phase,
    workspace: {
      machineId: id,
      projects: [{ id: 'p', name: 'Garden' }],
      topics: [
        { id: 't', projectId: 'p', title: 'Herbs' },
        { id: 'g', projectId: null, title: 'General' },
        { id: 'missing', projectId: 'gone', title: 'Removed' },
      ],
      sessions: [
        {
          id: 's',
          topicId: 't',
          agent: 'Codex CLI',
          title: 'Plan',
          status: 'Running',
          updatedAt: '2026-01-02T00:00:00Z',
        },
        { id: 'finished', topicId: 't', agent: 'Codex CLI', title: 'Previous', status: 'Exited' },
        {
          id: 'other',
          topicId: 'g',
          agent: 'Claude Code',
          title: 'General chat',
          status: 'Running',
        },
        {
          id: 'orphan',
          topicId: 'missing',
          agent: 'Codex CLI',
          title: 'Removed',
          status: 'Running',
        },
      ],
      control: {
        connection: 'epoch',
        targets: [
          {
            topicId: 't',
            agent: 'Codex CLI',
            policyRevision: 'rev',
            supportsInitialPrompt: true,
          },
        ],
        runs: [{ sessionId: 's', terminalId: 'term' }],
        resumes: [{ sessionId: 'finished', revision: 'previous' }],
        approvals: [
          {
            sessionId: 's',
            terminalId: 'term',
            requestId: 'request',
            toolName: 'Read',
            displaySummary: 'notes.md',
          },
        ],
      },
    },
  };
}

describe('cross-device sidebar', () => {
  it('keeps project and General creation visible even without eligible agents', () => {
    const peer = device('Office');
    if (!peer.workspace?.control) throw Error('Missing fixture');
    peer.workspace.control.targets = [];
    peer.workspace.sessions = [];
    const renderTree = () =>
      renderToStaticMarkup(
        createElement(RemoteProjects, {
          tree: deviceTree(peer),
          open: vi.fn(),
        }),
      );
    expect(renderTree()).toContain('New topic in Garden');
    expect(renderTree()).toContain('New session in General');
    peer.phase = 'offline';
    expect(renderTree()).not.toMatch(/remote-add-(topic|session)/);
  });
  it('interleaves live sessions by activity with independent keys for matching IDs', () => {
    const local: NowRun = {
      key: 'g',
      projectName: null,
      topicTitle: null,
      sessions: [{ id: 's' } as ShellSession],
    };
    const rows = mixedNow([local], 'General', 'Laptop', () => Date.parse('2026-01-01'), [
      deviceTree(device('Studio')),
      deviceTree(device('Office')),
    ]);
    expect(rows.map(r => r.label)).toEqual([
      'Studio · Garden / Herbs',
      'Office · Garden / Herbs',
      'Laptop · General',
      'Studio · General',
      'Office · General',
    ]);
    expect(new Set(rows.map(r => r.key)).size).toEqual(rows.length);
  });
  it('offers creation only on targeted project topics and retains stopped rows in Projects', () => {
    const tree = deviceTree(device('Office'));
    const topic = tree.projects[0].topics[0];
    expect(topic.canCreate).toBe(true);
    expect(topic.sessions.map(s => s.id)).toEqual(['s', 'finished']);
    expect(tree.general[0].canCreate).toBe(false);
    expect(tree.topics.has('missing')).toBe(false);
  });
  it('binds permission requests to one live run in Now and Projects', () => {
    const peer = device('Office');
    const tree = deviceTree(peer);
    const rows = mixedNow([], 'General', 'Laptop', () => 0, [tree]);
    expect(rows[0]).toMatchObject({ session: { approval: { requestId: 'request' } } });
    expect(tree.topics.get('t')?.sessions[0].approval?.toolName).toBe('Read');
    const control = peer.workspace?.control;
    if (!control) throw Error('Missing control fixture');
    control.runs[0].terminalId = 'replacement';
    expect(deviceTree(peer).topics.get('t')?.sessions[0].approval).toBeUndefined();
    control.runs = [];
    expect(deviceTree(peer).topics.get('t')?.sessions[0].approval).toBeUndefined();
  });
  it('offers resume only for the advertised inactive session and current revision', () => {
    const peer = device('Office');
    const control = peer.workspace?.control;
    if (!control) throw Error('Missing control fixture');
    const sessions = () => deviceTree(peer).projects[0].topics[0].sessions;
    expect(sessions()[1].resume).toEqual({ sessionId: 'finished', revision: 'previous' });
    control.resumes = [{ sessionId: 's', revision: 'stale' }];
    expect(sessions().map(s => s.resume)).toEqual([undefined, undefined]);
    control.resumes = [{ sessionId: 'finished', revision: 'next' }];
    expect(sessions()[1].resume?.revision).toBe('next');
    control.runs.push({ sessionId: 'finished', terminalId: 'new' });
    expect(sessions()[1].resume).toBeUndefined();
  });
  it('follows only the same live owner and run across connection changes', () => {
    const original = device('Studio');
    const select = (peer: PeerDevice) => {
      const tree = deviceTree(peer);
      return remoteTerminalTarget(tree, tree.topics.get('t')?.sessions[0]);
    };
    const first = select(original);
    expect(first?.target).toEqual({
      owner: 'Studio',
      sessionId: 's',
      terminalId: 'term',
      connection: 'epoch',
    });
    expect(select(device('Studio', 'offline'))).toBeNull();
    expect(select(device('Office'))?.runKey).not.toBe(first?.runKey);
    const control = original.workspace?.control;
    if (!control) throw Error('Missing control fixture');
    control.connection = 'next';
    expect(select(original)?.runKey).toBe(first?.runKey);
    expect(select(original)?.target.connection).toBe('next');
    control.runs[0].terminalId = 'replacement';
    expect(select(original)?.runKey).not.toBe(first?.runKey);
    control.runs = [];
    expect(select(original)).toBeNull();
  });
  it('excludes stale activity and controls when a workspace goes offline', () => {
    const tree = deviceTree(device('Studio', 'offline'));
    expect(tree.control).toBeNull();
    expect(tree.topics.get('t')?.sessions[0].approval).toBeUndefined();
    expect(tree.topics.get('t')?.sessions[1].resume).toBeUndefined();
    expect(tree.topics.get('t')?.canCreate).toBe(false);
    expect(mixedNow([], 'General', 'Laptop', () => 0, [tree])).toEqual([]);
  });
});

describe('paired navigation', () => {
  it('indexes each device alongside local matches before applying the result cap', () => {
    const local = Array.from({ length: 30 }, (_, i) => ({
      kind: 'focus' as const,
      id: String(i),
      title: 'Plan',
      projectId: null,
      projectName: null,
      sessionCount: 0,
    }));
    const entries = deviceEntries(local, 'Laptop', [
      deviceTree(device('Office')),
      deviceTree(device('Studio', 'offline')),
    ]);
    const hits = filterPalette(entries, 'plan');
    expect(hits).toHaveLength(25);
    expect(hits[0]).toMatchObject({ kind: 'focus', deviceName: 'Laptop' });
    expect(hits).toContainEqual(
      expect.objectContaining({
        deviceId: 'Office',
        topicId: 't',
        sessionId: 's',
        status: 'awaiting_permission',
      }),
    );
    expect(hits).toContainEqual(
      expect.objectContaining({
        deviceId: 'Studio',
        sessionId: 's',
        status: 'offline',
      }),
    );
    expect(filterPalette(entries, 'studio').every(e => e.deviceName === 'Studio')).toBe(true);
    expect(filterPalette(entries, 'Removed')).toEqual([]);
    expect(filterPalette(entries, 'Garden')[0]).toMatchObject({ topicId: 't', sessionId: 's' });
  });

  it('opens General only on an advertised creation target', () => {
    const peer = device('Office');
    const control = peer.workspace?.control;
    if (!control) throw Error('Missing control fixture');
    control.targets.push({ ...control.targets[0], topicId: 'g' });
    expect(deviceTree(peer).general[0].canCreate).toBe(true);
    peer.phase = 'offline';
    expect(deviceTree(peer).general[0].canCreate).toBe(false);
  });

  it('marks only the visible owner and live run, comparing owner timestamps', () => {
    const peer = device('Office');
    const workspace = peer.workspace;
    if (!workspace?.control) throw Error('Missing control fixture');
    const session = workspace.sessions[0];
    session.activity = 'awaiting_input';
    session.restingSince = '2026-01-01T00:00:00Z';
    const state = { viewerEpoch: 0, localName: 'Laptop', devices: [peer] };
    const target = { owner: 'Office', connection: 'epoch', terminalId: 'term', sessionId: 's' };
    const read = () => deviceTree(peer, peerViews.getState()).projects[0].topics[0].sessions[0];
    expect(remoteCell(read())).toBe('attention');
    workspace.control.approvals = [];
    expect(remoteCell(read())).toBe('finished');
    expect(visibleCompletion(state, { ...target, connection: 'stale' })).toBe(0);
    expect(visibleCompletion(state, { ...target, terminalId: 'old' })).toBe(0);
    const completed = visibleCompletion(state, target);
    expect(completed).toBe(Date.parse(session.restingSince));
    markPeerViewed('Studio', 's', completed);
    expect(remoteCell(read())).toBe('finished');
    markPeerViewed('Office', 's', completed);
    expect(remoteState(read(), completed + 100)).toBe('yourturn');
    session.activity = 'done';
    expect(remoteState(read(), completed + 100)).toBe('yourturn');
    session.restingSince = '2026-01-03T00:00:00Z';
    expect(remoteCell(read())).toBe('finished');
    session.lastViewedAt = session.restingSince;
    expect(remoteCell(read())).not.toBe('finished');
    peer.phase = 'offline';
    expect(visibleCompletion(state, target)).toBe(0);
    retainPeerViews(['Studio']);
    expect(peerViews.getState().size).toBe(1);
    retainPeerViews([]);
    expect(peerViews.getState().size).toBe(0);
  });

  it('uses the same follow-up, set-aside and aging rules as local work', () => {
    const peer = device('Office');
    const session = peer.workspace?.sessions[1];
    if (!session) throw Error('Missing session fixture');
    session.restingSince = '2026-01-01T00:00:00Z';
    session.lastViewedAt = session.restingSince;
    session.flaggedAt = '2026-01-01T01:00:00Z';
    const rows = (list: 'now' | 'earlier', day: number) =>
      mixedNow(
        [],
        'General',
        'Here',
        () => null,
        [deviceTree(peer)],
        list,
        Date.UTC(2026, 0, day),
      ).map(row => row.session.id);
    expect(rows('now', 10)).toContain('finished');
    session.workingSince = '2026-01-02T00:00:00Z';
    expect(rows('now', 10)).not.toContain('finished');
    expect(rows('earlier', 10)).not.toContain('finished');
    expect(rows('now', 3)).toContain('finished');
    session.setAsideAt = '2026-01-02T12:00:00Z';
    expect(rows('now', 3)).not.toContain('finished');
    expect(rows('earlier', 3)).toContain('finished');
    session.workingSince = '2026-01-03T00:00:00Z';
    expect(rows('now', 3)).toContain('finished');
  });
});

describe('remote session controls', () => {
  function render(peer: PeerDevice, sessionId?: string, topicId = 't') {
    const run = vi.fn();
    const markup = renderToStaticMarkup(
      createElement(PeerStage, {
        selection: { deviceId: peer.id, topicId, sessionId },
        tree: deviceTree(peer),
        peers: {
          native: true,
          state: { viewerEpoch: 0, localName: 'Laptop', devices: [peer] },
          busy: false,
          error: '',
          unavailable: false,
          run,
        },
      }),
    );
    expect(run).not.toHaveBeenCalled();
    return markup;
  }

  it('keeps New session accessible when only other topics offer agents', () => {
    const peer = device('Office');
    const control = peer.workspace?.control;
    if (!control) throw Error('Missing control fixture');
    control.targets[0].topicId = 'g';
    expect(render(peer, 's')).toMatch(/data-testid="create-session-button" title="New session"/);
    const unavailable = render(peer);
    expect(unavailable).toContain('Garden / Herbs');
    expect(unavailable).toContain('project folder');
    expect(unavailable).toContain('cancel-creation');
    expect(unavailable).not.toMatch(/cli-choice|Pick an agent/);
    const general = render(peer, undefined, 'g');
    expect(general).toContain('Start Codex CLI on Office');
    expect(general).not.toContain('project folder');
  });

  it('consumes a remote open once and never restarts a stopped or disconnected selection', () => {
    const peer = device('Office');
    const session = deviceTree(peer).projects[0].topics[0].sessions[1];
    const selection = { deviceId: peer.id, topicId: 't', sessionId: session.id };
    const action = { kind: 'resume', sessionId: session.id, revision: 'previous' };
    expect(takePeerResume(selection, session, true)).toEqual(action);
    expect(takePeerResume(selection, session, true)).toBeUndefined();
    const disconnected = { ...selection };
    expect(takePeerResume(disconnected, session, false)).toBeUndefined();
    expect(takePeerResume(disconnected, session, true)).toBeUndefined();
    const live = { ...selection };
    expect(
      takePeerResume(live, { ...session, status: 'Running', resume: undefined }, true),
    ).toBeUndefined();
    expect(takePeerResume(live, session, true)).toBeUndefined();
    expect(takePeerResume({ ...selection, autoStart: false }, session, true)).toBeUndefined();
    expect(takePeerResume({ ...selection, terminalId: 'stopped' }, session, true)).toBeUndefined();
    expect(takePeerResume({ ...selection }, session, true)).toEqual(action);
  });

  it('shows inherited Bypass and session overrides while resuming by revision', () => {
    const peer = device('Office');
    const workspace = peer.workspace;
    if (!workspace?.control) throw Error('Missing control fixture');
    workspace.topics[0].launchPolicy = { permission: 'bypass' };
    const composer = render(peer);
    expect(composer).toContain('session-options-toggle');
    expect(composer).not.toMatch(/Initial prompt|textarea|aria-label="Permissions"/);
    expect(render(peer, 's')).toContain('Session launch settings (Bypass)');
    expect(render(peer, 'finished')).toContain('Session launch settings (Bypass)');
    workspace.sessions[0].launchPolicyOverride = { permission: 'ask' };
    expect(render(peer, 's')).toContain('Session launch settings (Ask)');
    const session = deviceTree(peer).projects[0].topics[0].sessions[1];
    const selection = { deviceId: peer.id, topicId: 't', sessionId: session.id };
    expect(takePeerResume(selection, session, true)).toEqual({
      kind: 'resume',
      sessionId: session.id,
      revision: 'previous',
    });
    workspace.sessions[1].status = 'Not started';
    expect(render(peer, 'finished')).toContain('Starting Previous');
    workspace.sessions[1].status = 'Restore failed';
    expect(render(peer, 'finished')).toContain('Resume session');
    workspace.control.resumes = [];
    workspace.control.unavailable = [
      { sessionId: workspace.sessions[1].id, reason: 'Agent disabled.' },
    ];
    expect(render(peer, 'finished')).toContain('Agent disabled.');
    workspace.control.targets = [];
    workspace.control.unavailable = [
      { topicId: workspace.topics[0].id, reason: 'Folder missing.' },
    ];
    expect(render(peer)).toContain('Folder missing.');
  });

  it('requires a deliberate return when the remote session mounts after the page was hidden', () => {
    vi.stubGlobal('document', { hidden: true });
    try {
      const hidden = render(device('Office'), 's');
      expect(hidden).toContain('Return to session');
      expect(hidden).not.toMatch(/live-terminal|Approve|notes.md/);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('opens the shared terminal stage and shows permission actions in place', () => {
    const peer = device('Office');
    const session = deviceTree(peer).projects[0].topics[0].sessions[0];
    const row = renderToStaticMarkup(
      createElement(RemoteRow, { deviceId: peer.id, session, online: true, onOpen: vi.fn() }),
    );
    expect(row).toContain('Needs permission');
    const live = render(peer, 's');
    expect(live).toMatch(/session-tabs.*Read.*notes.md.*Deny.*Approve.*live-terminal/);
    expect(live).not.toMatch(/<dialog|Open terminal|Detach|data-drop-zone|>Office<|>Stop</);
    expect(render(peer, 'finished')).toContain('Resuming Previous');
    expect(render(peer, 'finished')).not.toContain('Resume session');
    expect(render(peer, 'finished')).not.toMatch(/Approve|notes.md/);
    peer.operation = { operationId: 'busy', status: 'pending' };
    const busy = render(peer, 's');
    expect(busy).toMatch(/disabled="".*Deny.*disabled="".*Approve/);
    expect(busy).not.toContain('Sending');
    expect(render(peer, 'finished')).toMatch(/disabled="".*Resume session/);
    peer.phase = 'offline';
    expect(render(peer, 's')).not.toMatch(/notes.md|Approve|Deny/);
    expect(render(peer, 'finished')).not.toContain('Resume session');
  });
  it('directs detect-only requests to the terminal', () => {
    const peer = device('Office');
    const control = peer.workspace?.control;
    if (!control || !peer.workspace) throw Error('Missing control fixture');
    control.approvals = [];
    peer.workspace.sessions[0].activity = 'awaiting_permission';
    expect(render(peer, 's')).toContain('Respond in the terminal');
    expect(render(peer, 's')).not.toMatch(/Approve|Deny/);
    peer.workspace.sessions[0].status = 'Restorable';
    expect(render(peer, 's')).not.toContain('Respond in the terminal');
  });
});
