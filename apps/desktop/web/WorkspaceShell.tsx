import { WorkspaceFrame } from './components/layout/WorkspaceFrame';
import { useDevice } from './services/device';
import { useEffect, useMemo } from 'react';

import {
  useAgentClis,
  useAppFocus,
  useAppQuit,
  useAutoUpdate,
  useCommandPalette,
  useCreationForm,
  useDispatchLaunch,
  useGitStatus,
  useNavPersistence,
  usePowerStatus,
  useSpeechEngine,
  useSessionActivity,
  useSessionViewed,
  useSessionTitle,
  useShellNavigation,
  useTerminalSession,
  useWebviewHeartbeat,
  useWorkspaceModel,
  useWorkspaceMutations,
} from './hooks';
import { useUiStore } from './store';
import { AppLayout } from './components/layout';
import { WorkspaceLoadError } from './components/onboarding';
import { maybeRunHarnessSmokeTest } from './harnessSmoke';

// Only a device with a local workspace can mount the local command hooks.
// Every window uses the same frame, device store and workspace surfaces.
export function WorkspaceShell() {
  const { role } = useDevice();
  return role === 'owner' ? <LocalWorkspace /> : <WorkspaceFrame />;
}

function LocalWorkspace() {
  const writeLog = useUiStore(s => s.appendLog);
  const setBusy = useUiStore(s => s.setBusy);
  const workspaceLoadFailed = useUiStore(s => s.workspaceLoadFailed);
  const isTauriRuntime = useMemo(
    () =>
      Boolean(
        window.__TAURI_INTERNALS__ || (window.__TAURI__ && !window.__REVERIE_BROWSER_FIXTURE__),
      ),
    [],
  );

  // Hydrate (and then persist) navigation from the saved view before the read
  // model runs, so it never seeds a default selection over a restored one.
  useNavPersistence();
  const model = useWorkspaceModel();
  const terminal = useTerminalSession({
    selectedSession: model.selectedSession,
    writeLog,
    loadWorkspaceShell: model.loadWorkspaceShell,
    setBusy,
    isTauriRuntime,
  });
  const nav = useShellNavigation({ model, terminal });
  const creation = useCreationForm({ model, terminal });
  // Main-window receiver for the dispatch popup's confirmed launches.
  useDispatchLaunch(creation.dispatchIntoWorkspace);
  const mutations = useWorkspaceMutations({
    model,
    terminal,
    selectSessionTab: nav.selectSessionTab,
    openFocus: nav.openFocus,
  });

  useCommandPalette();
  useAppQuit(writeLog);
  useWebviewHeartbeat();
  usePowerStatus();
  useAutoUpdate();
  useSessionActivity(writeLog, model.loadWorkspaceShell);
  useGitStatus();
  useSpeechEngine();
  useSessionViewed();
  useSessionTitle(writeLog);
  useAgentClis(
    creation.newSessionAgentKind,
    creation.setNewSessionAgentKind,
    model.shell.workspace.defaultAgentKind,
    mutations.setWorkspaceDefaultAgentKind,
    writeLog,
  );
  useAppFocus();
  useEffect(() => {
    if (!import.meta.env.DEV) return;
    void import('./agentAutomation').then(({ maybeInstallAgentAutomation }) => {
      maybeInstallAgentAutomation();
    });
  }, []);
  useEffect(() => {
    maybeRunHarnessSmokeTest();
  }, []);

  return (
    <>
      <AppLayout
        model={model}
        nav={nav}
        creation={creation}
        mutations={mutations}
        terminal={terminal}
      />
      {workspaceLoadFailed ? <WorkspaceLoadError onRetry={model.retryWorkspaceLoad} /> : null}
    </>
  );
}
