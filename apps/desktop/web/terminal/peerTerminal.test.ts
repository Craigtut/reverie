import { expect, it, vi } from 'vitest';
import { openPeerTerminal } from '../services/peerTerminal';
import { invoke } from '../services/runtime';

vi.mock('../services/runtime', () => ({ invoke: vi.fn() }));

it('delivers binary frames in order and abandons queued keystrokes on transport loss', async () => {
  const calls = vi.mocked(invoke);
  const frame = vi.fn();
  const failure = vi.fn();
  // Hold the key acknowledgement until another write is queued.
  let disconnect = () => {};
  calls
    .mockResolvedValueOnce(Uint8Array.of(2, 0, 0, 0, 1, 42).buffer)
    .mockImplementationOnce(
      () =>
        new Promise((_, reject) => {
          disconnect = () => reject('offline');
        }),
    )
    .mockResolvedValue(new ArrayBuffer(0));
  const terminal = openPeerTerminal(
    { owner: 'pc', connection: 'link', sessionId: 'session', terminalId: 'run' },
    80,
    24,
    frame,
    failure,
  );
  const pending = Promise.allSettled([terminal.input('a'), terminal.paste('unsubmitted')]);
  await Promise.resolve();
  expect(frame).toHaveBeenCalledWith(Uint8Array.of(1, 42).buffer);
  disconnect();
  expect((await pending).map(p => p.status)).toEqual(['rejected', 'rejected']);
  expect(failure).toHaveBeenCalledWith(expect.any(String), 'offline');
  expect(calls.mock.calls.map(([, args]) => args?.request)).toMatchObject([
    { sequence: 0, action: { kind: 'attach' } },
    { sequence: 1, action: { kind: 'input', input: 'a' } },
    { sequence: 2, action: { kind: 'release' } },
  ]);
});
