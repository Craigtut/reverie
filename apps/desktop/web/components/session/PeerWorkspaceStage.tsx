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
  type RemoteRoute,
  type RemoteSelection,
  type RemoteSession,
  type DeviceTree,
} from '../../store/peerNavigation';
import { peerDevices } from '../../store/peerDevices';
import { archiveRemote, changeRemote } from '../../store/peerSessionEdits';
import { Typography } from '../primitives/Typography';
import { PeerTopicComposer } from '../creation/PeerTopicComposer';
import { PeerSessionComposer } from '../creation/PeerSessionComposer';
import { SessionLaunchPolicy } from './SessionLaunchPolicy';
import { SessionTabStrip } from './SessionTabsBar';
import { SessionLaunchCard } from './SessionLaunchOverlay';
import { ApprovalButtons } from './ApprovalActions';
import { SessionPermissionBanner } from './TerminalSurface';
import { RemoteTerminal } from './RemoteTerminal';

type Commands = {
  pending: boolean;
  send: (action: PeerAction) => Promise<boolean>;
};

function resumeAction({ sessionId, revision }: NonNullable<RemoteSession['resume']>): PeerAction {
  return { kind: 'resume', sessionId, revision };
}

function autoResumeOffer(selection: RemoteSelection, session?: RemoteSession) {
  if (
    selection.autoStart === false ||
    selection.terminalId ||
    !session?.resume ||
    selection.sessionId !== session.resume.sessionId ||
    session.status === 'Running' ||
    session.status === 'Restore failed'
  )
    return;
  return session.resume;
}

// Opening the composer and cancelling returns the same selection. Consume its
// launch intent even for a live or unavailable session, so a later exit,
// reconnect or StrictMode remount can never turn it into another launch.
const opened = new WeakSet<RemoteSelection>();

export function takePeerResume(
  selection: RemoteSelection,
  session: RemoteSession | undefined,
  ready: boolean,
): PeerAction | undefined {
  if (opened.has(selection)) return;
  opened.add(selection);
  const offer = ready && autoResumeOffer(selection, session);
  if (offer) return resumeAction(offer);
}

export function PeerWorkspaceStage({ selection }: { selection: RemoteRoute }) {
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
  if (selection.newTopicProjectId != null) {
    return (
      <PeerTopicComposer
        key={selection.newTopicProjectId}
        projectId={selection.newTopicProjectId}
        tree={tree}
        peers={peers}
      />
    );
  }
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
  const [intent, setIntent] = useState<string | { connection: string } | null>(() => {
    if (typeof document !== 'undefined' && document.hidden) return null;
    const id = selection.terminalId ?? terminal?.run.terminalId;
    if (id) return id;
    // A Running row can arrive one snapshot ahead of its terminal offer.
    return control && session?.status === 'Running' && !session.unavailableReason
      ? { connection: control.connection }
      : null;
  });
  const [failure, setFailure] = useState<{ message: string; connection?: string }>();
  const [sent, setSent] = useState<{
    id: string;
    epoch: number;
    resuming: boolean;
    decision?: { requestId: string; allow: boolean; updatedAt?: string | null };
  }>();
  const operation = device?.operation;
  const own =
    operation && sent?.epoch === viewerEpoch && operation.operationId === sent?.id
      ? operation
      : undefined;
  const pending = peers.busy || operation?.status === 'pending';
  const resume = session?.resume;
  const [visited, setVisited] = useState<RemoteSelection>();
  const canOpen = !pending && !(typeof document !== 'undefined' && document.hidden);
  useEffect(() => {
    if (visited === selection || !selection.sessionId) return;
    setVisited(selection);
    const action = takePeerResume(
      selection,
      session,
      canOpen &&
        !document.hidden &&
        useNavigationStore.getState().remoteSelection === selection &&
        peerDevices.getState().state === peers.state,
    );
    if (action) void send(action);
  });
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
    if (!intent || typeof intent === 'string') return;
    if (
      control?.connection !== intent.connection ||
      activeEpoch !== viewerEpoch ||
      session?.status !== 'Running' ||
      session.unavailableReason
    )
      setIntent(null);
    else if (terminal) setIntent(terminal.run.terminalId);
  }, [intent, control, activeEpoch, viewerEpoch, session, terminal]);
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
      resuming: action.kind === 'resume',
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
  const opening =
    (visited !== selection && canOpen && autoResumeOffer(selection, session)) ||
    (sent?.resuming &&
      (own?.status === 'pending' || own?.status === 'started' || (!own && peers.busy)));
  const released = activeEpoch !== viewerEpoch || typeof intent !== 'string';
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
        canCreate={!pending}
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
        {session && (
          <SessionLaunchPolicy
            key={session.id}
            value={session.launchPolicyOverride ?? {}}
            inherited={topic.launchPolicy ?? {}}
            live={!!terminal}
            locked={pending || !!opening || session.status === 'Running'}
            onApply={policy =>
              changeRemote(device.id, session, { kind: 'setLaunchPolicy', policy })
            }
          />
        )}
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
      {session && opening ? (
        <div className={center} role="status">
          <Typography variant="smallBody">
            {session.status === 'Not started' ? 'Starting' : 'Resuming'} {session.title}…
          </Typography>
        </div>
      ) : session && terminal ? (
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
          label={session.status === 'Not started' ? 'Start session' : 'Resume session'}
          disabled={pending}
          onLaunch={() => void send(resumeAction(resume))}
        />
      ) : (
        <Typography role="status" variant="smallBody" tone="muted" className={center}>
          {session?.unavailableReason ??
            (session?.status === 'Running'
              ? `Waiting for the terminal on ${device.name}…`
              : `Open this session on ${device.name} to check its status.`)}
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
  topicCreated: 'Topic created.',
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
