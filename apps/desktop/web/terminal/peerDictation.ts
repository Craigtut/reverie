// A locally requested grid resize temporarily disarms input on the same
// attachment. A replacement attachment must never inherit its dictation.
export class PeerDictation {
  private pending?: { painted: Promise<void>; resume: () => void };
  private closed = false;

  constructor(private readonly write: (text: string) => Promise<void>) {}

  resizing() {
    if (this.pending || this.closed) return;
    let resume!: () => void;
    const painted = new Promise<void>(resolve => {
      resume = resolve;
    });
    this.pending = { painted, resume };
  }

  painted() {
    this.pending?.resume();
    this.pending = undefined;
  }

  close() {
    this.closed = true;
    this.painted();
  }

  paste = async (text: string, signal: AbortSignal) => {
    if (this.pending) await this.pending.painted;
    if (signal.aborted || this.closed || this.pending) throw new Error('Terminal control changed.');
    await this.write(text);
  };
}
