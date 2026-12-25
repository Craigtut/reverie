import { CaretRight, Devices, Microphone } from '@phosphor-icons/react';
import { useViewerNavigation, type ViewerSettingsPage as Page } from '../../store/viewerNavigation';

import { voiceModelStatus } from '../../domain/speech';
import { usePeerState } from '../../hooks/usePeerState';
import { useBackLayer } from '../../hooks/useViewerBack';
import { useSpeechEngineStore } from '../../store';
import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';
import { DevicesPanel } from '../settings/DevicesPanel';
import { ViewerScreen, listClass } from './chrome';
import { VoiceSettings } from '../voice/VoiceSettings';

export function ViewerSettings({ onClose }: { onClose?: () => void }) {
  const page = useViewerNavigation(s => s.settingsPage);
  const setPage = useViewerNavigation(s => s.openSettingsPage);
  const onBack = page ? () => setPage(undefined) : onClose;
  useBackLayer(onBack ?? null);
  return (
    <div className={container}>
      <ViewerScreen
        key={page ?? 'root'}
        title={page ?? 'Settings'}
        back={onBack ? { label: page ? 'Back to settings' : 'Back to pairing', onBack } : undefined}
      >
        {page === 'Devices' ? (
          <DevicesPanel />
        ) : page === 'Voice input' ? (
          <VoiceSettings />
        ) : (
          <SettingsList open={setPage} />
        )}
      </ViewerScreen>
    </div>
  );
}

function SettingsList({ open }: { open: (page: Page) => void }) {
  const { state } = usePeerState();
  const count = state?.devices.length ?? 0;
  const status = useSpeechEngineStore(s => voiceModelStatus(s.engine));
  const items = [
    { title: 'Devices', Icon: Devices, detail: count ? `${count} paired` : 'Pair a computer' },
    { title: 'Voice input', Icon: Microphone, detail: status },
  ] as const;
  return (
    <div className={listClass}>
      {items.map(({ title, Icon, detail }) => (
        <button key={title} type="button" className={row} onClick={() => open(title)}>
          <Icon size={22} />
          <Typography as="span" variant="bodyAlt">
            {title}
          </Typography>
          <Typography as="span" variant="smallBody" tone="muted" className={detailClass}>
            {detail}
          </Typography>
          <CaretRight size={16} />
        </button>
      ))}
    </div>
  );
}

const container = css({
  height: '100%',
  minHeight: 0,
  width: '100%',
  maxWidth: '680px',
  margin: '0 auto',
});
const row = css({
  display: 'grid',
  gridTemplateColumns: '22px auto minmax(0, 1fr) 16px',
  alignItems: 'center',
  gap: '12px',
  textAlign: 'left',
  background: 'transparent',
  color: 'var(--text-2)',
  border: 0,
  minHeight: '68px',
  padding: '12px 16px',
  cursor: 'pointer',
  _active: { background: 'var(--surface-3)' },
  '@media (max-width: 380px)': { gap: '8px', padding: '12px' },
});
const detailClass = css({ textAlign: 'right' });
