import { describe, it, expect } from 'vitest';

import { buildNowRuns, groupNowRunsByProject, nowRunLabel } from './nowSet';
import type { ShellFocus, ShellProject, ShellSession, WorkspaceShellSnapshot } from './types';

function session(id: string, focusId: string, sortOrder: number): ShellSession {
  return {
    id,
    focusId,
    title: id,
    agentKind: 'claude_code',
    cwd: '/tmp',
    nativeSessionRef: null,
    launchMode: 'new',
    launchPolicyOverride: null,
    status: 'restorable',
    sortOrder,
  };
}

function focus(id: string, projectId: string | null, sortOrder: number): ShellFocus {
  return { id, projectId, title: id, description: null, sortOrder, archived: false };
}

function project(id: string, sortOrder: number): ShellProject {
  return { id, name: id, path: `/tmp/${id}`, archived: false, sortOrder };
}

function makeShell(): WorkspaceShellSnapshot {
  return {
    workspace: {
      id: 'w',
      name: 'w',
      generalLabel: 'General',
      defaultLaunchPolicy: {},
    },
    projects: [project('beta', 2), project('alpha', 1)],
    focuses: [
      focus('general', null, 0),
      focus('alpha-b', 'alpha', 2),
      focus('alpha-a', 'alpha', 1),
      focus('beta-a', 'beta', 1),
    ],
    sessions: [
      session('beta-a-1', 'beta-a', 0),
      session('alpha-b-1', 'alpha-b', 0),
      session('alpha-a-2', 'alpha-a', 2),
      session('alpha-a-1', 'alpha-a', 1),
      session('general-1', 'general', 0),
      { ...session('alpha-a-archived', 'alpha-a', 0), archived: true },
    ],
  } as WorkspaceShellSnapshot;
}

describe('buildNowRuns', () => {
  it('keeps tree order: General, then projects, topics, and sessions by sort order', () => {
    const runs = buildNowRuns(makeShell(), () => true);
    expect(runs.map(run => run.key)).toEqual(['general', 'alpha-a', 'alpha-b', 'beta-a']);
    expect(runs[1].sessions.map(s => s.id)).toEqual(['alpha-a-1', 'alpha-a-2']);
  });

  it('drops sessions the caller excludes and runs left empty', () => {
    const runs = buildNowRuns(makeShell(), s => s.id === 'alpha-b-1' || s.id === 'beta-a-1');
    expect(runs.map(run => run.key)).toEqual(['alpha-b', 'beta-a']);
  });

  it('labels runs "project / topic", and General by its label', () => {
    const runs = buildNowRuns(makeShell(), () => true);
    expect(nowRunLabel(runs[0], 'General')).toBe('General');
    expect(nowRunLabel(runs[1], 'General')).toBe('alpha / alpha-a');
  });

  it('groups runs under their project, General first', () => {
    const groups = groupNowRunsByProject(buildNowRuns(makeShell(), () => true));
    expect(groups.map(group => group.projectName)).toEqual([null, 'alpha', 'beta']);
    expect(groups[1].runs.map(run => run.topicTitle)).toEqual(['alpha-a', 'alpha-b']);
  });
});
