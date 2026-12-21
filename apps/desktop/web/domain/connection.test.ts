import { expect, it } from 'vitest';
import { deliveryLabel } from './connection';

it('distinguishes a wake from an acknowledgement and an unknown outcome', () => {
  expect(deliveryLabel({ state: 'handed_off', attemptedAtMs: 1 })).toContain('awaiting');
  expect(deliveryLabel({ state: 'uncertain', attemptedAtMs: 2 })).toContain('unconfirmed');
  expect(deliveryLabel({ state: 'acknowledged' })).toBe('Acknowledged');
});

it('explains an interruption, a missing listener and a deferred retry', () => {
  expect(deliveryLabel({ state: 'paused', reason: 'interrupted' })).toContain('interruption');
  expect(deliveryLabel({ state: 'waiting_for_listener', agent: 'claude_code' })).toContain(
    'Claude',
  );
  expect(deliveryLabel({ state: 'deferred', retryAtMs: 123 })).toContain(
    new Date(123).toLocaleTimeString(),
  );
});
