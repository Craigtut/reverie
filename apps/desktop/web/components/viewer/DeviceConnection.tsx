import { useOverlayStore } from '../../store/overlayStore';
import { Desktop, WifiSlash } from '@phosphor-icons/react';
import { useState } from 'react';
import { usePeerState, type PeerDevice } from '../../hooks/usePeerState';
import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';
import { Waiting } from '../primitives/Waiting';

export function connectionLabel(device: PeerDevice) {
  if (device.searching) return 'Looking for device…';
  if (device.phase === 'connecting') return 'Connecting…';
  if (device.retryScheduled) return 'Offline. Retrying automatically.';
  if (device.phase === 'offline') return 'Offline';
  if (device.phase === 'online') return 'Online';
  return device.error || (device.phase === 'blocked' ? 'Access suspended' : 'Update both devices');
}

// One status per unavailable computer. Never suppress usable work on a second
// computer, or show empty workspace counts while the first view is pending.
export function DeviceConnection({ device }: { device: PeerDevice }) {
  const { run, busy } = usePeerState();
  const [pending, setPending] = useState(false);
  const offline = device.phase === 'offline';
  const connecting = device.phase === 'connecting' || device.searching || (offline && pending);
  async function reconnect() {
    setPending(true);
    const sent = await run({ command: 'peer_retry', args: { id: device.id } });
    setPending(false);
    if (!sent)
      useOverlayStore.getState().pushToast({ message: 'Couldn’t retry. Check your connection.' });
  }
  return (
    <div className={panel} data-testid="device-connection">
      {offline && !connecting ? <WifiSlash size={24} /> : <Desktop size={24} />}
      <div className={details} aria-live="polite">
        <Typography variant="bodyAlt" truncate>
          <bdi>{device.name}</bdi>
        </Typography>
        {connecting ? (
          <Waiting>{device.searching ? connectionLabel(device) : 'Connecting…'}</Waiting>
        ) : (
          <Typography variant="caption" tone="muted">
            {device.error || connectionLabel(device)}
          </Typography>
        )}
      </div>
      {offline && !connecting && (
        <button type="button" className={retryClass} onClick={reconnect} disabled={busy}>
          <Typography variant="caption">Retry</Typography>
        </button>
      )}
      {offline && !connecting && !device.retryScheduled && (
        <Typography variant="caption" tone="muted" className={hint}>
          Check that Reverie is open on this computer and both devices are on the same network.
        </Typography>
      )}
    </div>
  );
}

export function DeviceHeading({ name }: { name: string }) {
  return (
    <div className={heading}>
      <Desktop size={18} />
      <Typography variant="bodyAlt" truncate>
        {name}
      </Typography>
      <span role="img" aria-label="Online" className={dot} />
    </div>
  );
}

const heading = css({
  display: 'flex',
  alignItems: 'center',
  gap: '9px',
  padding: '0 3px',
  '& svg': { flexShrink: 0, color: 'var(--text-2)' },
});
const dot = css({
  width: '7px',
  height: '7px',
  flexShrink: 0,
  borderRadius: '50%',
  background: 'var(--good)',
});
const panel = css({
  width: '100%',
  display: 'grid',
  gridTemplateColumns: 'auto minmax(0, 1fr) auto',
  alignItems: 'center',
  columnGap: '12px',
  rowGap: '10px',
  padding: '16px',
  borderRadius: '16px',
  border: '1px solid var(--line-strong)',
  background: 'var(--viewer-panel)',
  '& > svg': { color: 'var(--text-2)' },
});
const details = css({ display: 'grid', gap: '3px', minWidth: 0, overflowWrap: 'anywhere' });
const retryClass = css({
  minHeight: '44px',
  paddingInline: '14px',
  borderRadius: '999px',
  border: '1px solid var(--line-strong)',
  background: 'var(--surface-2)',
  cursor: 'pointer',
});
const hint = css({ gridColumn: '1 / -1' });
