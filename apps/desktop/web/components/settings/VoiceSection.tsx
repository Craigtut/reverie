import { useEffect, useState } from 'react';

import { css } from '../../styled-system/css';
import { useShellStore } from '../../store';
import { VoiceSettings } from '../voice/VoiceSettings';
import { listAudioInputDevices, setVoiceInputDevice } from '../../services/speechApi';
import { Typography } from '../primitives/Typography';

export function VoiceSection() {
  const shell = useShellStore(s => s.shell);
  const setShell = useShellStore(s => s.setShell);

  const selectedDevice = shell.workspace.voiceInputDevice ?? '';
  const [devices, setDevices] = useState<string[]>([]);
  useEffect(() => {
    let cancelled = false;
    void listAudioInputDevices()
      .then(list => {
        if (!cancelled) setDevices(list);
      })
      .catch(() => {
        /* enumeration unavailable (e.g. harness): leave the default option */
      });
    return () => {
      cancelled = true;
    };
  }, []);

  const onSelectDevice = (value: string) => {
    void setVoiceInputDevice(value || null)
      .then(setShell)
      .catch(() => {
        /* surfaced by the command; keep the prior selection */
      });
  };

  return (
    <section className={groupClass} aria-labelledby="settings-voice-label">
      <Typography
        as="h2"
        id="settings-voice-label"
        variant="tiny"
        tone="faint"
        uppercase
        style={{ letterSpacing: '0.12em' }}
      >
        Voice input
      </Typography>

      <VoiceSettings />
      <label className={deviceRowClass}>
        <Typography as="span" variant="caption" tone="muted">
          Microphone
        </Typography>
        <select
          className={selectClass}
          value={selectedDevice}
          onChange={event => onSelectDevice(event.target.value)}
        >
          <option value="">System default</option>
          {devices.map(device => (
            <option key={device} value={device}>
              {device}
            </option>
          ))}
        </select>
      </label>
    </section>
  );
}

const groupClass = css({
  display: 'flex',
  flexDirection: 'column',
  gap: '12px',
});

const deviceRowClass = css({
  display: 'flex',
  alignItems: 'center',
  justifyContent: 'space-between',
  gap: '12px',
});

const selectClass = css({
  flexShrink: 0,
  maxWidth: '60%',
  padding: '4px 8px',
  borderRadius: '7px',
  border: '1px solid var(--colors-border-subtle)',
  background: 'var(--colors-surface-raised)',
  color: 'var(--text)',
  fontFamily: 'inherit',
  fontSize: '12px',
  cursor: 'pointer',
});
