import { deviceTree } from '../store/peerNavigation';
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

export function usePeerViewed(target: Parameters<typeof visibleCompletion>[1], ready: boolean) {
  const completed = useStore(peerDevices, s => (ready ? visibleCompletion(s.state, target) : 0));
  const owner = target.pairing;
  const { sessionId } = target;
  useEffect(() => {
    if (completed && !document.hidden) markPeerViewed(owner, sessionId, completed);
  }, [owner, sessionId, completed]);
}
