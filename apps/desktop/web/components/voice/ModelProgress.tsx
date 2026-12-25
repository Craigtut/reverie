import type { EngineState } from '../../domain/speech';
import { css } from '../../styled-system/css';
import { Typography } from '../primitives/Typography';

type Progress = NonNullable<Extract<EngineState, { kind: 'provisioning' }>['progress']>;

export function ModelProgress({ progress }: { progress: Progress }) {
  const { received, total } = progress;
  const mb = Math.ceil(total / 1e6);
  return (
    <div className={css({ display: 'grid', gap: '8px' })}>
      <progress aria-label="Model download" value={received} max={total} className={meter} />
      <Typography variant="caption" tone="muted">
        {received === total ? mb : Math.floor(received / 1e6)} of {mb} MB
      </Typography>
    </div>
  );
}

const meter = css({
  width: '100%',
  height: '6px',
  appearance: 'none',
  border: 0,
  borderRadius: '6px',
  overflow: 'hidden',
  '&::-webkit-progress-bar': { background: 'var(--line-strong)' },
  '&::-webkit-progress-value': { background: 'var(--text)', borderRadius: '6px' },
});
