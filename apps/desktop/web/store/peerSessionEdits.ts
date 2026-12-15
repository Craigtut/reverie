import { useNavigationStore } from './navigationStore';
import { useOverlayStore } from './overlayStore';
import { peerDevices, type PeerControl, type PeerDevice, type SessionEdit } from './peerDevices';
import type { RemoteSession } from './peerNavigation';

function toast(message: string) {
  useOverlayStore.getState().pushToast({ message });
}

function currentDevice(id: string) {
  return peerDevices.getState().state?.devices.find(device => device.id === id);
}

// Capture the offer before opening the confirmation. A reconnect or a new
// process invalidates that confirmation even if the tab still has the same ID.
export function archiveRemote(deviceId: string, session: RemoteSession) {
  const viewerEpoch = peerDevices.getState().state?.viewerEpoch;
  const device = currentDevice(deviceId);
  const run = device?.workspace?.control?.runs.find(r => r.sessionId === session.id);
  if (session.status === 'Running' && !run) {
    toast('This session can only be closed on its own device.');
    return;
  }
  const submit = () =>
    void sendSessionAction(
      device,
      session,
      { kind: 'archive', terminalId: run?.terminalId ?? null },
      viewerEpoch,
    );
  if (!run) return submit();
  useOverlayStore.getState().requestConfirm({
    title: `Close “${session.title}” on ${device?.name}?`,
    body: 'This stops the agent and archives the session on that device. Switching tabs leaves it running.',
    confirmLabel: 'Close and stop',
    danger: true,
    onConfirm: submit,
  });
}

export function stopRemote(deviceId: string, session: RemoteSession) {
  const viewerEpoch = peerDevices.getState().state?.viewerEpoch;
  const device = currentDevice(deviceId);
  const { terminalId } = session;
  if (!device || !terminalId) return;
  useOverlayStore.getState().requestConfirm({
    title: `Stop “${session.title}” on ${device.name}?`,
    body: 'The agent will stop. The session will stay in Projects.',
    confirmLabel: 'Stop agent',
    danger: true,
    onConfirm: () =>
      void sendSessionAction(device, session, { kind: 'stop', terminalId }, viewerEpoch),
  });
}

export function changeRemote(
  deviceId: string,
  session: RemoteSession,
  change: Exclude<SessionEdit, { kind: 'archive' }>,
) {
  void sendSessionAction(
    currentDevice(deviceId),
    session,
    change,
    peerDevices.getState().state?.viewerEpoch,
  );
}

// Answer a permission request from outside the session, such as a Home card.
// The offer is captured now; a changed connection rejects it like any edit.
export function answerRemote(
  deviceId: string,
  session: RemoteSession,
  approval: PeerControl['approvals'][number],
  allow: boolean,
) {
  return sendSessionAction(
    currentDevice(deviceId),
    session,
    {
      kind: 'decide',
      terminalId: approval.terminalId,
      requestId: approval.requestId,
      allow,
    },
    peerDevices.getState().state?.viewerEpoch,
  );
}

type Decision = { kind: 'decide'; terminalId: string; requestId: string; allow: boolean };

async function sendSessionAction(
  device: PeerDevice | undefined,
  session: RemoteSession,
  change: SessionEdit | { kind: 'stop'; terminalId: string } | Decision,
  viewerEpoch: number | undefined,
) {
  const workspace = device?.workspace;
  const connection = workspace?.control?.connection;
  if (
    viewerEpoch == null ||
    viewerEpoch !== peerDevices.getState().state?.viewerEpoch ||
    !device ||
    !workspace ||
    !connection ||
    device.phase !== 'online' ||
    currentDevice(device.id)?.workspace?.control?.connection !== connection
  ) {
    toast('The device connection changed. Check the session and try again.');
    return;
  }
  const operationId = crypto.randomUUID();
  const accepted = await peerDevices.getState().run({
    command: 'peer_command',
    args: {
      viewerEpoch,
      request: {
        owner: workspace.machineId,
        connection,
        operationId,
        action:
          change.kind === 'stop' || change.kind === 'decide'
            ? { ...change, sessionId: session.id }
            : { kind: 'edit', sessionId: session.id, topicId: session.topicId, change },
      },
    },
  });
  if (!accepted) {
    toast('Could not confirm the change. Check the session before trying again.');
    return;
  }
  // A row can disappear on success. Observe the receipt outside React and
  // never retry a mutation just because the transport closed.
  const timer = setTimeout(() => finish(false), 20000);
  const unsubscribe = peerDevices.subscribe(check);
  check();
  function check() {
    const receipt = device && currentDevice(device.id)?.operation;
    if (receipt?.operationId !== operationId || receipt.status === 'pending') return;
    finish(
      receipt.sessionId === session.id &&
        (change.kind === 'stop'
          ? receipt.status === 'stopped' && receipt.terminalId === change.terminalId
          : change.kind === 'decide'
            ? receipt.status === 'answered'
            : receipt.status === 'edited'),
    );
  }
  function finish(ok: boolean) {
    clearTimeout(timer);
    unsubscribe();
    if (!ok) return toast('Could not confirm the change. Check the session before trying again.');
    if (
      change.kind !== 'archive' ||
      !device ||
      !workspace ||
      viewerEpoch !== peerDevices.getState().state?.viewerEpoch
    )
      return;
    toast(`Archived on ${device.name}. Restore it from that device’s archive.`);
    const nav = useNavigationStore.getState();
    const selected = nav.remoteSelection;
    if (selected?.deviceId !== device.id || selected.sessionId !== session.id) return;
    const siblings = workspace.sessions.filter(s => s.topicId === session.topicId);
    const index = siblings.findIndex(s => s.id === session.id);
    const remaining = currentDevice(device.id)?.workspace?.sessions ?? [];
    const next = [siblings[index + 1], siblings[index - 1]].find(
      candidate =>
        candidate && remaining.some(s => s.id === candidate.id && s.topicId === session.topicId),
    );
    if (next)
      nav.openRemote({
        deviceId: device.id,
        topicId: next.topicId,
        sessionId: next.id,
        autoStart: false,
      });
    else nav.setSurfaceMode('dashboard');
  }
}
