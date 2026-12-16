import { appRuntimeMode, invoke } from './runtime';

export interface Target {
  pairing: string;
  viewerEpoch: number;
  owner: string;
  connection: string;
  sessionId: string;
  terminalId: string;
}

export type TerminalFailure = 'offline' | 'stopped' | 'inUse' | 'released';

export interface PeerTerminal {
  received(generation: number | null): void;
  input(input: string): Promise<void>;
  paste(text: string): Promise<void>;
  resize(cols: number, rows: number): Promise<void>;
  history(startId: number, count: number, generation: number): Promise<ArrayBuffer>;
  close(): void;
}

export type PeerTerminalAction =
  | { kind: 'received'; generation: number | null }
  | { kind: 'input' | 'paste'; text: string; generation: number }
  | { kind: 'resize'; cols: number; rows: number; generation: number }
  | { kind: 'renew' | 'release' };

const interrupted = 'Terminal link interrupted. Check the session before repeating input.';
const encoder = new TextEncoder();

// One ordered queue for the attachment. History has its own stream and
// never holds up a key, an acknowledgement or a release.
export function openPeerTerminal(
  { owner, connection, viewerEpoch, pairing, sessionId, terminalId }: Target,
  cols: number,
  rows: number,
  onFrame: (bytes: ArrayBuffer) => void,
  onError: (message: string, reason: TerminalFailure) => void,
  takeControl = false,
): PeerTerminal {
  const target = {
    owner,
    connection,
    viewerEpoch,
    pairing,
    run: { sessionId, terminalId },
    attachment: crypto.randomUUID(),
  };
  let closed = false;
  let opened = false;
  let pending = 0;
  let bytes = 0;
  let sequence = 0;
  let generation: number | undefined;
  let receiving = false;
  let reading = false;
  let last = Date.now();
  const expired = () => Date.now() < last || Date.now() - last >= 6000;
  let timer: ReturnType<typeof setInterval> | undefined;
  function send(action: PeerTerminalAction) {
    return invoke<void>('device_link_terminal_action', { target, sequence: sequence++, action });
  }
  function close() {
    if (closed) return;
    closed = true;
    clearInterval(timer);
    // Only the in-flight operation can still have effects. Queued sends
    // check closed before taking their sequence number.
    void tail.then(async () => {
      if (opened) await send({ kind: 'release' }).catch(() => {});
    });
  }
  function fail(error: unknown) {
    if (closed) return;
    close();
    if (error === 'inUse') {
      onError('Another device is using this terminal', 'inUse');
      return;
    }
    // The connection survived but the live attachment ended. The owner
    // may have reclaimed it, or the lease may simply have expired.
    if (error === 'unavailable' && generation != null) {
      onError('Terminal control was released', 'released');
      return;
    }
    const message =
      error === 'unavailable'
        ? 'The remote terminal is unavailable. Check the session and try again.'
        : error === 'busy'
          ? 'Terminal is busy. Try again.'
          : interrupted;
    onError(message, error === 'offline' ? 'offline' : 'stopped');
  }
  async function start() {
    const onmessage = (frame: ArrayBuffer) => {
      if (closed) return;
      // Local IPC end markers are shorter than any terminal frame.
      if (!frame.byteLength) return fail('offline');
      if (frame.byteLength === 1)
        return fail(new Uint8Array(frame)[0] === 1 ? 'inUse' : 'unavailable');
      if (receiving || expired()) return fail('stopped');
      receiving = true;
      onFrame(frame);
    };
    const core = appRuntimeMode() === 'tauri' ? await import('@tauri-apps/api/core') : null;
    if (closed) return;
    const frames = core ? new core.Channel<ArrayBuffer>(onmessage) : { onmessage };
    await invoke('device_link_terminal_open', { target, cols, rows, takeControl, frames });
    opened = true;
    if (closed) return;
    timer = setInterval(() => {
      if (expired() || document.hidden) return fail('stopped');
      if (!pending) void enqueue({ kind: 'renew' }).catch(fail);
    }, 1500);
  }
  let tail = Promise.resolve().then(start).catch(fail);
  let applied = tail;

  function enqueue(action: PeerTerminalAction) {
    const size = 'text' in action ? encoder.encode(action.text).length : 0;
    if (closed || pending >= 64 || bytes + size > 128 * 1024 || expired()) {
      fail('stopped');
      return Promise.reject(new Error(interrupted));
    }
    bytes += size;
    pending++;
    const added = performance.now();
    const result = tail.then(async () => {
      try {
        if (closed || expired() || performance.now() - added >= 3000) throw new Error(interrupted);
        await send(action);
        if (closed || expired()) throw new Error(interrupted);
        last = Date.now();
      } finally {
        pending--;
        bytes -= size;
      }
    });
    tail = result.catch(fail);
    return result;
  }

  function write(kind: 'input' | 'paste', text: string) {
    if (generation == null) return Promise.reject(new Error(interrupted));
    return text ? enqueue({ kind, text, generation }) : Promise.resolve();
  }
  return {
    received(rendered) {
      if (!receiving || closed) return;
      receiving = false;
      if (rendered !== null) generation = rendered;
      applied = enqueue({ kind: 'received', generation: rendered }).catch(fail);
    },
    input: text => write('input', text),
    paste: text => write('paste', text),
    resize(cols, rows) {
      if (generation == null) return Promise.reject(new Error(interrupted));
      const previous = generation;
      generation = undefined;
      return enqueue({ kind: 'resize', generation: previous, cols, rows });
    },
    async history(start, count, requested) {
      // The renderer can request missing rows synchronously while applying
      // the first screen. Let ingestion finish and enqueue its acknowledgement.
      if (receiving) await Promise.resolve();
      if (reading || closed || requested !== generation) throw new Error(interrupted);
      reading = true;
      try {
        await applied;
        if (closed || expired() || requested !== generation) throw new Error(interrupted);
        const band = await invoke<ArrayBuffer>('device_link_terminal_history', {
          target,
          start,
          count,
          generation: requested,
        });
        if (closed || expired() || requested !== generation) throw new Error(interrupted);
        return band;
      } finally {
        reading = false;
      }
    },
    close,
  };
}
