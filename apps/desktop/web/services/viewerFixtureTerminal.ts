import type { PeerTerminalAction } from './peerTerminal';

// A pretend remote terminal for the browser harness's viewer fixture, so the
// phone and tablet terminal can be exercised without a paired computer. It
// speaks the real wire format (terminal/wireDecode.ts is the reference) so the
// production decoder, renderer and input path all run unchanged.
//
// It is a tiny echo shell: typing echoes, Enter answers, Backspace deletes,
// and `tui` switches to a fullscreen screen with mouse reporting on, which
// counts the wheel reports it receives (q leaves). Harness only.

type Rgb = [number, number, number];
interface Cell {
  text: string;
  fg?: Rgb;
  bold?: boolean;
}
type Line = Cell[];

const GREEN: Rgb = [140, 200, 120];
const DIM: Rgb = [150, 145, 138];
const FG: Rgb = [232, 228, 222];
const BG: Rgb = [12, 11, 10];
const encoder = new TextEncoder();
const ESC = String.fromCharCode(27);
// SGR wheel reports: ESC [ < 64;x;yM (up) and 65 (down).
const WHEEL = new RegExp(`${ESC}\\[<(\\d+);\\d+;\\d+[Mm]`, 'g');
// Other escape sequences (arrows, function keys), which the echo shell ignores.
const OTHER_KEYS = new RegExp(`${ESC}\\[[0-9;]*[A-Za-z~]|${ESC}O[A-Z]`, 'g');

function plain(text: string, fg?: Rgb, bold = false): Line {
  return Array.from(text, ch => ({ text: ch, fg, bold }));
}

class FakeShell {
  private lines: Line[] = [];
  private input = '';
  private tui = false;
  private wheel = { up: 0, down: 0 };
  generation = 1;
  cols: number;
  rows: number;
  private dirty = true;

  constructor(cols: number, rows: number, title: string) {
    this.cols = cols;
    this.rows = rows;
    this.lines.push(plain(`Connected to ${title} (browser preview)`, DIM));
    for (let i = 1; i <= 60; i++) this.lines.push(plain(`earlier output line ${i}`, DIM));
    this.lines.push(plain('Type, or run `tui` for a fullscreen app.', DIM));
  }

  resize(cols: number, rows: number) {
    this.cols = cols;
    this.rows = rows;
    this.generation++;
    this.dirty = true;
  }

  write(text: string) {
    for (const match of text.matchAll(WHEEL)) {
      if (match[1] === '64') this.wheel.up++;
      if (match[1] === '65') this.wheel.down++;
    }
    const keys = text.replace(WHEEL, '');
    if (this.tui) {
      if (keys.includes('q')) this.tui = false;
      this.dirty = true;
      return;
    }
    for (const ch of keys.replace(OTHER_KEYS, '')) {
      if (ch === '\r' || ch === '\n') this.enter();
      else if (ch === '\x7f' || ch === '\b') this.input = this.input.slice(0, -1);
      else if (ch === String.fromCharCode(3)) {
        this.lines.push([...this.prompt(), ...plain(`${this.input}^C`)]);
        this.input = '';
      } else if (ch >= ' ') this.input += ch;
    }
    this.dirty = true;
  }

  private enter() {
    const command = this.input.trim();
    this.lines.push([...this.prompt(), ...plain(this.input)]);
    this.input = '';
    if (command === 'tui') {
      this.tui = true;
      this.wheel = { up: 0, down: 0 };
    } else if (command) this.lines.push(plain(`ran: ${command}`, DIM));
  }

  private prompt(): Line {
    return plain('$ ', GREEN, true);
  }

  // A full frame when anything changed since the last call, else nothing.
  frame(): ArrayBuffer | null {
    if (!this.dirty) return null;
    this.dirty = false;
    return this.tui ? this.encodeTui() : this.encodeShell();
  }

  history(startId: number, count: number, generation: number) {
    const rows = this.all().slice(startId, startId + count);
    return encodeBand(generation, startId, rows, this.cols);
  }

  private all(): Line[] {
    const live = [...this.prompt(), ...plain(this.input)];
    return [...this.lines, live].map(line => line.slice(0, this.cols));
  }

  private encodeShell() {
    const all = this.all();
    const total = Math.max(all.length, this.rows);
    const offset = total - this.rows;
    const viewport = Array.from({ length: this.rows }, (_, i) => all[offset + i] ?? []);
    const cursorRow = all.length - 1 - offset;
    const cursorCol = Math.min(this.cols - 1, all[all.length - 1].length);
    return encodeFrame(this, viewport, {
      total,
      offset,
      cursor: [cursorCol, cursorRow],
      modes: 0,
    });
  }

  private encodeTui() {
    const viewport: Line[] = Array.from({ length: this.rows }, () => []);
    viewport[0] = plain(' FULLSCREEN APP '.padEnd(this.cols), FG, true);
    viewport[2] = plain(`  Wheel up:   ${this.wheel.up}`);
    viewport[3] = plain(`  Wheel down: ${this.wheel.down}`);
    viewport[5] = plain('  Drag to scroll. Press q to leave.', DIM);
    if (this.rows >= 12) {
      viewport[7] = plain('  https://example.com/help');
      viewport[this.rows - 4] = plain('─'.repeat(this.cols));
      viewport[this.rows - 3] = plain('Draft message');
      viewport[this.rows - 2] = plain('─'.repeat(this.cols));
      viewport[this.rows - 1] = plain('  Status');
    }
    // Mouse tracking + alternate screen.
    return encodeFrame(this, viewport, {
      total: this.rows,
      offset: 0,
      cursor: this.rows >= 12 ? [Math.min(13, this.cols - 1), this.rows - 3] : null,
      modes: (1 << 4) | (1 << 5),
    });
  }
}

class Writer {
  private bytes: number[] = [];
  u8(v: number) {
    this.bytes.push(v & 0xff);
  }
  u16(v: number) {
    this.u8(v);
    this.u8(v >> 8);
  }
  u32(v: number) {
    for (let i = 0; i < 4; i++) this.u8(v >>> (8 * i));
  }
  u64(v: number) {
    this.u32(v);
    this.u32(0);
  }
  rgb([r, g, b]: Rgb) {
    this.u8(r);
    this.u8(g);
    this.u8(b);
  }
  text(s: string) {
    const data = encoder.encode(s);
    this.u16(data.length);
    for (const b of data) this.u8(b);
  }
  cells(line: Line) {
    const cells = line.map((cell, col) => ({ cell, col })).filter(({ cell }) => cell.text !== ' ');
    this.u16(cells.length);
    for (const { cell, col } of cells) {
      this.u16(col);
      this.u16(1);
      this.u16(cell.bold ? 1 : 0);
      this.u8(cell.fg ? 1 : 0);
      if (cell.fg) this.rgb(cell.fg);
      this.text(cell.text);
    }
  }
  buffer() {
    return new Uint8Array(this.bytes).buffer;
  }
}

function encodeFrame(
  shell: FakeShell,
  viewport: Line[],
  {
    total,
    offset,
    cursor,
    modes,
  }: { total: number; offset: number; cursor: [number, number] | null; modes: number },
) {
  const w = new Writer();
  w.u8(1);
  w.u32(shell.generation);
  w.u8(2); // full
  w.u16(shell.cols);
  w.u16(shell.rows);
  w.u8(cursor ? 0b111 : 0); // visible, blinking, has position
  w.u8(2); // bar
  if (cursor) {
    w.u16(cursor[0]);
    w.u16(cursor[1]);
  }
  w.u16(modes);
  w.u8(0);
  w.rgb(FG);
  w.rgb(BG);
  w.u8(0);
  w.u32(total);
  w.u32(offset);
  w.u32(offset);
  w.u32(shell.rows);
  w.u8(1);
  w.u64(0);
  w.u32(viewport.length);
  viewport.forEach((line, index) => {
    w.u16(index);
    w.u8(1);
    w.cells(line.slice(0, shell.cols));
  });
  return w.buffer();
}

function encodeBand(generation: number, startId: number, rows: Line[], cols: number) {
  const w = new Writer();
  w.u8(2);
  w.u32(generation);
  w.u64(startId);
  w.u32(rows.length);
  for (const line of rows) w.cells(line.slice(0, cols));
  return w.buffer();
}

type Open = {
  takeControl?: boolean;
  cols: number;
  rows: number;
  frames: { onmessage(frame: ArrayBuffer): void };
};
type History = { start: number; count: number; generation: number };
type Request = { target: { attachment: string; run: { sessionId: string } } } & (
  | Open
  | { action: PeerTerminalAction }
  | History
);

const shells = new Map<string, { shell: FakeShell; frames: Open['frames']; waiting: boolean }>();

export function fakeTerminal(request: Request) {
  const { attachment, run } = request.target;
  if ('frames' in request) {
    if (!request.takeControl && new URLSearchParams(window.location.search).has('terminalInUse')) {
      request.frames.onmessage(Uint8Array.of(1).buffer);
      return;
    }
    shells.set(attachment, {
      shell: new FakeShell(request.cols, request.rows, run.sessionId),
      frames: request.frames,
      waiting: false,
    });
  }
  const viewer = shells.get(attachment);
  if (!viewer) throw 'unavailable';
  const { shell } = viewer;
  if ('start' in request) return shell.history(request.start, request.count, request.generation);
  if ('action' in request) {
    const { action } = request;
    if (action.kind === 'release') {
      shells.delete(attachment);
      return;
    }
    if (action.kind === 'received') viewer.waiting = false;
    if (action.kind === 'resize') shell.resize(action.cols, action.rows);
    if (action.kind === 'input' || action.kind === 'paste') shell.write(action.text);
  }
  // Coalesce changes until the canvas acknowledges the previous push.
  if (viewer.waiting) return;
  const frame = shell.frame();
  if (!frame) return;
  viewer.waiting = true;
  viewer.frames.onmessage(frame);
}
