import { describe, it, expect } from 'vitest';

import {
  activityForSession,
  activitySupersedes,
  cellStateFor,
  classifyForDashboard,
  dashboardToneForState,
  deriveSessionState,
  enteredCurrentStateAt,
  glyphStateFor,
  groupSessionsByState,
  IN_PLAY_WINDOW_MS,
  isFollowingUp,
  isInPlayState,
  isSetAside,
  lastTurnAtMs,
  lastTurnCompletedAtMs,
  pendingAttention,
  plainLanguageStatus,
  rollupSessionStates,
  sortGroupByRecency,
  statusDotColor,
  timelineForSession,
} from './activity';
import type {
  ActivityError,
  ActivityState,
  SessionStateTimeline,
  SessionTerminalBinding,
  ShellSession,
} from './types';

function makeSession(overrides: Partial<ShellSession> = {}): ShellSession {
  return {
    id: 'session-1',
    focusId: 'focus-1',
    title: 'Session',
    agentKind: 'claude_code',
    cwd: '/Users/user/Code/reverie',
    nativeSessionRef: null,
    launchMode: 'new',
    launchPolicyOverride: null,
    status: 'not_started',
    ...overrides,
  };
}

function makeActivity(overrides: Partial<ActivityState> = {}): ActivityState {
  return {
    version: 1,
    sessionId: 'native-1',
    status: 'working',
    updatedAt: '2026-05-28T00:00:00.000Z',
    sequence: 1,
    cwd: '/Users/user/Code/reverie',
    ...overrides,
  };
}

function nonRecoverableError(): ActivityError {
  return {
    category: 'authentication',
    message: 'auth failed',
    recoverable: false,
    occurredAt: '2026-05-28T00:00:00.000Z',
  };
}

function recoverableError(): ActivityError {
  return {
    category: 'rate_limit',
    message: 'slow down',
    recoverable: true,
    occurredAt: '2026-05-28T00:00:00.000Z',
  };
}

describe('activitySupersedes', () => {
  it('accepts a process restart: newer wall-clock time wins over a lower sequence', () => {
    // The Cortex "running session shows idle" bug: the CLI restarts mid-session
    // and its per-run sequence resets to 1, but real time moved forward.
    const prior = makeActivity({ sequence: 115, updatedAt: '2026-06-14T18:04:20.000Z' });
    const next = makeActivity({ sequence: 1, updatedAt: '2026-06-14T18:25:27.631Z' });
    expect(activitySupersedes(next, prior)).toBe(true);
  });

  it('drops a true straggler: older wall-clock time loses even with a higher sequence', () => {
    const prior = makeActivity({ sequence: 1, updatedAt: '2026-06-14T18:25:27.631Z' });
    const next = makeActivity({ sequence: 115, updatedAt: '2026-06-14T18:04:20.000Z' });
    expect(activitySupersedes(next, prior)).toBe(false);
  });

  it('falls back to sequence within one run (equal timestamps)', () => {
    const prior = makeActivity({ sequence: 5, updatedAt: '2026-06-14T18:25:27.631Z' });
    const higher = makeActivity({ sequence: 6, updatedAt: '2026-06-14T18:25:27.631Z' });
    const lower = makeActivity({ sequence: 4, updatedAt: '2026-06-14T18:25:27.631Z' });
    expect(activitySupersedes(higher, prior)).toBe(true);
    expect(activitySupersedes(lower, prior)).toBe(false);
  });

  it('falls back to sequence when a timestamp is unparseable', () => {
    const prior = makeActivity({ sequence: 5, updatedAt: 't' });
    const next = makeActivity({ sequence: 6, updatedAt: 't' });
    expect(activitySupersedes(next, prior)).toBe(true);
  });
});

describe('activityForSession', () => {
  it('returns null when the session has no nativeSessionRef', () => {
    expect(activityForSession(makeSession(), { 'native-1': makeActivity() })).toBeNull();
  });

  it('returns null when nativeSessionRef has no sessionId', () => {
    const session = makeSession({ nativeSessionRef: { kind: 'claude_code', sessionId: null } });
    expect(activityForSession(session, { 'native-1': makeActivity() })).toBeNull();
  });

  it('returns the activity for a matching native session id', () => {
    const session = makeSession({
      nativeSessionRef: { kind: 'claude_code', sessionId: 'native-1' },
    });
    const activity = makeActivity();
    expect(activityForSession(session, { 'native-1': activity })).toBe(activity);
  });

  it('returns null on a lookup miss', () => {
    const session = makeSession({
      nativeSessionRef: { kind: 'claude_code', sessionId: 'missing' },
    });
    expect(activityForSession(session, { 'native-1': makeActivity() })).toBeNull();
  });
});

describe('classifyForDashboard', () => {
  describe('with live activity', () => {
    it('classifies awaiting_permission as attention', () => {
      expect(
        classifyForDashboard(makeSession(), false, makeActivity({ status: 'awaiting_permission' })),
      ).toBe('attention');
    });

    it('classifies a non-recoverable error as attention', () => {
      const activity = makeActivity({ status: 'error', lastError: nonRecoverableError() });
      expect(classifyForDashboard(makeSession(), true, activity)).toBe('attention');
    });

    it('treats a non-recoverable error as attention even while working', () => {
      const activity = makeActivity({ status: 'working', lastError: nonRecoverableError() });
      expect(classifyForDashboard(makeSession(), true, activity)).toBe('attention');
    });

    it('classifies working as live', () => {
      expect(classifyForDashboard(makeSession(), false, makeActivity({ status: 'working' }))).toBe(
        'live',
      );
    });

    it('classifies a raised question (awaiting_response) as attention', () => {
      expect(
        classifyForDashboard(makeSession(), true, makeActivity({ status: 'awaiting_response' })),
      ).toBe('attention');
    });

    it('classifies awaiting_input as live when bound', () => {
      expect(
        classifyForDashboard(makeSession(), true, makeActivity({ status: 'awaiting_input' })),
      ).toBe('live');
    });

    it('classifies awaiting_input as recent when not bound', () => {
      expect(
        classifyForDashboard(makeSession(), false, makeActivity({ status: 'awaiting_input' })),
      ).toBe('recent');
    });

    it('classifies done as recent', () => {
      expect(classifyForDashboard(makeSession(), true, makeActivity({ status: 'done' }))).toBe(
        'recent',
      );
    });

    it('classifies a recoverable error as recent', () => {
      const activity = makeActivity({ status: 'error', lastError: recoverableError() });
      expect(classifyForDashboard(makeSession(), true, activity)).toBe('recent');
    });
  });

  describe('without activity (record fallback)', () => {
    it('classifies restore_failed as attention', () => {
      expect(classifyForDashboard(makeSession({ status: 'restore_failed' }), false, null)).toBe(
        'attention',
      );
    });

    it('classifies running as live', () => {
      expect(classifyForDashboard(makeSession({ status: 'running' }), false, null)).toBe('live');
    });

    it('classifies a bound session as live', () => {
      expect(classifyForDashboard(makeSession({ status: 'not_started' }), true, null)).toBe('live');
    });

    it('falls back to recent otherwise', () => {
      expect(classifyForDashboard(makeSession({ status: 'restorable' }), false, null)).toBe(
        'recent',
      );
      expect(classifyForDashboard(makeSession({ status: 'not_started' }), false, null)).toBe(
        'recent',
      );
    });
  });
});

describe('deriveSessionState', () => {
  it('routes an awaiting-permission ask to blocked and an unrecoverable error to errored', () => {
    expect(
      deriveSessionState(makeSession(), false, makeActivity({ status: 'awaiting_permission' })),
    ).toBe('blocked');
    expect(
      deriveSessionState(
        makeSession(),
        true,
        makeActivity({ status: 'error', lastError: nonRecoverableError() }),
      ),
    ).toBe('errored');
  });

  // Errored is the louder tier: a stuck agent ranks above a blocking ask, even
  // when both signals are present at once.
  it('lets an unrecoverable error win over a blocking ask (errored beats blocked)', () => {
    expect(
      deriveSessionState(
        makeSession(),
        true,
        makeActivity({ status: 'awaiting_permission', lastError: nonRecoverableError() }),
      ),
    ).toBe('errored');
    expect(
      deriveSessionState(
        makeSession(),
        true,
        makeActivity({ status: 'working', lastError: nonRecoverableError() }),
      ),
    ).toBe('errored');
  });

  it('routes only a working signal to active', () => {
    expect(deriveSessionState(makeSession(), false, makeActivity({ status: 'working' }))).toBe(
      'active',
    );
  });

  // A mid-turn question / plan approval the agent raised is a blocking ask, not
  // the at-rest awaiting_input: it must read as blocked and win over working,
  // even for the session you are currently viewing (an AskUserQuestion pause
  // should never sit on screen looking like a busy green agent).
  it('routes a raised question (awaiting_response) to blocked, beating working', () => {
    expect(
      deriveSessionState(makeSession(), true, makeActivity({ status: 'awaiting_response' })),
    ).toBe('blocked');
    expect(
      deriveSessionState(makeSession(), true, makeActivity({ status: 'awaiting_response' }), true),
    ).toBe('blocked');
  });

  // A turn that came to rest is `idle` only once it has been seen: the session
  // was viewed after it completed (lastViewedAt > completion) or is the one on
  // screen now (isViewed). A recoverable error never counts as a completion.
  it('routes a seen awaiting-input or done turn to idle', () => {
    const seen = makeSession({ lastViewedAt: '2026-06-01T00:00:00.000Z' }); // after the 2026-05-28 feed
    expect(deriveSessionState(seen, true, makeActivity({ status: 'awaiting_input' }))).toBe('idle');
    expect(deriveSessionState(seen, false, makeActivity({ status: 'done' }))).toBe('idle');
  });

  it('routes a turn you are currently viewing to idle, even if unseen-by-timestamp', () => {
    expect(deriveSessionState(makeSession(), false, makeActivity({ status: 'done' }), true)).toBe(
      'idle',
    );
  });

  it('routes a recoverable error to idle, never finished', () => {
    expect(
      deriveSessionState(
        makeSession(),
        false,
        makeActivity({ status: 'error', lastError: recoverableError() }),
      ),
    ).toBe('idle');
  });

  describe('finished (a turn finished off-screen, unseen)', () => {
    it('routes an unseen done/awaiting-input turn to finished when not viewed', () => {
      // No lastViewedAt (epoch) -> the 2026 completion is unseen.
      expect(deriveSessionState(makeSession(), false, makeActivity({ status: 'done' }))).toBe(
        'finished',
      );
      expect(
        deriveSessionState(makeSession(), false, makeActivity({ status: 'awaiting_input' })),
      ).toBe('finished');
    });

    it('routes a turn that completed after the last view to finished', () => {
      const session = makeSession({ lastViewedAt: '2026-05-01T00:00:00.000Z' }); // before the feed
      expect(deriveSessionState(session, false, makeActivity({ status: 'done' }))).toBe('finished');
    });

    it('uses turn.endedAt over updatedAt when present', () => {
      const seenBetween = makeSession({ lastViewedAt: '2026-05-28T12:00:00.000Z' });
      // updatedAt is 2026-05-28T00:00 (before the view) but the turn ended after it.
      const activity = makeActivity({
        status: 'done',
        turn: { id: 't', status: 'completed', startedAt: 'x', endedAt: '2026-05-28T18:00:00.000Z' },
      });
      expect(deriveSessionState(seenBetween, false, activity)).toBe('finished');
    });

    // A `done` activity is a SessionEnd: it fires the instant the agent process
    // exits, which is what quitting Reverie does to every running session. Its
    // updatedAt is the quit moment, so a session you already opened would flood
    // back into "Ready for you" on the next launch if we trusted it. The genuine
    // turn rest is restingSince, which a same-class awaiting_input -> done
    // transition never restamps, so a quit-after-view stays idle.
    it('keeps a viewed session idle when a SessionEnd `done` bumps updatedAt past the view', () => {
      const session = makeSession({
        // Looked at it at 14:00, after its turn rested at 12:00.
        lastViewedAt: '2026-06-13T14:00:00.000Z',
        stateTimeline: { restingSince: '2026-06-13T12:00:00.000Z' },
      });
      // Quit at 20:00 -> SessionEnd stamps `done` with updatedAt = quit time.
      const exited = makeActivity({ status: 'done', updatedAt: '2026-06-13T20:00:00.000Z' });
      expect(deriveSessionState(session, false, exited)).toBe('idle');
    });

    it('still flags a genuinely unseen turn whose rest came after the last view', () => {
      const session = makeSession({
        lastViewedAt: '2026-06-13T12:00:00.000Z',
        // The agent finished a turn at 14:00, after you last looked at 12:00.
        stateTimeline: { restingSince: '2026-06-13T14:00:00.000Z' },
      });
      const exited = makeActivity({ status: 'done', updatedAt: '2026-06-13T20:00:00.000Z' });
      expect(deriveSessionState(session, false, exited)).toBe('finished');
    });
  });

  describe('without activity (record fallback)', () => {
    it('routes restore_failed to errored', () => {
      expect(deriveSessionState(makeSession({ status: 'restore_failed' }), false, null)).toBe(
        'errored',
      );
    });

    it('routes a running or bound session to idle, not active (no working signal)', () => {
      expect(deriveSessionState(makeSession({ status: 'running' }), false, null)).toBe('idle');
      expect(deriveSessionState(makeSession({ status: 'not_started' }), true, null)).toBe('idle');
    });

    it('routes a never-launched session to fresh', () => {
      expect(deriveSessionState(makeSession({ status: 'not_started' }), false, null)).toBe('fresh');
    });

    it('routes an exited or resumable session to idle (open resumes it transparently)', () => {
      expect(deriveSessionState(makeSession({ status: 'restorable' }), false, null)).toBe('idle');
      expect(deriveSessionState(makeSession({ status: 'exited' }), false, null)).toBe('idle');
    });
  });
});

describe('isFollowingUp (the user-applied follow-up flag)', () => {
  it('is false when the session has no flag', () => {
    expect(isFollowingUp(makeSession(), null)).toBe(false);
    expect(isFollowingUp(makeSession(), makeActivity({ status: 'awaiting_input' }))).toBe(false);
  });

  it('is true when flagged and the session has not worked since', () => {
    const flagged = makeSession({ flaggedAt: '2026-06-15T00:00:00.000Z' });
    expect(isFollowingUp(flagged, null)).toBe(true);
    expect(isFollowingUp(flagged, makeActivity({ status: 'awaiting_input' }))).toBe(true);
  });

  it('clears (false) once a reply starts a new turn after the flag (live turn start)', () => {
    const flagged = makeSession({ flaggedAt: '2026-06-15T00:00:00.000Z' });
    const replied = makeActivity({
      status: 'working',
      turn: { id: 't', status: 'running', startedAt: '2026-06-15T09:00:00.000Z' },
    });
    expect(isFollowingUp(flagged, replied)).toBe(false);
  });

  it('clears (false) once workingSince advances past the flag (snapshot, between refetches)', () => {
    const flagged = makeSession({
      flaggedAt: '2026-06-15T00:00:00.000Z',
      stateTimeline: { workingSince: '2026-06-15T09:00:00.000Z' },
    });
    expect(isFollowingUp(flagged, null)).toBe(false);
  });

  it('stays set when the only working turn predates the flag (flagged during/after that work)', () => {
    const flagged = makeSession({
      flaggedAt: '2026-06-15T12:00:00.000Z',
      stateTimeline: { workingSince: '2026-06-15T09:00:00.000Z' },
    });
    expect(isFollowingUp(flagged, makeActivity({ status: 'awaiting_input' }))).toBe(true);
  });
});

describe('deriveSessionState (follow-up)', () => {
  // The flag's whole point: viewing a session does not clear it (unlike finished).
  it('routes a seen, flagged at-rest session to followup', () => {
    const session = makeSession({
      flaggedAt: '2026-06-15T00:00:00.000Z',
      lastViewedAt: '2026-06-01T00:00:00.000Z', // after the 2026-05-28 feed: completion is seen
    });
    expect(deriveSessionState(session, true, makeActivity({ status: 'awaiting_input' }))).toBe(
      'followup',
    );
  });

  it('keeps a flagged session in followup even while it is the one on screen', () => {
    const session = makeSession({ flaggedAt: '2026-06-15T00:00:00.000Z' });
    expect(deriveSessionState(session, true, makeActivity({ status: 'done' }), true)).toBe(
      'followup',
    );
  });

  it('lets an unseen completion (Ready for you) win over the flag', () => {
    // Flagged but the latest turn finished off-screen and is unseen: surface it as
    // the fresher "finished" until the user looks.
    const session = makeSession({ flaggedAt: '2026-06-15T00:00:00.000Z' });
    expect(deriveSessionState(session, false, makeActivity({ status: 'done' }))).toBe('finished');
  });

  it('lets active work win over the flag (a reply in progress reads truthfully)', () => {
    const session = makeSession({ flaggedAt: '2026-06-15T00:00:00.000Z' });
    expect(deriveSessionState(session, true, makeActivity({ status: 'working' }))).toBe('active');
  });

  it('routes a flagged session with no activity feed to followup', () => {
    const session = makeSession({ status: 'exited', flaggedAt: '2026-06-15T00:00:00.000Z' });
    expect(deriveSessionState(session, false, null)).toBe('followup');
  });
});

describe('deriveSessionState (your turn / in play)', () => {
  const rest = '2026-12-10T12:00:00.000Z';
  const restMs = Date.parse(rest);
  const seenAfterRest = {
    lastViewedAt: '2026-12-10T12:05:00.000Z',
    nativeSessionRef: { kind: 'claude_code' as const, sessionId: 'native-1' },
    stateTimeline: { workingSince: '2026-12-10T11:50:00.000Z', restingSince: rest },
  };
  const resting = makeActivity({
    status: 'awaiting_input',
    updatedAt: rest,
    turn: { id: 't', status: 'completed', startedAt: '2026-12-10T11:50:00.000Z', endedAt: rest },
  });

  it('keeps a seen, at-rest session in play inside the window', () => {
    const s = makeSession(seenAfterRest);
    expect(deriveSessionState(s, true, resting, false, restMs + 60_000)).toBe('yourturn');
    // Viewing it does not drop it out: reading the output is not handling it.
    expect(deriveSessionState(s, true, resting, true, restMs + 60_000)).toBe('yourturn');
    expect(cellStateFor(s, true, resting, false, restMs + 60_000)).toBe('yourturn');
  });

  it('settles to idle once the window passes', () => {
    const s = makeSession(seenAfterRest);
    expect(deriveSessionState(s, true, resting, false, restMs + IN_PLAY_WINDOW_MS)).toBe('idle');
  });

  it('settles to idle when set aside, until the next turn', () => {
    const aside = makeSession({ ...seenAfterRest, setAsideAt: '2026-12-10T13:00:00.000Z' });
    expect(isSetAside(aside, resting)).toBe(true);
    expect(deriveSessionState(aside, true, resting, false, restMs + 60_000)).toBe('idle');

    // A new turn after the marker supersedes it.
    const replied = makeActivity({
      status: 'working',
      updatedAt: '2026-12-10T14:00:00.000Z',
      turn: { id: 't2', status: 'running', startedAt: '2026-12-10T14:00:00.000Z' },
    });
    expect(isSetAside(aside, replied)).toBe(false);
    expect(deriveSessionState(aside, true, replied, false, restMs + 60_000)).toBe('active');
  });

  it('applies the window to sessions with no live activity feed', () => {
    const s = makeSession({ status: 'restorable', stateTimeline: { restingSince: rest } });
    expect(deriveSessionState(s, false, null, false, restMs + 60_000)).toBe('yourturn');
    expect(deriveSessionState(s, false, null, false, restMs + IN_PLAY_WINDOW_MS + 1)).toBe('idle');
  });

  it('never puts a never-launched session in play', () => {
    const s = makeSession({ stateTimeline: { createdAt: rest } });
    expect(deriveSessionState(s, false, null, false, restMs + 60_000)).toBe('fresh');
  });

  it('shows the follow-up flag with the your-turn ring', () => {
    const s = makeSession({ ...seenAfterRest, flaggedAt: '2026-12-10T12:10:00.000Z' });
    expect(deriveSessionState(s, true, resting, false, restMs + 60_000)).toBe('followup');
    expect(cellStateFor(s, true, resting, false, restMs + 60_000)).toBe('yourturn');
  });

  it('reads the last turn from the freshest signal', () => {
    const s = makeSession(seenAfterRest);
    expect(lastTurnAtMs(s, resting)).toBe(restMs);
    expect(lastTurnAtMs(makeSession(), null)).toBeNull();
  });

  it('counts only dormant and fresh sessions as out of play', () => {
    expect(isInPlayState('idle')).toBe(false);
    expect(isInPlayState('fresh')).toBe(false);
    for (const state of [
      'errored',
      'blocked',
      'active',
      'finished',
      'followup',
      'yourturn',
    ] as const)
      expect(isInPlayState(state)).toBe(true);
  });
});

describe('dashboardToneForState', () => {
  it('maps states to card tones', () => {
    expect(dashboardToneForState('errored')).toBe('attention');
    expect(dashboardToneForState('blocked')).toBe('attention');
    expect(dashboardToneForState('active')).toBe('live');
    expect(dashboardToneForState('finished')).toBe('recent'); // no status hue; distinguished by the cell
    expect(dashboardToneForState('followup')).toBe('recent'); // a quiet user marker, not a status hue
    expect(dashboardToneForState('idle')).toBe('recent');
    expect(dashboardToneForState('fresh')).toBe('recent');
  });
});

describe('lastTurnCompletedAtMs', () => {
  it('is null when there is no activity or the agent has not come to rest', () => {
    expect(lastTurnCompletedAtMs(null)).toBeNull();
    expect(lastTurnCompletedAtMs(makeActivity({ status: 'working' }))).toBeNull();
    expect(lastTurnCompletedAtMs(makeActivity({ status: 'awaiting_permission' }))).toBeNull();
    expect(
      lastTurnCompletedAtMs(makeActivity({ status: 'error', lastError: recoverableError() })),
    ).toBeNull();
  });

  it('returns the rest time for done / awaiting_input, preferring turn.endedAt', () => {
    expect(lastTurnCompletedAtMs(makeActivity({ status: 'done' }))).toBe(
      Date.parse('2026-05-28T00:00:00.000Z'),
    );
    const withTurn = makeActivity({
      status: 'awaiting_input',
      turn: { id: 't', status: 'completed', startedAt: 'x', endedAt: '2026-05-28T18:00:00.000Z' },
    });
    expect(lastTurnCompletedAtMs(withTurn)).toBe(Date.parse('2026-05-28T18:00:00.000Z'));
  });
});

describe('groupSessionsByState', () => {
  it('partitions sessions into the state buckets', () => {
    const running = makeSession({ id: 'a', status: 'running' }); // no feed -> idle
    const fresh = makeSession({ id: 'b', status: 'not_started' });
    const resumable = makeSession({ id: 'c', status: 'restorable' }); // exited but resumable -> idle
    const failed = makeSession({ id: 'd', status: 'restore_failed' });
    const bindings: Record<string, SessionTerminalBinding> = {};
    const groups = groupSessionsByState([running, fresh, resumable, failed], bindings, {});
    expect(groups.idle.map(s => s.id)).toEqual(['a', 'c']);
    expect(groups.fresh.map(s => s.id)).toEqual(['b']);
    expect(groups.errored.map(s => s.id)).toEqual(['d']);
    expect(groups.active).toHaveLength(0);
  });

  it('puts a session with a live working signal in active', () => {
    const session = makeSession({
      id: 'x',
      nativeSessionRef: { kind: 'claude_code', sessionId: 'n1' },
    });
    const groups = groupSessionsByState([session], {}, { n1: makeActivity({ status: 'working' }) });
    expect(groups.active.map(s => s.id)).toEqual(['x']);
    expect(groups.idle).toHaveLength(0);
  });

  it('puts an unseen finished turn in finished, but not the session being viewed', () => {
    const done = makeActivity({ status: 'done' });
    const a = makeSession({ id: 'a', nativeSessionRef: { kind: 'claude_code', sessionId: 'na' } });
    const b = makeSession({ id: 'b', nativeSessionRef: { kind: 'claude_code', sessionId: 'nb' } });
    const activity = { na: done, nb: done };
    // Nothing viewed: both unseen completions land in finished.
    let groups = groupSessionsByState([a, b], {}, activity);
    expect(groups.finished.map(s => s.id)).toEqual(['a', 'b']);
    // Viewing 'a' keeps it out of finished (it falls back to idle).
    groups = groupSessionsByState([a, b], {}, activity, 'a');
    expect(groups.finished.map(s => s.id)).toEqual(['b']);
    expect(groups.idle.map(s => s.id)).toEqual(['a']);
  });
});

describe('rollupSessionStates', () => {
  it('counts attention/active/finished and never lets finished raise the tone', () => {
    const working = makeSession({
      id: 'w',
      nativeSessionRef: { kind: 'claude_code', sessionId: 'nw' },
    });
    const finished = makeSession({
      id: 'f',
      nativeSessionRef: { kind: 'claude_code', sessionId: 'nf' },
    });
    const rollup = rollupSessionStates(
      [working, finished],
      {},
      {
        nw: makeActivity({ status: 'working' }),
        nf: makeActivity({ status: 'done' }),
      },
    );
    expect(rollup).toMatchObject({ total: 2, active: 1, finished: 1, attention: 0 });
    expect(rollup.tone).toBe('live'); // active wins; finished is invitational, not a tone

    const onlyFinished = rollupSessionStates(
      [finished],
      {},
      { nf: makeActivity({ status: 'done' }) },
    );
    expect(onlyFinished).toMatchObject({ finished: 1, tone: 'recent' });
  });

  it('does not count the viewed session as finished', () => {
    const finished = makeSession({
      id: 'f',
      nativeSessionRef: { kind: 'claude_code', sessionId: 'nf' },
    });
    const rollup = rollupSessionStates(
      [finished],
      {},
      { nf: makeActivity({ status: 'done' }) },
      'f',
    );
    expect(rollup.finished).toBe(0);
  });
});

describe('cellStateFor', () => {
  it('maps an unseen completion to the finished cell', () => {
    expect(cellStateFor(makeSession(), false, makeActivity({ status: 'done' }))).toBe('finished');
  });

  it('keeps a non-recoverable error as the error cell, not finished', () => {
    expect(
      cellStateFor(
        makeSession(),
        false,
        makeActivity({ status: 'error', lastError: nonRecoverableError() }),
      ),
    ).toBe('error');
  });

  it('does not show finished for the session being viewed', () => {
    expect(cellStateFor(makeSession(), false, makeActivity({ status: 'done' }), true)).toBe('idle');
  });
});

describe('plainLanguageStatus', () => {
  describe('with live activity', () => {
    it('reports awaiting_permission', () => {
      expect(
        plainLanguageStatus(makeSession(), false, makeActivity({ status: 'awaiting_permission' })),
      ).toBe('Needs your approval');
    });

    it('reports a raised question (awaiting_response) as needing your answer', () => {
      expect(
        plainLanguageStatus(makeSession(), true, makeActivity({ status: 'awaiting_response' })),
      ).toBe('Needs your answer');
    });

    it('prefers a tool displaySummary while working', () => {
      const activity = makeActivity({
        status: 'working',
        activeTools: [
          { toolCallId: 't1', toolName: 'bash', startedAt: 'now', displaySummary: 'Running tests' },
        ],
      });
      expect(plainLanguageStatus(makeSession(), true, activity)).toBe('Running tests');
    });

    it('falls back to the tool name while working without a summary', () => {
      const activity = makeActivity({
        status: 'working',
        activeTools: [
          { toolCallId: 't1', toolName: 'bash', startedAt: 'now', displaySummary: null },
        ],
      });
      expect(plainLanguageStatus(makeSession(), true, activity)).toBe('Running bash');
    });

    it('reports a generic Working when there is no active tool', () => {
      expect(
        plainLanguageStatus(
          makeSession(),
          true,
          makeActivity({ status: 'working', activeTools: [] }),
        ),
      ).toBe('Working');
      expect(plainLanguageStatus(makeSession(), true, makeActivity({ status: 'working' }))).toBe(
        'Working',
      );
    });

    it('reports a seen awaiting_input/done turn as waiting, regardless of bound state', () => {
      const seen = makeSession({ lastViewedAt: '2026-06-01T00:00:00.000Z' });
      expect(plainLanguageStatus(seen, true, makeActivity({ status: 'awaiting_input' }))).toBe(
        'Waiting for you',
      );
      expect(plainLanguageStatus(seen, false, makeActivity({ status: 'awaiting_input' }))).toBe(
        'Waiting for you',
      );
      expect(plainLanguageStatus(seen, true, makeActivity({ status: 'done' }))).toBe(
        'Waiting for you',
      );
    });

    it('reports an unseen, off-screen completion as "Ready for you"', () => {
      // No lastViewedAt -> the completion is unseen; not currently viewed.
      expect(plainLanguageStatus(makeSession(), false, makeActivity({ status: 'done' }))).toBe(
        'Ready for you',
      );
      expect(
        plainLanguageStatus(makeSession(), false, makeActivity({ status: 'awaiting_input' })),
      ).toBe('Ready for you');
      // The one on screen is never "Ready for you" (you are looking at it).
      expect(
        plainLanguageStatus(makeSession(), false, makeActivity({ status: 'done' }), true),
      ).toBe('Waiting for you');
    });

    it('distinguishes recovered and unrecovered errors', () => {
      expect(
        plainLanguageStatus(
          makeSession(),
          true,
          makeActivity({ status: 'error', lastError: recoverableError() }),
        ),
      ).toBe('Recovered from error');
      expect(
        plainLanguageStatus(
          makeSession(),
          true,
          makeActivity({ status: 'error', lastError: nonRecoverableError() }),
        ),
      ).toBe('Errored');
      expect(
        plainLanguageStatus(
          makeSession(),
          true,
          makeActivity({ status: 'error', lastError: null }),
        ),
      ).toBe('Errored');
    });
  });

  describe('without activity (record fallback)', () => {
    it('reports restore_failed as needing attention', () => {
      expect(plainLanguageStatus(makeSession({ status: 'restore_failed' }), false, null)).toBe(
        'Needs your attention',
      );
    });

    it('reports running, resumable, and exited sessions all as "Waiting for you"', () => {
      expect(plainLanguageStatus(makeSession({ status: 'running' }), false, null)).toBe(
        'Waiting for you',
      );
      expect(plainLanguageStatus(makeSession({ status: 'not_started' }), true, null)).toBe(
        'Waiting for you',
      );
      expect(plainLanguageStatus(makeSession({ status: 'restorable' }), false, null)).toBe(
        'Waiting for you',
      );
      const withNative = makeSession({
        status: 'not_started',
        nativeSessionRef: { kind: 'claude_code', sessionId: 'n1' },
      });
      expect(plainLanguageStatus(withNative, false, null)).toBe('Waiting for you');
      expect(plainLanguageStatus(makeSession({ status: 'exited' }), false, null)).toBe(
        'Waiting for you',
      );
    });

    it('reports a never-launched session as "Ready to start"', () => {
      expect(plainLanguageStatus(makeSession({ status: 'not_started' }), false, null)).toBe(
        'Ready to start',
      );
    });
  });
});

describe('statusDotColor', () => {
  it('maps each tone to its CSS variable', () => {
    expect(statusDotColor('attention')).toBe('var(--warn)');
    expect(statusDotColor('live')).toBe('var(--good)');
    expect(statusDotColor('recent')).toBe('var(--text-4)');
  });
});

describe('glyphStateFor', () => {
  it('returns working when the activity is working', () => {
    expect(glyphStateFor(makeActivity({ status: 'working' }), 'live')).toBe('working');
  });

  it('returns attention when awaiting permission', () => {
    expect(glyphStateFor(makeActivity({ status: 'awaiting_permission' }), 'recent')).toBe(
      'attention',
    );
  });

  it('returns attention for a raised question (awaiting_response)', () => {
    expect(glyphStateFor(makeActivity({ status: 'awaiting_response' }), 'recent')).toBe(
      'attention',
    );
  });

  it('returns attention when the tone is attention even without activity', () => {
    expect(glyphStateFor(null, 'attention')).toBe('attention');
  });

  it('returns error for a non-recoverable error activity', () => {
    expect(
      glyphStateFor(makeActivity({ status: 'error', lastError: nonRecoverableError() }), 'recent'),
    ).toBe('error');
  });

  it('returns idle for a recoverable error activity', () => {
    expect(
      glyphStateFor(makeActivity({ status: 'error', lastError: recoverableError() }), 'recent'),
    ).toBe('idle');
  });

  it('returns idle when there is no activity and the tone is not attention', () => {
    expect(glyphStateFor(null, 'live')).toBe('idle');
    expect(glyphStateFor(null, 'recent')).toBe('idle');
  });

  it('returns idle for done/awaiting_input activity in a non-attention tone', () => {
    expect(glyphStateFor(makeActivity({ status: 'done' }), 'recent')).toBe('idle');
    expect(glyphStateFor(makeActivity({ status: 'awaiting_input' }), 'live')).toBe('idle');
  });
});

function timeline(overrides: Partial<SessionStateTimeline> = {}): SessionStateTimeline {
  return { ...overrides };
}

describe('enteredCurrentStateAt', () => {
  it('keys each group off its own marker', () => {
    const tl = timeline({
      createdAt: '2026-06-06T10:00:00.000Z',
      workingSince: '2026-06-06T11:00:00.000Z',
      restingSince: '2026-06-06T12:00:00.000Z',
      blockedSince: '2026-06-06T13:00:00.000Z',
      exitedAt: '2026-06-06T12:30:00.000Z',
    });
    const session = makeSession();
    expect(enteredCurrentStateAt('fresh', session, tl, null)).toBe(
      Date.parse('2026-06-06T10:00:00.000Z'),
    );
    expect(enteredCurrentStateAt('active', session, tl, null)).toBe(
      Date.parse('2026-06-06T11:00:00.000Z'),
    );
    expect(enteredCurrentStateAt('blocked', session, tl, null)).toBe(
      Date.parse('2026-06-06T13:00:00.000Z'),
    );
  });

  it('uses the most recent of rest / exit / last-viewed for idle', () => {
    const tl = timeline({
      restingSince: '2026-06-06T12:00:00.000Z',
      exitedAt: '2026-06-06T12:30:00.000Z',
    });
    const session = makeSession({ lastViewedAt: '2026-06-06T13:15:00.000Z' });
    expect(enteredCurrentStateAt('idle', session, tl, null)).toBe(
      Date.parse('2026-06-06T13:15:00.000Z'),
    );
  });

  it('prefers the live turn-completion time for finished, falling back to restingSince', () => {
    const session = makeSession();
    const activity = makeActivity({
      status: 'done',
      turn: {
        id: 't',
        status: 'completed',
        startedAt: '2026-06-06T11:00:00.000Z',
        endedAt: '2026-06-06T14:00:00.000Z',
      },
    });
    expect(enteredCurrentStateAt('finished', session, timeline(), activity)).toBe(
      Date.parse('2026-06-06T14:00:00.000Z'),
    );
    // No live activity: fall back to the persisted marker.
    expect(
      enteredCurrentStateAt(
        'finished',
        session,
        timeline({ restingSince: '2026-06-06T09:00:00.000Z' }),
        null,
      ),
    ).toBe(Date.parse('2026-06-06T09:00:00.000Z'));
  });

  it('returns null when the relevant marker is missing', () => {
    expect(enteredCurrentStateAt('active', makeSession(), timeline(), null)).toBeNull();
    expect(enteredCurrentStateAt('fresh', makeSession(), null, null)).toBeNull();
  });
});

describe('timelineForSession', () => {
  it('falls back to the snapshot timeline when there is no live copy', () => {
    const session = makeSession({ stateTimeline: timeline({ workingSince: 'a' }) });
    expect(timelineForSession(session, {})).toEqual(timeline({ workingSince: 'a' }));
  });

  it('merges live and snapshot per-field, taking the later timestamp', () => {
    const session = makeSession({
      nativeSessionRef: { kind: 'claude_code', sessionId: 'native-1' },
      // Snapshot is the only source of exitedAt; live is fresher for workingSince.
      stateTimeline: timeline({
        workingSince: '2026-06-06T11:00:00.000Z',
        exitedAt: '2026-06-06T12:30:00.000Z',
      }),
    });
    const live = { 'native-1': timeline({ workingSince: '2026-06-06T11:30:00.000Z' }) };
    const merged = timelineForSession(session, live);
    expect(merged?.workingSince).toBe('2026-06-06T11:30:00.000Z');
    expect(merged?.exitedAt).toBe('2026-06-06T12:30:00.000Z');
  });
});

describe('sortGroupByRecency', () => {
  it('orders a group most-recent transition first', () => {
    const older = makeSession({ id: 'older', stateTimeline: timeline({ workingSince: 'A' }) });
    const newer = makeSession({ id: 'newer', stateTimeline: timeline({ workingSince: 'B' }) });
    // 'A' < 'B' chronologically (ISO compares fine here for the assert).
    const ordered = sortGroupByRecency([older, newer], 'active', {}, {});
    expect(ordered.map(s => s.id)).toEqual(['newer', 'older']);
  });

  it('sorts sessions with no known time last, keeping their manual order', () => {
    const withTime = makeSession({
      id: 'with',
      sortOrder: 30,
      stateTimeline: timeline({ workingSince: '2026-06-06T12:00:00.000Z' }),
    });
    const noTimeA = makeSession({ id: 'a', sortOrder: 10 });
    const noTimeB = makeSession({ id: 'b', sortOrder: 20 });
    const ordered = sortGroupByRecency([noTimeB, withTime, noTimeA], 'active', {}, {});
    // The timed one leads; the untimed ones follow in sortOrder order.
    expect(ordered.map(s => s.id)).toEqual(['with', 'a', 'b']);
  });
});

describe('neutral prompt state', () => {
  it('opening a conversation stays idle without creating a review notification', () => {
    const session = makeSession({
      status: 'running',
      launchMode: 'resume',
      nativeSessionRef: { kind: 'codex_cli', sessionId: 'native-1', adapterPayload: null },
      lastViewedAt: '2026-10-10T12:00:00.000Z',
    });
    const opened = makeActivity({ status: 'idle', updatedAt: '2026-10-10T12:00:01.000Z' });
    expect(lastTurnCompletedAtMs(opened)).toBeNull();
    expect(deriveSessionState(session, true, opened, false)).toBe('idle');
    expect(cellStateFor(session, true, opened, false)).toBe('idle');
    const complete = makeActivity({
      status: 'awaiting_input',
      updatedAt: '2026-10-10T12:00:02.000Z',
    });
    expect(deriveSessionState(session, true, complete, false)).toBe('finished');
  });
});

describe('agent attention (the attention bridge tool)', () => {
  const attention = { message: 'Pick a migration strategy', raisedAt: '2026-05-28T00:05:00.000Z' };
  const working = makeActivity({
    status: 'working',
    turn: { id: 't', status: 'running', startedAt: '2026-05-28T00:00:00.000Z' },
  });

  it('stands until a turn starts after it', () => {
    const session = makeSession({ attention });
    expect(pendingAttention(session, working)).toEqual(attention);
    const replied = makeActivity({
      status: 'working',
      turn: { id: 't2', status: 'running', startedAt: '2026-05-28T00:06:00.000Z' },
    });
    expect(pendingAttention(session, replied)).toBeNull();
    // The persisted workingSince alone also supersedes it (no live feed yet).
    const resumed = makeSession({
      attention,
      stateTimeline: { workingSince: '2026-05-28T00:07:00.000Z' },
    });
    expect(pendingAttention(resumed, null)).toBeNull();
    expect(pendingAttention(makeSession(), working)).toBeNull();
  });

  it('reads as blocked and attention even while the agent keeps working', () => {
    const session = makeSession({ attention, status: 'running' });
    expect(deriveSessionState(session, true, working)).toBe('blocked');
    expect(classifyForDashboard(session, true, working)).toBe('attention');
    expect(plainLanguageStatus(session, true, working)).toBe('Pick a migration strategy');
    // A session with no activity feed still surfaces it.
    expect(deriveSessionState(makeSession({ attention }), false, null)).toBe('blocked');
  });

  it('never outranks an unrecoverable error or hides a permission ask', () => {
    const errored = makeActivity({ status: 'working', lastError: nonRecoverableError() });
    expect(deriveSessionState(makeSession({ attention }), true, errored)).toBe('errored');
    const asking = makeActivity({ status: 'awaiting_permission' });
    expect(plainLanguageStatus(makeSession({ attention }), true, asking)).toBe(
      'Needs your approval',
    );
  });

  it('orders the blocked group by when the agent raised it', () => {
    const session = makeSession({ attention });
    expect(enteredCurrentStateAt('blocked', session, {}, working)).toBe(
      Date.parse(attention.raisedAt),
    );
  });
});
