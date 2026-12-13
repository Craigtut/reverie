import { useLayoutEffect, useRef, useState } from 'react';
import type {
  PeerAction,
  PeerControl,
  PeerOperation,
  PeerTarget,
  usePeerState,
} from '../../hooks/usePeerState';
import { css } from '../../styled-system/css';
import { listen } from '../../services/runtime';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';

import {
  remoteTerminalTarget,
  type DeviceTree,
  type RemoteSelection,
} from '../../store/peerNavigation';
import { RemoteTerminal } from '../session/RemoteTerminal';
import { X } from '@phosphor-icons/react';

type Commands = {
  pending: boolean;
  send: (action: PeerAction) => Promise<boolean>;
};

export function RemoteDialog({
  selection,
  tree,
  peers,
  close,
}: {
  selection: RemoteSelection;
  tree: DeviceTree | undefined;
  peers: ReturnType<typeof usePeerState>;
  close: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [operationId, setOperationId] = useState<string | null>(null);
  useLayoutEffect(() => {
    const el = dialog.current;
    el?.showModal();
    return () => el?.close();
  }, []);
  const { device, control } = tree ?? {};
  const topic = tree?.topics.get(selection.topicId);
  const session = topic?.sessions.find(s => s.id === selection.sessionId);
  const terminal = remoteTerminalTarget(tree, session);
  const runKey = terminal?.runKey;
  // Preserve intent during transport loss only. A new connection must still
  // publish exactly the original live run before a new lease is requested.
  const [intent, setIntent] = useState<{ runKey: string; lostConnection?: string } | null>(null);
  useLayoutEffect(() => {
    if (device?.phase === 'online' && intent && intent.runKey !== runKey) setIntent(null);
  }, [device?.phase, intent, runKey]);
  useLayoutEffect(() => {
    // Closing to the tray leaves this WebView mounted. Release control of
    // the remote terminal, including any intent to reattach after a drop.
    const unlisten = listen('main_window_hidden', () => setIntent(null));
    return () => {
      void unlisten.then(stop => stop());
    };
  }, []);
  const operation = device?.operation;
  const pending = peers.busy || operation?.status === 'pending';
  const send = async (action: PeerAction) => {
    if (!control || !device?.workspace || pending) return false;
    const id = crypto.randomUUID();
    setOperationId(id);
    return peers.run({
      command: 'peer_command',
      args: {
        request: {
          owner: device.workspace.machineId,
          connection: control.connection,
          operationId: id,
          action,
        },
      },
    });
  };
  return (
    <dialog
      onWheel={event => event.stopPropagation()}
      onKeyDown={event => event.stopPropagation()}
      ref={dialog}
      className={panel}
      onCancel={close}
      aria-labelledby="remote-session-title"
    >
      <div className={content}>
        <div className={header}>
          <Typography variant="caption" tone="muted">
            {device?.name} {topic && `· ${topic.label}`}
          </Typography>
          <button type="button" aria-label="Close" className={closeClass} onClick={close}>
            <X size={15} />
          </button>
        </div>
        <Typography as="h2" variant="subtitle" id="remote-session-title">
          {selection.sessionId ? (session?.title ?? 'Remote session') : 'New remote session'}
        </Typography>
        {device?.phase !== 'online' || !topic ? (
          <Typography variant="smallBody" tone="muted">
            This workspace is unavailable.
            {device?.phase === 'offline' && (
              <button
                type="button"
                className={secondaryComposerButtonClass}
                disabled={peers.busy}
                onClick={() => void peers.run({ command: 'peer_retry', args: { id: device.id } })}
              >
                <Typography variant="caption" tone="inherit">
                  Reconnect
                </Typography>
              </button>
            )}
          </Typography>
        ) : selection.sessionId ? (
          session ? (
            <>
              <Typography variant="smallBody" tone="muted">
                {session.agent} · {session.status}
                {session.status === 'Running' &&
                  session.activity &&
                  ` · ${session.activity.replaceAll('_', ' ')}`}
              </Typography>
              {terminal ? (
                <RemoteTerminal
                  key={JSON.stringify([terminal.runKey, terminal.target.connection])}
                  attached={
                    intent?.runKey === terminal.runKey &&
                    intent.lostConnection !== terminal.target.connection
                  }
                  onIntent={change =>
                    setIntent(
                      change === 'detach'
                        ? null
                        : {
                            runKey: terminal.runKey,
                            lostConnection:
                              change === 'offline' ? terminal.target.connection : undefined,
                          },
                    )
                  }
                  target={terminal.target}
                  agent={session.agent}
                >
                  <StopRun run={terminal.run} title={session.title} pending={pending} send={send} />
                </RemoteTerminal>
              ) : (
                <Typography variant="caption" tone="faint">
                  No live terminal is available for this session.
                </Typography>
              )}
            </>
          ) : (
            <Typography variant="smallBody" tone="muted">
              Session unavailable.
            </Typography>
          )
        ) : control && topic.canCreate && topic.projectId ? (
          <RemoteComposer
            key={control.connection}
            targets={control.targets.filter(t => t.topicId === topic.id)}
            projectId={topic.projectId}
            pending={pending}
            send={send}
          />
        ) : (
          <Typography variant="smallBody" tone="muted">
            No agents available for this topic.
          </Typography>
        )}
        {operation && (operation.operationId === operationId || operation.status === 'pending') && (
          <OperationStatus operation={operation} />
        )}
        {operationId && peers.error && (
          <Typography role="alert" variant="caption" tone="bad">
            {peers.error}
          </Typography>
        )}
      </div>
    </dialog>
  );
}

function RemoteComposer({
  targets,
  projectId,
  pending,
  send,
}: Commands & { targets: PeerTarget[]; projectId: string }) {
  const [selection, setSelection] = useState<PeerTarget | null>(null);
  const [prompt, setPrompt] = useState('');
  // A policy change requires a fresh choice even if the agent name is unchanged.
  const target = targets.find(
    t => t.agent === selection?.agent && t.policyRevision === selection.policyRevision,
  );
  const tooLong = new TextEncoder().encode(prompt).length > 8192;
  const ready = !pending && target && prompt.trim() && !tooLong;
  return (
    <div className={form}>
      <div className={fields}>
        <Typography variant="caption" as="label" className={field}>
          Agent
          <select
            className={input}
            disabled={pending}
            value={target?.agent ?? ''}
            onChange={event =>
              setSelection(targets.find(t => t.agent === event.currentTarget.value) ?? null)
            }
          >
            <option value="">Choose an agent</option>
            {targets.map(t => (
              <option key={t.agent} value={t.agent}>
                {t.agent}
              </option>
            ))}
          </select>
        </Typography>
      </div>
      <Typography variant="caption" as="label" className={field}>
        Initial prompt
        <textarea
          className={input}
          rows={3}
          value={prompt}
          disabled={pending}
          onChange={event => setPrompt(event.currentTarget.value)}
          aria-invalid={tooLong}
        />
      </Typography>
      {tooLong && (
        <Typography role="alert" variant="caption" tone="bad">
          Shorten the prompt to 8,192 bytes or less.
        </Typography>
      )}
      {selection && !target && (
        <Typography role="status" variant="caption" tone="warn">
          Remote settings changed. Review the topic and choose an agent again.
        </Typography>
      )}
      <div>
        <button
          type="button"
          disabled={!ready}
          className={primaryComposerButtonClass}
          onClick={async () => {
            if (!ready || !target) return;
            const queued = await send({
              kind: 'create',
              projectId,
              topicId: target.topicId,
              agent: target.agent,
              policyRevision: target.policyRevision,
              prompt,
            });
            if (queued) setPrompt('');
          }}
        >
          <Typography variant="caption" tone="inherit">
            Start remote session
          </Typography>
        </button>
      </div>
    </div>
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
    <div className={fields}>
      {confirm && (
        <button
          type="button"
          className={secondaryComposerButtonClass}
          onClick={() => setConfirm(false)}
        >
          <Typography variant="caption" tone="inherit">
            Cancel
          </Typography>
        </button>
      )}
      <button
        type="button"
        className={secondaryComposerButtonClass}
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
  startFailed: 'The remote session failed to start.',
  stopped: 'Remote run stopped.',
  stopFailed: 'Could not stop the remote run.',
  rejected: 'The remote device rejected the request.',
  unknown: 'Outcome unknown. Check the remote workspace before trying again.',
};

function OperationStatus({ operation }: { operation: PeerOperation }) {
  const { status, message } = operation;
  const success = status === 'started' || status === 'stopped';
  return (
    <Typography
      role="status"
      variant="caption"
      tone={success ? 'good' : status === 'pending' ? 'muted' : 'warn'}
    >
      {outcomes[status]} {message}
    </Typography>
  );
}

const form = css({
  display: 'grid',
  minWidth: 0,
  gap: '10px',
});
const fields = css({ display: 'flex', flexWrap: 'wrap', gap: '8px' });
const field = css({ display: 'grid', flex: '1 1 150px', gap: '5px', minWidth: 0 });
const input = css({
  minWidth: 0,
  width: '100%',
  minHeight: '34px',
  padding: '7px 10px',
  resize: 'vertical',
  borderRadius: '10px',
  background: 'var(--surface-1)',
  border: '1px solid var(--line)',
  _focusVisible: { outline: '1px solid var(--line-strong)' },
});

const panel = css({
  margin: 'auto',
  padding: '20px',
  width: 'min(420px, calc(100vw - 40px))',
  maxHeight: 'calc(100vh - 40px)',
  overflowY: 'auto',
  background: 'var(--surface-1)',
  border: '1px solid var(--line-strong)',
  borderRadius: '20px',
  boxShadow: '0 20px 80px rgb(0 0 0 / 0.24)',
  '&:has([data-remote-terminal])': { width: 'calc(100vw - 40px)' },
  '&::backdrop': { background: 'rgb(0 0 0 / 0.26)' },
});
const content = css({
  display: 'grid',
  gap: '12px',
  gridTemplateColumns: 'minmax(0,1fr)',
  overflowWrap: 'anywhere',
});
const header = css({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  gap: '10px',
});
const closeClass = css({
  display: 'grid',
  placeItems: 'center',
  width: '26px',
  height: '26px',
  flexShrink: 0,
  borderRadius: '8px',
  cursor: 'pointer',
  '& svg': { color: 'var(--text-2)' },
  _hover: { background: 'var(--surface-2)' },
});
