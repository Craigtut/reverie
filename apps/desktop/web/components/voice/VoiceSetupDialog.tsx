import { CheckCircle, Microphone, WarningCircle, X } from '@phosphor-icons/react';
import { useLayoutEffect, useRef, useState } from 'react';

import type { EngineState } from '../../domain/speech';
import { useBackLayer } from '../../hooks/useViewerBack';
import { speechProvision } from '../../services/speechApi';
import { css } from '../../styled-system/css';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import { ModelProgress } from './ModelProgress';

function content(engine: EngineState) {
  switch (engine.kind) {
    case 'needsSetup':
      return {
        title: 'Set up dictation',
        detail: `Download a ${Math.ceil(engine.bytes / 1e6)} MB speech model using your current connection. After that, dictation works offline and audio stays on this device.`,
        action: 'Download now',
      };
    case 'provisioning':
      return engine.phase === 'downloading'
        ? {
            title: 'Downloading the speech model',
            detail:
              'Keep working while the download finishes. Dictation runs on this device and works offline.',
          }
        : {
            title: 'Preparing dictation',
            detail:
              'Reverie is loading the speech model on this device. The first time can take a little longer.',
          };
    case 'error':
      return { title: 'Dictation setup failed', detail: engine.message, action: 'Retry setup' };
    case 'ready':
      return {
        title: 'Dictation is ready',
        detail:
          'Start speaking when the microphone turns on. Stop to insert the text, then review it before sending.',
        action: 'Start dictation',
      };
    case 'unavailable':
      return { title: 'Dictation is unavailable', detail: engine.reason };
  }
}

// A setup request is never a pending recording. Only a new user gesture on
// the ready screen can open the microphone.
export function VoiceSetupDialog({
  engine,
  close,
  start,
}: {
  engine: EngineState;
  close: () => void;
  start: () => void;
}) {
  const dialog = useRef<HTMLDialogElement>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useBackLayer(close);
  useLayoutEffect(() => {
    const node = dialog.current;
    node?.showModal();
    return () => node?.close();
  }, []);
  const { title, detail, action } = content(engine);
  const Icon =
    engine.kind === 'ready' ? CheckCircle : engine.kind === 'error' ? WarningCircle : Microphone;
  async function confirm() {
    if (engine.kind === 'ready') {
      close();
      start();
      return;
    }
    setBusy(true);
    setError('');
    try {
      await speechProvision();
    } catch {
      setError('Couldn’t start the download. Please try again.');
    } finally {
      setBusy(false);
    }
  }
  return (
    <dialog
      ref={dialog}
      aria-labelledby="voice-setup-title"
      aria-describedby="voice-setup-detail"
      className={dialogClass}
      onCancel={close}
    >
      <div className={header}>
        <Icon size={24} />
        <button type="button" aria-label="Close" className={closeButton} onClick={close}>
          <X size={18} />
        </button>
      </div>
      <div className={copy}>
        <Typography as="h2" variant="title3" id="voice-setup-title" aria-live="polite">
          {title}
        </Typography>
        <Typography as="p" variant="body" tone="muted" id="voice-setup-detail">
          {detail}
        </Typography>
        {engine.kind === 'provisioning' && engine.progress && (
          <ModelProgress progress={engine.progress} />
        )}
        {error && (
          <Typography variant="smallBody" role="alert" tone="warn">
            {error}
          </Typography>
        )}
      </div>
      <div className={actions}>
        <button
          type="button"
          className={action ? secondaryComposerButtonClass : primaryComposerButtonClass}
          onClick={close}
        >
          <Typography variant="smallBodyAlt" tone="inherit">
            {engine.kind === 'provisioning'
              ? 'Continue in background'
              : action
                ? 'Not now'
                : 'Close'}
          </Typography>
        </button>
        {action && (
          <button
            type="button"
            className={primaryComposerButtonClass}
            disabled={busy}
            onClick={() => void confirm()}
          >
            <Typography variant="smallBodyAlt" tone="inherit">
              {action}
            </Typography>
          </button>
        )}
      </div>
    </dialog>
  );
}

const dialogClass = css({
  margin: 'auto',
  width: 'min(428px, calc(100vw - 32px))',
  maxHeight: 'calc(100dvh - 32px)',
  border: '1px solid var(--line-strong)',
  background: 'var(--surface-1)',
  color: 'var(--text)',
  padding: '18px 24px 22px',
  borderRadius: '22px',
  boxShadow: 'var(--shadow)',
  '&::backdrop': { background: 'rgba(0,0,0,0.48)', backdropFilter: 'blur(4px)' },
});
const header = css({ display: 'flex', alignItems: 'center', justifyContent: 'space-between' });
const closeButton = css({
  display: 'grid',
  placeItems: 'center',
  width: '44px',
  height: '44px',
  marginRight: '-10px',
  borderRadius: '50%',
  border: 0,
  background: 'transparent',
  color: 'var(--text-2)',
  cursor: 'pointer',
  _hover: { background: 'var(--surface-3)' },
});
const copy = css({ display: 'grid', gap: '12px', margin: '10px 0 22px', overflowWrap: 'anywhere' });
const actions = css({ display: 'flex', justifyContent: 'flex-end', flexWrap: 'wrap', gap: '8px' });
