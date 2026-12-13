import { Laptop, Monitor, Plus } from '@phosphor-icons/react';
import { AddDeviceDialog } from './AddDeviceDialog';
import { useState } from 'react';
import { type PeerDevice, usePeerState } from '../../hooks/usePeerState';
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
  const [opening, setOpening] = useState(false);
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
  const adding = !state.pairing?.incoming && (opening || !!state.pairing);
  const message = error || state.error;
  const add = (
    <button
      type="button"
      className={primaryComposerButtonClass}
      aria-haspopup="dialog"
      disabled={busy}
      onClick={() => setOpening(true)}
    >
      <Plus size={14} weight="bold" />
      <Typography variant="smallBodyAlt" tone="inherit">
        Add a device
      </Typography>
    </button>
  );
  return (
    <section className={group} aria-labelledby="devices-saved">
      {adding && (
        <AddDeviceDialog
          pairing={state.pairing}
          error={message}
          run={run}
          busy={busy}
          setDraft={setOpening}
        />
      )}
      {!adding && message && (
        <Typography role="alert" variant="smallBody" tone="bad">
          {message}
        </Typography>
      )}
      {state.devices.length ? (
        <>
          <div className={row}>
            <Typography as="h2" id="devices-saved" variant="bodyAlt" className={name}>
              Paired devices
            </Typography>
            {add}
          </div>
          {state.devices.map(device => (
            <SavedDevice key={device.id} device={device} run={run} busy={busy} />
          ))}
        </>
      ) : (
        <div className={empty}>
          <div aria-hidden="true" className={illustration}>
            <Laptop size={34} weight="light" />
            <span className={dots} />
            <Monitor size={30} weight="light" />
          </div>
          <Typography as="h2" id="devices-saved" variant="subtitle">
            No paired devices
          </Typography>
          <Typography variant="smallBody" tone="muted" className={description}>
            Connect to another computer over SSH.
          </Typography>
          {add}
        </div>
      )}
    </section>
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

const group = css({
  display: 'grid',
  minWidth: 0,
  gap: '10px',
  overflowWrap: 'anywhere',
});
const row = css({
  display: 'flex',
  alignItems: 'center',
  flexWrap: 'wrap',
  gap: '10px',
});
const name = css({ display: 'grid', minWidth: 0, flex: '1 1 120px' });
const empty = css({
  display: 'grid',
  justifyItems: 'center',
  textAlign: 'center',
  gap: '8px',
  padding: 'clamp(24px, 6vh, 68px) 12px',
});
const illustration = css({
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  marginBottom: '10px',
  '& svg': { stroke: 'var(--text-2)', fill: 'var(--text-2)', strokeWidth: 0 },
});
const dots = css({
  width: '36px',
  height: '4px',
  background: 'radial-gradient(circle, var(--text-3) 1.3px, transparent 1.6px) center / 9px 4px',
});
const description = css({
  maxWidth: '42ch',
  marginBottom: '14px',
  textWrap: 'balance',
});
const deviceRow = css({
  display: 'grid',
  gap: '8px',
  paddingTop: '12px',
  borderTop: '1px solid var(--line)',
});
