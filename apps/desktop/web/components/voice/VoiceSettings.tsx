import { CheckCircle, Waveform } from '@phosphor-icons/react';
import { useEffect, useRef, useState } from 'react';

import { DICTATION_KEYS } from '../../domain/shortcuts';
import { voiceModelStatus } from '../../domain/speech';
import { useSpeechCapture } from '../../hooks/useSpeechCapture';
import {
  type SpeechDownloadSettings,
  speechDownloadSettings,
  speechProvision,
  speechSetAutoDownload,
} from '../../services/speechApi';
import { useSpeechEngineStore } from '../../store';
import { css, cx } from '../../styled-system/css';
import { Kbd } from '../primitives/Kbd';
import { Switch } from '../primitives/Switch';
import { Typography } from '../primitives/Typography';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { ModelProgress } from './ModelProgress';

export function VoiceSettings() {
  const engine = useSpeechEngineStore(s => s.engine);
  const showMic = useSpeechEngineStore(s => s.showSessionMic);
  const setShowMic = useSpeechEngineStore(s => s.setShowSessionMic);
  const [settings, setSettings] = useState<SpeechDownloadSettings>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  useEffect(() => {
    let active = true;
    void speechDownloadSettings().then(
      value => {
        if (active) setSettings(value);
      },
      () => {
        if (active) setError('Couldn’t read download settings.');
      },
    );
    return () => {
      active = false;
    };
  }, []);

  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    setError('');
    try {
      await action();
    } catch (cause) {
      setError(String(cause));
    } finally {
      setBusy(false);
    }
  }
  function configure(enabled: boolean, cancel = false) {
    void run(async () => {
      await speechSetAutoDownload(enabled, cancel);
      setSettings(current => current && { ...current, automatic: enabled });
    });
  }

  if (engine.kind === 'unavailable') {
    return (
      <Typography variant="body" tone="muted">
        {engine.reason}
      </Typography>
    );
  }
  const progress = engine.kind === 'provisioning' ? engine.progress : undefined;
  const bytes =
    progress?.total ?? settings?.bytes ?? (engine.kind === 'needsSetup' ? engine.bytes : 0);
  const loaded =
    engine.kind === 'ready' || (engine.kind === 'provisioning' && engine.phase === 'optimizing');
  const canDownload = engine.kind === 'needsSetup' || engine.kind === 'error';
  return (
    <div className={sections}>
      <div className={group}>
        <Typography as="h2" variant="smallBodyAlt" tone="muted">
          Session dictation
        </Typography>
        <div className={listClass}>
          <div className={block}>
            <div className={row}>
              <Typography variant="bodyAlt" className={copy}>
                Show microphone in sessions
              </Typography>
              <Switch
                ariaLabel="Show microphone in sessions"
                checked={showMic}
                onChange={setShowMic}
              />
            </div>
          </div>
          <div className={block}>
            <div className={row}>
              <Typography variant="body" className={copy}>
                Start or stop dictation
              </Typography>
              <Kbd keys={DICTATION_KEYS} />
            </div>
          </div>
        </div>
        <Typography variant="smallBody" tone="muted">
          The keyboard shortcut works even when the button is hidden. Press Escape to cancel.
        </Typography>
      </div>
      <div className={group}>
        <Typography as="h2" variant="smallBodyAlt" tone="muted">
          Speech model
        </Typography>
        <div className={listClass}>
          <div className={block}>
            <div className={row}>
              <Waveform size={26} />
              <div className={copy}>
                <Typography variant="bodyAlt">Cohere Transcribe 2 Nano</Typography>
                <Typography variant="smallBody" tone="muted">
                  {voiceModelStatus(engine)}
                  {!progress && bytes > 0 && ` · ${Math.ceil(bytes / 1e6)} MB`}
                </Typography>
              </div>
              {engine.kind === 'ready' && <CheckCircle size={22} />}
            </div>
            {engine.kind === 'error' && (
              <Typography role="alert" variant="smallBody" tone="warn">
                {engine.message}
              </Typography>
            )}
            {progress && <ModelProgress progress={progress} />}
            {canDownload && (
              <button
                type="button"
                className={bigButton}
                disabled={busy}
                onClick={() => void run(speechProvision)}
              >
                <Typography variant="bodyAlt" tone="inherit">
                  {engine.kind === 'error' ? 'Retry setup' : 'Download now'}
                </Typography>
              </button>
            )}
            {progress && (
              <button
                type="button"
                className={bigLineButton}
                disabled={busy}
                onClick={() => configure(false, true)}
              >
                <Typography variant="bodyAlt" tone="inherit">
                  Cancel download
                </Typography>
              </button>
            )}
          </div>
          {settings && (
            <div className={block}>
              <div className={row}>
                <Typography variant="bodyAlt" className={copy}>
                  Download automatically
                </Typography>
                <Switch
                  ariaLabel="Download automatically"
                  checked={settings.automatic}
                  disabled={busy}
                  onChange={configure}
                />
              </div>
            </div>
          )}
        </div>
        {error && (
          <Typography role="alert" variant="smallBody" tone="warn">
            {error}
          </Typography>
        )}
        <Typography variant="smallBody" tone="muted">
          {!settings
            ? ''
            : progress && settings.automatic
              ? 'Cancelling turns off automatic downloads.'
              : settings?.automatic
                ? 'Reverie installs the model in the background on unmetered connections.'
                : 'Automatic downloads are off.'}
          {canDownload && ' Manual downloads use your current connection.'}
        </Typography>
      </div>
      <div className={group}>
        <Typography as="h2" variant="smallBodyAlt" tone="muted">
          Microphone test
        </Typography>
        <Typography variant="smallBody" tone="muted">
          Audio stays on this device. Reverie asks for microphone access the first time you record.
        </Typography>
        {loaded && <VoiceTest />}
      </div>
    </div>
  );
}

// Keep the test mounted during lazy model loading. Leaving the page releases
// the capture through useSpeechCapture and discards any local preview.
function VoiceTest() {
  const preparing = useSpeechEngineStore(s => s.engine.kind === 'provisioning');
  const [phase, setPhase] = useState<'idle' | 'starting' | 'listening' | 'decoding'>('idle');
  const [text, setText] = useState('');
  const [error, setError] = useState('');
  const resultBox = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (text || error) resultBox.current?.scrollIntoView({ block: 'nearest' });
  }, [text, error]);
  const capture = useSpeechCapture(message => {
    setError(message);
    setPhase('idle');
  });
  async function toggle() {
    if (phase === 'idle') {
      setText('');
      setError('');
      setPhase('starting');
      await capture.start();
      if (capture.isActive()) setPhase('listening');
    } else if (phase === 'listening') {
      setPhase('decoding');
      const result = await capture.stop();
      if (result?.text.trim()) setText(result.text);
      else setError(result ? 'No speech detected. Try again.' : 'Couldn’t transcribe. Try again.');
      setPhase('idle');
    }
  }
  const labels = {
    idle: preparing ? 'Preparing speech model…' : 'Test dictation',
    starting: capture.authorizing ? 'Checking microphone access…' : 'Opening microphone…',
    listening: 'Stop and preview',
    decoding: preparing ? 'Preparing speech model…' : 'Transcribing…',
  };
  return (
    <>
      <button
        type="button"
        className={phase === 'listening' ? bigButton : bigLineButton}
        disabled={phase === 'starting' || phase === 'decoding' || (phase === 'idle' && preparing)}
        onClick={() => void toggle()}
      >
        <Typography variant="bodyAlt" tone="inherit">
          {labels[phase]}
        </Typography>
      </button>
      {phase === 'listening' && (
        <div className={listeningRow}>
          <Typography role="status" variant="smallBodyAlt">
            Listening
          </Typography>
          <div className={levelTrack} aria-hidden="true">
            <div
              className={levelFill}
              style={{ transform: `scaleX(${Math.min(1, Math.sqrt(capture.level * 5))})` }}
            />
          </div>
        </div>
      )}
      <Typography variant="smallBody" tone="muted">
        {phase === 'decoding' && preparing
          ? 'Recording stopped. The first preview can take longer while the model loads.'
          : 'Your test appears here only. Nothing is sent to a session.'}
      </Typography>
      <div ref={resultBox} className={resultClass}>
        {text && (
          <Typography role="status" variant="body" className={preview}>
            {text}
          </Typography>
        )}
        {error && (
          <Typography role="alert" variant="smallBody" tone="warn">
            {error}
          </Typography>
        )}
      </div>
    </>
  );
}

const resultClass = css({
  scrollMarginBottom: 'var(--viewer-bottom-space, 32px)',
  '&:empty': { display: 'none' },
});
const group = css({ display: 'grid', gap: '12px', gridTemplateColumns: 'minmax(0,1fr)' });
const row = css({ display: 'flex', alignItems: 'center', gap: '12px', color: 'var(--text-2)' });
const block = css({
  display: 'grid',
  gap: '16px',
  padding: '18px 16px',
  '& [role="switch"]::after': { content: '""', position: 'absolute', inset: '-12px -6px' },
});
const copy = css({ display: 'grid', flex: 1, gap: '4px' });
const sections = css({ display: 'grid', gap: '22px', gridTemplateColumns: 'minmax(0,1fr)' });
const buttonSize = css({ width: '100%', '[data-touch-ui] &': { minHeight: '52px' } });
const bigButton = cx(primaryComposerButtonClass, buttonSize);
const bigLineButton = cx(secondaryComposerButtonClass, buttonSize);
const listClass = css({
  display: 'grid',
  gridTemplateColumns: 'minmax(0,1fr)',
  borderRadius: '16px',
  border: '1px solid var(--line-strong)',
  background: 'var(--list-surface)',
  overflow: 'hidden',
  '& > * + *': { borderTop: '1px solid var(--line)' },
});
const preview = css({
  overflowWrap: 'anywhere',
  background: 'var(--surface-2)',
  borderRadius: '12px',
  padding: '14px',
});

const listeningRow = css({ display: 'flex', alignItems: 'center', gap: '12px' });
const levelTrack = css({
  flex: 1,
  height: '6px',
  background: 'var(--line-strong)',
  overflow: 'hidden',
  borderRadius: '6px',
});
const levelFill = css({
  height: '100%',
  background: 'var(--text)',
  transformOrigin: 'left',
  transition: 'transform 80ms linear',
});
