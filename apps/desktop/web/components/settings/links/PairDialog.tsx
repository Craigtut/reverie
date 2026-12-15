import { Check, Copy } from '@phosphor-icons/react';
import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { useDevice } from '../../../services/device';
import { css, cx } from '../../../styled-system/css';
import { rimLitPanelClass } from '../../../themes/surfaces';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../../primitives/buttons';
import { SegmentedTabs } from '../../primitives/SegmentedTabs';
import { Typography } from '../../primitives/Typography';
import { actions, body, card, digits, input, label, modal } from '../deviceDialogStyles';
import { groupNumber, useComparison } from './comparison';
import type { Display, Panel } from './controller';

export function PairDialog({
  panel,
  view,
  close,
}: {
  panel: Panel;
  view: Display;
  close: () => void;
}) {
  const { platform } = useDevice();
  const dialog = useRef<HTMLDialogElement>(null);
  const field = useRef<HTMLInputElement>(null);
  const { pending, message, busy, unavailable } = view;
  const disabled = busy || unavailable || !!view.snapshot?.uncertain;
  const invitation = pending?.invitation;
  const review = pending?.review;
  // Opens straight to a fresh invitation. The other tab pastes one instead.
  const [tab, setTab] = useState<'show' | 'use'>('show');
  const hosted = useRef(false);
  const stalled = useComparison(panel, view);
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);
  // biome-ignore lint/correctness/useExhaustiveDependencies: hosts once when the dialog opens.
  useEffect(() => {
    if (hosted.current || pending || disabled) return;
    hosted.current = true;
    void panel.run({ action: 'host' });
  }, [disabled]);

  // An attempt that ends without pairing stays here with its reason and a
  // retry. A paired device closes the dialog; the list shows the result.
  const [ended, setEnded] = useState<string>();
  const switching = useRef(false);
  const attempt = useRef(pending?.operation);
  useEffect(() => {
    const was = attempt.current;
    attempt.current = pending?.operation;
    if (!was || pending || switching.current) return;
    if (message === 'Device paired.') close();
    else setEnded(message ?? 'Pairing stopped before both devices confirmed.');
  }, [pending, message, close]);

  // Tabs stay only while nothing has claimed the invitation yet.
  const choosing = !ended && (!pending || (!!invitation && pending.phase === 'open'));
  async function choose(next: 'show' | 'use') {
    if (next === tab || busy) return;
    switching.current = true;
    try {
      if (pending && !(await panel.run({ action: 'cancel', operation: pending.operation }))) return;
    } finally {
      switching.current = false;
    }
    setTab(next);
    if (next === 'show') void panel.run({ action: 'host' });
  }
  function retry() {
    setEnded(undefined);
    panel.dismiss();
    setTab('show');
    void panel.run({ action: 'host' });
  }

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
    close();
  }

  return (
    <dialog
      ref={dialog}
      className={modal}
      aria-labelledby="device-link-title"
      onCancel={event => {
        event.preventDefault();
        void cancel();
      }}
      onKeyDown={event => event.stopPropagation()}
    >
      <div className={cx(rimLitPanelClass, card)}>
        <Typography as="h2" variant="subtitle" id="device-link-title">
          {ended ? "Pairing didn't finish" : review ? 'Compare both screens' : 'Add a device'}
        </Typography>
        {choosing && (
          <SegmentedTabs
            ariaLabel="Pairing"
            stretch
            value={tab}
            onChange={next => void choose(next)}
            tabs={[
              { id: 'show', label: 'Show an invitation' },
              { id: 'use', label: 'Use an invitation' },
            ]}
          />
        )}
        {ended ? (
          <Typography role="alert" variant="smallBody">
            {ended}
          </Typography>
        ) : choosing && tab === 'use' ? (
          <form
            autoComplete="off"
            id="join-device"
            className={body}
            onSubmit={async event => {
              event.preventDefault();
              const target = field.current;
              const invitation = target?.value.trim();
              if (!target || !invitation || disabled) return;
              target.value = '';
              await panel.run({ action: 'join', invitation });
            }}
          >
            <Typography variant="smallBody" tone="muted">
              On the other computer, open Add a device and copy its invitation. Paste it here.
              You'll compare a number on both screens.
            </Typography>
            <Typography as="label" variant="smallBodyAlt" className={label}>
              Invitation
              <input
                ref={field}
                type="text"
                autoComplete="off"
                autoCapitalize="none"
                spellCheck={false}
                required
                pattern="[A-Za-z0-9_\-]{1,683}"
                disabled={disabled}
                className={input}
              />
            </Typography>
          </form>
        ) : choosing ? (
          <>
            <Typography variant="smallBody" tone="muted">
              Scan this with Reverie on your phone, or copy it into Add a device on another
              computer. You'll compare a number on both screens.
            </Typography>
            {invitation ? (
              <>
                <InvitationCode rows={invitation.qr} />
                <InvitationText text={invitation.text} expires={invitation.expires} />
              </>
            ) : (
              <div className={placeholder}>
                {busy ? (
                  <Typography role="status" variant="smallBody" tone="muted">
                    Preparing an invitation…
                  </Typography>
                ) : (
                  <button
                    type="button"
                    className={secondaryComposerButtonClass}
                    disabled={disabled}
                    onClick={() => void panel.run({ action: 'host' })}
                  >
                    <Typography variant="smallBodyAlt" tone="inherit">
                      Show a new invitation
                    </Typography>
                  </button>
                )}
              </div>
            )}
            <Typography variant="caption" tone="muted">
              {platform === 'windows'
                ? 'If Windows Firewall asks, allow Reverie on a trusted private network. Leave public networks unchecked.'
                : platform === 'macos'
                  ? 'If macOS asks, allow Reverie to use the local network and accept incoming connections from your devices.'
                  : 'Reverie may ask for local network access to connect your devices.'}
            </Typography>
          </>
        ) : review ? (
          <>
            <Typography variant="bodyAlt">
              <bdi>{review.name}</bdi> ({review.kind})
            </Typography>
            <Typography variant="smallBody">{review.access}</Typography>
            <Typography
              as="output"
              aria-label="Comparison number"
              align="center"
              variant="title"
              className={digits}
              selectable
            >
              {groupNumber(review.number)}
            </Typography>
            <Typography variant="smallBody" tone="muted">
              Confirm only if all six digits match on both devices. Decline if either number is
              missing or different.
            </Typography>
          </>
        ) : pending ? (
          <Typography role="status" variant="smallBody" tone="muted">
            {pending.phase === 'reviewing'
              ? stalled
                ? "Couldn't get the number to compare. Try again, or cancel and start over."
                : 'Getting the number to compare…'
              : pending.phase === 'approved'
                ? 'Waiting for the other device to confirm.'
                : ['saving', 'saved', 'writing'].includes(pending.phase)
                  ? 'Saving the pairing. Cancelling now may leave a saved device.'
                  : 'Waiting for the other device…'}
          </Typography>
        ) : null}
        {message && !ended && (
          <Typography role="alert" variant="smallBody" tone="warn">
            {message}
          </Typography>
        )}
        {unavailable && (
          <Typography role="alert" variant="smallBody" tone="warn">
            Unable to refresh the pairing. Retrying…
          </Typography>
        )}
        <div className={actions}>
          <button
            type="button"
            className={secondaryComposerButtonClass}
            disabled={busy}
            onClick={() => void cancel()}
          >
            <Typography variant="smallBodyAlt" tone="inherit">
              {review ? 'Decline' : ended ? 'Close' : 'Cancel'}
            </Typography>
          </button>
          {ended && (
            <button
              type="button"
              disabled={disabled}
              className={primaryComposerButtonClass}
              onClick={retry}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Show a new invitation
              </Typography>
            </button>
          )}
          {choosing && tab === 'use' && (
            <button
              type="submit"
              form="join-device"
              disabled={disabled}
              className={primaryComposerButtonClass}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Use invitation
              </Typography>
            </button>
          )}
          {stalled && pending && (
            <button
              type="button"
              disabled={disabled}
              className={primaryComposerButtonClass}
              onClick={() =>
                void panel.run({
                  action: 'review',
                  operation: pending.operation,
                })
              }
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Try again
              </Typography>
            </button>
          )}
          {review && (
            <button
              type="button"
              disabled={disabled}
              className={primaryComposerButtonClass}
              onClick={() => void panel.run({ action: 'approve', decision: review.decision })}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Numbers match, pair devices
              </Typography>
            </button>
          )}
        </div>
      </div>
    </dialog>
  );
}

const QR_LIGHT = '#F4F1EB';
const QR_DARK = '#0B0A09';

function InvitationCode({ rows }: { rows: string[] }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const node = canvas.current;
    const context = node?.getContext('2d');
    if (!node || !context) return;
    const scale = Math.max(1, Math.floor(256 / rows.length));
    node.width = node.height = rows.length * scale;
    // Dark modules on a light field in both themes: many scanners can't read
    // an inverted code. The two tones are the palette's light and dark grounds.
    context.fillStyle = QR_LIGHT;
    context.fillRect(0, 0, node.width, node.height);
    context.fillStyle = QR_DARK;
    rows.forEach((row, y) => {
      for (let x = 0; x < row.length; x++) {
        if (row[x] === '1') context.fillRect(x * scale, y * scale, scale, scale);
      }
    });
    return () => context.clearRect(0, 0, node.width, node.height);
  }, [rows]);
  return (
    <canvas
      ref={canvas}
      role="img"
      aria-label="Device invitation QR code"
      className={css({
        justifySelf: 'center',
        width: '216px',
        maxWidth: '100%',
        height: 'auto',
        borderRadius: '14px',
        imageRendering: 'pixelated',
      })}
    />
  );
}

// The invitation as text, for another computer or a phone that can't scan.
function InvitationText({ text, expires }: { text: string; expires: number }) {
  const [copied, setCopied] = useState(false);
  const [now, setNow] = useState(Date.now);
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const left = Math.max(0, Math.ceil(expires - now / 1000));
  return (
    <div className={body}>
      <label htmlFor="device-invitation">
        <Typography variant="smallBodyAlt">Invitation</Typography>
      </label>
      <div className={textRow}>
        <input
          id="device-invitation"
          readOnly
          value={text}
          aria-describedby="device-invitation-expiry"
          className={cx(input, mono)}
          onFocus={event => event.currentTarget.select()}
        />
        <button
          type="button"
          className={secondaryComposerButtonClass}
          onClick={async () => {
            try {
              await navigator.clipboard.writeText(text);
              setCopied(true);
            } catch {
              setCopied(false);
            }
          }}
        >
          {copied ? <Check size={13} weight="bold" /> : <Copy size={13} />}
          <Typography variant="smallBodyAlt" tone="inherit">
            {copied ? 'Copied' : 'Copy'}
          </Typography>
        </button>
      </div>
      <Typography id="device-invitation-expiry" variant="caption" tone="muted">
        Works once. Expires in {Math.floor(left / 60)}:{String(left % 60).padStart(2, '0')}.
      </Typography>
    </div>
  );
}

const textRow = css({ display: 'flex', gap: '8px', minWidth: 0 });
const mono = css({ fontFamily: 'monospace', textOverflow: 'ellipsis' });
const placeholder = css({
  justifySelf: 'center',
  display: 'grid',
  placeItems: 'center',
  width: '256px',
  maxWidth: '100%',
  aspectRatio: '1',
  borderRadius: '10px',
  border: '1px dashed var(--line)',
});
