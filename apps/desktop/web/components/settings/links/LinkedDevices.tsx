import { Desktop, DeviceMobile, Plus } from '@phosphor-icons/react';
import { useEffect, useState } from 'react';
import { useStore } from 'zustand';
import { usePeerState } from '../../../hooks/usePeerState';
import { useDevice } from '../../../services/device';
import { invoke } from '../../../services/runtime';
import { css } from '../../../styled-system/css';
import {
  dangerComposerButtonClass,
  primaryComposerButtonClass,
  secondaryComposerButtonClass,
} from '../../primitives/buttons';
import { Typography } from '../../primitives/Typography';
import { PairDialog } from './PairDialog';
import { createPanel, type Display, type Grant, type Panel } from './controller';

export default function LinkedDevices() {
  const [panel] = useState(() => createPanel(request => invoke('device_link_action', { request })));
  useEffect(() => panel.watch(), [panel]);
  const view = useStore(panel.state);
  return <DeviceList panel={panel} view={view} />;
}

export function DeviceList({ panel, view }: { panel: Panel; view: Display }) {
  const { snapshot, busy, pending, unavailable, message } = view;
  const [draft, setDraft] = useState(false);
  const [removing, setRemoving] = useState<string>();
  const { role } = useDevice();
  const localName = usePeerState().state?.localName;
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
            setRemoving(undefined);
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
      {open && <PairDialog panel={panel} view={view} close={() => setDraft(false)} />}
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
              <GrantStatus grant={grant} />
            </div>
            {removing !== grant.pairing && !(grant.suspended && snapshot.uncertain) && (
              <button
                type="button"
                disabled={busy || unavailable}
                className={secondaryComposerButtonClass}
                aria-label={
                  grant.suspended ? `Retry removal of ${grant.name}` : `Remove ${grant.name}`
                }
                onClick={() => setRemoving(grant.pairing)}
              >
                <Typography variant="caption" tone="inherit">
                  {grant.suspended ? 'Retry removal' : 'Remove'}
                </Typography>
              </button>
            )}
          </div>
          {removing === grant.pairing && !(grant.suspended && snapshot.uncertain) && (
            <>
              <Typography variant="smallBody">
                {grant.suspended
                  ? 'Retry saving this removal? Access will stay suspended.'
                  : 'Remove this device? Its views will close. Agents running here will keep working.'}
              </Typography>
              <div className={row}>
                <button
                  type="button"
                  disabled={busy}
                  className={secondaryComposerButtonClass}
                  onClick={() => setRemoving(undefined)}
                >
                  <Typography variant="caption" tone="inherit">
                    {grant.suspended ? 'Cancel' : 'Keep device'}
                  </Typography>
                </button>
                <button
                  type="button"
                  disabled={busy}
                  className={dangerComposerButtonClass}
                  onClick={async () => {
                    if (
                      await panel.run({
                        action: 'remove',
                        pairing: grant.pairing,
                      })
                    )
                      setRemoving(undefined);
                  }}
                >
                  <Typography variant="caption" tone="inherit">
                    {grant.suspended ? 'Retry removal' : 'Remove device'}
                  </Typography>
                </button>
              </div>
            </>
          )}
        </div>
      ))}
    </section>
  );
}

function GrantStatus({ grant }: { grant: Grant }) {
  if (grant.suspended)
    return (
      <Typography variant="caption" tone="warn">
        Access suspended. Removal is unconfirmed and access may return after restart.
      </Typography>
    );
  return (
    <>
      <Typography
        variant="caption"
        tone={grant.versionMismatch ? 'warn' : grant.connected ? 'good' : 'muted'}
      >
        {grant.versionMismatch
          ? 'Different versions. Update both devices to the same version.'
          : grant.connected
            ? 'Online'
            : 'Offline'}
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
