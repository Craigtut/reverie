import { deviceTree, remoteState } from '../store/peerNavigation';
import { peerViews, markPeerViewed, visibleCompletion } from '../store/peerViews';
import { useEffect, useMemo } from 'react';
import { useStore } from 'zustand';
import { peerDevices, watchPeerDevices } from '../store/peerDevices';

export type {
  PeerAction,
  PeerControl,
  PeerDevice,
  PeerOperation,
  PeerState,
  PeerTarget,
  PeerWorkspace,
} from '../store/peerDevices';

export function usePeerState() {
  useEffect(watchPeerDevices, []);
  return useStore(peerDevices);
}

export function useDeviceTrees() {
  const devices = useStore(peerDevices, s => s.state?.devices);
  const seen = useStore(peerViews);
  return useMemo(() => devices?.map(device => deviceTree(device, seen)) ?? [], [devices, seen]);
}

// The same Home indicator on the tab bar and in both sidebar layouts.
// Local counts are optional. Saved names never imply current activity.
export function useHomeIndicator(local?: { attention: number; active: number; finished: number }) {
  const trees = useDeviceTrees();
  const paired = useMemo(() => {
    const counts = { attention: 0, active: 0, finished: 0 };
    for (const tree of trees) {
      if (tree.device.phase !== 'online') continue;
      for (const topic of tree.topics.values()) {
        for (const session of topic.sessions) {
          const state = remoteState(session);
          if (state === 'blocked' || state === 'errored') counts.attention++;
          else if (state === 'active' || state === 'finished') counts[state]++;
        }
      }
    }
    return counts;
  }, [trees]);
  return {
    active: paired.active + (local?.active ?? 0),
    attention: paired.attention + (local?.attention ?? 0),
    finished: paired.finished + (local?.finished ?? 0),
  };
}

export function usePeerViewed(target: Parameters<typeof visibleCompletion>[1], ready: boolean) {
  const completed = useStore(peerDevices, s => (ready ? visibleCompletion(s.state, target) : 0));
  const owner = target.pairing;
  const { sessionId } = target;
  useEffect(() => {
    if (completed && !document.hidden) markPeerViewed(owner, sessionId, completed);
  }, [owner, sessionId, completed]);
}
