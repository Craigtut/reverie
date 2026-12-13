import { useLayoutEffect, useRef, useState } from 'react';
import type { PeerState, usePeerState } from '../../hooks/usePeerState';
import { css, cx } from '../../styled-system/css';
import { rimLitPanelClass } from '../../themes/surfaces';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';

type Props = Pick<ReturnType<typeof usePeerState>, 'busy' | 'run'> & {
  setDraft?: (open: boolean) => void;
  pairing: PeerState['pairing'];
  error?: string | null;
};

export function AddDeviceDialog({ pairing, error, busy, run, setDraft }: Props) {
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const [host, setHost] = useState('');
  const destination = host.trim();
  const phase = pairing?.phase ?? 'waiting';
  const valid = destination.length <= 255 && /^(?!-)[\w.-]+(?:@(?!-)[\w.-]+)?$/.test(destination);
  const code = pairing?.code && /^\d{6}$/.test(pairing.code) ? pairing.code : null;
  const comparing = phase === 'confirm' || phase === 'approved';
  const ready = !busy && valid && !pairing;
  const incoming = pairing?.incoming;
  const message = pairing?.error || error;

  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);
  useLayoutEffect(() => {
    if (phase === 'waiting' && !busy) field.current?.focus();
  }, [phase, busy]);

  function cancel() {
    if (busy) return;
    setDraft?.(false);
    if (pairing) void run({ command: 'peer_cancel' });
  }

  return (
    <dialog
      ref={dialog}
      aria-labelledby="pair-title"
      className={modal}
      onCancel={event => {
        event.preventDefault();
        cancel();
      }}
      onKeyDown={event => event.stopPropagation()}
    >
      <div className={cx(rimLitPanelClass, card)}>
        <Typography as="h2" id="pair-title" variant="subtitle">
          {incoming
            ? 'Device pairing request'
            : comparing
              ? 'Verify the code'
              : phase === 'failed'
                ? 'Couldn’t add device'
                : 'Add a device'}
        </Typography>
        {phase === 'waiting' && (
          <form
            id="add-device"
            className={body}
            autoComplete="off"
            onSubmit={async event => {
              event.preventDefault();
              if (ready && (await run({ command: 'peer_connect', args: { destination } })))
                setDraft?.(false);
            }}
          >
            <Typography variant="smallBody" tone="muted">
              Keep Reverie open on the other computer. You’ll confirm a code on both screens.
            </Typography>
            <Typography as="label" variant="smallBodyAlt" className={label}>
              SSH destination
              <input
                ref={field}
                className={input}
                placeholder="user@host or SSH alias"
                autoCapitalize="none"
                spellCheck={false}
                readOnly={busy}
                value={host}
                aria-describedby="ssh-hint"
                aria-invalid={!!destination && !valid}
                onChange={event => setHost(event.currentTarget.value)}
              />
            </Typography>
            <Typography
              id="ssh-hint"
              variant="caption"
              tone={destination && !valid ? 'warn' : 'muted'}
            >
              {destination && !valid
                ? 'Enter just the host, SSH alias or user@host.'
                : 'SSH must work without a password prompt.'}
            </Typography>
          </form>
        )}
        <div role="status" className={body}>
          {phase === 'connecting' && (
            <Typography variant="smallBody" tone="muted">
              Contacting {destination || 'the other computer'}…
            </Typography>
          )}
          {comparing && (
            <>
              <Typography variant="smallBody">
                {phase === 'approved' ? (
                  <>
                    Waiting for confirmation on <bdi>{pairing?.name}</bdi>…
                  </>
                ) : incoming ? (
                  <>
                    <bdi>{pairing?.name}</bdi> wants to connect. Only accept if you sent the request
                    and both codes match.
                  </>
                ) : (
                  <>
                    Confirm that <bdi>{pairing?.name}</bdi> shows the same code.
                  </>
                )}
              </Typography>
              {code && (
                <Typography variant="title" align="center" className={digits}>
                  {code}
                </Typography>
              )}
              <Typography variant="caption" tone="muted">
                Each computer can control the other’s terminals, run agents and change files.
              </Typography>
            </>
          )}
        </div>
        {message && (
          <Typography role="alert" variant="smallBody" tone="bad">
            {message}
          </Typography>
        )}
        <div className={actions}>
          <button
            type="button"
            className={secondaryComposerButtonClass}
            disabled={busy}
            onClick={cancel}
          >
            <Typography variant="smallBody" tone="inherit">
              {incoming ? 'Decline' : 'Cancel'}
            </Typography>
          </button>
          {phase === 'waiting' && (
            <button
              type="submit"
              form="add-device"
              className={primaryComposerButtonClass}
              disabled={!ready}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Send request
              </Typography>
            </button>
          )}
          {phase === 'failed' && (
            <button
              type="button"
              disabled={busy}
              className={primaryComposerButtonClass}
              onClick={() => {
                setDraft?.(true);
                void run({ command: 'peer_cancel' });
              }}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Try again
              </Typography>
            </button>
          )}
          {phase === 'confirm' && code && !pairing?.error && (
            <button
              type="button"
              disabled={busy}
              className={primaryComposerButtonClass}
              onClick={() => void run({ command: 'peer_approve', args: { code } })}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Codes match, pair devices
              </Typography>
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}

const modal = css({
  position: 'fixed',
  inset: 0,
  margin: 'auto',
  padding: 0,
  border: 'none',
  overflow: 'visible',
  background: 'transparent',
  width: 'min(440px, calc(100vw - 40px))',
  '&::backdrop': {
    background: 'rgba(0,0,0,0.42)',
    backdropFilter: 'blur(4px)',
  },
});
const card = css({
  display: 'grid',
  gap: '14px',
  padding: '26px',
  maxHeight: 'calc(100vh - 48px)',
  overflowWrap: 'anywhere',
  '&:not(:empty)': { overflowY: 'auto' },
});
const body = css({
  display: 'grid',
  gap: '9px',
  minWidth: 0,
  '&:empty': { display: 'none' },
});
const label = css({ display: 'grid', gap: '6px', marginTop: '10px' });
const input = css({
  height: '40px',
  padding: '0 12px',
  width: '100%',
  minWidth: 0,
  borderRadius: '10px',
  background: 'var(--surface-2)',
  border: '1px solid var(--line-strong)',
  _focusVisible: { outline: '1px solid var(--text-3)' },
});
const digits = css({
  fontVariantNumeric: 'tabular-nums',
  letterSpacing: '0.16em',
  paddingBlock: '10px',
});
const actions = css({
  display: 'flex',
  justifyContent: 'flex-end',
  alignItems: 'center',
  gap: '8px',
  marginTop: '10px',
  flexWrap: 'wrap',
});
