import { useRef, useState, type MouseEvent } from 'react';
import {
  Archive,
  Copy,
  Folder,
  FolderOpen,
  GearSix,
  House,
  MagnifyingGlass,
  PencilSimple,
  Plus,
} from '@phosphor-icons/react';
import { css, cx } from '../../styled-system/css';
import { rimLitPanelClass } from '../../themes/surfaces';
import {
  activeGeneralSessions,
  activeSessionsInFocus,
  activeWorkspaceSessions,
  activityForSession,
  buildNowRuns,
  cellStateFor,
  compactAge,
  deriveSessionState,
  isFollowingUp,
  isInPlayState,
  lastTurnAtMs,
  primaryGeneralFocus,
  rollupSessionStates,
} from '../../domain';
import type {
  ActivityState,
  CellSessionState,
  SessionState,
  CreationMode,
  SessionTerminalBinding,
  ShellFocus,
  ShellProject,
  ShellSession,
  SurfaceMode,
  WorkspaceShellSnapshot,
} from '../../domain';
import { useGitStatusStore, useNavigationStore } from '../../store';
import { useMinuteClock, useSidebarFolderDrop, SIDEBAR_PROJECT_DROP_ZONE } from '../../hooks';
import { ReverieMark, TrafficLights } from '../chrome';
import { Typography } from '../primitives/Typography';
import { OverlayScrollbar } from '../primitives/OverlayScrollbar';
import { ProjectGroup } from './ProjectGroup';
import { SidebarDropOverlay } from './SidebarDropOverlay';
import { UpdateNavRow } from './UpdateNavRow';
import { FocusRow } from './FocusRow';
import { SessionRow } from './SessionRow';
import { NowSection } from './NowSection';
import { NavContextMenu, type NavMenuItem, type NavMenuModel } from './NavContextMenu';
import { buildSessionMenuItems } from './sessionMenu';
import { liveIconAttrs, liveStatusIconClass, rowAddClass, sectionLabelClass } from './navStyles';
import { SortableContext, verticalListSortingStrategy } from '@dnd-kit/sortable';
import { NavDndProvider } from './NavDndProvider';
import { SortableRow } from './SortableRow';
import { SessionDropZone } from './SessionDropZone';
import { requestGitStatus } from '../../services/gitApi';
import {
  PROJECTS_CONTAINER,
  projectSortId,
  sessionSortId,
  sessionsContainer,
  topicSortId,
  topicsContainer,
} from './navDnd';

export interface SidebarProps {
  shell: WorkspaceShellSnapshot;
  surfaceMode: SurfaceMode;
  selectedFocusId: string | null;
  sessionTerminalBindings: Record<string, SessionTerminalBinding>;
  cortexActivity: Record<string, ActivityState>;
  busy: boolean;
  canUseAppServices: boolean;
  onOpenCommandPalette: () => void;
  onGoToDashboard: () => void;
  onOpenProject: (projectId: string) => void;
  onOpenFocus: (projectId: string | null, focusId: string) => void;
  onOpenSession: (session: ShellSession) => void;
  // Open a session without expanding its project and topic in the tree (the Now
  // rows: the row is already on screen, and the user's collapsed tree stays put).
  onOpenSessionInPlace: (session: ShellSession) => void;
  onCloseSession: (session: ShellSession) => void;
  onCreateSession: (projectId: string | null, focusId: string) => void;
  onArchiveFocus: (focus: ShellFocus) => void;
  onArchiveProject: (project: ShellProject) => void;
  onOpenCreation: (mode: NonNullable<CreationMode>, projectId?: string | null) => void;
  onOpenSettings: () => void;
  // A folder (or several) dropped onto the rail: each becomes a new project.
  onAddProjectsFromFolders: (paths: string[]) => void;
  // Rename + context-menu actions. Rename commits the inline editor's value
  // (empty clears a session's custom name back to automatic). Reveal/copy act on
  // a folder path. The menu's one removal is archive (reversible); it reuses the
  // same close/archive handlers as the row hover actions.
  onRenameSession: (session: ShellSession, title: string) => void;
  onUseAutomaticSessionTitle: (session: ShellSession) => void;
  // Toggle a session's follow-up flag from its right-click menu.
  onToggleSessionFollowUp: (session: ShellSession) => void;
  // Mark a session "done for now": out of the Now set until its next turn.
  onSetSessionAside: (session: ShellSession) => void;
  onRenameFocus: (focus: ShellFocus, title: string) => void;
  onRenameProject: (project: ShellProject, name: string) => void;
  onRevealPath: (path: string) => void;
  onCopyPath: (path: string) => void;
  // Repair a project whose folder is missing: opens the native folder picker to
  // point it at the folder's new location.
  onLocateProjectFolder: (project: ShellProject) => void;
}

// The left navigation rail: workspace search, the Home row, the General group
// (sessions nested directly), the per-project focus accordions (each focus
// expands to its sessions), and the settings footer. Accordion open/close state
// lives in the navigation store; the shell owns the data and mutations.
export function Sidebar({
  shell,
  surfaceMode,
  selectedFocusId,
  sessionTerminalBindings,
  cortexActivity,
  busy,
  canUseAppServices,
  onOpenCommandPalette,
  onGoToDashboard,
  onOpenProject,
  onOpenFocus,
  onOpenSession,
  onOpenSessionInPlace,
  onCloseSession,
  onCreateSession,
  onArchiveFocus,
  onArchiveProject,
  onOpenCreation,
  onOpenSettings,
  onAddProjectsFromFolders,
  onRenameSession,
  onUseAutomaticSessionTitle,
  onToggleSessionFollowUp,
  onSetSessionAside,
  onRenameFocus,
  onRenameProject,
  onRevealPath,
  onCopyPath,
  onLocateProjectFolder,
}: SidebarProps) {
  // The whole rail is a folder drop zone (marked on the <aside> below). A folder
  // dropped anywhere on it adds a project; the visual is confined to the panel.
  const folderDrop = useSidebarFolderDrop({ onDropFolders: onAddProjectsFromFolders });
  // The nav list scroller, reflected by the auto-hiding OverlayScrollbar beside it.
  const navScrollRef = useRef<HTMLElement | null>(null);
  const gitIntentRefreshAt = useRef(new Map<string, number>());
  const selectedSessionId = useNavigationStore(s => s.selectedSessionId);
  const selectedProjectId = useNavigationStore(s => s.selectedProjectId);
  const repoStatus = useGitStatusStore(s => s.repoStatus);
  const collapsedProjectIds = useNavigationStore(s => s.collapsedProjectIds);
  const expandedFocusIds = useNavigationStore(s => s.expandedFocusIds);
  const generalCollapsed = useNavigationStore(s => s.generalCollapsed);
  const toggleProjectCollapsed = useNavigationStore(s => s.toggleProjectCollapsed);
  const toggleFocusExpanded = useNavigationStore(s => s.toggleFocusExpanded);
  const toggleGeneralCollapsed = useNavigationStore(s => s.toggleGeneralCollapsed);
  // The session whose terminal is on screen: never badged "finished" (you are
  // looking at it). Only the terminal surface counts as viewing; on other
  // surfaces nothing is being viewed, so a finished result still shows.
  const viewedSessionId = surfaceMode === 'terminal' ? selectedSessionId : null;
  // Time moves sessions out of play and ages the labels, so re-derive on a
  // minute clock as well as on every state change.
  const nowMs = useMinuteClock();

  // Each session's derived state, cell, and last-turn time, computed once per
  // render and shared by the Now set, the Earlier list, and the tree rows, so
  // all three always agree on which sessions are in play.
  const sessionInfo = new Map<string, SessionInfo>();
  for (const session of shell.sessions) {
    if (session.archived) continue;
    const isBound = Boolean(sessionTerminalBindings[session.id]);
    const activity = activityForSession(session, cortexActivity);
    const isViewed = session.id === viewedSessionId;
    sessionInfo.set(session.id, {
      activity,
      state: deriveSessionState(session, isBound, activity, isViewed, nowMs),
      cell: cellStateFor(session, isBound, activity, isViewed, nowMs),
      lastTurnMs: lastTurnAtMs(session, activity),
    });
  }
  const infoFor = (session: ShellSession): SessionInfo =>
    sessionInfo.get(session.id) ?? {
      activity: null,
      state: 'idle',
      cell: 'idle',
      lastTurnMs: null,
    };
  // A dormant row's age label; live and in-play rows keep their state cell.
  const dormantAge = (info: SessionInfo): string | null =>
    info.state === 'idle' && info.lastTurnMs != null ? compactAge(info.lastTurnMs, nowMs) : null;
  // A container's age: the freshest turn of any session inside it. A session
  // that was never launched has not taken a turn, so its creation time does not
  // count.
  const freshestAge = (sessions: ShellSession[]): string | null => {
    let freshest: number | null = null;
    for (const session of sessions) {
      const info = infoFor(session);
      if (info.state === 'fresh') continue;
      const turn = info.lastTurnMs;
      if (turn != null && (freshest == null || turn > freshest)) freshest = turn;
    }
    return freshest == null ? null : compactAge(freshest, nowMs);
  };

  // Inline rename + right-click menu state. The id of the row being edited (a
  // session, topic, or project id; a Now or Earlier row prefixes the session id
  // with its list, since the same session also has a tree row) and the menu model
  // both live here because the rows and the menu all render inside this rail. A rename commit clears the id
  // and forwards the value; the editor's blur path commits too, so clicking away
  // saves rather than discards.
  const [renamingId, setRenamingId] = useState<string | null>(null);
  const [menu, setMenu] = useState<NavMenuModel | null>(null);

  function openMenu(event: MouseEvent<HTMLElement>, items: NavMenuItem[]) {
    event.preventDefault();
    setMenu({ x: event.clientX, y: event.clientY, items });
  }

  function refreshProjectGitOnIntent(projectId: string) {
    const now = performance.now();
    const last = gitIntentRefreshAt.current.get(projectId) ?? 0;
    if (now - last < 10_000) return;
    gitIntentRefreshAt.current.set(projectId, now);
    void requestGitStatus(projectId).catch(() => {});
  }

  // Session menu: built from the shared builder so a right-click on a session
  // reads identically here and on every dashboard card. The sidebar binds rename
  // to its own inline editor; the rest forward straight to the shell handlers.
  function sessionMenuItems(session: ShellSession, renameKey = session.id): NavMenuItem[] {
    const info = infoFor(session);
    return buildSessionMenuItems(
      session,
      { followingUp: isFollowingUp(session, info.activity), inPlay: isInPlayState(info.state) },
      {
        onRename: () => setRenamingId(renameKey),
        onUseAutomaticName: () => onUseAutomaticSessionTitle(session),
        onToggleFollowUp: () => onToggleSessionFollowUp(session),
        onSetAside: () => onSetSessionAside(session),
        onArchive: () => onCloseSession(session),
      },
    );
  }

  // One row in the Now or Earlier list. Same row as the tree's, opened in place
  // (no tree expansion). A Now row whose ball is in your court offers "done for
  // now" on hover; anything live keeps the tree's archive action.
  function renderListRow(session: ShellSession, list: 'now' | 'earlier') {
    const info = infoFor(session);
    const renameKey = `${list}:${session.id}`;
    const canSetAside =
      list === 'now' &&
      (info.state === 'yourturn' || info.state === 'followup' || info.state === 'finished');
    return (
      <SessionRow
        key={session.id}
        session={session}
        active={surfaceMode === 'terminal' && selectedSessionId === session.id}
        cellState={info.cell}
        followUp={isFollowingUp(session, info.activity)}
        age={list === 'earlier' ? dormantAge(info) : null}
        renaming={renamingId === renameKey}
        testId={`${list}-session-row`}
        onOpen={() => onOpenSessionInPlace(session)}
        onClose={(event: MouseEvent<HTMLElement>) => {
          event.stopPropagation();
          onCloseSession(session);
        }}
        onSetAside={
          canSetAside
            ? (event: MouseEvent<HTMLElement>) => {
                event.stopPropagation();
                onSetSessionAside(session);
              }
            : undefined
        }
        onStartRename={() => setRenamingId(renameKey)}
        onCommitRename={value => {
          setRenamingId(null);
          onRenameSession(session, value);
        }}
        onCancelRename={() => setRenamingId(null)}
        onContextMenu={event => openMenu(event, sessionMenuItems(session, renameKey))}
      />
    );
  }

  // Topic menu: rename and archive. A topic is a pure Reverie grouping with no
  // folder on disk, so there is nothing else useful to offer here.
  function focusMenuItems(focus: ShellFocus): NavMenuItem[] {
    return [
      {
        id: 'rename',
        label: 'Rename',
        icon: <PencilSimple size={15} />,
        onSelect: () => setRenamingId(focus.id),
      },
      {
        id: 'archive',
        label: 'Archive topic',
        icon: <Archive size={15} />,
        danger: true,
        dividerBefore: true,
        onSelect: () => onArchiveFocus(focus),
      },
    ];
  }

  // Project menu: rename (label only, never the folder), the folder utilities,
  // then archive. Like the others, no permanent delete here.
  function projectMenuItems(project: ShellProject): NavMenuItem[] {
    return [
      {
        id: 'rename',
        label: 'Rename',
        icon: <PencilSimple size={15} />,
        onSelect: () => setRenamingId(project.id),
      },
      {
        id: 'reveal',
        label: 'Reveal folder in Finder',
        icon: <FolderOpen size={15} />,
        dividerBefore: true,
        onSelect: () => onRevealPath(project.path),
      },
      {
        id: 'copy-path',
        label: 'Copy folder path',
        icon: <Copy size={15} />,
        onSelect: () => onCopyPath(project.path),
      },
      {
        id: 'locate',
        // When the folder is missing this is the repair; otherwise it's a manual
        // way to re-point a project the user moved themselves.
        label: project.folderMissing ? 'Locate folder…' : 'Move to folder…',
        icon: <Folder size={15} />,
        dividerBefore: true,
        onSelect: () => onLocateProjectFolder(project),
      },
      {
        id: 'archive',
        label: 'Archive project',
        icon: <Archive size={15} />,
        danger: true,
        dividerBefore: true,
        onSelect: () => onArchiveProject(project),
      },
    ];
  }

  // One topic's (or General's) sessions, each a sortable row, wrapped in the
  // topic's drop zone. The "add session" affordance lives on the parent row's
  // hover plus, so the in-list "New session" button shows only when the topic is
  // empty: it gives an otherwise empty topic both a visible way in and real drop
  // height. `projectId` is null for General.
  function renderSessionList(focusId: string, projectId: string | null, sessions: ShellSession[]) {
    const sorted = sessions.slice().sort((a, b) => (a.sortOrder ?? 0) - (b.sortOrder ?? 0));
    return (
      <SessionDropZone focusId={focusId} sessionIds={sorted.map(session => session.id)}>
        {sorted.map(session => {
          const info = infoFor(session);
          return (
            <SortableRow
              key={session.id}
              id={sessionSortId(session.id)}
              data={{
                kind: 'session',
                entityId: session.id,
                containerId: sessionsContainer(focusId),
              }}
            >
              <SessionRow
                session={session}
                active={surfaceMode === 'terminal' && selectedSessionId === session.id}
                cellState={info.cell}
                followUp={isFollowingUp(session, info.activity)}
                age={dormantAge(info)}
                renaming={renamingId === session.id}
                onOpen={() => onOpenSession(session)}
                onClose={(event: MouseEvent<HTMLElement>) => {
                  event.stopPropagation();
                  onCloseSession(session);
                }}
                onStartRename={() => setRenamingId(session.id)}
                onCommitRename={value => {
                  setRenamingId(null);
                  onRenameSession(session, value);
                }}
                onCancelRename={() => setRenamingId(null)}
                onContextMenu={event => openMenu(event, sessionMenuItems(session))}
              />
            </SortableRow>
          );
        })}
        {sorted.length === 0 ? (
          <button
            className={rowAddClass}
            type="button"
            data-testid={
              projectId === null ? 'create-general-session-button' : 'create-focus-session-button'
            }
            disabled={busy || !canUseAppServices}
            onClick={() => onCreateSession(projectId, focusId)}
          >
            <Plus size={projectId === null ? 13 : 12} />
            <Typography as="span" variant="smallBody" tone="inherit">
              New session
            </Typography>
          </button>
        ) : null}
      </SessionDropZone>
    );
  }

  const generalFocus = primaryGeneralFocus(shell);
  const generalSessions = activeGeneralSessions(shell);
  const generalRollup = rollupSessionStates(
    generalSessions,
    sessionTerminalBindings,
    cortexActivity,
    viewedSessionId,
  );
  // The Home row carries the same rollup as a project, scoped to the whole
  // workspace. Its trailing badges count the demanding states: how many sessions
  // need you (a blocking ask or a hard failure) and how many finished off-screen
  // and are waiting to be seen, so the count reads as "look here" rather than a
  // running-process tally. The House icon is the rollup mark: a steady amber while
  // anything anywhere needs you, and once nothing does, a slow green breath while
  // an agent is still working, a calm sign that something is alive in the
  // background. When nothing needs you, nothing is working, and nothing is ready,
  // the row is fully at rest.
  const workspaceRollup = rollupSessionStates(
    activeWorkspaceSessions(shell),
    sessionTerminalBindings,
    cortexActivity,
    viewedSessionId,
  );
  // The Now set and the Earlier list, both in tree order. Earlier holds dormant
  // sessions whose last turn was within the past week: the ones that aged out
  // of Now or were marked done for now.
  const nowRuns = buildNowRuns(shell, session => isInPlayState(infoFor(session).state));
  const earlierRuns = buildNowRuns(shell, session => {
    const info = infoFor(session);
    return (
      info.state === 'idle' &&
      info.lastTurnMs != null &&
      nowMs - info.lastTurnMs < EARLIER_WINDOW_MS
    );
  });
  const sortedProjects = shell.projects
    .filter(project => !project.archived)
    .slice()
    .sort((a, b) => (a.sortOrder ?? 0) - (b.sortOrder ?? 0));

  return (
    <aside
      className={cx(rimLitPanelClass, leftPanelClass)}
      aria-label="Reverie navigation"
      data-testid="left-panel"
      data-drop-zone={SIDEBAR_PROJECT_DROP_ZONE}
      data-drop-id="sidebar"
    >
      <div className={titlebarClass} data-tauri-drag-region>
        {/* Reverie's own window controls, not macOS's. The window is natively
            decorated (for the resize edges and the system corner radius) but its
            real traffic lights are hidden in window_chrome.rs, because AppKit
            re-lays out the titlebar on every resize and drags them back to the
            corner. Drawing them here is the only way to keep them in the panel. */}
        <TrafficLights />
        <ReverieMark />
      </div>

      {/* Search and Home share the fixed header row. Home is an icon now: the
          Now section below carries the working set, so Home is the expanded
          card view of it rather than a row you visit to find your agents. Its
          icon keeps the workspace rollup tint (amber while anything needs you,
          a green breath while agents work), so it still signals when Now has
          scrolled out of view. */}
      <div className={headerRowClass}>
        <button
          type="button"
          className={searchClass}
          data-testid="focus-search"
          aria-label="Open command palette"
          onClick={onOpenCommandPalette}
        >
          <MagnifyingGlass size={14} />
          <Typography as="span" variant="smallBody" tone="faint" className={searchPlaceholderClass}>
            Search topics, sessions…
          </Typography>
          <Typography as="span" variant="tiny" tone="faint" className={searchShortcutClass}>
            ⌘K
          </Typography>
        </button>
        <button
          type="button"
          className={homeButtonClass({ active: surfaceMode === 'dashboard' })}
          data-testid="home-nav-button"
          data-active={surfaceMode === 'dashboard' ? 'true' : 'false'}
          aria-label="Home"
          title={homeTitle(workspaceRollup.attention, workspaceRollup.finished)}
          onClick={onGoToDashboard}
        >
          <span
            className={liveStatusIconClass}
            {...liveIconAttrs(workspaceRollup.active > 0, workspaceRollup.attention)}
            aria-hidden="true"
          >
            <House size={16} weight={surfaceMode === 'dashboard' ? 'fill' : 'regular'} />
          </span>
        </button>
      </div>

      <div className={navViewportClass}>
        <nav className={navClass} data-testid="workspace-nav" ref={navScrollRef}>
          <NowSection
            runs={nowRuns}
            earlierRuns={earlierRuns}
            generalLabel={shell.workspace.generalLabel}
            renderRow={session => renderListRow(session, 'now')}
            renderEarlierRow={session => renderListRow(session, 'earlier')}
          />
          <NavDndProvider shell={shell}>
            <ProjectGroup
              title={shell.workspace.generalLabel}
              count={generalRollup.total}
              age={freshestAge(generalSessions)}
              attention={generalRollup.attention}
              finished={generalRollup.finished}
              expanded={!generalCollapsed}
              onToggle={toggleGeneralCollapsed}
              onAdd={
                generalFocus
                  ? (event: MouseEvent<HTMLElement>) => {
                      event.stopPropagation();
                      onCreateSession(null, generalFocus.id);
                    }
                  : undefined
              }
              addTitle="New session"
              addTestId="general-add-session-button"
              testId="general-group-toggle"
            >
              {generalFocus ? renderSessionList(generalFocus.id, null, generalSessions) : null}
            </ProjectGroup>

            <div className={sectionLabelClass}>
              <Typography
                as="span"
                variant="tiny"
                tone="faint"
                uppercase
                style={{ letterSpacing: '0.08em' }}
              >
                Projects
              </Typography>
              <button
                type="button"
                title="Add project"
                data-testid="add-project-button"
                disabled={busy || !canUseAppServices}
                onClick={() => onOpenCreation('project')}
              >
                <Plus size={13} />
              </button>
            </div>

            <SortableContext
              items={sortedProjects.map(project => projectSortId(project.id))}
              strategy={verticalListSortingStrategy}
            >
              {sortedProjects.map(project => {
                const projectFocuses = shell.focuses
                  .filter(focus => !focus.archived && focus.projectId === project.id)
                  .sort((a, b) => a.sortOrder - b.sortOrder);
                const projectFocusIds = new Set(projectFocuses.map(focus => focus.id));
                const projectSessions = shell.sessions.filter(
                  session => projectFocusIds.has(session.focusId) && !session.archived,
                );
                const projectRollup = rollupSessionStates(
                  projectSessions,
                  sessionTerminalBindings,
                  cortexActivity,
                  viewedSessionId,
                );
                const expanded = !collapsedProjectIds.has(project.id);
                const gitDirty = repoStatus[project.id]?.dirty;
                return (
                  <SortableRow
                    key={project.id}
                    id={projectSortId(project.id)}
                    data={{
                      kind: 'project',
                      entityId: project.id,
                      containerId: PROJECTS_CONTAINER,
                    }}
                  >
                    <ProjectGroup
                      icon={expanded ? <FolderOpen size={15} /> : <Folder size={15} />}
                      title={project.name}
                      count={projectRollup.total}
                      age={freshestAge(projectSessions)}
                      attention={projectRollup.attention}
                      finished={projectRollup.finished}
                      live={projectRollup.active > 0}
                      gitInsertions={gitDirty?.insertions ?? 0}
                      gitDeletions={gitDirty?.deletions ?? 0}
                      folderMissing={project.folderMissing ?? false}
                      expanded={expanded}
                      active={
                        surfaceMode === 'project-dashboard' && selectedProjectId === project.id
                      }
                      renaming={renamingId === project.id}
                      onToggle={() => toggleProjectCollapsed(project.id)}
                      onOpen={() => {
                        refreshProjectGitOnIntent(project.id);
                        onOpenProject(project.id);
                      }}
                      onIntent={() => refreshProjectGitOnIntent(project.id)}
                      onAdd={(event: MouseEvent<HTMLElement>) => {
                        event.stopPropagation();
                        onOpenCreation('focus', project.id);
                      }}
                      onStartRename={() => setRenamingId(project.id)}
                      onCommitRename={value => {
                        setRenamingId(null);
                        onRenameProject(project, value);
                      }}
                      onCancelRename={() => setRenamingId(null)}
                      onContextMenu={event => openMenu(event, projectMenuItems(project))}
                      addTitle={`New topic in ${project.name}`}
                    >
                      <SortableContext
                        items={projectFocuses.map(focus => topicSortId(focus.id))}
                        strategy={verticalListSortingStrategy}
                      >
                        {projectFocuses.map(focus => {
                          const focusSessions = activeSessionsInFocus(shell, focus.id);
                          const focusRollup = rollupSessionStates(
                            focusSessions,
                            sessionTerminalBindings,
                            cortexActivity,
                            viewedSessionId,
                          );
                          return (
                            <SortableRow
                              key={focus.id}
                              id={topicSortId(focus.id)}
                              data={{
                                kind: 'topic',
                                entityId: focus.id,
                                containerId: topicsContainer(project.id),
                              }}
                            >
                              <FocusRow
                                focus={focus}
                                rollup={focusRollup}
                                age={freshestAge(focusSessions)}
                                active={
                                  focus.id === selectedFocusId &&
                                  surfaceMode !== 'dashboard' &&
                                  surfaceMode !== 'project-dashboard'
                                }
                                expanded={expandedFocusIds.has(focus.id)}
                                renaming={renamingId === focus.id}
                                onToggle={() => toggleFocusExpanded(focus.id)}
                                onOpen={() => onOpenFocus(project.id, focus.id)}
                                onStartRename={() => setRenamingId(focus.id)}
                                onCommitRename={value => {
                                  setRenamingId(null);
                                  onRenameFocus(focus, value);
                                }}
                                onCancelRename={() => setRenamingId(null)}
                                onContextMenu={event => openMenu(event, focusMenuItems(focus))}
                                onAddSession={(event: MouseEvent<HTMLElement>) => {
                                  event.stopPropagation();
                                  onCreateSession(project.id, focus.id);
                                }}
                              >
                                {renderSessionList(focus.id, project.id, focusSessions)}
                              </FocusRow>
                            </SortableRow>
                          );
                        })}
                      </SortableContext>
                      {/* The "add topic" affordance lives on the project row's
                          hover plus; the in-list line shows only when the
                          project has no topics yet, so an empty project still
                          has a visible way in. */}
                      {projectFocuses.length === 0 ? (
                        <button
                          className={rowAddClass}
                          type="button"
                          data-testid="create-project-focus-button"
                          disabled={busy || !canUseAppServices}
                          onClick={() => onOpenCreation('focus', project.id)}
                        >
                          <Plus size={13} />
                          <Typography as="span" variant="smallBody" tone="inherit">
                            New topic
                          </Typography>
                        </button>
                      ) : null}
                    </ProjectGroup>
                  </SortableRow>
                );
              })}
            </SortableContext>
          </NavDndProvider>
        </nav>
        <OverlayScrollbar scrollRef={navScrollRef} />
      </div>

      <div className={leftFooterClass}>
        <UpdateNavRow />
        <button
          type="button"
          className={settingsNavRowClass({ active: surfaceMode === 'settings' })}
          data-testid="open-settings-button"
          data-active={surfaceMode === 'settings' ? 'true' : 'false'}
          onClick={onOpenSettings}
        >
          <GearSix size={15} weight={surfaceMode === 'settings' ? 'fill' : 'regular'} />
          <Typography as="span" variant="smallBody" tone="inherit">
            Settings
          </Typography>
        </button>
      </div>

      {/* The folder-drop field, confined to the rail (contain): it rises with a
          gravity-well under the cursor and splashes on release. pointer-events
          none, so the native drop still lands on the <aside> zone beneath it. */}
      <SidebarDropOverlay model={folderDrop} />

      {/* The right-click menu for nav rows (rename, folder actions, remove,
          delete). Position-fixed and rendered last so it floats above the rail. */}
      <NavContextMenu model={menu} onClose={() => setMenu(null)} />
    </aside>
  );
}

// Layout-only; the rim-lit surface treatment is composed in via cx() at the
// call site (see themes/surfaces.ts rimLitPanelClass).
const leftPanelClass = css({
  // Above the frame glow (canvas stage is zIndex 2; the glow sits inside it), so
  // the side panel reads as the top layer and the glow never washes over it.
  zIndex: 3,
  display: 'flex',
  flexDirection: 'column',
  minHeight: 0,
  // Override the shared rim-lit default (22px) with a radius that stays
  // proportional to the 28px window corner: at a 20px inset the panel is a
  // floating card, not concentric, so 20px reads as a calm, related curve.
  borderRadius: '20px',
});

const titlebarClass = css({
  position: 'relative',
  zIndex: 2,
  padding: '14px 16px 10px',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  gap: '12px',
});

const headerRowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  margin: '6px 14px 0',
  paddingBottom: '10px',
  borderBottom: '1px solid var(--line-faint)',
  position: 'relative',
  zIndex: 2,
});

const searchClass = css({
  flex: 1,
  minWidth: 0,
  padding: '8px 10px',
  background: 'var(--surface-2)',
  border: '1px solid var(--line)',
  borderRadius: '10px',
  display: 'flex',
  alignItems: 'center',
  gap: '8px',
  color: 'var(--text-3)',
  position: 'relative',
  zIndex: 2,
  cursor: 'pointer',
  textAlign: 'left',
  transition: 'border-color 120ms ease, color 120ms ease',
  _hover: { borderColor: 'var(--line-strong)', color: 'var(--text-2)' },
});

const searchPlaceholderClass = css({
  flex: 1,
  minWidth: 0,
  overflow: 'hidden',
  textOverflow: 'ellipsis',
  whiteSpace: 'nowrap',
});

const searchShortcutClass = css({
  padding: '1px 5px',
  border: '1px solid var(--line)',
  borderRadius: '4px',
  background: 'var(--surface-1)',
  flexShrink: 0,
});

// The scroll viewport: a flex row holding the nav list and the auto-hiding
// OverlayScrollbar's reserved gutter beside it. Owns the flex-grow and stacking
// the nav used to carry, so the bar pins to the panel viewport (it never scrolls
// away with the content).
const navViewportClass = css({
  flex: 1,
  minHeight: 0,
  display: 'flex',
  position: 'relative',
  zIndex: 2,
});

const navClass = css({
  flex: 1,
  minWidth: 0,
  overflowY: 'auto',
  padding: '4px 8px 12px',
  position: 'relative',
  // The native scrollbar is hidden; the OverlayScrollbar sibling reflects position
  // in its own gutter and auto-hides like the terminal's custom bar.
  scrollbarWidth: 'none',
  '&::-webkit-scrollbar': { width: 0, height: 0 },
});

// The Home button beside search: square, the same height as the search field.
function homeButtonClass({ active }: { active: boolean }) {
  return css({
    flexShrink: 0,
    width: '35px',
    height: '35px',
    display: 'grid',
    placeItems: 'center',
    borderRadius: '10px',
    border: '1px solid',
    borderColor: active ? 'var(--line-strong)' : 'var(--line)',
    background: active ? 'var(--surface-3)' : 'var(--surface-2)',
    cursor: 'pointer',
    transition: 'background 120ms ease, border-color 120ms ease',
    _hover: { borderColor: 'var(--line-strong)' },
    '& svg': { color: active ? 'var(--text)' : 'var(--text-3)' },
  });
}

function homeTitle(attention: number, finished: number): string {
  const parts: string[] = [];
  if (attention > 0) parts.push(`${attention} need${attention === 1 ? 's' : ''} you`);
  if (finished > 0) parts.push(`${finished} ready`);
  return parts.length > 0 ? `Home (${parts.join(', ')})` : 'Home';
}

// How far back the Earlier list reaches: a week covers the sessions that aged
// out of Now (IN_PLAY_WINDOW_MS) plus the ones set aside this week.
const EARLIER_WINDOW_MS = 7 * 24 * 60 * 60 * 1000;

interface SessionInfo {
  activity: ActivityState | null;
  state: SessionState;
  cell: CellSessionState;
  lastTurnMs: number | null;
}

const leftFooterClass = css({
  borderTop: '1px solid var(--line-faint)',
  padding: '8px 10px 10px',
  position: 'relative',
  zIndex: 2,
});

function settingsNavRowClass({ active }: { active: boolean }) {
  return css({
    display: 'flex',
    alignItems: 'center',
    gap: '10px',
    width: '100%',
    padding: '9px 10px',
    borderRadius: '8px',
    border: '1px solid',
    borderColor: active ? 'var(--line-strong)' : 'transparent',
    color: active ? 'var(--text)' : 'var(--text-2)',
    background: active ? 'var(--surface-3)' : 'transparent',
    cursor: 'pointer',
    userSelect: 'none',
    textAlign: 'left',
    transition: 'background 120ms ease, color 120ms ease, border-color 120ms ease',
    _hover: { background: 'var(--surface-2)', color: 'var(--text)' },
    '& svg': { color: active ? 'var(--text)' : 'var(--text-3)', flexShrink: 0 },
    '& span': {
      flex: 1,
      minWidth: 0,
      overflow: 'hidden',
      textOverflow: 'ellipsis',
      whiteSpace: 'nowrap',
    },
  });
}
