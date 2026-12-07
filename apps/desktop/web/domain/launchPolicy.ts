import type { LaunchPolicy, PermissionMode, SandboxMode } from './types';

export const PERMISSION_LABELS: Record<PermissionMode, string> = {
  ask: 'Ask',
  auto: 'Auto',
  bypass: 'Bypass',
};

export const SANDBOX_LABELS: Record<SandboxMode, string> = {
  agent_default: 'Mode default',
  on: 'On',
  off: 'Off',
};

export function inheritLaunchPolicy(
  policy: LaunchPolicy | null | undefined,
  parent: LaunchPolicy,
): LaunchPolicy {
  return {
    permission: policy?.permission ?? parent.permission,
    sandbox: policy?.sandbox ?? parent.sandbox,
  };
}
