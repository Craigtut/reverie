import { Waiting } from '../../primitives/Waiting';
import { useEffect, useState } from 'react';

import {
  cameraAccess,
  cancelScan,
  cleanInvitation,
  openCameraSettings,
  scanInvitation,
} from '../../../services/invitationScanner';
import { css, cx } from '../../../styled-system/css';
import { Typography } from '../../primitives/Typography';
import { glassClass } from '../chrome';
import { PairScreen, bigButton, bigLineButton } from './PairScreen';

type Stage = 'starting' | 'scanning' | 'sent' | 'denied' | 'invalid' | 'failed';

// Scans the invitation QR code on the computer's screen. The camera shows
// through a transparent page (the plugin's windowed mode), so while scanning
// everything but this screen's frame and Cancel is hidden and see-through.
type Props = {
  /** Why the scanned invitation didn't start pairing, once it's known. */
  error?: string;
  onInvitation: (invitation: string) => void;
  onPaste: () => void;
  onClose: () => void;
};

export function ScanScreen(props: Props) {
  // Scanning again starts a fresh scan with a fresh camera session.
  const [attempt, setAttempt] = useState(0);
  return <Scan key={attempt} {...props} retry={() => setAttempt(n => n + 1)} />;
}

function Scan({ error, onInvitation, onPaste, onClose, retry }: Props & { retry: () => void }) {
  const [stage, setStage] = useState<Stage>('starting');

  useEffect(() => {
    let live = true;
    void (async () => {
      try {
        if ((await cameraAccess()) !== 'granted') {
          if (live) setStage('denied');
          return;
        }
        if (!live) return;
        setStage('scanning');
        const text = await scanInvitation();
        if (!live || text === null) return;
        const invitation = cleanInvitation(text);
        if (!invitation) return setStage('invalid');
        // The camera is done. Leave the see-through page while the join runs.
        setStage('sent');
        onInvitation(invitation);
      } catch {
        if (live) setStage('failed');
      }
    })();
    return () => {
      live = false;
      void cancelScan();
    };
  }, [onInvitation]);

  useEffect(() => {
    if (stage !== 'scanning') return;
    // main.css clears the root backgrounds while this attribute is set.
    const root = document.documentElement;
    root.dataset.scanning = '';
    return () => {
      delete root.dataset.scanning;
    };
  }, [stage]);

  if (stage === 'sent' && !error)
    return (
      <PairScreen title="Scan code" onBack={onClose}>
        <Waiting>Checking the invitation…</Waiting>
      </PairScreen>
    );

  if (stage === 'scanning' || stage === 'starting')
    return (
      <div className={scannerClass} data-scanner="">
        <div className={finderClass} aria-hidden="true" />
        <Typography
          variant="smallBodyAlt"
          align="center"
          className={cx(glassClass, hintClass)}
          role="status"
        >
          Point the camera at the code on your computer's screen.
        </Typography>
        <button type="button" className={cx(glassClass, cancelClass)} onClick={onClose}>
          <Typography variant="bodyAlt" tone="inherit">
            Cancel
          </Typography>
        </button>
      </div>
    );

  return (
    <PairScreen
      title={
        stage === 'denied'
          ? 'Camera access is off'
          : stage === 'sent'
            ? "Couldn't add device"
            : "Couldn't read the code"
      }
      onBack={onClose}
      actions={
        <>
          {stage === 'denied' ? (
            <button type="button" className={bigButton} onClick={() => void openCameraSettings()}>
              <Typography variant="bodyAlt" tone="inherit">
                Open Settings
              </Typography>
            </button>
          ) : (
            <button type="button" className={bigButton} onClick={retry}>
              <Typography variant="bodyAlt" tone="inherit">
                Scan again
              </Typography>
            </button>
          )}
          <button type="button" className={bigLineButton} onClick={onPaste}>
            <Typography variant="bodyAlt" tone="inherit">
              Paste invitation instead
            </Typography>
          </button>
        </>
      }
    >
      <Typography variant="body" tone="muted" role="alert">
        {stage === 'sent'
          ? error
          : stage === 'denied'
            ? 'Allow Reverie to use the camera in Settings to scan the code, or paste the invitation text instead.'
            : stage === 'invalid'
              ? "That code isn't a Reverie invitation. On the computer, open Settings, then Devices, then Add a device, and choose Show invitation."
              : 'The camera could not start. Try again, or paste the invitation text instead.'}
      </Typography>
    </PairScreen>
  );
}

const scannerClass = css({
  position: 'fixed',
  inset: 0,
  zIndex: 70,
  display: 'grid',
  gridTemplateRows: '1fr auto auto',
  justifyItems: 'center',
  alignItems: 'center',
  gap: '18px',
  padding: 'calc(env(safe-area-inset-top) + 24px) 24px calc(env(safe-area-inset-bottom) + 28px)',
  // The page is see-through while scanning; this frame and Cancel stay visible.
  visibility: 'visible',
});
// A clear square in a dimmed field: the shadow darkens everything around it.
const finderClass = css({
  width: 'min(68vw, 280px)',
  aspectRatio: '1',
  borderRadius: '24px',
  border: '2px solid color-mix(in srgb, white 85%, transparent)',
  boxShadow: '0 0 0 100vmax rgba(0, 0, 0, 0.45)',
});
const hintClass = css({
  maxWidth: '300px',
  padding: '10px 16px',
  borderRadius: '14px',
  color: 'var(--text)',
});
const cancelClass = css({
  height: '52px',
  minWidth: '160px',
  padding: '0 28px',
  borderRadius: '999px',
  color: 'var(--text)',
  cursor: 'pointer',
});
