import type { PeerDevice } from './peerDevices';
import { create } from 'zustand';

import { preserveStoreAcrossHmr } from './hmr';

// Where the viewer app is, above the session level. A session (or a new topic
// or session form) is the existing remote selection in navigationStore, so
// PeerWorkspaceStage works unchanged; this store only holds the tab and the
// Projects drill-down beneath it.
export type ViewerTab = 'home' | 'recent' | 'projects' | 'settings';

export type ViewerSettingsPage = 'Devices' | 'Voice input';

export type BrowseRoute =
  | { kind: 'device'; deviceId: string }
  | { kind: 'project'; deviceId: string; projectId: string }
  | { kind: 'topic'; deviceId: string; topicId: string };

interface ViewerNavigationState {
  tab: ViewerTab;
  history: ViewerTab[];
  settingsPage?: ViewerSettingsPage;
  openSettingsPage: (page?: ViewerSettingsPage) => void;
  previousTab: () => void;
  // The Projects drill-down, root first. Empty shows every paired computer.
  browse: BrowseRoute[];
  setTab: (tab: ViewerTab) => void;
  push: (route: BrowseRoute) => void;
  pop: () => void;
}

export const useViewerNavigation = create<ViewerNavigationState>(set => ({
  tab: 'home',
  history: [],
  openSettingsPage: settingsPage => set({ settingsPage }),
  browse: [],
  // Tapping the current tab again returns to its root, as native tab bars do.
  setTab: tab =>
    set(s => {
      if (s.tab === tab) {
        if (tab === 'settings') return { settingsPage: undefined };
        return tab === 'projects' ? { browse: [] } : s;
      }
      // Home is the root. Visit each other tab at most once on the way back.
      const history = tab === 'home' ? [] : [...s.history.filter(t => t !== tab), s.tab];
      return { tab, history, settingsPage: undefined };
    }),
  previousTab: () =>
    set(s => ({
      tab: s.history.at(-1) ?? 'home',
      history: s.history.slice(0, -1),
    })),
  push: route => set(s => ({ browse: [...s.browse, route] })),
  pop: () => set(s => ({ browse: s.browse.slice(0, -1) })),
}));

preserveStoreAcrossHmr(useViewerNavigation, import.meta.hot, s => ({
  tab: s.tab,
  history: s.history,
  browse: s.browse,
}));

// A saved route can disappear while offline. Walk up to the closest surviving
// parent when the owner sends the next workspace, including behind Settings.
export function reconcileBrowse(devices: readonly PeerDevice[]) {
  const { browse } = useViewerNavigation.getState();
  const invalid = browse.findIndex(route => {
    const device = devices.find(d => d.id === route.deviceId);
    if (!device || device.phase === 'blocked') return true;
    if (device.phase !== 'online' || !device.workspace) return false;
    if (route.kind === 'project')
      return !device.workspace.projects.some(p => p.id === route.projectId);
    if (route.kind === 'topic') return !device.workspace.topics.some(t => t.id === route.topicId);
    return false;
  });
  if (invalid !== -1) useViewerNavigation.setState({ browse: browse.slice(0, invalid) });
}
