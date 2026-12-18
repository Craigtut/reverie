import { useOverlayStore } from '../../../store/overlayStore';
import { css } from '../../../styled-system/css';
import { secondaryComposerButtonClass } from '../../primitives/buttons';
import { Typography } from '../../primitives/Typography';
import type { Grant, Panel } from './controller';

interface Props {
  grant: Grant;
  panel: Panel;
  busy: boolean;
  uncertain: boolean;
}

export function RemoveDevice({ grant, panel, busy, uncertain }: Props) {
  const requestConfirm = useOverlayStore(s => s.requestConfirm);
  const remove = () =>
    requestConfirm({
      title: grant.suspended ? `Retry removal of ${grant.name}?` : `Remove ${grant.name}?`,
      body: grant.suspended
        ? 'Access will stay suspended.'
        : grant.kind === 'desktop'
          ? 'This clears saved project, topic and session names from this device. Agents keep working. Pair again with a new invitation.'
          : 'This device will lose access to this computer. Agents running here keep working.',
      confirmLabel: grant.suspended ? 'Retry removal' : 'Remove device',
      danger: true,
      onConfirm: () => void panel.run({ action: 'remove', pairing: grant.pairing }),
    });

  return (
    <button
      type="button"
      className={`${secondaryComposerButtonClass} ${removeClass}`}
      disabled={busy || (grant.suspended && uncertain)}
      aria-label={
        grant.suspended && !uncertain ? `Retry removal of ${grant.name}` : `Remove ${grant.name}`
      }
      onClick={remove}
    >
      <Typography variant="smallBodyAlt" tone="inherit">
        {grant.suspended && !uncertain ? 'Retry removal' : 'Remove'}
      </Typography>
    </button>
  );
}

const removeClass = css({ minHeight: '44px', padding: '0 14px', flex: 'none' });
