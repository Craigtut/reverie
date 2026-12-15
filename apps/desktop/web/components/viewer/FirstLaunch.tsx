import { DeviceMobile, Laptop } from '@phosphor-icons/react';
import { useState } from 'react';

import { usePeerState } from '../../hooks/usePeerState';
import { useDevice } from '../../services/device';
import { css } from '../../styled-system/css';
import { ReverieMark } from '../chrome/ReverieMark';
import { Typography } from '../primitives/Typography';
import { DeviceRecovery } from '../settings/DevicesPanel';
import { JoinDevice, type PairEntry } from './pairing/PairFlow';
import { bigButton, bigLineButton } from './pairing/PairScreen';

// A phone or tablet with nothing paired has nothing else to show, so this is
// the whole app until the first pairing. Pairing joins a computer that shows
// an invitation; once it is saved, the computer appears and Home replaces this.
// If the saved pairings can't be opened, this offers recovery instead, since
// pairing again would fail the same way.
export function FirstLaunch() {
  const { role } = useDevice();
  const { state, busy, error, run } = usePeerState();
  const canScan = role === 'viewer';
  const [pairing, setPairing] = useState<PairEntry>();
  if (state?.loadFailed || (!state && error)) {
    return (
      <main className={screen}>
        <header className={brand}>
          <ReverieMark size={20} />
          <Typography variant="bodyAlt">Reverie</Typography>
        </header>
        <div className={recovery}>
          <DeviceRecovery
            key={state?.resetToken}
            token={state?.resetToken}
            message={!state?.resetToken ? state?.error || error : error || state.error}
            busy={busy}
            run={run}
            local="viewer"
          />
        </div>
      </main>
    );
  }
  return (
    <main className={screen}>
      <header className={brand}>
        <ReverieMark size={20} />
        <Typography variant="bodyAlt">Reverie</Typography>
      </header>
      <section className={empty} aria-labelledby="first-launch-title">
        <div aria-hidden="true" className={illustration}>
          <DeviceMobile size={30} weight="light" />
          <span className={dots} />
          <Laptop size={34} weight="light" />
        </div>
        <Typography as="h1" id="first-launch-title" variant="title3">
          No paired devices
        </Typography>
        <Typography variant="body" tone="muted" className={description}>
          Pair with a computer running Reverie. On the computer, open Settings, then Devices, then
          Add a device.
        </Typography>
      </section>
      <div className={actions}>
        {canScan ? (
          <button type="button" className={bigButton} onClick={() => setPairing('scan')}>
            <Typography variant="bodyAlt" tone="inherit">
              Scan code
            </Typography>
          </button>
        ) : null}
        <button
          type="button"
          className={canScan ? bigLineButton : bigButton}
          onClick={() => setPairing('paste')}
        >
          <Typography variant="bodyAlt" tone="inherit">
            Paste invitation
          </Typography>
        </button>
      </div>
      {pairing ? <JoinDevice entry={pairing} onClose={() => setPairing(undefined)} /> : null}
    </main>
  );
}

const screen = css({
  display: 'grid',
  gridTemplateRows: 'auto minmax(0, 1fr) auto',
  minHeight: 0,
  width: '100%',
  maxWidth: '480px',
  margin: '0 auto',
  padding: '0 20px',
  // On a tablet the message and its buttons sit together in the middle.
  '@media (min-width: 640px)': { gridTemplateRows: 'auto 1fr auto 1fr' },
});
const recovery = css({ display: 'grid', alignContent: 'center' });
const brand = css({
  display: 'flex',
  alignItems: 'center',
  gap: '8px',
  height: '52px',
});
const empty = css({
  display: 'grid',
  alignContent: 'center',
  justifyItems: 'center',
  textAlign: 'center',
  gap: '12px',
  '@media (min-width: 640px)': { alignContent: 'end', paddingBottom: '28px' },
});
const illustration = css({
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  marginBottom: '6px',
  '& svg': { stroke: 'var(--text-2)', fill: 'var(--text-2)', strokeWidth: 0 },
});
const dots = css({
  width: '36px',
  height: '4px',
  background: 'radial-gradient(circle, var(--text-3) 1.3px, transparent 1.6px) center / 9px 4px',
});
const description = css({
  maxWidth: '36ch',
  textWrap: 'balance',
});
const actions = css({
  display: 'flex',
  flexDirection: 'column',
  gap: '10px',
  paddingBottom: '28px',
});
