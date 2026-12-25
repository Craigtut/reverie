import type { SessionTerminalBinding } from '../domain';

type Binding = SessionTerminalBinding;

// Preserve order within a terminal without blocking other terminals. A handoff
// replaces the binding even when the same terminal later returns to this view.
export class TerminalInputQueue {
  private readonly tails = new Map<string, Promise<void>>();

  constructor(private readonly current: () => Binding | undefined) {}

  async send(binding: Binding, write: (id: string) => Promise<unknown>, signal?: AbortSignal) {
    const valid = () =>
      !signal?.aborted &&
      binding.inputArmed &&
      !binding.remoteControlled &&
      this.current() === binding;
    if (!valid()) return false;

    const id = binding.terminalId;
    const previous = this.tails.get(id) ?? Promise.resolve();
    let delivered = false;
    const send = async () => {
      if (!valid()) return;
      await write(id);
      delivered = true;
    };
    const next = previous.then(send, send).finally(() => {
      if (this.tails.get(id) === next) this.tails.delete(id);
    });
    this.tails.set(id, next);
    await next;
    return delivered;
  }
}
