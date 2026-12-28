import { afterEach, expect, it, vi } from 'vitest';
import type { TerminalController } from '../terminalController';
import { bindPeerInput, KEYBOARD_HIDDEN_EVENT } from './peerInput';

// The real module reads the page's address for its browser fixtures.
vi.mock('../../services/openApi', () => ({ openExternalUrl: vi.fn() }));

afterEach(() => vi.unstubAllGlobals());

function harness() {
  const window = new EventTarget();
  const document: { activeElement: unknown } = { activeElement: null };
  vi.stubGlobal('window', window);
  vi.stubGlobal('document', document);
  const element = () => {
    const target = Object.assign(new EventTarget(), {
      style: {},
      focus: vi.fn(() => {
        document.activeElement = target;
      }),
    });
    return target;
  };
  const canvas = element();
  const input = element();
  const peerInput = bindPeerInput({
    controller: {
      getCanvas: () => canvas,
      setHoverLink: vi.fn(),
    } as unknown as TerminalController,
    canvas: canvas as unknown as HTMLCanvasElement,
    viewport: element() as unknown as HTMLDivElement,
    input: input as unknown as HTMLTextAreaElement,
    agent: 'Claude Code',
    windows: false,
    active: () => undefined,
    fail: vi.fn(),
    notice: vi.fn(),
    onTouchSelection: vi.fn(),
  });
  const hideKeyboard = () => window.dispatchEvent(new Event(KEYBOARD_HIDDEN_EVENT));
  return { canvas, input, document, peerInput, hideKeyboard };
}

it('releases the text field when the keyboard is dismissed, so a drag cannot reopen it', () => {
  const { canvas, input, document, hideKeyboard } = harness();
  input.focus();
  hideKeyboard();
  expect(document.activeElement).toBe(canvas);
});

it('leaves other fields and a closed terminal alone', () => {
  const { canvas, input, document, peerInput, hideKeyboard } = harness();
  const search = {};
  document.activeElement = search;
  hideKeyboard();
  expect(document.activeElement).toBe(search);
  input.focus();
  peerInput.dispose();
  hideKeyboard();
  expect(document.activeElement).toBe(input);
  expect(canvas.focus).not.toHaveBeenCalled();
});
