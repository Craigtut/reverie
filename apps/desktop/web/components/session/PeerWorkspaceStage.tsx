import { useEffect, useLayoutEffect, useState } from 'react';
import { flushSync } from 'react-dom';
import { Desktop } from '@phosphor-icons/react';
import { css } from '../../styled-system/css';
import { listen } from '../../services/runtime';
import {
  useDeviceTrees,
  usePeerState,
  type PeerAction,
  type PeerControl,
} from '../../hooks/usePeerState';
import { useSessionTabShortcuts } from '../../hooks/useSessionTabShortcuts';
import { useNavigationStore, usePaletteStore } from '../../store';
import {
  peerAgentKind,
  remoteCell,
  remoteTerminalTarget,
  type RemoteSelection,
  type RemoteSession,
  type DeviceTree,
} from '../../store/peerNavigation';
import { archiveRemote } from '../../store/peerSessionEdits';
import { Typography } from '../primitives/Typography';
import { PeerSessionComposer } from '../creation/PeerSessionComposer';
import { SessionTabStrip } from './SessionTabsBar';
import { SessionLaunchCard } from './SessionLaunchOverlay';
import { ApprovalButtons } from './ApprovalActions';
import { SessionPermissionBanner } from './TerminalSurface';
import { RemoteTerminal } from './RemoteTerminal';

type Commands = {
  pending: boolean;
  send: (action: PeerAction) => Promise<boolean>;
};

export function PeerWorkspaceStage({ selection }: { selection: RemoteSelection }) {
  const peers = usePeerState();
  const tree = useDeviceTrees().find(t => t.device.id === selection.deviceId);
  // Offline peers stay in the roster. Only a successful read that no longer
  // contains this device means the selected workspace has been removed.
  const removed = !!peers.state && !peers.state.loadFailed && !tree;
  useEffect(() => {
    const navigation = useNavigationStore.getState();
    if (removed && navigation.remoteSelection === selection) navigation.setSurfaceMode('dashboard');
  }, [removed, selection]);
  if (removed) return null;
  return <PeerStage selection={selection} peers={peers} tree={tree} />;
}

// The selection belongs to navigation. Only a live offer for that selection
// can acquire input. Losing transport preserves intent for the same run only.
export function PeerStage({
  selection,
  tree,
  peers,
}: {
  selection: RemoteSelection;
  tree: DeviceTree | undefined;
  peers: ReturnType<typeof usePeerState>;
}) {
  const open = useNavigationStore(s => s.openRemote);
  const home = useNavigationStore(s => s.setSurfaceMode);
  const paletteOpen = usePaletteStore(s => s.paletteOpen);
  const { device, control } = tree ?? {};
  const topic = tree?.topics.get(selection.topicId);
  const session = topic?.sessions.find(s => s.id === selection.sessionId);
  const terminal = remoteTerminalTarget(tree, session);
  const viewerEpoch = peers.state?.viewerEpoch;
  const [intent, setIntent] = useState<string | null>(() =>
    typeof document !== 'undefined' && document.hidden
      ? null
      : (selection.terminalId ?? terminal?.run.terminalId ?? null),
  );
  const [failure, setFailure] = useState<{ message: string; connection?: string }>();
  const [sent, setSent] = useState<{
    id: string;
    epoch: number;
    decision?: { requestId: string; allow: boolean; updatedAt?: string | null };
  }>();
  const operation = device?.operation;
  const own =
    operation && sent?.epoch === viewerEpoch && operation.operationId === sent?.id
      ? operation
      : undefined;
  const pending = peers.busy || operation?.status === 'pending';
  const select = (s: RemoteSession) =>
    open({ deviceId: selection.deviceId, topicId: s.topicId, sessionId: s.id });
  const cancel = () => (selection.backTo ? open(selection.backTo) : home('dashboard'));
  useSessionTabShortcuts({
    enabled: !!session && !paletteOpen,
    sessions: topic?.sessions ?? [],
    selectedSessionId: session?.id ?? null,
    onSelect: select,
  });
  // A native suspension also changes the snapshot. This covers missed
  // events and late launch receipts when the WebView itself was paused.
  const [activeEpoch, setActiveEpoch] = useState(viewerEpoch);
  useLayoutEffect(() => {
    const release = () => {
      // Unmount the canvas and close the input queue before a pending poll
      // can settle or the browser can freeze this page.
      flushSync(() => {
        setIntent(null);
        setSent(undefined);
        setFailure(undefined);
      });
    };
    const visibility = () => {
      if (document.hidden) release();
    };
    const sub = listen('remote_viewer_suspended', release);
    document.addEventListener('visibilitychange', visibility);
    window.addEventListener('pagehide', release);
    return () => {
      document.removeEventListener('visibilitychange', visibility);
      window.removeEventListener('pagehide', release);
      void sub.then(stop => stop());
    };
  }, []);
  useEffect(() => {
    if (!selection.sessionId && !paletteOpen) {
      const onEscape = (event: KeyboardEvent) => {
        if (event.key === 'Escape' && !pending) cancel();
      };
      window.addEventListener('keydown', onEscape);
      return () => window.removeEventListener('keydown', onEscape);
    }
  });
  // Only follow a launch initiated in this still-visible stage. A late receipt
  // cannot pull the user back from another project, tab or device.
  useEffect(() => {
    if (own?.status !== 'started' || !own.sessionId || !own.terminalId) return;
    if (useNavigationStore.getState().remoteSelection !== selection) return;
    const published = control?.runs.some(
      run => run.sessionId === own.sessionId && run.terminalId === own.terminalId,
    );
    if (!published && !topic?.sessions.some(s => s.id === own.sessionId && s.status !== 'Running'))
      return;
    open({
      deviceId: selection.deviceId,
      topicId: selection.topicId,
      sessionId: own.sessionId,
      terminalId: own.terminalId,
    });
  }, [own, control, topic, selection, open]);

  async function send(action: PeerAction) {
    if (viewerEpoch == null || !control || !device?.workspace || pending) return false;
    const id = crypto.randomUUID();
    setSent({
      id,
      epoch: viewerEpoch,
      decision:
        action.kind === 'decide'
          ? { requestId: action.requestId, allow: action.allow, updatedAt: session?.updatedAt }
          : undefined,
    });
    return peers.run({
      command: 'peer_command',
      args: {
        viewerEpoch,
        request: {
          owner: device.workspace.machineId,
          connection: control.connection,
          operationId: id,
          action,
        },
      },
    });
  }
  if (viewerEpoch == null || device?.phase !== 'online' || !topic || !control) {
    return (
      <div role="status" className={center}>
        <Typography variant="body">{device?.name ?? 'Device unavailable'}</Typography>
        <Typography variant="smallBody" tone="muted">
          {device?.error ??
            (device?.phase === 'online'
              ? 'This topic is unavailable.'
              : 'Waiting for the device to reconnect…')}
        </Typography>
        {device?.phase === 'offline' && (
          <button
            className={quietAction}
            disabled={peers.busy}
            type="button"
            onClick={() => void peers.run({ command: 'peer_retry', args: { id: device.id } })}
          >
            <Typography variant="caption">Try again</Typography>
          </button>
        )}
      </div>
    );
  }
  const operationMessage =
    own && !['started', 'answered', 'stopped'].includes(own.status)
      ? outcomes[own.status]
      : sent && peers.error;
  const notice = operationMessage && (
    <Typography
      role="status"
      variant="caption"
      tone={pending ? 'muted' : 'warn'}
      className={statusClass}
    >
      {operationMessage}
    </Typography>
  );
  if (!selection.sessionId)
    return (
      <>
        <PeerSessionComposer
          key={control.connection}
          deviceName={device.name}
          topic={topic}
          targets={control.targets.filter(t => t.topicId === topic.id)}
          pending={pending}
          onCancel={cancel}
          send={send}
        />
        {notice}
      </>
    );
  const failed =
    failure && (!failure.connection || failure.connection === control.connection)
      ? failure.message
      : null;
  const resume = session?.resume;
  const released = activeEpoch !== viewerEpoch || !intent;
  const approval = released ? undefined : session?.approval;
  // The decision receipt can arrive one snapshot before the activity change.
  const answered =
    own?.status === 'answered' &&
    own.terminalId === terminal?.run.terminalId &&
    sent?.decision?.updatedAt != null &&
    sent.decision.updatedAt === session?.updatedAt;
  const sending =
    sent?.decision && sent.decision.requestId === approval?.requestId && (pending || answered)
      ? sent.decision.allow
        ? 'allow'
        : 'deny'
      : null;
  return (
    <>
      <SessionTabStrip
        tabs={topic.sessions.map(s => ({
          id: s.id,
          label: s.title,
          agentKind: peerAgentKind(s.agent),
          state: remoteCell(s),
          value: s,
        }))}
        selectedSessionId={selection.sessionId}
        onSelect={select}
        onClose={(event, tab) => {
          event.stopPropagation();
          archiveRemote(device.id, tab);
        }}
        canCreate={topic.canCreate && !pending}
        onCreateSession={() => open({ deviceId: device.id, topicId: topic.id, backTo: selection })}
      >
        <Typography
          className={deviceClass}
          variant="caption"
          tone="muted"
          title={`${device.name} · ${topic.label}`}
        >
          <Desktop size={14} />
          <bdi>{device.name}</bdi>
        </Typography>
        {terminal && (
          <StopRun
            key={JSON.stringify([viewerEpoch, terminal.runKey])}
            run={terminal.run}
            title={session?.title ?? ''}
            pending={pending}
            send={send}
          />
        )}
      </SessionTabStrip>
      {session && approval && (
        <RemoteApproval
          key={JSON.stringify([control.connection, approval.terminalId, approval.requestId])}
          agent={session.agent}
          approval={approval}
          sending={sending}
          pending={pending}
          send={send}
        />
      )}
      {session && terminal ? (
        !released && intent === terminal.run.terminalId && !failed ? (
          <RemoteTerminal
            key={JSON.stringify([terminal.runKey, control.connection])}
            target={{ ...terminal.target, viewerEpoch }}
            agent={session.agent}
            onFailure={(message, reason) =>
              setFailure({
                message,
                connection: reason === 'offline' ? control.connection : undefined,
              })
            }
          />
        ) : (
          <SessionLaunchCard
            title={session.title}
            detail={failed ?? 'Terminal control was released.'}
            label={failed ? 'Try again' : 'Return to session'}
            disabled={false}
            onLaunch={() => {
              setFailure(undefined);
              setActiveEpoch(viewerEpoch);
              setIntent(terminal.run.terminalId);
            }}
          />
        )
      ) : session && resume ? (
        <SessionLaunchCard
          title={session.title}
          detail={`${session.agent} · ${topic.label}`}
          label="Resume session"
          disabled={pending}
          onLaunch={() => void send({ kind: 'resume', ...resume })}
        />
      ) : (
        <Typography role="status" variant="smallBody" tone="muted" className={center}>
          {session ? 'This session has no available terminal.' : 'Session unavailable.'}
        </Typography>
      )}
      {notice ||
        (!released &&
          terminal &&
          session?.activity === 'awaiting_permission' &&
          !approval &&
          !answered && (
            <Typography className={statusClass} variant="caption" tone="warn">
              Respond in the terminal.
            </Typography>
          ))}
    </>
  );
}

function RemoteApproval({
  agent,
  approval,
  sending,
  pending,
  send,
}: Commands & {
  agent: string;
  approval: PeerControl['approvals'][number];
  sending: 'allow' | 'deny' | null;
}) {
  const { sessionId, terminalId, requestId, toolName, displaySummary } = approval;
  return (
    <SessionPermissionBanner agent={agent} toolName={toolName} summary={displaySummary}>
      <ApprovalButtons
        disabled={pending}
        sending={sending}
        decide={(_event, decision) => {
          if (pending || sending) return;
          void send({
            kind: 'decide',
            sessionId,
            terminalId,
            requestId,
            allow: decision === 'allow',
          });
        }}
      />
    </SessionPermissionBanner>
  );
}

function StopRun({
  run,
  title,
  pending,
  send,
}: Commands & { run: PeerControl['runs'][number]; title: string }) {
  const [confirm, setConfirm] = useState(false);
  return (
    <div className={stopActions}>
      {confirm && (
        <button type="button" className={quietAction} onClick={() => setConfirm(false)}>
          <Typography variant="caption" tone="inherit">
            Cancel
          </Typography>
        </button>
      )}
      <button
        type="button"
        className={quietAction}
        disabled={pending}
        aria-label={`${confirm ? 'Confirm stop' : 'Stop'} ${title}`}
        onClick={() => {
          if (confirm)
            void send({ kind: 'stop', sessionId: run.sessionId, terminalId: run.terminalId });
          setConfirm(!confirm);
        }}
      >
        <Typography variant="caption" tone={confirm ? 'bad' : 'inherit'}>
          {confirm ? 'Confirm stop' : 'Stop'}
        </Typography>
      </button>
    </div>
  );
}

const outcomes = {
  pending: 'Waiting for the remote device…',
  started: 'Remote session started.',
  answered: 'Permission decision sent.',
  edited: 'Session updated.',
  startFailed: 'The remote session failed to start.',
  stopped: 'Remote run stopped.',
  stopFailed: 'Could not stop the remote run.',
  rejected: 'The remote device rejected the request.',
  unknown: 'Outcome unknown. Check the remote workspace before trying again.',
};

const center = css({
  height: '100%',
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'center',
  flexDirection: 'column',
  gap: '12px',
});
const statusClass = css({
  position: 'absolute',
  bottom: '24px',
  left: '50%',
  transform: 'translateX(-50%)',
  zIndex: 6,
  background: 'var(--surface-1)',
  border: '1px solid var(--line)',
  borderRadius: '10px',
  padding: '9px 14px',
});
const stopActions = css({ display: 'flex', gap: '4px' });
const quietAction = css({
  padding: '6px 9px',
  cursor: 'pointer',
  borderRadius: '8px',
  background: 'var(--surface-1)',
  border: '1px solid var(--line)',
  _hover: { background: 'var(--surface-2)' },
});
const deviceClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '6px',
  maxWidth: 'min(20vw, 190px)',
  '& bdi': { overflow: 'hidden', whiteSpace: 'nowrap', textOverflow: 'ellipsis' },
  '& svg': { flexShrink: 0 },
});
