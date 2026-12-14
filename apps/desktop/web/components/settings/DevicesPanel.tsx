import { lazy, Suspense, useState } from 'react';
import { usePeerState } from '../../hooks/usePeerState';
import { css } from '../../styled-system/css';
import { dangerComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';

const LinkedDevices = lazy(() => import('./links/LinkedDevices'));

type Actions = Pick<ReturnType<typeof usePeerState>, 'busy' | 'run'>;

export function DevicesPanel() {
  const { native, state, busy, error, run } = usePeerState();
  if (!native)
    return <Typography variant="smallBody">Open the desktop app to pair devices.</Typography>;
  if (state?.linkStopped) {
    return (
      <Typography role="alert" variant="smallBody" tone="warn">
        Device links stopped. Restart Reverie to reconnect, then check your saved devices.
      </Typography>
    );
  }
  if (state?.loadFailed) {
    return (
      <DeviceRecovery
        key={state.resetToken}
        token={state.resetToken}
        message={!state.resetToken ? state.error || error : error || state.error}
        busy={busy}
        run={run}
      />
    );
  }
  return (
    <Suspense fallback={<Typography variant="smallBody">Checking devices…</Typography>}>
      <LinkedDevices />
    </Suspense>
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
            ? 'Remove all pairings from this computer? Your projects and running agents stay unchanged. Remove this computer from each other device before pairing again.'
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
