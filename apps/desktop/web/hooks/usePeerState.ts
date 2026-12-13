import { useEffect } from 'react';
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
