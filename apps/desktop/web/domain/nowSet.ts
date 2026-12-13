import { activeGeneralSessions, activeSessionsInFocus } from './session';
import type { ShellSession, WorkspaceShellSnapshot } from './types';

// The sidebar's "Now" working set, laid out the way the user already holds it in
// their head: the same order as the tree below it (General first, then projects
// in sidebar order, topics in topic order, sessions in session order), broken
// into runs that share a project and topic so each run carries one small
// "project / topic" label. Membership is decided by the caller (see
// isInPlayState); this module only owns order and grouping, so a session's
// position in Now never moves while it stays in play.

export interface NowRun {
  // Stable key for React: the focus id (General's sessions collapse into one run).
  key: string;
  // The project name, or null for General.
  projectName: string | null;
  // The topic title, or null for General (which has no visible topic).
  topicTitle: string | null;
  sessions: ShellSession[];
}

export const EARLIER_WINDOW_MS = 7 * 24 * 60 * 60 * 1000;

const GENERAL_RUN_KEY = 'general';

function bySortOrder<T extends { sortOrder?: number }>(a: T, b: T): number {
  return (a.sortOrder ?? 0) - (b.sortOrder ?? 0);
}

// Every non-archived session in tree order, each with the run it belongs to.
// Shared by Now and Earlier so both lists read in the same order as the tree.
function sessionsInTreeOrder(
  shell: WorkspaceShellSnapshot,
): Array<{ session: ShellSession; run: Omit<NowRun, 'sessions'> }> {
  const out: Array<{ session: ShellSession; run: Omit<NowRun, 'sessions'> }> = [];
  const generalRun = { key: GENERAL_RUN_KEY, projectName: null, topicTitle: null };
  for (const session of activeGeneralSessions(shell).slice().sort(bySortOrder)) {
    out.push({ session, run: generalRun });
  }
  const projects = shell.projects.filter(project => !project.archived).sort(bySortOrder);
  for (const project of projects) {
    const focuses = shell.focuses
      .filter(focus => !focus.archived && focus.projectId === project.id)
      .sort(bySortOrder);
    for (const focus of focuses) {
      const run = { key: focus.id, projectName: project.name, topicTitle: focus.title };
      for (const session of activeSessionsInFocus(shell, focus.id).slice().sort(bySortOrder)) {
        out.push({ session, run });
      }
    }
  }
  return out;
}

// Group the sessions `include` accepts into consecutive runs, in tree order.
export function buildNowRuns(
  shell: WorkspaceShellSnapshot,
  include: (session: ShellSession) => boolean,
): NowRun[] {
  const runs: NowRun[] = [];
  for (const { session, run } of sessionsInTreeOrder(shell)) {
    if (!include(session)) continue;
    const last = runs[runs.length - 1];
    if (last && last.key === run.key) last.sessions.push(session);
    else runs.push({ ...run, sessions: [session] });
  }
  return runs;
}

// The run's label as one line, e.g. "cortex / evals", or "General".
export function nowRunLabel(run: NowRun, generalLabel: string): string {
  if (run.projectName == null) return generalLabel;
  return run.topicTitle ? `${run.projectName} / ${run.topicTitle}` : run.projectName;
}
