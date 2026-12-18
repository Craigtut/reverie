import { Waiting } from '../../primitives/Waiting';
import { useBackLayer } from '../../../hooks/useViewerBack';
import { useCallback, useEffect, useRef, useState } from 'react';

import { cleanInvitation } from '../../../services/invitationScanner';
import { useDevice } from '../../../services/device';
import { useOverlayStore } from '../../../store';
import { css } from '../../../styled-system/css';
import { Typography } from '../../primitives/Typography';
import { groupNumber, useComparison } from '../../settings/links/comparison';
import type { Display, Panel } from '../../settings/links/controller';
import { PairScreen, bigButton, bigLineButton } from './PairScreen';
import { ScanScreen } from './ScanScreen';
import { usePairingPanel } from '../../settings/links/usePairingPanel';

export type PairEntry = 'choose' | 'scan' | 'paste';

type Review = NonNullable<NonNullable<Display['pending']>['review']>;

// How long the phone waits on an unclaimed invitation before suggesting what
// might be wrong. The invitation itself lasts two minutes.
const SLOW_MS = 15_000;

// Joining a computer from a phone or tablet: the desktop's Add a device dialog
// as full screens, on the same controller. The computer shows the invitation;
// the phone scans or pastes it, then both compare a six-digit code and confirm.
export function PairFlow({
  panel,
  view,
  entry,
  onClose,
}: {
  panel: Panel;
  view: Display;
  entry: PairEntry;
  onClose: () => void;
}) {
  const { role } = useDevice();
  const canScan = role === 'viewer';
  const [step, setStep] = useState<PairEntry>(entry);
  const [started, setStarted] = useState<string>();
  // The last code, kept only to show beside "waiting for the computer" after
  // approving. While reviewing, the code and its button come from the current
  // review alone.
  const [approved, setApproved] = useState<Review>();
  const [slow, setSlow] = useState(false);
  // A join from this flow ended without an attempt: show why on the entry screen.
  const [submitted, setSubmitted] = useState(false);
  const { pending, busy, message, unavailable, snapshot, refreshed } = view;
  const phase = pending?.phase;
  const review = pending?.review;
  const operation = pending?.operation;

  useEffect(() => {
    if (operation) setStarted(operation);
    setApproved(undefined);
  }, [operation]);
  useEffect(() => {
    if (unavailable) setApproved(undefined);
  }, [unavailable]);

  useComparison(panel, view);

  // A fresh invitation for a computer that's already paired only updates its
  // addresses. Nothing more to do here.
  const seenRefreshes = useRef(refreshed);
  useEffect(() => {
    if (refreshed === seenRefreshes.current) return;
    seenRefreshes.current = refreshed;
    useOverlayStore
      .getState()
      .pushToast({ message: 'Already paired. Connection details updated.' });
    onClose();
  }, [refreshed, onClose]);

  const connecting = phase === 'open' || phase === 'claimed';
  useEffect(() => {
    setSlow(false);
    if (!connecting) return;
    const timer = setTimeout(() => setSlow(true), SLOW_MS);
    return () => clearTimeout(timer);
  }, [connecting]);

  // The attempt this flow started has ended.
  const ended =
    !pending && started && snapshot?.operation === started ? snapshot.attempt : undefined;
  const paired = ended?.phase === 'done' && ended.peerConfirmed;
  useEffect(() => {
    if (paired) onClose();
  }, [paired, onClose]);

  const join = useCallback(
    (invitation: string) => {
      setSubmitted(true);
      void panel.run({ action: 'join', invitation });
    },
    [panel],
  );
  // Why the last join from this flow didn't start an attempt, if it didn't.
  const joinError = submitted && !pending && !busy ? message : undefined;

  async function cancel() {
    if (busy) return;
    if (pending) {
      const done = await panel.run(
        review
          ? { action: 'decline', decision: review.decision }
          : { action: 'cancel', operation: pending.operation },
      );
      if (!done) return;
    }
    onClose();
  }

  const back =
    entry === 'choose' && step !== 'choose' && !started
      ? () => {
          if (!busy) {
            setSubmitted(false);
            setStep('choose');
          }
        }
      : onClose;
  useBackLayer(pending ? () => void cancel() : back);

  function again() {
    setStarted(undefined);
    setApproved(undefined);
    setSubmitted(false);
    setStep(canScan ? 'scan' : 'paste');
  }

  const name = approved?.name ?? 'the computer';
  const notice = (
    <>
      {message && pending ? (
        <Typography role="alert" variant="smallBody" tone="warn">
          {message}
        </Typography>
      ) : null}
      {unavailable ? (
        <Typography role="alert" variant="smallBody" tone="warn">
          Unable to check on pairing. Retrying…
        </Typography>
      ) : null}
    </>
  );

  if (ended && !paired && ended.phase !== 'cancelled') {
    const saved = !!ended.saved;
    return (
      <PairScreen
        title={saved ? 'Almost paired' : "Couldn't add device"}
        onBack={onClose}
        actions={
          <>
            {!saved && (
              <button type="button" className={bigButton} onClick={again}>
                <Typography variant="bodyAlt" tone="inherit">
                  Try again
                </Typography>
              </button>
            )}
            <button type="button" className={saved ? bigButton : bigLineButton} onClick={onClose}>
              <Typography variant="bodyAlt" tone="inherit">
                {saved ? 'Done' : 'Cancel'}
              </Typography>
            </button>
          </>
        }
      >
        <Typography role="alert" variant="body" tone="muted">
          {message ?? 'Pairing stopped. Check saved devices on both screens before trying again.'}
        </Typography>
      </PairScreen>
    );
  }

  if (pending) {
    if (connecting)
      return (
        <PairScreen
          title="Connecting"
          onBack={() => void cancel()}
          actions={
            <button
              type="button"
              className={bigLineButton}
              disabled={busy}
              onClick={() => void cancel()}
            >
              <Typography variant="bodyAlt" tone="inherit">
                Cancel
              </Typography>
            </button>
          }
        >
          <Waiting>Reaching the computer…</Waiting>
          {slow ? (
            <Typography variant="smallBody" tone="muted">
              Still trying. Check that both devices are on the same Wi‑Fi or Tailscale network and
              that Reverie is open on the computer, showing the invitation.
            </Typography>
          ) : null}
          {notice}
        </PairScreen>
      );

    const confirming = !!review && phase === 'reviewing';
    const shown = phase === 'reviewing' ? review : approved;
    const saving = phase === 'saving' || phase === 'writing' || phase === 'saved';
    return (
      <PairScreen
        title="Verify the code"
        onBack={() => void cancel()}
        actions={
          <>
            {confirming ? (
              <button
                type="button"
                className={bigButton}
                disabled={busy || unavailable || !!snapshot?.uncertain}
                onClick={() => {
                  setApproved(review);
                  void panel.run({ action: 'approve', decision: review.decision });
                }}
              >
                <Typography variant="bodyAlt" tone="inherit">
                  Codes match, pair devices
                </Typography>
              </button>
            ) : null}
            <button
              type="button"
              className={bigLineButton}
              disabled={busy}
              onClick={() => void cancel()}
            >
              <Typography variant="bodyAlt" tone="inherit">
                {confirming ? 'Decline' : 'Cancel'}
              </Typography>
            </button>
          </>
        }
      >
        {shown ? (
          <>
            <Typography variant="body" tone="muted">
              Confirm that <bdi>{shown.name}</bdi> shows the same code. Decline if any digit is
              different.
            </Typography>
            <div className={codeClass}>
              <Typography
                as="output"
                aria-label="Comparison code"
                variant="display3"
                align="center"
                selectable
                className={digitsClass}
              >
                {groupNumber(shown.number)}
              </Typography>
            </div>
            {confirming ? (
              <Typography variant="caption" tone="faint">
                {shown.access}
              </Typography>
            ) : null}
          </>
        ) : (
          <Waiting>Getting the code…</Waiting>
        )}
        {phase === 'approved' ? (
          <Waiting>
            Waiting for confirmation on <bdi>{name}</bdi>…
          </Waiting>
        ) : saving ? (
          <Waiting>Saving the pairing…</Waiting>
        ) : null}
        {notice}
      </PairScreen>
    );
  }

  if (step === 'scan')
    return (
      <ScanScreen
        error={joinError}
        onInvitation={join}
        onPaste={() => {
          setSubmitted(false);
          setStep('paste');
        }}
        onClose={back}
      />
    );
  if (step === 'paste')
    return <PasteScreen busy={busy} error={joinError} onJoin={join} onBack={back} />;
  return (
    <PairScreen
      title="Add a device"
      onBack={onClose}
      actions={
        <>
          {canScan ? (
            <button type="button" className={bigButton} onClick={() => setStep('scan')}>
              <Typography variant="bodyAlt" tone="inherit">
                Scan code
              </Typography>
            </button>
          ) : null}
          <button
            type="button"
            className={canScan ? bigLineButton : bigButton}
            onClick={() => setStep('paste')}
          >
            <Typography variant="bodyAlt" tone="inherit">
              Paste invitation
            </Typography>
          </button>
        </>
      }
    >
      <Typography variant="body" tone="muted">
        {OPEN_INVITATION}
      </Typography>
      {message ? (
        <Typography role="status" variant="smallBody">
          {message}
        </Typography>
      ) : null}
    </PairScreen>
  );
}

export const OPEN_INVITATION =
  'Pair with a computer running Reverie. On the computer, open Settings, then Devices, then Add a device, and choose Show invitation.';

function PasteScreen({
  busy,
  error,
  onJoin,
  onBack,
}: {
  busy: boolean;
  error?: string;
  onJoin: (invitation: string) => void;
  onBack: () => void;
}) {
  const [text, setText] = useState('');
  const [invalid, setInvalid] = useState(false);
  return (
    <PairScreen title="Paste invitation" onBack={onBack}>
      <Typography variant="body" tone="muted">
        Copy the text under the code on your computer, then paste it here.
      </Typography>
      <form
        className={formClass}
        autoComplete="off"
        onSubmit={event => {
          event.preventDefault();
          const invitation = cleanInvitation(text);
          if (!invitation) return setInvalid(true);
          // Pasted invitations are never kept.
          setText('');
          onJoin(invitation);
        }}
      >
        {/* Body size: iOS zooms into a field whose text is under 16px. */}
        <Typography as="label" variant="body" className={labelClass}>
          <Typography variant="smallBodyAlt">Invitation</Typography>
          <textarea
            value={text}
            rows={4}
            autoCapitalize="none"
            autoCorrect="off"
            spellCheck={false}
            enterKeyHint="go"
            aria-invalid={invalid || undefined}
            className={fieldClass}
            onChange={event => {
              setText(event.target.value);
              setInvalid(false);
            }}
          />
        </Typography>
        {invalid ? (
          <Typography role="alert" variant="smallBody" tone="warn">
            That isn't a Reverie invitation. Copy the whole text under the code.
          </Typography>
        ) : error ? (
          <Typography role="alert" variant="smallBody" tone="warn">
            {error}
          </Typography>
        ) : null}
        <button type="submit" className={bigButton} disabled={busy || !text.trim()}>
          <Typography variant="bodyAlt" tone="inherit">
            Continue
          </Typography>
        </button>
      </form>
    </PairScreen>
  );
}

const codeClass = css({
  borderRadius: '18px',
  border: '1px solid var(--line)',
  background: 'color-mix(in srgb, var(--surface-1) 78%, transparent)',
  padding: '24px 16px',
});
const digitsClass = css({
  display: 'block',
  fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
  fontVariantNumeric: 'tabular-nums',
  letterSpacing: '0.08em',
});
const formClass = css({ display: 'flex', flexDirection: 'column', gap: '12px' });
const labelClass = css({ display: 'grid', gap: '8px' });
const fieldClass = css({
  width: '100%',
  minHeight: '112px',
  padding: '12px 14px',
  borderRadius: '14px',
  background: 'var(--surface-2)',
  border: '1px solid var(--line-strong)',
  fontFamily: 'ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, monospace',
  wordBreak: 'break-all',
  resize: 'none',
  _focusVisible: { outline: '1px solid var(--text-3)' },
  '&[aria-invalid]': { borderColor: 'var(--warn)' },
});

// A pairing flow with its own controller, for screens that show no pairing
// state of their own (first launch). It polls only while open.
export function JoinDevice({ entry, onClose }: { entry: PairEntry; onClose: () => void }) {
  const { panel, view } = usePairingPanel();
  return <PairFlow panel={panel} view={view} entry={entry} onClose={onClose} />;
}
