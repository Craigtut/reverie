import { useLayoutEffect, useRef } from 'react';
import { useDevice } from '../../../services/device';
import { css, cx } from '../../../styled-system/css';
import { rimLitPanelClass } from '../../../themes/surfaces';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../../primitives/buttons';
import { Typography } from '../../primitives/Typography';
import { actions, body, card, digits, input, label, modal } from '../deviceDialogStyles';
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
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);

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
          {review ? 'Compare both screens' : invitation ? 'Invite a device' : 'Add a device'}
        </Typography>
        {!pending ? (
          <>
            <Typography variant="smallBody" tone="muted">
              Keep both devices nearby. Show an invitation on one and enter it on the other.
            </Typography>
            <Typography variant="smallBody" tone="muted">
              {platform === 'windows'
                ? 'If Windows Firewall asks, allow Reverie on a trusted private network. Leave public networks unchecked.'
                : platform === 'macos'
                  ? 'If macOS asks, allow Reverie to use the local network and accept incoming connections from your devices.'
                  : 'Reverie may ask for local network access to connect your devices.'}
            </Typography>
            <button
              type="button"
              className={primaryComposerButtonClass}
              disabled={disabled}
              onClick={async () => {
                if (await panel.run({ action: 'host' })) close();
              }}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Show invitation
              </Typography>
            </button>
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
                if (await panel.run({ action: 'join', invitation })) close();
              }}
            >
              <Typography as="label" variant="smallBodyAlt" className={label}>
                Or paste an invitation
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
          </>
        ) : invitation ? (
          <>
            <Typography variant="smallBody" tone="muted">
              Scan this code or copy the text below to the other device. Keep the invitation
              private. It expires in two minutes.
            </Typography>
            <InvitationCode rows={invitation.qr} />
            <Typography
              as="code"
              aria-label="Invitation text"
              variant="caption"
              selectable
              className={text}
            >
              {invitation.text}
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
              {review.number}
            </Typography>
            <Typography variant="smallBody" tone="muted">
              Confirm only if all six digits match on both devices. Decline if either number is
              missing or different.
            </Typography>
          </>
        ) : (
          <Typography role="status" variant="smallBody" tone="muted">
            {pending.phase === 'reviewing'
              ? 'The other device is ready. Check its name and the number on both screens.'
              : pending.phase === 'approved'
                ? 'Waiting for the other device to confirm.'
                : ['saving', 'saved', 'writing'].includes(pending.phase)
                  ? 'Saving the pairing. Cancelling now may leave a saved device.'
                  : 'Waiting for the other device…'}
          </Typography>
        )}
        {message && (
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
              {review ? 'Decline' : 'Cancel'}
            </Typography>
          </button>
          {!pending && (
            <button
              type="submit"
              form="join-device"
              disabled={disabled}
              className={secondaryComposerButtonClass}
            >
              <Typography variant="smallBodyAlt" tone="inherit">
                Use invitation
              </Typography>
            </button>
          )}
          {pending?.phase === 'reviewing' && !review && (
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
                Review device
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

function InvitationCode({ rows }: { rows: string[] }) {
  const canvas = useRef<HTMLCanvasElement>(null);
  useLayoutEffect(() => {
    const node = canvas.current;
    const context = node?.getContext('2d');
    if (!node || !context) return;
    const scale = Math.max(1, Math.floor(256 / rows.length));
    node.width = node.height = rows.length * scale;
    context.fillStyle = 'white';
    context.fillRect(0, 0, node.width, node.height);
    context.fillStyle = 'black';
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
        maxWidth: '100%',
        height: 'auto',
        imageRendering: 'pixelated',
      })}
    />
  );
}

const text = css({
  fontFamily: 'monospace',
  wordBreak: 'break-all',
  border: '1px solid var(--line)',
  padding: '10px',
  borderRadius: '10px',
  maxHeight: '90px',
  overflowY: 'auto',
});
