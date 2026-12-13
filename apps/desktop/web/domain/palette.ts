import { isFocusEffectivelyArchived, isSessionEffectivelyArchived } from './archive';
import type { ActivityState, PaletteEntry, WorkspaceShellSnapshot } from './types';

// Pure command-palette index: flatten the shell snapshot into focus + session
// entries, then substring-filter them.

export function buildPaletteEntries(
  shell: WorkspaceShellSnapshot,
  cortexActivity: Record<string, ActivityState>,
): PaletteEntry[] {
  const entries: PaletteEntry[] = [];
  for (const focus of shell.focuses) {
    if (isFocusEffectivelyArchived(focus, shell)) continue;
    const project = focus.projectId
      ? (shell.projects.find(p => p.id === focus.projectId) ?? null)
      : null;
    entries.push({
      kind: 'focus',
      id: focus.id,
      title: focus.title,
      projectId: focus.projectId ?? null,
      projectName: project?.name ?? null,
      // The focus is active here, so an effectively-archived session under it is
      // exactly one the user archived on its own.
      sessionCount: shell.sessions.filter(s => s.focusId === focus.id && !s.archived).length,
    });
  }
  for (const session of shell.sessions) {
    if (isSessionEffectivelyArchived(session, shell)) continue;
    const focus = shell.focuses.find(f => f.id === session.focusId);
    if (!focus) continue;
    const project = focus.projectId
      ? (shell.projects.find(p => p.id === focus.projectId) ?? null)
      : null;
    const breadcrumb = project ? `${project.name} · ${focus.title}` : focus.title;
    const cortexId = session.nativeSessionRef?.sessionId;
    const activity = cortexId ? (cortexActivity[cortexId] ?? null) : null;
    entries.push({ kind: 'session', session, breadcrumb, activity });
  }
  return entries;
}

export function paletteHaystack(entry: PaletteEntry): string {
  if (entry.kind === 'remote') {
    return [entry.title, entry.breadcrumb, entry.agentKind, entry.deviceName]
      .filter(Boolean)
      .join(' ')
      .toLowerCase();
  }
  if (entry.kind === 'focus') {
    return [entry.title, entry.projectName, entry.deviceName]
      .filter(Boolean)
      .join(' ')
      .toLowerCase();
  }
  return [
    entry.session.title,
    entry.breadcrumb,
    entry.session.cwd,
    entry.session.agentKind,
    entry.session.customTitle,
    entry.deviceName,
  ]
    .filter(Boolean)
    .join(' ')
    .toLowerCase();
}

export function filterPalette(entries: PaletteEntry[], query: string): PaletteEntry[] {
  const needle = query.trim().toLowerCase();
  if (needle.length === 0) return entries.slice(0, 25);
  // Simple substring filter; small workspace sizes make a fancier matcher
  // unnecessary for v1. If results explode we can swap in a fuse-style scorer.
  return entries.filter(entry => paletteHaystack(entry).includes(needle)).slice(0, 25);
}
