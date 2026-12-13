import { invoke } from './runtime';

interface Target {
  viewerEpoch: number;
  owner: string;
  connection: string;
  sessionId: string;
  terminalId: string;
}

export interface PeerTerminal {
  input(input: string): Promise<void>;
  paste(text: string): Promise<void>;
  resize(cols: number, rows: number): Promise<void>;
  history(startId: number, count: number, generation: number): Promise<ArrayBuffer>;
  close(): void;
}

type Action =
  | { kind: 'attach' | 'resize'; cols: number; rows: number }
  | { kind: 'poll' | 'release' }
  | { kind: 'input'; input: string }
  | { kind: 'paste'; text: string }
  | { kind: 'history'; startId: number; count: number; generation: number };

type Pending = {
  action: Action;
  added: number;
  resolve: (response: ArrayBuffer | undefined) => void;
  reject: (error: Error) => void;
};

const maxText = 128 * 1024;
const encoder = new TextEncoder();
const interrupted = 'Terminal link interrupted. Check the session before repeating input.';

// The owner sends the existing binary payloads, each preceded by its byte
// length. The request sequence covers the entire batch, including empty polls.
function consume(bytes: ArrayBuffer, onFrame: (frame: ArrayBuffer) => void) {
  const data = new DataView(bytes);
  let history: ArrayBuffer | undefined;
  for (let offset = 0; offset < bytes.byteLength; ) {
    const length = data.getUint32(offset, true);
    offset += 4;
    if (!length || offset + length > bytes.byteLength) throw new Error(interrupted);
    const item = bytes.slice(offset, offset + length);
    const kind = data.getUint8(offset);
    if (kind === 1) onFrame(item);
    else if (kind === 2 && !history) history = item;
    else throw new Error(interrupted);
    offset += length;
  }
  return history;
}

export function openPeerTerminal(
  { owner, connection, sessionId, terminalId, viewerEpoch }: Target,
  cols: number,
  rows: number,
  onFrame: (bytes: ArrayBuffer) => void,
  onError: (message: string, reason: 'offline' | 'stopped') => void,
): PeerTerminal {
  const attachment = crypto.randomUUID();
  const pending: Pending[] = [];
  let sequence = 0;
  let closed = false;
  let busy = false;
  let timer: ReturnType<typeof setTimeout> | undefined;
  let queuedBytes = 0;
  let lastExchange = Date.now();
  const expired = () => {
    const age = Date.now() - lastExchange;
    return age < 0 || age >= 6000;
  };

  function send(action: Action) {
    return invoke<ArrayBuffer>('peer_terminal', {
      viewerEpoch,
      request: {
        owner,
        connection,
        run: { sessionId, terminalId },
        attachment,
        sequence: sequence++,
        action,
      },
    });
  }

  function release() {
    void send({ kind: 'release' }).catch(() => {
      // Transport loss also drops the lease. Never redial for cleanup.
    });
  }

  function close() {
    if (closed) return;
    closed = true;
    clearTimeout(timer);
    for (const item of pending.splice(0)) item.reject(new Error(interrupted));
    if (!busy) release();
  }

  async function pump() {
    if (closed || busy) return;
    busy = true;
    clearTimeout(timer);
    const item = pending.shift();
    const action: Action =
      item?.action ?? (sequence === 0 ? { kind: 'attach', cols, rows } : { kind: 'poll' });
    try {
      if (expired() || (item && performance.now() - item.added > 3000))
        throw new Error(interrupted);
      const bytes = await send(action);
      if (closed || expired()) throw new Error(interrupted);
      lastExchange = Date.now();
      // A newer measurement may have arrived while this request was in
      // flight. Only its resize reply or a later poll can arm that grid.
      const superseded = pending.some(next => next.action.kind === 'resize');
      const band = consume(bytes, frame => {
        if (!closed && !superseded) onFrame(frame);
      });
      if (closed || (action.kind === 'history') !== Boolean(band)) throw new Error(interrupted);
      item?.resolve(band);
    } catch (error) {
      item?.reject(new Error(interrupted));
      if (!closed) {
        close();
        const message =
          error === 'unavailable'
            ? 'Terminal unavailable. Switch away from this session on the other computer and try again.'
            : error === 'tooLarge'
              ? 'Terminal update too large. Try a smaller window.'
              : error === 'busy'
                ? 'Terminal is busy. Try again.'
                : error === 'invalid'
                  ? 'Invalid terminal size or request.'
                  : interrupted;
        onError(message, error === 'offline' ? 'offline' : 'stopped');
      }
    } finally {
      busy = false;
      if (closed) release();
      else if (pending.length) void pump();
      else timer = setTimeout(pump, 30);
    }
  }

  function enqueue(action: Action) {
    if (closed) return Promise.reject(new Error(interrupted));
    const text =
      action.kind === 'input' ? action.input : action.kind === 'paste' ? action.text : '';
    const size = encoder.encode(text).length;
    if (pending.length >= 64 || queuedBytes + size > maxText) {
      close();
      onError('Too much pending input. Check the terminal before trying again.', 'stopped');
      return Promise.reject(new Error(interrupted));
    }
    queuedBytes += size;
    const result = new Promise<ArrayBuffer | undefined>((resolve, reject) => {
      pending.push({ action, added: performance.now(), resolve, reject });
    });
    void pump();
    return result.finally(() => {
      queuedBytes -= size;
    });
  }

  void pump();
  return {
    async input(input) {
      if (input) await enqueue({ kind: 'input', input });
    },
    async paste(text) {
      if (text) await enqueue({ kind: 'paste', text });
    },
    async resize(cols, rows) {
      await enqueue({ kind: 'resize', cols, rows });
    },
    async history(startId, count, generation) {
      const band = await enqueue({ kind: 'history', startId, count, generation });
      if (!band) throw new Error(interrupted);
      return band;
    },
    close,
  };
}
