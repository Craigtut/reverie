import { useLayoutEffect, useRef, useState, type ReactNode } from 'react';
import { openPeerTerminal } from '../../services/peerTerminal';
import { useDevice } from '../../services/device';
import { useTerminalStore, useUiStore } from '../../store';
import { css } from '../../styled-system/css';
import {
  createTerminalController,
  terminalFrameMatchesSurface,
} from '../../terminal/terminalController';
import { decodeRowBand, decodeTerminalFrame } from '../../terminal/wireDecode';
import { MAX_PENDING_TERMINAL_FRAMES } from '../../terminal/frameBacklog';
import { terminalSurfaceForBounds } from '../../terminalScrollback';
import type { TerminalFrame } from '../../terminalTypes';
import { TERMINAL_THEME } from '../../themes/terminalTheme';
import { bindPeerInput } from '../../terminal/interaction/peerInput';
import { primaryComposerButtonClass, secondaryComposerButtonClass } from '../primitives/buttons';
import { Typography } from '../primitives/Typography';
import { terminalScrollSpacerClass, terminalTextInputClass } from './TerminalSurface';

type Target = Parameters<typeof openPeerTerminal>[0];
type Props = {
  target: Target;
  agent: string;
  children: ReactNode;
  attached: boolean;
  onIntent: (change: 'attach' | 'detach' | 'offline') => void;
};

// Replacing the connection or run always creates a fresh canvas and input target.
export function RemoteTerminal({ target, agent, children, attached, onIntent }: Props) {
  const [failure, setFailure] = useState('');
  return (
    <>
      {attached ? (
        <Viewer
          target={target}
          agent={agent}
          onFailure={(message, reason) => {
            setFailure(message);
            onIntent(reason === 'offline' ? 'offline' : 'detach');
          }}
        />
      ) : (
        <>
          {failure && (
            <Typography role="alert" variant="smallBody" tone="warn">
              {failure}
            </Typography>
          )}
          <Typography variant="caption" tone="muted">
            Viewing this terminal on the other computer takes control back.
          </Typography>
        </>
      )}
      <div className={actions}>
        <button
          type="button"
          className={attached ? secondaryComposerButtonClass : primaryComposerButtonClass}
          onClick={() => onIntent(attached ? 'detach' : 'attach')}
        >
          <Typography variant="caption" tone="inherit">
            {attached ? 'Detach' : failure ? 'Retry terminal' : 'Open terminal'}
          </Typography>
        </button>
        {!attached && children}
      </div>
    </>
  );
}

const insetPx = { top: 8, bottom: 8 };
function Viewer({
  target,
  agent,
  onFailure,
}: Pick<Props, 'agent' | 'target'> & {
  onFailure: (message: string, reason: 'offline' | 'stopped') => void;
}) {
  const viewportRef = useRef<HTMLDivElement>(null);
  const spacerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const [ready, setReady] = useState(false);
  const [notice, setNotice] = useState('');
  const { platform } = useDevice();
  // Snapshot the request once. Workspace refreshes must not create another lease.
  const request = useRef({ target, agent, onFailure, platform });
  useLayoutEffect(() => {
    const { target, agent, onFailure, platform } = request.current;
    const viewport = viewportRef.current,
      canvas = canvasRef.current,
      input = inputRef.current;
    if (!viewport || !canvas || !input) return;
    let closed = false,
      armed = false,
      generation = -1;
    let resize = 0;
    let paint = 0,
      timeout = 0;
    let peer: ReturnType<typeof openPeerTerminal> | undefined;
    const pending: TerminalFrame[] = [];
    let fetching = false;
    let refreshHistory = false;
    const measure = () => {
      const measured = terminalSurfaceForBounds(
        viewport.clientWidth,
        viewport.clientHeight,
        useTerminalStore.getState().terminalSurface,
        insetPx,
      );
      const cols = Math.min(measured.cols, 500);
      const rows = Math.min(measured.rows, 250, Math.floor(64000 / cols));
      return { ...measured, cols, rows };
    };
    const controller = createTerminalController({
      surface: measure(),
      insetPx,
      onScrollbackRowCount: () => {},
      onLiveFollow: () => {},
      onMissingLiveRows({ generation: requested, startRow, rowCount, totalRows }) {
        if (closed || resize || !peer || requested !== generation) return false;
        // One band at a time keeps fast scrolling from queuing a stream
        // of stale history reads ahead of keystrokes.
        if (fetching) {
          refreshHistory = true;
          return true;
        }
        fetching = true;
        const start = controller.getOldestId() + startRow;
        const batch = Math.max(1, Math.floor(32000 / controller.getSurface().cols));
        const source = peer;
        async function fetchBand() {
          for (let offset = 0; offset < rowCount; offset += batch) {
            if (closed || generation !== requested) return;
            const bytes = await source.history(
              start + offset,
              Math.min(rowCount - offset, batch),
              requested,
            );
            if (closed || generation !== requested) return;
            const band = decodeRowBand(bytes);
            if (band.generation !== requested || !band.rows.length) return;
            controller.mergeLiveRows(
              { dirty: 'full', cols: controller.getSurface().cols, rows: band.rows },
              band.startId,
              totalRows,
              requested,
            );
          }
        }
        void fetchBand()
          .catch(() => {
            if (!closed && generation === requested)
              setNotice('Some earlier output is unavailable.');
          })
          .finally(() => {
            fetching = false;
            if (!closed && refreshHistory) controller.schedulePaintWindow();
            refreshHistory = false;
          });
        return true;
      },
    });
    controller.attach({ canvas, input, viewport, spacer: spacerRef.current });
    controller.setThemeColors(TERMINAL_THEME[useUiStore.getState().theme]);
    controller.setCurrentSession('peer');
    const unsubscribe = useUiStore.subscribe((state, previous) => {
      if (state.theme !== previous.theme) controller.setThemeColors(TERMINAL_THEME[state.theme]);
    });

    function close() {
      if (closed) return;
      closed = true;
      armed = false;
      cancelAnimationFrame(paint);
      clearTimeout(resize);
      clearTimeout(timeout);
      peer?.close();
    }
    function fail(message: string, reason: 'offline' | 'stopped' = 'stopped') {
      if (closed) return;
      close();
      onFailure(message || 'The remote terminal is unavailable.', reason);
    }
    function waitForSeed() {
      armed = false;
      generation = -1;
      setReady(false);
      pending.length = 0;
      clearTimeout(timeout);
      timeout = window.setTimeout(
        () => fail('The remote terminal did not send a matching screen.'),
        15000,
      );
    }
    function flush() {
      cancelAnimationFrame(paint);
      paint = 0;
      if (closed || !pending.length) return;
      try {
        controller.setLiveGeneration(generation, 'peer', true);
        controller.ingestFrames('peer', pending.splice(0), true);
        if (!armed) {
          armed = true;
          clearTimeout(timeout);
          setReady(true);
          controller.focusCanvas();
        }
      } catch {
        fail('Could not display the remote terminal.');
      }
    }
    function receive(bytes: ArrayBuffer) {
      if (closed || resize) return;
      try {
        const decoded = decodeTerminalFrame(bytes);
        const { frame } = decoded;
        if (decoded.generation < generation) return;
        if (
          !frame.cols ||
          !frame.scrollback?.viewportRows ||
          !terminalFrameMatchesSurface(frame, controller.getSurface())
        ) {
          if (armed) fail('The terminal size changed on the other computer.');
          return;
        }
        if (decoded.dirty === 'full') {
          generation = decoded.generation;
          pending.length = 0;
        } else if (decoded.generation !== generation || (!armed && !pending.length)) {
          if (armed) fail('Lost sync with the remote terminal.');
          return;
        }
        pending.push(frame);
        if (pending.length >= MAX_PENDING_TERMINAL_FRAMES) flush();
        else if (!paint) paint = requestAnimationFrame(flush);
      } catch {
        fail('Could not read the remote terminal screen.');
      }
    }

    const unbind = bindPeerInput({
      controller,
      viewport,
      canvas,
      input,
      agent,
      windows: platform === 'windows',
      active: () => (armed ? peer : undefined),
      fail,
      notice: setNotice,
    });
    const observer = new ResizeObserver(() => {
      if (closed || !viewport.clientWidth || !viewport.clientHeight) return;
      const next = measure();
      if (!peer) {
        controller.setSurface(next);
        waitForSeed();
        try {
          peer = openPeerTerminal(target, next.cols, next.rows, receive, fail);
          if (closed) peer.close();
        } catch {
          fail('Could not attach to the remote terminal.');
        }
        return;
      }
      const current = controller.getSurface();
      if (current.cols === next.cols && current.rows === next.rows) return;
      waitForSeed();
      controller.setSurface(next);
      clearTimeout(resize);
      resize = window.setTimeout(() => {
        resize = 0;
        if (!closed)
          void peer
            ?.resize(next.cols, next.rows)
            .catch(() => fail('Could not resize the remote terminal.'));
      }, 90);
    });
    observer.observe(viewport);
    return () => {
      close();
      observer.disconnect();
      unbind();
      unsubscribe();
      controller.attach({ canvas: null, viewport: null, spacer: null, input: null });
    };
  }, []);
  return (
    <div data-remote-terminal="" className={container}>
      <div
        ref={viewportRef}
        className={viewportClass}
        role="application"
        aria-label="Remote terminal"
      >
        <div ref={spacerRef} className={terminalScrollSpacerClass} data-content-ready={ready}>
          <canvas className="terminal-canvas" ref={canvasRef} />
          <textarea
            ref={inputRef}
            className={terminalTextInputClass}
            aria-label="Remote terminal input"
            autoCapitalize="off"
            autoCorrect="off"
            autoComplete="off"
            spellCheck={false}
            rows={1}
          />
        </div>
      </div>
      {(!ready || notice) && (
        <Typography className={overlay} variant="caption" tone="muted" role="status">
          {ready ? notice : 'Waiting for the remote screen…'}
        </Typography>
      )}
    </div>
  );
}
const actions = css({ display: 'flex', gap: '8px', alignItems: 'center' });
const container = css({ position: 'relative', minWidth: 0 });
const viewportClass = css({
  height: 'max(220px, calc(100vh - 250px))',
  position: 'relative',
  overflow: 'auto',
  overscrollBehavior: 'contain',
  borderRadius: '12px',
  background: 'var(--terminal-bg)',
});
const overlay = css({
  position: 'absolute',
  top: '8px',
  left: '50%',
  transform: 'translateX(-50%)',
  background: 'var(--surface-2)',
  padding: '6px 10px',
  borderRadius: '10px',
  pointerEvents: 'none',
});
