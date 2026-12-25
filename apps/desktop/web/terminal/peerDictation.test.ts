import { expect, it, vi } from 'vitest';
import { PeerDictation } from './peerDictation';

it('waits for the resized screen before pasting once', async () => {
  const write = vi.fn(async () => {});
  const binding = new PeerDictation(write);
  binding.resizing();
  const done = binding.paste('final', new AbortController().signal);
  expect(write).not.toHaveBeenCalled();
  binding.painted();
  await done;
  expect(write).toHaveBeenCalledExactlyOnceWith('final');
});

it('drops a pending paste on cancellation or loss of control', async () => {
  for (const reason of ['cancel', 'handoff']) {
    const write = vi.fn(async () => {});
    const binding = new PeerDictation(write);
    const capture = new AbortController();
    binding.resizing();
    const done = binding.paste('old text', capture.signal);
    if (reason === 'cancel') capture.abort();
    else binding.close();
    binding.painted();
    await expect(done).rejects.toThrow('control changed');
    expect(write).not.toHaveBeenCalled();
  }
});
