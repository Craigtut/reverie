import { useEffect, useRef } from 'react';

import { errorMessage } from '../domain';
import type { ShellSession } from '../domain';
import { useNavigationStore, useShellStore, useUiStore } from '../store';
import { listen } from '../services/runtime';
import type { TerminalSession } from './useTerminalSession';
import type { WorkspaceModel } from './useWorkspaceModel';

interface ShellNavigationOptions {
  model: WorkspaceModel;
  terminal: TerminalSession;
}

// Navigation intents: selecting/opening a session (which launches or resumes
// it), opening a focus or its history, and jumping home. Also the safety-net
// effect that auto-launches a selected-but-idle session once. Reads the current
// selection straight from the navigation store; the shell snapshot from the
// shell store. No selection refs: opens always run on a later interaction than
// the store write that set the selection, so the store is already current.
export function useShellNavigation({ model, terminal }: ShellNavigationOptions) {
  const setSelectedProjectId = useNavigationStore(s => s.setSelectedProjectId);
  const setSelectedFocusId = useNavigationStore(s => s.setSelectedFocusId);
  const setSelectedSessionId = useNavigationStore(s => s.setSelectedSessionId);
  const setCreationMode = useNavigationStore(s => s.setCreationMode);
  const setSurfaceMode = useNavigationStore(s => s.setSurfaceMode);
  const revealFocus = useNavigationStore(s => s.revealFocus);
  const revealProject = useNavigationStore(s => s.revealProject);
  const appendLog = useUiStore(s => s.appendLog);

  // The session id we've already auto-launched for the current selection.
  // Opening a session in the terminal surface starts it once; if that launch
  // fails the idle overlay's Run/Resume button is the manual fallback.
  const autoLaunchedSessionIdRef = useRef<string | null>(null);

  function selectSessionTab(session: ShellSession) {
    // Selecting a tab is an "open this session" intent. If it's already bound
    // to a live PTY we just re-focus it; otherwise we launch (or resume, if
    // there's a native session ref). The user shouldn't have to also click a
    // separate Run button just to start a session they meant to open.
    const attached = terminal.activateSession(session);
    if (attached) return;
    void terminal.launchSession(session).catch(error => {
      const verb = session.nativeSessionRef ? 'Resume' : 'Launch';
      appendLog(`${verb} failed for ${session.title}: ${errorMessage(error)}`);
    });
  }

  function goToDashboard() {
    setCreationMode(null);
    setSurfaceMode('dashboard');
  }

  // `reveal` expands the session's project and topic in the tree so the active
  // row is visible there. Opening from the sidebar's Now set passes false: the
  // row is already on screen in Now, and expanding would undo the projects the
  // user deliberately collapsed.
  function openSessionFromDashboard(session: ShellSession, options: { reveal?: boolean } = {}) {
    const shell = useShellStore.getState().shell;
    const focus = shell.focuses.find(f => f.id === session.focusId);
    if (!focus) return;
    setSelectedProjectId(focus.projectId ?? null);
    setSelectedFocusId(session.focusId);
    setSelectedSessionId(session.id);
    setCreationMode(null);
    setSurfaceMode('terminal');
    if (options.reveal !== false) revealFocus(focus.projectId ?? null, session.focusId);
    selectSessionTab(session);
  }

  // Opening a project shows its dashboard: every active session across the
  // project's topics, intermingled and grouped by state, one zoom level below
  // Home. It also reveals the project's accordion in the tree, so clicking the
  // row both opens the overview and drops the topics open beneath it. No focus
  // or session selection (the surface spans all of them); like a focus, it never
  // launches a process.
  function openProject(projectId: string) {
    setSelectedProjectId(projectId);
    setSelectedSessionId(null);
    revealProject(projectId);
    setCreationMode(null);
    setSurfaceMode('project-dashboard');
    terminal.clearSurface();
  }

  // Opening a focus shows its dashboard (active sessions grouped by state, plus
  // the archived list), parallel to Home. The terminal is one click away via a
  // session card or the tree's session rows; we deliberately don't auto-launch
  // here so a focus stays a calm overview rather than jumping straight into a
  // process.
  function openFocus(projectId: string | null, focusId: string) {
    setSelectedProjectId(projectId);
    setSelectedFocusId(focusId);
    setSelectedSessionId(null);
    revealFocus(projectId, focusId);
    setCreationMode(null);
    setSurfaceMode('session-history');
    terminal.clearSurface();
  }

  // Same destination as openFocus; kept as a distinct intent for callers that
  // mean "show this focus's history" explicitly.
  function openSessionHistory(projectId: string | null, focusId: string) {
    openFocus(projectId, focusId);
  }

  // A terminal session you're looking at should be running, not parked behind a
  // Run button. Opening a focus, clicking a tab, or creating a session already
  // launches directly; this is the safety net for the remaining ways the
  // terminal surface can land on an idle session (opening a project or the
  // General group, falling back to the first visible tab). We auto-launch a
  // selection once: a restore_failed session waits for an explicit retry, and a
  // launch that fails falls back to the overlay's manual Run/Resume button.
  const { selectedSession, selectedTerminalBinding, isLaunchingSelectedSession } = model;
  const surfaceMode = useNavigationStore(s => s.surfaceMode);
  const creationMode = useNavigationStore(s => s.creationMode);
  useEffect(() => {
    if (surfaceMode !== 'terminal' || creationMode || !selectedSession) return;
    if (selectedTerminalBinding || isLaunchingSelectedSession) {
      // Recovered runs count as opened too. Their exit must leave the session
      // idle until the user explicitly opens or resumes it again.
      autoLaunchedSessionIdRef.current = selectedSession.id;
      return;
    }
    if (selectedSession.status === 'restore_failed') return;
    if (autoLaunchedSessionIdRef.current === selectedSession.id) return;
    // Record the selection as auto-launched before starting it. Without this the
    // once-guard above never trips, so a resume that exits (a stale CLI --resume,
    // or a process that ends) clears the binding + launching flags, re-fires this
    // effect, and relaunches in a loop, flickering the bloom against the idle
    // Run/Resume card. Marking it here rests on that idle card as the manual retry.
    autoLaunchedSessionIdRef.current = selectedSession.id;
    const cancel = terminal.autostartSession(selectedSession);
    return () => {
      cancel();
      autoLaunchedSessionIdRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mirrors the original effect deps.
  }, [
    surfaceMode,
    creationMode,
    selectedSession?.id,
    selectedSession?.status,
    selectedTerminalBinding,
    isLaunchingSelectedSession,
  ]);

  // Clicking a system notification ("this session needs you") brings the window
  // forward natively; the backend then asks us to open that session. The ref
  // keeps the long-lived listener on the latest render's navigation closures.
  const openFromNoticeRef = useRef(openSessionFromDashboard);
  openFromNoticeRef.current = openSessionFromDashboard;
  useEffect(() => {
    let cancelled = false;
    let unlisten: (() => void) | null = null;
    void listen<{ sessionId: string }>('notice_open_session', event => {
      const session = useShellStore
        .getState()
        .shell.sessions.find(s => s.id === event.payload.sessionId);
      if (session) openFromNoticeRef.current(session);
    })
      .then(fn => {
        if (cancelled) fn();
        else unlisten = fn;
      })
      .catch(() => {
        // The browser harness has no Tauri event bus.
      });
    return () => {
      cancelled = true;
      unlisten?.();
    };
  }, []);

  return {
    selectSessionTab,
    goToDashboard,
    openSessionFromDashboard,
    openProject,
    openFocus,
    openSessionHistory,
  };
}

export type ShellNavigation = ReturnType<typeof useShellNavigation>;
