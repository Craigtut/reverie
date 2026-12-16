import { connectionLabel } from './DeviceConnection';
import { Desktop, DeviceMobile, Plus } from '@phosphor-icons/react';
import { useState } from 'react';

import { usePeerState, type PeerDevice } from '../../hooks/usePeerState';
import { css } from '../../styled-system/css';
import { primaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import type { Grant } from '../settings/links/controller';
import { ViewerRemoval } from './ViewerRemoval';
import { ViewerScreen, listClass } from './chrome';
import { PairFlow } from './pairing/PairFlow';
import { usePairingPanel } from './pairing/usePairingPanel';

// Settings on a phone or tablet: its paired computers, from the same pairing
// controller as the desktop's Devices panel. Add a device opens the join flow;
// Remove asks first, since the computer's sessions leave this device.
export function ViewerSettings() {
  const { panel, view } = usePairingPanel();
  const [adding, setAdding] = useState(false);
  const state = usePeerState().state;
  const { snapshot, busy, unavailable, pending, message } = view;
  const open = adding || !!pending;
  const disabled = busy || unavailable || !!snapshot?.uncertain;

  return (
    <ViewerScreen title="Settings">
      <section className={sectionClass} aria-labelledby="viewer-devices">
        <Typography as="h2" id="viewer-devices" variant="caption" tone="faint" uppercase>
          Paired devices
        </Typography>
        {!snapshot ? (
          <Typography role="status" variant="smallBody" tone="muted">
            {unavailable ? 'Unable to check devices. Retrying…' : 'Checking devices…'}
          </Typography>
        ) : snapshot.grants.length ? (
          <div className={listClass}>
            {/* This device, listed beside its pairings. It can't remove itself. */}
            <div className={rowClass}>
              <DeviceMobile size={20} />
              <div className={nameClass}>
                <Typography variant="body" truncate>
                  <bdi>{state?.localName || 'This device'}</bdi>
                </Typography>
                <Typography variant="caption" tone="muted">
                  This device
                </Typography>
              </div>
            </div>
            {snapshot.grants.map(grant => (
              <div key={grant.pairing} className={rowClass}>
                {grant.kind === 'phone' ? <DeviceMobile size={20} /> : <Desktop size={20} />}
                <div className={nameClass}>
                  <Typography variant="body" truncate>
                    <bdi>{grant.name}</bdi>
                  </Typography>
                  <GrantStatus
                    grant={grant}
                    device={state?.devices.find(d => d.id === grant.pairing)}
                  />
                </div>
                <ViewerRemoval
                  grant={grant}
                  panel={panel}
                  busy={busy}
                  uncertain={snapshot.uncertain}
                />
              </div>
            ))}
          </div>
        ) : null}
        {snapshot?.uncertain ? (
          <Typography role="alert" variant="smallBody" tone="warn">
            A change could not be confirmed. Pairing is paused until saved devices are checked.
          </Typography>
        ) : null}
        {snapshot?.cleanupPending ? (
          <Typography role="alert" variant="smallBody" tone="warn">
            A cancelled pairing still needs cleanup. It has no access.
          </Typography>
        ) : null}
        {!open && message ? (
          <Typography role="status" variant="smallBody">
            {message}
          </Typography>
        ) : null}
        <button
          type="button"
          className={`${primaryComposerButtonClass} ${addClass}`}
          disabled={!snapshot || disabled || open}
          onClick={() => setAdding(true)}
        >
          <Plus size={14} weight="bold" />
          <Typography variant="smallBodyAlt" tone="inherit">
            Add a device
          </Typography>
        </button>
      </section>
      {open ? (
        <PairFlow panel={panel} view={view} entry="choose" onClose={() => setAdding(false)} />
      ) : null}
    </ViewerScreen>
  );
}

function GrantStatus({ grant, device }: { grant: Grant; device?: PeerDevice }) {
  const [text, tone] = grant.suspended
    ? ([
        'Access suspended. Removal is unconfirmed and access may return after restart.',
        'warn',
      ] as const)
    : grant.versionMismatch
      ? (['Different versions. Update both devices.', 'warn'] as const)
      : !grant.peerConfirmed
        ? (['Unfinished pairing. Remove it to start again.', 'warn'] as const)
        : device
          ? ([connectionLabel(device), device.phase === 'online' ? 'good' : 'muted'] as const)
          : grant.connected
            ? (['Online', 'good'] as const)
            : (['Offline', 'muted'] as const);
  return (
    <Typography variant="caption" tone={tone}>
      {text}
    </Typography>
  );
}

const sectionClass = css({ display: 'flex', flexDirection: 'column', gap: '10px' });
const rowClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '12px',
  minHeight: '64px',
  padding: '8px 10px 8px 14px',
  '& > svg': { color: 'var(--text-2)', flexShrink: 0 },
});
const nameClass = css({ flex: 1, minWidth: 0, display: 'grid', overflowWrap: 'anywhere' });
const addClass = css({ alignSelf: 'flex-start', height: '44px', padding: '0 18px' });
