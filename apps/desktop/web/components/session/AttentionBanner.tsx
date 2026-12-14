import { HandWaving, X } from '@phosphor-icons/react';
import { useState } from 'react';

import { css } from '../../styled-system/css';
import type { SessionAttention } from '../../domain';
import { Typography } from '../primitives/Typography';
import { sessionBannerBodyClass, sessionBannerClass } from './sessionBanner';

// The agent's own "please look at me" (raised with the `attention` bridge tool),
// floated over the terminal like the permission banner. The agent may still be
// working; this is a signal, not a gate. Replying in the terminal answers it (the
// next turn supersedes it); Dismiss clears it without replying.
export function SessionAttentionBanner({
  agent,
  attention,
  onDismiss,
}: {
  agent: string;
  attention: SessionAttention;
  onDismiss: () => Promise<void>;
}) {
  const [dismissing, setDismissing] = useState(false);
  return (
    <div
      className={sessionBannerClass}
      data-testid="session-attention-banner"
      role="status"
      onWheel={event => event.stopPropagation()}
    >
      <HandWaving size={14} weight="fill" />
      <div className={sessionBannerBodyClass}>
        <Typography as="strong" variant="caption" tone="default">
          {agent} needs you
        </Typography>
        <Typography
          as="span"
          variant="caption"
          tone="muted"
          selectable
          data-testid="session-attention-message"
        >
          {attention.message}
        </Typography>
      </div>
      <button
        type="button"
        className={dismissButtonClass}
        disabled={dismissing}
        data-testid="session-attention-dismiss"
        onClick={() => {
          setDismissing(true);
          void onDismiss().finally(() => setDismissing(false));
        }}
      >
        <X size={12} weight="bold" />
        <Typography as="span" variant="caption" tone="inherit">
          Dismiss
        </Typography>
      </button>
    </div>
  );
}

const dismissButtonClass = css({
  flexShrink: 0,
  display: 'inline-flex',
  alignItems: 'center',
  gap: '5px',
  height: '26px',
  padding: '0 11px',
  borderRadius: '7px',
  border: '1px solid var(--line-strong)',
  cursor: 'pointer',
  transition: 'background 140ms ease, opacity 140ms ease',
  background: 'var(--surface-2)',
  color: 'var(--text-2)',
  _hover: { background: 'var(--surface-hi)', color: 'var(--text)' },
  _disabled: { opacity: 0.6, cursor: 'default' },
});
