import { createElement } from 'react';
import { renderToStaticMarkup } from 'react-dom/server';
import { describe, expect, it, vi } from 'vitest';
import { PeerStage } from '../components/session/PeerWorkspaceStage';
import { RemoteRow } from '../components/nav/DeviceProjects';
import type { NowRun, ShellSession } from '../domain';
import type { PeerDevice } from './peerDevices';
import { deviceTree, mixedNow, remoteTerminalTarget } from './peerNavigation';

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
        targets: [{ topicId: 't', agent: 'Codex CLI', policyRevision: 'rev' }],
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

describe('remote session controls', () => {
  function render(peer: PeerDevice, sessionId: string) {
    const run = vi.fn();
    const markup = renderToStaticMarkup(
      createElement(PeerStage, {
        selection: { deviceId: peer.id, topicId: 't', sessionId },
        tree: deviceTree(peer),
        peers: {
          native: true,
          state: { localName: 'Laptop', devices: [peer] },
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

  it('opens the shared terminal stage and shows permission actions in place', () => {
    const peer = device('Office');
    const session = deviceTree(peer).projects[0].topics[0].sessions[0];
    const row = renderToStaticMarkup(
      createElement(RemoteRow, { deviceId: peer.id, session, online: true, onOpen: vi.fn() }),
    );
    expect(row).toContain('Needs permission');
    const live = render(peer, 's');
    expect(live).toMatch(/session-tabs.*Read.*notes.md.*Deny.*Approve.*live-terminal/);
    expect(live).not.toMatch(/<dialog|Open terminal|Detach|data-drop-zone/);
    expect(render(peer, 'finished')).toContain('Resume session');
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
