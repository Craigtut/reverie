import { Channel } from '@tauri-apps/api/core';
import { clearMocks, mockIPC } from '@tauri-apps/api/mocks';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { openPeerTerminal } from '../services/peerTerminal';
import { invoke } from '../services/runtime';

vi.mock('../services/runtime', () => ({ appRuntimeMode: () => 'tauri', invoke: vi.fn() }));

const target = {
  pairing: 'pair',
  viewerEpoch: 5,
  owner: 'owner',
  connection: 'link',
  sessionId: 'session',
  terminalId: 'term',
};
const calls = vi.mocked(invoke);
const actions = () =>
  calls.mock.calls
    .filter(([command]) => command === 'device_link_terminal_action')
    .map(([, args]) => args?.action);
const frame = Uint8Array.of(1, 7, 0, 0, 0, 2).buffer;
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>(done => {
    resolve = done;
  });
  return { promise, resolve };
}
async function open() {
  const render = vi.fn();
  const fail = vi.fn();
  const terminal = openPeerTerminal(target, 80, 24, render, fail);
  await vi.dynamicImportSettled();
  expect(calls.mock.calls[0]).toMatchObject([
    'device_link_terminal_open',
    {
      target: {
        pairing: 'pair',
        viewerEpoch: 5,
        owner: 'owner',
        connection: 'link',
        run: { sessionId: 'session', terminalId: 'term' },
      },
      cols: 80,
      rows: 24,
    },
  ]);
  const channel = calls.mock.calls[0][1]?.frames as Channel<ArrayBuffer>;
  expect(channel).toBeInstanceOf(Channel);
  return { terminal, render, fail, push: channel.onmessage };
}

beforeEach(() => {
  calls.mockReset().mockResolvedValue(undefined);
  vi.stubGlobal('document', { hidden: false });
  vi.stubGlobal('window', { crypto });
  mockIPC(() => undefined);
});
afterEach(() => {
  clearMocks();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

it('pushes frames without polling and waits for render before sending a key', async () => {
  const { terminal, render, fail, push } = await open();
  push(frame);
  expect(render).toHaveBeenCalledWith(frame);
  await expect(terminal.input('early')).rejects.toThrow();
  expect(actions()).toEqual([]);
  const applied = deferred<void>();
  calls.mockImplementationOnce(() => applied.promise);
  terminal.received(7);
  const key = terminal.input('a');
  await Promise.resolve();
  expect(actions()).toEqual([{ kind: 'received', generation: 7 }]);
  applied.resolve();
  await key;
  await terminal.paste('bc');
  terminal.close();
  push(frame);
  await Promise.resolve();
  expect(render).toHaveBeenCalledTimes(1);
  expect(actions()).toEqual([
    { kind: 'received', generation: 7 },
    { kind: 'input', generation: 7, text: 'a' },
    { kind: 'paste', generation: 7, text: 'bc' },
    { kind: 'release' },
  ]);
  expect(calls.mock.calls.slice(1).map(([, args]) => args?.sequence)).toEqual([0, 1, 2, 3]);
  expect(fail).not.toHaveBeenCalled();
});

it('does not let history block input and discards a band after resize', async () => {
  const { terminal, push } = await open();
  push(frame);
  terminal.received(7);
  await terminal.input('x');
  const band = deferred<ArrayBuffer>();
  calls.mockImplementationOnce(() => band.promise);
  const read = terminal.history(1, 2, 7);
  await Promise.resolve();
  expect(calls).toHaveBeenLastCalledWith(
    'device_link_terminal_history',
    expect.objectContaining({ start: 1, count: 2, generation: 7 }),
  );
  await expect(terminal.history(1, 2, 7)).rejects.toThrow();
  await terminal.input('y');
  await terminal.resize(100, 24);
  await expect(terminal.input('old')).rejects.toThrow();
  push(frame);
  terminal.received(null);
  await expect(terminal.input('discarded')).rejects.toThrow();
  push(frame);
  terminal.received(8);
  await terminal.input('new');
  expect(actions().at(-1)).toEqual({ kind: 'input', generation: 8, text: 'new' });
  band.resolve(new ArrayBuffer(2));
  await expect(read).rejects.toThrow();
  terminal.close();
});

it('drops queued input when the channel ends during an uncertain write', async () => {
  const { terminal, push, fail } = await open();
  push(frame);
  terminal.received(7);
  await terminal.input('a');
  const delivered = deferred<void>();
  calls.mockImplementationOnce(() => delivered.promise);
  const pending = Promise.allSettled([terminal.input('b'), terminal.input('c')]);
  await Promise.resolve();
  push(new ArrayBuffer(0));
  delivered.resolve();
  expect((await pending).map(r => r.status)).toEqual(['rejected', 'rejected']);
  expect(actions()).toEqual([
    { kind: 'received', generation: 7 },
    { kind: 'input', generation: 7, text: 'a' },
    { kind: 'input', generation: 7, text: 'b' },
    { kind: 'release' },
  ]);
  expect(fail).toHaveBeenCalledExactlyOnceWith(expect.any(String), 'offline');
});

it('caps in-flight and queued UTF-8 bytes together', async () => {
  const { terminal, push, fail } = await open();
  push(frame);
  terminal.received(7);
  await terminal.input('a');
  const done = deferred<void>();
  calls.mockImplementationOnce(() => done.promise);
  const full = terminal.paste('é'.repeat(65536));
  await Promise.resolve();
  await expect(terminal.input('x')).rejects.toThrow();
  done.resolve();
  await expect(full).rejects.toThrow();
  expect(fail).toHaveBeenCalledTimes(1);
  expect(actions().at(-1)).toEqual({ kind: 'release' });
});

it('renews from the visible WebView and drops the lease on a clock gap', async () => {
  vi.useFakeTimers();
  const { terminal, fail } = await open();
  await vi.advanceTimersByTimeAsync(1500);
  expect(actions()).toEqual([{ kind: 'renew' }]);
  vi.setSystemTime(Date.now() + 7000);
  await vi.advanceTimersByTimeAsync(1500);
  expect(actions()).toEqual([{ kind: 'renew' }, { kind: 'release' }]);
  expect(fail).toHaveBeenCalledOnce();
  terminal.close();
});

it('releases exactly once if the canvas unmounts before open resolves', async () => {
  const pending = deferred<void>();
  calls.mockImplementationOnce(() => pending.promise);
  const { terminal, push, render, fail } = await open();
  terminal.close();
  terminal.close();
  push(frame);
  pending.resolve();
  await vi.waitFor(() => expect(actions()).toEqual([{ kind: 'release' }]));
  expect(render).not.toHaveBeenCalled();
  expect(fail).not.toHaveBeenCalled();
});

it('waits for a synchronous history request during the first render to be applied', async () => {
  const { terminal, push } = await open();
  const ack = deferred<void>();
  calls.mockImplementationOnce(() => ack.promise).mockResolvedValueOnce(frame);
  push(frame);
  const band = terminal.history(1, 2, 7);
  terminal.received(7);
  await Promise.resolve();
  expect(actions()).toEqual([{ kind: 'received', generation: 7 }]);
  expect(calls).toHaveBeenCalledTimes(2);
  ack.resolve();
  await expect(band).resolves.toBe(frame);
  expect(calls.mock.calls[2][0]).toBe('device_link_terminal_history');
  terminal.close();
});

it('distinguishes a control conflict and opens a fresh attachment only on takeover', async () => {
  const { render, fail, push } = await open();
  const initial = calls.mock.calls[0][1];
  expect(initial?.takeControl).toBe(false);
  push(Uint8Array.of(1).buffer);
  expect(fail).toHaveBeenCalledExactlyOnceWith(expect.any(String), 'inUse');
  expect(render).not.toHaveBeenCalled();
  await Promise.resolve();
  expect(actions()).toEqual([{ kind: 'release' }]);
  const takeover = openPeerTerminal(target, 42, 50, render, fail, true);
  await vi.dynamicImportSettled();
  const next = calls.mock.calls.at(-1)?.[1];
  expect(next).toMatchObject({ takeControl: true, cols: 42, rows: 50 });
  expect(next?.target).not.toEqual(initial?.target);
  await expect(takeover.input('too soon')).rejects.toThrow();
  takeover.close();
});

it('offers a deliberate takeover when the live attachment ends on a healthy link', async () => {
  const { terminal, push, fail } = await open();
  push(frame);
  terminal.received(7);
  await terminal.input('a');
  push(Uint8Array.of(0).buffer);
  expect(fail).toHaveBeenCalledExactlyOnceWith(expect.any(String), 'released');
  await expect(terminal.input('after takeover')).rejects.toThrow();
  expect(actions().at(-1)).toEqual({ kind: 'release' });
});
