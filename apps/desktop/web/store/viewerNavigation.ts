import { create } from 'zustand';

import { preserveStoreAcrossHmr } from './hmr';

// Where the viewer app is, above the session level. A session (or a new topic
// or session form) is the existing remote selection in navigationStore, so
// PeerWorkspaceStage works unchanged; this store only holds the tab and the
// Projects drill-down beneath it.
export type ViewerTab = 'home' | 'recent' | 'projects' | 'settings';

export type BrowseRoute =
  | { kind: 'device'; deviceId: string }
  | { kind: 'project'; deviceId: string; projectId: string }
  | { kind: 'topic'; deviceId: string; topicId: string };

interface ViewerNavigationState {
  tab: ViewerTab;
  // The Projects drill-down, root first. Empty shows every paired computer.
  browse: BrowseRoute[];
  setTab: (tab: ViewerTab) => void;
  push: (route: BrowseRoute) => void;
  pop: () => void;
}

export const useViewerNavigation = create<ViewerNavigationState>(set => ({
  tab: 'home',
  browse: [],
  // Tapping the current tab again returns to its root, as native tab bars do.
  setTab: tab => set(s => (s.tab === tab ? { browse: [] } : { tab })),
  push: route => set(s => ({ browse: [...s.browse, route] })),
  pop: () => set(s => ({ browse: s.browse.slice(0, -1) })),
}));

preserveStoreAcrossHmr(useViewerNavigation, import.meta.hot, s => ({
  tab: s.tab,
  browse: s.browse,
}));
