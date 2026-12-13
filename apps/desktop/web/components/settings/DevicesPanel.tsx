import { Monitor } from '@phosphor-icons/react';
import { useState } from 'react';
import { type PeerDevice, type PeerState, usePeerState } from '../../hooks/usePeerState';
import { css } from '../../styled-system/css';
import {
  dangerComposerButtonClass,
  primaryComposerButtonClass,
  secondaryComposerButtonClass,
} from '../primitives/buttons';
import { Typography } from '../primitives/Typography';

type Actions = Pick<ReturnType<typeof usePeerState>, 'busy' | 'run'>;

export function DevicesPanel() {
  const { native, state, unavailable, busy, error, run } = usePeerState();
  if (!native)
    return <Typography variant="smallBody">Open the desktop app to pair devices.</Typography>;
  if (!state) {
    return (
      <Typography role="status" variant="smallBody" tone={unavailable ? 'warn' : 'muted'}>
        {unavailable ? 'Unable to check devices. Retrying…' : 'Checking devices…'}
      </Typography>
    );
  }
  if (state.loadFailed) {
    return (
      <DeviceRecovery
        key={state.resetToken}
        token={state.resetToken}
        message={error || state.error}
        busy={busy}
        run={run}
      />
    );
  }
  return (
    <>
      {(error || state.error) && (
        <Typography role="alert" variant="smallBody" tone="bad">
          {error || state.error}
        </Typography>
      )}
      <section className={group} aria-labelledby="devices-local">
        <div className={row}>
          <Monitor size={16} />
          <div className={name}>
            <Typography as="h2" id="devices-local" variant="smallBodyAlt">
              {state.localName}
            </Typography>
            <Typography variant="caption" tone="muted">
              This computer
            </Typography>
          </div>
          {!state.pairing && (
            <button
              type="button"
              disabled={busy}
              className={secondaryComposerButtonClass}
              onClick={() => void run({ command: 'peer_invite' })}
            >
              <Typography variant="caption" tone="inherit">
                Pair this computer
              </Typography>
            </button>
          )}
        </div>
        {state.pairing ? (
          <Pairing pairing={state.pairing} run={run} busy={busy} />
        ) : (
          <Typography variant="caption" tone="muted">
            Allow another computer to start pairing for 5 minutes. You’ll confirm on both computers.
          </Typography>
        )}
      </section>
      {!state.pairing && <AddDevice run={run} busy={busy} />}
      <section className={group} aria-labelledby="devices-saved">
        <Typography as="h2" id="devices-saved" variant="smallBodyAlt">
          Saved devices
        </Typography>
        <Typography variant="caption" tone="muted">
          {state.devices.length
            ? 'Reverie reconnects automatically when both computers are available.'
            : 'No devices paired yet. Paired computers stay saved across restarts.'}
        </Typography>
        {state.devices.map(device => (
          <SavedDevice key={device.id} device={device} run={run} busy={busy} />
        ))}
      </section>
    </>
  );
}

function DeviceRecovery({
  token,
  message,
  busy,
  run,
}: Actions & { token?: string; message?: string | null }) {
  const [confirm, setConfirm] = useState(false);
  return (
    <section className={group} aria-labelledby="devices-recovery">
      <Typography as="h2" id="devices-recovery" variant="smallBodyAlt">
        Saved devices unavailable
      </Typography>
      <Typography role="alert" variant="smallBody" tone="warn">
        {message}
      </Typography>
      {token && (
        <Typography variant="caption" tone="muted">
          {confirm
            ? 'Remove all pairings from this computer? Your projects, running agents and SSH settings stay unchanged. Remove this computer from each other device before pairing again.'
            : 'If you can restore the key, do that first and try again. Reset pairings only if the key is permanently lost.'}
        </Typography>
      )}
      <div className={row}>
        {confirm && token ? (
          <>
            <button
              type="button"
              className={secondaryComposerButtonClass}
              disabled={busy}
              onClick={() => setConfirm(false)}
            >
              <Typography variant="caption" tone="inherit">
                Cancel
              </Typography>
            </button>
            <button
              type="button"
              className={dangerComposerButtonClass}
              disabled={busy}
              onClick={() => void run({ command: 'peer_reset_pairings', args: { token } })}
            >
              <Typography variant="caption" tone="inherit">
                Remove all pairings
              </Typography>
            </button>
          </>
        ) : (
          <>
            <button
              type="button"
              className={secondaryComposerButtonClass}
              disabled={busy}
              onClick={() => void run({ command: 'peer_reload' })}
            >
              <Typography variant="caption" tone="inherit">
                Try again
              </Typography>
            </button>
            {token && (
              <button
                type="button"
                className={secondaryComposerButtonClass}
                disabled={busy}
                onClick={() => setConfirm(true)}
              >
                <Typography variant="caption" tone="inherit">
                  Reset pairings…
                </Typography>
              </button>
            )}
          </>
        )}
      </div>
    </section>
  );
}

function AddDevice({ busy, run }: Actions) {
  const [host, setHost] = useState('');
  const [windows, setWindows] = useState(false);
  const destination = host.trim();
  const ready = !busy && !!destination && !/^-|\s/.test(destination);
  return (
    <form
      autoComplete="off"
      className={group}
      aria-labelledby="devices-add"
      onSubmit={event => {
        event.preventDefault();
        if (ready) void run({ command: 'peer_connect', args: { destination, windows } });
      }}
    >
      <Typography as="h2" id="devices-add" variant="smallBodyAlt">
        Add a device
      </Typography>
      <Typography variant="caption" tone="muted">
        SSH must already trust the other computer and sign in with a key without prompting. On that
        computer, open Settings → Devices in Reverie and select “Pair this computer”.
      </Typography>
      <div className={fields}>
        <Typography as="label" variant="caption" className={field}>
          SSH destination
          <input
            className={input}
            placeholder="Alias or user@host"
            autoCapitalize="none"
            spellCheck={false}
            disabled={busy}
            value={host}
            onChange={event => setHost(event.currentTarget.value)}
          />
        </Typography>
        <Typography as="label" variant="caption" className={platform}>
          Other computer
          <select
            className={input}
            value={windows ? 'windows' : 'macos'}
            disabled={busy}
            onChange={event => setWindows(event.currentTarget.value === 'windows')}
          >
            <option value="macos">macOS</option>
            <option value="windows">Windows</option>
          </select>
        </Typography>
        <button type="submit" disabled={!ready} className={primaryComposerButtonClass}>
          <Typography variant="caption" tone="inherit">
            Add device
          </Typography>
        </button>
      </div>
    </form>
  );
}

function Pairing({ pairing, busy, run }: Actions & { pairing: NonNullable<PeerState['pairing']> }) {
  const { phase, code, name, error } = pairing;
  const validCode = code && /^\d{6}$/.test(code) ? code : null;
  const comparing = phase === 'confirm' || phase === 'approved';
  return (
    <div className={group}>
      <div role="status" className={group}>
        {phase === 'waiting' && (
          <Typography variant="caption" tone="muted">
            Waiting for 5 minutes. On the other computer, open Settings → Devices and add this
            computer using its trusted SSH alias or user@host.
          </Typography>
        )}
        {phase === 'connecting' && (
          <Typography variant="caption" tone="muted">
            Contacting {name || 'the other computer'} over SSH…
          </Typography>
        )}
        {comparing && (
          <>
            <Typography variant="smallBody">
              {phase === 'approved'
                ? `Waiting for confirmation on ${name || 'the other computer'}…`
                : `Check that this code matches the one on ${name || 'the other computer'}.`}
            </Typography>
            {validCode && (
              <Typography
                variant="title3"
                style={{ fontFamily: 'ui-monospace, monospace', letterSpacing: '0.12em' }}
              >
                {validCode}
              </Typography>
            )}
            <Typography variant="caption" tone="warn">
              Each computer can read and control terminals, run agents and change files on the
              other. Cancel if the codes differ or you don’t recognize this computer.
            </Typography>
          </>
        )}
      </div>
      {(phase === 'failed' || error) && (
        <Typography role="alert" variant="caption" tone="bad">
          {error || 'Pairing failed. Check SSH key access and start pairing again.'}
        </Typography>
      )}
      <div className={row}>
        <button
          type="button"
          disabled={busy}
          className={secondaryComposerButtonClass}
          onClick={() => void run({ command: 'peer_cancel' })}
        >
          <Typography variant="caption" tone="inherit">
            {phase === 'failed' ? 'Dismiss' : 'Cancel pairing'}
          </Typography>
        </button>
        {phase === 'confirm' && validCode && !error && (
          <button
            type="button"
            disabled={busy}
            className={primaryComposerButtonClass}
            onClick={() => void run({ command: 'peer_approve', args: { code: validCode } })}
          >
            <Typography variant="caption" tone="inherit">
              Codes match, pair devices
            </Typography>
          </button>
        )}
      </div>
    </div>
  );
}

const statuses = {
  online: 'Online',
  offline: 'Offline',
  connecting: 'Connecting…',
  incompatible: 'Incompatible version',
  blocked: 'Blocked',
};

function SavedDevice({ device, busy, run }: Actions & { device: PeerDevice }) {
  const [confirm, setConfirm] = useState(false);
  const { id, name: label, phase, error } = device;
  return (
    <div className={deviceRow}>
      <div className={row}>
        <Monitor size={16} />
        <div className={name}>
          <Typography variant="smallBody">{label}</Typography>
          <Typography variant="caption" tone={phase === 'online' ? 'good' : 'muted'}>
            {statuses[phase]}
          </Typography>
        </div>
        {!confirm && (
          <>
            {phase === 'offline' && (
              <button
                type="button"
                className={secondaryComposerButtonClass}
                disabled={busy}
                aria-label={`Retry ${label}`}
                onClick={() => void run({ command: 'peer_retry', args: { id } })}
              >
                <Typography variant="caption" tone="inherit">
                  Retry
                </Typography>
              </button>
            )}
            <button
              type="button"
              disabled={busy}
              aria-label={`Remove ${label}`}
              className={secondaryComposerButtonClass}
              onClick={() => setConfirm(true)}
            >
              <Typography variant="caption" tone="inherit">
                Remove
              </Typography>
            </button>
          </>
        )}
      </div>
      {error && (
        <Typography variant="caption" tone="warn">
          {error}
        </Typography>
      )}
      {confirm && (
        <>
          <Typography role="alert" variant="caption">
            Remove {label}? This ends access in both directions. Running agents keep working and SSH
            access stays unchanged.
          </Typography>
          <div className={row}>
            <button
              type="button"
              disabled={busy}
              className={secondaryComposerButtonClass}
              onClick={() => setConfirm(false)}
            >
              <Typography variant="caption" tone="inherit">
                Cancel
              </Typography>
            </button>
            <button
              type="button"
              disabled={busy}
              className={dangerComposerButtonClass}
              onClick={() => void run({ command: 'peer_remove', args: { id } })}
            >
              <Typography variant="caption" tone="inherit">
                Remove device
              </Typography>
            </button>
          </div>
        </>
      )}
    </div>
  );
}

const group = css({ display: 'grid', minWidth: 0, gap: '10px', overflowWrap: 'anywhere' });
const row = css({ display: 'flex', alignItems: 'center', flexWrap: 'wrap', gap: '10px' });
const name = css({ display: 'grid', minWidth: 0, flex: '1 1 120px' });
const fields = css({ display: 'flex', alignItems: 'end', flexWrap: 'wrap', gap: '10px' });
const field = css({ display: 'grid', flex: '1 1 180px', minWidth: 0, gap: '5px' });
const platform = css({ display: 'grid', gap: '5px', minWidth: '115px' });
const input = css({
  height: '34px',
  minWidth: 0,
  width: '100%',
  padding: '0 10px',
  borderRadius: '10px',
  background: 'var(--surface-1)',
  border: '1px solid var(--line)',
  _focusVisible: { outline: '1px solid var(--line-strong)' },
});
const deviceRow = css({
  display: 'grid',
  gap: '8px',
  paddingTop: '12px',
  borderTop: '1px solid var(--line)',
});
