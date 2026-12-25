import { describe, expect, it, vi } from 'vitest';
import { TerminalInputQueue } from './terminalInputQueue';
import { dictationText } from '../domain/speech';

describe('dictation into terminal input', () => {
  it('preserves Unicode and strips submit, escape and other control characters', () => {
    expect(dictationText('  Café\r\n第二行\tسلام\u001b\u0003\u2028test\n')).toBe(
      'Café 第二行 سلام test',
    );
    expect(dictationText('\r\n\t\u0000')).toBe('');
  });

  it('cannot follow a session switch or reacquisition of the same terminal', async () => {
    const original = { terminalId: 'a', inputArmed: true };
    let current = original;
    const queue = new TerminalInputQueue(() => current);
    const write = vi.fn(async () => {});
    const queued = queue.send(original, write);
    current = { ...original };
    expect(await queued).toBe(false);
    current = { ...original, terminalId: 'b' };
    expect(await queue.send(original, write)).toBe(false);
    expect(write).not.toHaveBeenCalled();
  });

  it('honors cancellation behind another write and recovers from a failed paste', async () => {
    const binding = { terminalId: 't', inputArmed: true };
    const queue = new TerminalInputQueue(() => binding);
    const ac = new AbortController();
    const write = vi.fn(async () => {});
    const first = queue.send(binding, async () => {
      ac.abort();
      throw new Error('offline');
    });
    const second = queue.send(binding, write, ac.signal);
    const third = queue.send(binding, write);
    await expect(first).rejects.toThrow('offline');
    expect(await second).toBe(false);
    expect(await third).toBe(true);
    expect(write).toHaveBeenCalledExactlyOnceWith('t');
  });

  it('refuses disarmed and remotely controlled bindings', async () => {
    for (const binding of [
      { terminalId: 't', inputArmed: false },
      { terminalId: 't', inputArmed: true, remoteControlled: true },
    ]) {
      const queue = new TerminalInputQueue(() => binding);
      expect(
        await queue.send(binding, async () => {
          throw new Error('unexpected write');
        }),
      ).toBe(false);
    }
  });
});
