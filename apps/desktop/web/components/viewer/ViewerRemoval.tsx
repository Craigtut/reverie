import { useOverlayStore } from '../../store/overlayStore';
import { css } from '../../styled-system/css';
import { secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import type { Grant, Panel } from '../settings/links/controller';

interface Props {
  grant: Grant;
  panel: Panel;
  busy: boolean;
  uncertain: boolean;
}

export function ViewerRemoval({ grant, panel, busy, uncertain }: Props) {
  const requestConfirm = useOverlayStore(s => s.requestConfirm);
  const remove = () =>
    requestConfirm({
      title: grant.suspended ? `Retry removal of ${grant.name}?` : `Remove ${grant.name}?`,
      body: grant.suspended
        ? 'Access will stay suspended.'
        : 'Its sessions leave this device. Agents running on it keep working. To pair again, show a new invitation on the computer.',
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
