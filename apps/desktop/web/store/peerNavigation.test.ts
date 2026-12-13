import { describe, expect, it } from 'vitest';
import type { NowRun, ShellSession } from '../domain';
import type { PeerDevice } from './peerDevices';
import { deviceTree, mixedNow, remoteTerminalTarget } from './peerNavigation';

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
    expect(tree.topics.get('t')?.canCreate).toBe(false);
    expect(mixedNow([], 'General', 'Laptop', () => 0, [tree])).toEqual([]);
  });
});
