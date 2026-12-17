import { useAgentMessaging } from '../../hooks/useConnectionsState';
import { css } from '../../styled-system/css';
import { Switch } from '../primitives/Switch';
import { Typography } from '../primitives/Typography';

export function AgentMessagingSection() {
  const { enabled, saving, error, update } = useAgentMessaging();
  return (
    <section className={rowClass} aria-labelledby="agent-messaging-label">
      <div className={textClass}>
        <Typography as="h2" id="agent-messaging-label" variant="smallBody">
          Agent messaging
        </Typography>
        <Typography as="p" variant="caption" tone="muted">
          Let agents message each other across all projects on this computer. Paired devices still
          need approval. Local messages can start turns and use tokens in supported Claude and Codex
          sessions, including Bypass.
        </Typography>
        <Typography as="p" variant="caption" tone="faint">
          For existing sessions, exit the CLI and resume the conversation in Reverie.
        </Typography>
        {error && (
          <Typography as="p" variant="caption" tone="warn" role="alert">
            {error}
          </Typography>
        )}
      </div>
      <Switch
        checked={enabled === true}
        disabled={enabled === null || saving}
        onChange={next => void update(next)}
        ariaLabel="Agent messaging"
        testId="agent-messaging-switch"
      />
    </section>
  );
}

const rowClass = css({ display: 'flex', alignItems: 'center', gap: '24px', paddingInline: '4px' });
const textClass = css({ flex: 1, minWidth: 0, display: 'grid', gap: '4px' });
