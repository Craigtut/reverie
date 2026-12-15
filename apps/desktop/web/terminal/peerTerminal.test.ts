import { expect, it, vi } from 'vitest';
import { openPeerTerminal } from '../services/peerTerminal';
import { decodeRowBand, decodeTerminalFrame } from './wireDecode';

vi.mock('../services/fixtures', () => ({}));

it('uses pushed frames and separate history in the browser harness', async () => {
  vi.stubGlobal('window', {
    location: { search: '?device=tablet' },
    localStorage: { getItem: () => null },
  });
  const frames: ReturnType<typeof decodeTerminalFrame>[] = [];
  const fail = vi.fn();
  const terminal = openPeerTerminal(
    {
      pairing: 'pair',
      viewerEpoch: 1,
      owner: 'owner',
      connection: 'link',
      sessionId: 's',
      terminalId: 't',
    },
    80,
    24,
    bytes => frames.push(decodeTerminalFrame(bytes)),
    fail,
  );
  try {
    await vi.waitFor(() => expect(frames).toHaveLength(1));
    expect(frames[0].generation).toBe(1);
    terminal.received(1);
    await terminal.input('a');
    await terminal.paste('bc');
    expect(frames).toHaveLength(2);
    terminal.received(1);
    await vi.waitFor(() => expect(frames).toHaveLength(3));
    terminal.received(1);
    const history = decodeRowBand(await terminal.history(0, 2, 1));
    expect(history.rows).toHaveLength(2);
    expect(history.generation).toBe(1);
    await terminal.resize(90, 24);
    expect(frames[3]).toMatchObject({ generation: 2, frame: { cols: 90 } });
    expect(fail).not.toHaveBeenCalled();
  } finally {
    terminal.close();
    await Promise.resolve();
    vi.unstubAllGlobals();
  }
});
