import { Desktop, DeviceMobile, Plus } from '@phosphor-icons/react';
import { useState } from 'react';
import { usePairingPanel } from './usePairingPanel';
import { RemoveDevice } from './RemoveDevice';
import { connectionLabel } from '../../nav/DeviceConnection';
import { PairFlow } from '../../viewer/pairing/PairFlow';
import { usePeerState, type PeerDevice } from '../../../hooks/usePeerState';
import { useDevice } from '../../../services/device';
import { css } from '../../../styled-system/css';
import { primaryComposerButtonClass } from '../../primitives/buttons';
import { Typography } from '../../primitives/Typography';
import { PairDialog } from './PairDialog';
import type { Display, Grant, Panel } from './controller';

export default function LinkedDevices() {
  const { panel, view } = usePairingPanel();
  return <DeviceList panel={panel} view={view} />;
}

export function DeviceList({ panel, view }: { panel: Panel; view: Display }) {
  const { snapshot, busy, pending, unavailable, message } = view;
  const [draft, setDraft] = useState(false);
  const { role } = useDevice();
  const { state } = usePeerState();
  const localName = state?.localName;
  if (!snapshot)
    return (
      <Typography role="status" variant="smallBody" tone="muted">
        {unavailable ? 'Unable to check devices. Retrying…' : 'Checking devices…'}
      </Typography>
    );
  const open = draft || !!pending;
  const disabled = busy || unavailable || snapshot.uncertain;
  return (
    <section className={group} aria-labelledby="linked-devices">
      <div className={row}>
        <Typography as="h2" variant="bodyAlt" id="linked-devices" className={grow}>
          Paired devices
        </Typography>
        <button
          type="button"
          aria-haspopup="dialog"
          className={primaryComposerButtonClass}
          disabled={disabled || open}
          onClick={() => {
            panel.dismiss();
            setDraft(true);
          }}
        >
          <Plus size={14} weight="bold" />
          <Typography variant="smallBodyAlt" tone="inherit">
            Add a device
          </Typography>
        </button>
      </div>
      {open &&
        (role === 'viewer' ? (
          <PairFlow panel={panel} view={view} entry="choose" onClose={() => setDraft(false)} />
        ) : (
          <PairDialog panel={panel} view={view} close={() => setDraft(false)} />
        ))}
      {unavailable && (
        <Typography role="alert" variant="smallBody" tone="warn">
          Unable to refresh. The device list may be out of date.
        </Typography>
      )}
      {snapshot.uncertain && (
        <Typography role="alert" variant="smallBody" tone="warn">
          A change could not be confirmed. Pairing is paused until saved devices are checked.
        </Typography>
      )}
      {snapshot.cleanupPending && (
        <Typography role="alert" variant="smallBody" tone="warn">
          A cancelled pairing still needs cleanup. It has no access.
        </Typography>
      )}
      {!open && message && (
        <Typography role="status" variant="smallBody">
          {message}
        </Typography>
      )}
      {!snapshot.grants.length && (
        <Typography variant="smallBody" tone="muted">
          Use an invitation to connect directly to another device. Keep both screens in view.
        </Typography>
      )}
      {snapshot.grants.length > 0 && (
        // This device, listed beside its pairings. It can't remove itself.
        <div className={entry}>
          <div className={row}>
            {role === 'viewer' ? <DeviceMobile size={18} /> : <Desktop size={18} />}
            <div className={grow}>
              <Typography variant="smallBodyAlt">
                <bdi>{localName || (role === 'viewer' ? 'This phone' : 'This computer')}</bdi>
              </Typography>
              <Typography variant="caption" tone="muted">
                This device
              </Typography>
            </div>
          </div>
        </div>
      )}
      {snapshot.grants.map(grant => (
        <div key={grant.pairing} className={entry}>
          <div className={row}>
            {grant.kind === 'phone' ? <DeviceMobile size={18} /> : <Desktop size={18} />}
            <div className={grow}>
              <Typography variant="smallBodyAlt">
                <bdi>{grant.name}</bdi>
              </Typography>
              <GrantStatus
                grant={grant}
                device={state?.devices?.find(d => d.id === grant.pairing)}
              />
            </div>
            <RemoveDevice
              grant={grant}
              panel={panel}
              busy={busy || unavailable}
              uncertain={snapshot.uncertain}
            />
          </div>
        </div>
      ))}
      {snapshot.grants.some(grant => grant.kind === 'desktop') && (
        <Typography variant="caption" tone="muted">
          This device keeps project, topic and session names for up to seven days offline. Removing
          a computer clears its saved list.
        </Typography>
      )}
    </section>
  );
}

function GrantStatus({ grant, device }: { grant: Grant; device?: PeerDevice }) {
  if (grant.suspended)
    return (
      <Typography variant="caption" tone="warn">
        Access suspended. Removal is unconfirmed and access may return after restart.
      </Typography>
    );
  const phase = device ? connectionLabel(device) : grant.connected ? 'Online' : 'Offline';
  return (
    <>
      <Typography
        variant="caption"
        tone={grant.versionMismatch ? 'warn' : phase === 'Online' ? 'good' : 'muted'}
      >
        {grant.versionMismatch
          ? 'Different versions. Update both devices to the same version.'
          : phase}
      </Typography>
      {!grant.peerConfirmed && (
        <Typography variant="caption" tone="warn">
          Unfinished pairing. Access is saved here. Remove this device to start again.
        </Typography>
      )}
    </>
  );
}

const group = css({
  display: 'grid',
  minWidth: 0,
  gap: '14px',
  overflowWrap: 'anywhere',
});
const row = css({
  display: 'flex',
  alignItems: 'center',
  flexWrap: 'wrap',
  gap: '10px',
});
const grow = css({
  display: 'grid',
  minWidth: 0,
  flex: '1 1 120px',
  gap: '2px',
});
const entry = css({
  display: 'grid',
  gap: '8px',
  borderTop: '1px solid var(--line)',
  paddingTop: '12px',
});
