import { describe, expect, it, vi } from 'vitest';

import { cleanInvitation } from './invitationScanner';

// The runtime module reads the harness fixtures, which need a browser window.
vi.mock('./runtime', () => ({ appRuntimeMode: () => 'tauri' }));

describe('cleanInvitation', () => {
  it('keeps an invitation and drops the line breaks a copy can add', () => {
    expect(cleanInvitation('aB_7-\n  aB_7-\t')).toBe('aB_7-aB_7-');
  });

  it('rejects text outside the invitation alphabet or budget', () => {
    expect(cleanInvitation('https://example.com/invite')).toBeNull();
    expect(cleanInvitation('')).toBeNull();
    expect(cleanInvitation('a'.repeat(684))).toBeNull();
  });
});
