import { Microphone, Stop, X } from '@phosphor-icons/react';
import { useCallback, useLayoutEffect, useRef, useState } from 'react';
import { dictationText } from '../../domain';
import { useDictationShortcut } from '../../hooks/useDictationShortcut';
import { useSpeechCapture } from '../../hooks/useSpeechCapture';
import { useDevice } from '../../services/device';
import { VoiceSetupDialog } from '../voice/VoiceSetupDialog';
import { useShellStore, useSpeechEngineStore } from '../../store';
import { css } from '../../styled-system/css';
import { Spinner } from '../primitives/Waiting';
import { Typography } from '../primitives/Typography';

type DictationPaste = (text: string, signal: AbortSignal) => Promise<void>;

interface Props {
  // Changes when control changes, even if the terminal id stays the same.
  binding: object;
  paste: DictationPaste;
}

export function SessionMicrophone(props: Props) {
  const { voice, role } = useDevice();
  const enabled = useShellStore(s => s.shell.workspace.voiceEnabled !== false);
  const available = useSpeechEngineStore(s => s.engine.kind !== 'unavailable');
  if (!voice || !available || (role === 'owner' && !enabled)) return null;
  return <MicrophoneControl {...props} />;
}

type Phase = 'idle' | 'opening' | 'listening' | 'transcribing' | 'pasting';

function MicrophoneControl({ binding, paste }: Props) {
  const engine = useSpeechEngineStore(s => s.engine);
  const { touch } = useDevice();
  const showMic = useSpeechEngineStore(s => s.showSessionMic);
  const [phase, setPhase] = useState<Phase>('idle');
  const [message, setMessage] = useState('');
  const [lastPreview, setLastPreview] = useState('');
  const [setup, setSetup] = useState(false);

  const attempt = useRef<AbortController | null>(null);
  const held = useRef<number | null>(null);
  const capture = useSpeechCapture(reason => {
    attempt.current?.abort();
    setLastPreview('');
    attempt.current = null;
    setPhase('idle');
    setMessage(reason);
  });
  const { cancel } = capture;
  const dismiss = useCallback(() => {
    held.current = null;
    attempt.current?.abort();
    setLastPreview('');
    attempt.current = null;
    void cancel();
    setPhase('idle');
    setSetup(false);
    setMessage('');
  }, [cancel]);

  useLayoutEffect(() => {
    const handleEscape = (e: KeyboardEvent) => {
      if (e.key !== 'Escape' || (!attempt.current && !message)) return;
      e.preventDefault();
      e.stopImmediatePropagation();
      dismiss();
    };
    const hide = () => {
      if (document.hidden && !(touch && capture.isStarting())) dismiss();
    };
    const blur = () => {
      if (!capture.isStarting()) dismiss();
    };
    window.addEventListener('keydown', handleEscape, true);
    window.addEventListener('blur', blur);
    document.addEventListener('visibilitychange', hide);
    return () => {
      window.removeEventListener('keydown', handleEscape, true);
      window.removeEventListener('blur', blur);
      document.removeEventListener('visibilitychange', hide);
    };
  }, [dismiss, capture.isStarting, message, touch]);
  // Layout cleanup invalidates even a pending transcript before the next view paints.
  useLayoutEffect(() => {
    if (binding) return dismiss;
  }, [binding, dismiss]);

  async function start() {
    if (attempt.current) return;
    setMessage('');
    if (engine.kind !== 'ready') {
      setSetup(true);
      return;
    }
    setSetup(false);
    const current = new AbortController();
    attempt.current = current;
    setPhase('opening');
    await capture.start({ livePreview: true });
    if (current.signal.aborted) return;
    if (!capture.isActive() || document.hidden || (!touch && !document.hasFocus())) {
      dismiss();
      return;
    }
    setPhase('listening');
  }

  async function finish() {
    const current = attempt.current;
    if (!current || !capture.isActive()) return;
    setLastPreview(capture.preview);
    setPhase('transcribing');
    const result = await capture.stop();
    if (current.signal.aborted) return;
    const text = dictationText(result?.text ?? '');
    if (!text) {
      setMessage(result ? 'No speech detected.' : 'Couldn’t transcribe. Try again.');
    } else {
      setPhase('pasting');
      try {
        await paste(text, current.signal);
      } catch {
        if (!current.signal.aborted) setMessage('Check the terminal before trying again.');
      }
    }
    if (!current.signal.aborted) {
      setLastPreview('');
      attempt.current = null;
      setPhase('idle');
    }
  }

  const listening = phase === 'listening';
  const busy = phase !== 'idle' && !listening;
  const shortcut = useDictationShortcut(() => {
    if (busy || setup || held.current !== null) return;
    if (listening) void finish();
    else void start();
  });
  const label = listening
    ? 'Stop and insert dictation'
    : phase === 'opening'
      ? capture.authorizing
        ? 'Checking microphone access'
        : 'Opening microphone'
      : phase === 'transcribing'
        ? engine.kind === 'provisioning'
          ? 'Preparing speech model'
          : 'Transcribing'
        : phase === 'pasting'
          ? 'Inserting text'
          : 'Dictate into session';
  const expanded = Boolean(message || busy || listening);
  const preview = listening ? capture.preview : phase === 'transcribing' ? lastPreview : '';
  const previewBox = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const box = previewBox.current;
    if (box && preview) box.scrollTop = box.scrollHeight;
  }, [preview]);
  // Keep the shortcut mounted. Hiding the idle button never hides recording
  // feedback, setup or the controls needed to stop and cancel.
  if (!showMic && !expanded && !setup) return null;
  return (
    <>
      {setup && (
        <VoiceSetupDialog
          engine={engine}
          close={() => setSetup(false)}
          start={() => void start()}
        />
      )}
      {(showMic || expanded) && (
        <div className={controlClass} data-touch={touch} data-expanded={expanded}>
          {expanded && phase !== 'pasting' && (
            <button
              type="button"
              className={buttonClass}
              onMouseDown={e => e.preventDefault()}
              aria-label="Cancel dictation"
              title="Cancel"
              onClick={dismiss}
            >
              <X size={16} />
            </button>
          )}
          {expanded && (
            <Typography
              as="div"
              className={statusClass}
              variant="smallBody"
              tone={preview || message ? 'default' : 'muted'}
              role="status"
            >
              <div ref={previewBox} className={textClass} dir="auto">
                {message || preview || (listening ? 'Listening…' : label)}
              </div>
            </Typography>
          )}
          <button
            type="button"
            className={buttonClass}
            onMouseDown={e => e.preventDefault()}
            aria-label={label}
            aria-keyshortcuts={shortcut}
            title={
              touch || phase !== 'idle' ? label : 'Dictate into session. Click or hold to record.'
            }
            aria-pressed={listening}
            aria-disabled={busy || setup}
            style={
              listening
                ? {
                    boxShadow: `inset 0 0 0 ${Math.min(9, 2 + capture.level * 55)}px var(--text-3)`,
                  }
                : undefined
            }
            onPointerDown={e => {
              if (
                engine.kind !== 'ready' ||
                e.button !== 0 ||
                !e.isPrimary ||
                busy ||
                setup ||
                touch ||
                listening
              )
                return;
              e.currentTarget.setPointerCapture(e.pointerId);
              held.current = performance.now();
              void start();
            }}
            onPointerCancel={dismiss}
            onPointerUp={e => {
              if (!e.isPrimary || e.button !== 0 || touch) return;
              const since = held.current;
              held.current = null;
              if (since !== null && performance.now() - since >= 350) {
                if (capture.isActive()) void finish();
                else if (capture.isStarting()) dismiss();
              } else if (since === null && listening) void finish();
            }}
            onClick={e => {
              if (busy || setup || (!touch && e.detail !== 0 && engine.kind === 'ready')) return;
              if (listening) void finish();
              else void start();
            }}
          >
            {listening ? (
              <Stop size={17} weight="fill" />
            ) : busy ? (
              <Spinner />
            ) : (
              <Microphone size={20} weight="bold" />
            )}
          </button>
        </div>
      )}
    </>
  );
}

const controlClass = css({
  display: 'flex',
  alignItems: 'center',
  gap: '10px',
  '&[data-expanded="false"]': {
    position: 'absolute',
    right: '32px',
    bottom: 'var(--mic-bottom, 16px)',
    borderRadius: '50%',
    border: '1px solid var(--line-strong)',
    background: 'color-mix(in srgb, var(--surface-2) 92%, transparent)',
    backdropFilter: 'blur(10px)',
    boxShadow: '0 4px 12px rgba(0,0,0,0.16)',
  },
  '&[data-expanded="true"]': {
    height: '68px',
    padding: '0 12px',
    borderTop: '1px solid var(--line)',
    background: 'var(--surface-1)',
  },
  '&[data-touch="true"]': { '--mic-size': '46px' },
});
const buttonClass = css({
  display: 'grid',
  placeItems: 'center',
  width: 'var(--mic-size, 38px)',
  height: 'var(--mic-size, 38px)',
  flexShrink: 0,
  borderRadius: '50%',
  color: 'var(--text-2)',
  background: 'transparent',
  border: 'none',
  cursor: 'pointer',
  touchAction: 'none',
  _hover: { background: 'var(--surface-3)' },
  '&[aria-pressed="true"]': { background: 'var(--text)', color: 'var(--bg)' },
});
const statusClass = css({
  flex: 1,
  minWidth: 0,
});
const textClass = css({
  maxHeight: '2lh',
  overflow: 'hidden',
  overflowWrap: 'anywhere',
});
