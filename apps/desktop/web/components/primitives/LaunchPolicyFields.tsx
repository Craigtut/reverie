import { PERMISSION_LABELS, SANDBOX_LABELS } from '../../domain';
import type { LaunchPolicy, PermissionMode, SandboxMode } from '../../domain';
import { css } from '../../styled-system/css';
import { Typography } from './Typography';

const permissionModes = Object.keys(PERMISSION_LABELS) as PermissionMode[];
const sandboxModes = Object.keys(SANDBOX_LABELS) as SandboxMode[];

export function LaunchPolicyFields({
  value,
  inherited,
  onChange,
  disabled,
}: {
  value: LaunchPolicy;
  inherited?: LaunchPolicy;
  onChange: (policy: LaunchPolicy) => void;
  disabled?: boolean;
}) {
  const permission = value.permission ?? inherited?.permission ?? 'ask';
  const sandbox = value.sandbox ?? inherited?.sandbox ?? 'agent_default';

  return (
    <div className={fieldsClass}>
      <label className={fieldClass}>
        <Typography variant="caption" tone="faint">
          Permissions
        </Typography>
        <Typography variant="caption" tone={permission === 'bypass' ? 'warn' : 'muted'}>
          <select
            aria-label="Permissions"
            className={selectClass}
            disabled={disabled}
            value={value.permission ?? (inherited ? '' : 'ask')}
            onChange={event => {
              const choice = event.currentTarget.value;
              onChange({ ...value, permission: permissionModes.find(mode => mode === choice) });
            }}
          >
            {inherited ? (
              <option value="">Inherit ({PERMISSION_LABELS[inherited.permission ?? 'ask']})</option>
            ) : null}
            {permissionModes.map(mode => (
              <option key={mode} value={mode}>
                {PERMISSION_LABELS[mode]}
              </option>
            ))}
          </select>
        </Typography>
      </label>
      <label className={fieldClass}>
        <Typography variant="caption" tone="faint">
          Sandbox
        </Typography>
        <Typography variant="caption" tone={sandbox === 'off' ? 'warn' : 'muted'}>
          <select
            aria-label="Sandbox"
            className={selectClass}
            disabled={disabled}
            value={value.sandbox ?? (inherited ? '' : 'agent_default')}
            onChange={event => {
              const choice = event.currentTarget.value;
              onChange({ ...value, sandbox: sandboxModes.find(mode => mode === choice) });
            }}
          >
            {inherited ? (
              <option value="">
                Inherit ({SANDBOX_LABELS[inherited.sandbox ?? 'agent_default']})
              </option>
            ) : null}
            {sandboxModes.map(mode => (
              <option key={mode} value={mode}>
                {SANDBOX_LABELS[mode]}
              </option>
            ))}
          </select>
        </Typography>
      </label>
    </div>
  );
}

const fieldsClass = css({
  display: 'flex',
  alignItems: 'flex-end',
  flexWrap: 'wrap',
  gap: '6px',
});

const fieldClass = css({
  display: 'grid',
  gap: '4px',
});

const selectClass = css({
  background: 'var(--surface-1)',
  border: '1px solid var(--line)',
  borderRadius: '8px',
  padding: '4px 6px',
  height: '28px',
  font: 'inherit',
  color: 'inherit',
  cursor: 'pointer',
  _disabled: { opacity: 0.55, cursor: 'not-allowed' },
});
