import { usePeerViewed } from '../../hooks/usePeerState';
import { useLayoutEffect, useRef, useState } from 'react';
import type { TouchSelection } from '../../terminal/interaction/touchInteraction';
import type { PeerInput } from '../../terminal/interaction/peerInput';
import { openPeerTerminal, type TerminalFailure } from '../../services/peerTerminal';
import { useDevice } from '../../services/device';
import { useTerminalStore, useUiStore } from '../../store';
import { css } from '../../styled-system/css';
import {
  createTerminalController,
  type TerminalController,
  terminalFrameMatchesSurface,
} from '../../terminal/terminalController';
import { decodeRowBand, decodeTerminalFrame } from '../../terminal/wireDecode';
import { MAX_PENDING_TERMINAL_FRAMES } from '../../terminal/frameBacklog';
import {
  DOCKED_INSET_PX,
  terminalSurfaceForBounds,
  type TerminalScrollMetrics,
} from '../../terminalScrollback';
import type { TerminalFrame } from '../../terminalTypes';
import { TERMINAL_THEME } from '../../themes/terminalTheme';
import { bindPeerInput } from '../../terminal/interaction/peerInput';
import { Typography } from '../primitives/Typography';
import { SessionLaunchCard } from './SessionLaunchOverlay';
import { SelectionHandles } from './SelectionHandles';
import { TerminalKeyBar } from './TerminalKeyBar';
import { PeerDictation } from '../../terminal/peerDictation';
import { SessionMicrophone } from './SessionMicrophone';
import { TerminalPanel } from './TerminalSurface';

type Target = Parameters<typeof openPeerTerminal>[0];
type Props = {
  target: Target;
  agent: string;
  // The session's chrome sits above the terminal (a phone), not floating over it.
  docked?: boolean;
  onFailure: (message: string, reason: 'offline' | 'stopped') => void;
};

// The parent keys this by run and connection. A takeover belongs only to
// the fresh canvas opened by the button, never to a reconnect or a new run.
export function RemoteTerminal(props: Props) {
  const [access, setAccess] = useState<
    'open' | 'takeControl' | { title: string; released: boolean }
  >('open');
  if (typeof access !== 'string') {
    return (
      <SessionLaunchCard
        title={access.title}
        detail={
          access.released
            ? 'Take control to continue here. Check the screen before repeating input.'
            : 'Taking control moves the live view here and resizes the terminal to fit.'
        }
        label="Take control"
        disabled={false}
        onLaunch={() => setAccess('takeControl')}
      />
    );
  }
  return (
    <RemoteCanvas
      {...props}
      takeControl={access === 'takeControl'}
      onFailure={(message, reason) => {
        if (reason === 'inUse' || reason === 'released') {
          setAccess({ title: message, released: reason === 'released' });
        } else props.onFailure(message, reason);
      }}
    />
  );
}

function RemoteCanvas({
  target,
  agent,
  docked = false,
  takeControl,
  onFailure,
}: Omit<Props, 'onFailure'> & {
  takeControl: boolean;
  onFailure: (message: string, reason: TerminalFailure) => void;
}) {
  const controllerRef = useRef<TerminalController | null>(null);
  const [metrics, setMetrics] = useState<TerminalScrollMetrics | null>(null);
  const [following, setFollowing] = useState(true);
  const [fullscreen, setFullscreen] = useState(false);
  const failRef = useRef(onFailure);
  useLayoutEffect(() => {
    failRef.current = onFailure;
  }, [onFailure]);
  const viewportRef = useRef<HTMLDivElement>(null);
  const spacerRef = useRef<HTMLDivElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const inputRef = useRef<HTMLTextAreaElement>(null);
  const [inputBinding, setInputBinding] = useState<PeerDictation | null>(null);
  const ready = Boolean(inputBinding);
  usePeerViewed(target, ready);
  const [notice, setNotice] = useState('');
  const { platform, touch } = useDevice();
  const inputApi = useRef<PeerInput | null>(null);
  const [selection, setSelection] = useState<TouchSelection | null>(null);
  const [ctrl, setCtrl] = useState(false);
  const [keyboardOpen, setKeyboardOpen] = useState(false);
  // Snapshot the request once. Workspace refreshes must not create another lease.
  const request = useRef({ target, agent, platform, docked, takeControl, touch });
  useLayoutEffect(() => {
    const { target, agent, platform, docked, takeControl, touch } = request.current;
    const inset = docked ? DOCKED_INSET_PX : undefined;
    const viewport = viewportRef.current,
      canvas = canvasRef.current,
      input = inputRef.current;
    if (!viewport || !canvas || !input) return;
    let closed = false,
      armed = false,
      generation = -1;
    const initialFocus = document.activeElement;
    let firstScreen = true;
    let fullscreenApp = false;
    let modeTimer = 0;
    let resize = 0;
    let paint = 0,
      timeout = 0;
    let dictation: PeerDictation | undefined;
    let peer: ReturnType<typeof openPeerTerminal> | undefined;
    const pending: TerminalFrame[] = [];
    let fetching = false;
    let refreshHistory = false;
    let waitingForPaint = false;
    const measure = () => {
      const surface = { ...useTerminalStore.getState().terminalSurface, fullscreenApp };
      const measured = terminalSurfaceForBounds(
        viewport.clientWidth,
        viewport.clientHeight,
        surface,
        inset,
      );
      const cols = Math.min(measured.cols, 500);
      const rows = Math.min(measured.rows, 250, Math.floor(64000 / cols));
      return { ...measured, cols, rows };
    };
    const controller = createTerminalController({
      surface: measure(),
      insetPx: inset,
      onScrollbackRowCount: () => {},
      onLiveFollow: setFollowing,
      onScrollMetrics: setMetrics,
      onPaintSample() {
        if (!waitingForPaint) return;
        waitingForPaint = false;
        const painted = generation;
        // Renderer creation may finish asynchronously. Let ingestion unwind
        // before telling the owner this grid can receive input.
        queueMicrotask(() => {
          if (!closed && painted === generation) finishFrame();
        });
      },
      onMissingLiveRows({ generation: requested, startRow, rowCount, totalRows }) {
        if (closed || !peer || requested !== generation) return false;
        // One band at a time keeps fast scrolling from queuing a stream
        // of stale history reads ahead of keystrokes.
        if (fetching || !armed) {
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
    function contextLost() {
      fail('The terminal display was interrupted. Reopen the session to continue.');
    }
    canvas.addEventListener('webglcontextlost', contextLost);
    controllerRef.current = controller;
    controller.attach({ canvas, input, viewport, spacer: spacerRef.current });
    controller.setThemeColors(TERMINAL_THEME[useUiStore.getState().theme]);
    controller.setCurrentSession('peer');
    const unsubscribe = useUiStore.subscribe((state, previous) => {
      if (state.theme !== previous.theme) controller.setThemeColors(TERMINAL_THEME[state.theme]);
    });

    function close() {
      if (closed) return;
      closed = true;
      dictation?.close();
      armed = false;
      cancelAnimationFrame(paint);
      clearTimeout(resize);
      clearTimeout(modeTimer);
      clearTimeout(timeout);
      peer?.close();
    }
    function fail(message: string, reason: TerminalFailure = 'stopped') {
      if (closed) return;
      close();
      failRef.current(message || 'The remote terminal is unavailable.', reason);
    }
    function waitForSeed(localResize = false) {
      peerInput.touch?.clear();
      armed = false;
      generation = -1;
      if (localResize) {
        dictation?.resizing();
      } else {
        dictation?.close();
        dictation = undefined;
        setInputBinding(null);
      }
      if (pending.length) peer?.received(null);
      pending.length = 0;
      waitingForPaint = false;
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
        const requirePaint = !armed;
        // A scroll during resize can remount the old grid. Its renderer can
        // require history that the owner only sends after this first paint.
        if (requirePaint && !firstScreen) controller.resetRenderer('remote_resize');
        waitingForPaint = requirePaint;
        if (
          Boolean(pending.at(-1)?.modes?.alternateScreen) !==
          Boolean(controller.getLastFrameModes()?.alternateScreen)
        )
          peerInput.touch?.clear();
        controller.ingestFrames('peer', pending.splice(0), true);
        if (!requirePaint) finishFrame();
      } catch {
        fail('Could not display the remote terminal.');
      }
    }
    function finishFrame() {
      try {
        peer?.received(generation);
        if (!armed) {
          armed = true;
          clearTimeout(timeout);
          if (dictation) {
            dictation.painted();
          } else {
            const source = peer;
            dictation = new PeerDictation(async text => {
              if (closed || !armed || !source || source !== peer)
                throw new Error('Terminal control changed.');
              controller.clearSelection();
              controller.setLiveFollow(true);
              controller.scrollToTail();
              if (!touch) controller.focusCanvas();
              await source.paste(text);
            });
            setInputBinding(dictation);
          }
          fitViewport();
          if (refreshHistory && !fetching) {
            refreshHistory = false;
            controller.schedulePaintWindow();
          }
          if (firstScreen) {
            firstScreen = false;
            if (document.activeElement === initialFocus || document.activeElement === document.body)
              peerInput.focus();
          }
        }
        // A CLI can briefly show its inline startup screen before switching
        // modes. Wait for the mode to settle before resizing the owner.
        const alternate = Boolean(controller.getLastFrameModes()?.alternateScreen);
        if (alternate === fullscreenApp) {
          clearTimeout(modeTimer);
          modeTimer = 0;
        } else if (!modeTimer) {
          modeTimer = window.setTimeout(() => {
            modeTimer = 0;
            if (closed || !armed) return;
            fullscreenApp = alternate;
            setFullscreen(alternate);
            fitViewport();
          }, 750);
        }
      } catch {
        fail('Could not display the remote terminal.');
      }
    }
    function receive(bytes: ArrayBuffer) {
      if (closed) return;
      try {
        const decoded = decodeTerminalFrame(bytes);
        const { frame } = decoded;
        if (decoded.generation < generation) return peer?.received(null);
        if (
          !frame.cols ||
          !frame.scrollback?.viewportRows ||
          !terminalFrameMatchesSurface(frame, controller.getSurface())
        ) {
          if (armed) fail('The terminal size changed on the other computer.');
          else peer?.received(null);
          return;
        }
        if (decoded.dirty === 'full') {
          if (armed && decoded.generation !== generation) waitForSeed();
          generation = decoded.generation;
          pending.length = 0;
        } else if (decoded.generation !== generation || (!armed && !pending.length)) {
          if (armed) fail('Lost sync with the remote terminal.');
          else peer?.received(null);
          return;
        }
        pending.push(frame);
        if (pending.length >= MAX_PENDING_TERMINAL_FRAMES) flush();
        else if (!paint) paint = requestAnimationFrame(flush);
      } catch {
        fail('Could not read the remote terminal screen.');
      }
    }

    const peerInput = bindPeerInput({
      controller,
      viewport,
      canvas,
      input,
      agent,
      windows: platform === 'windows',
      active: () => (armed ? peer : undefined),
      fail,
      notice: setNotice,
      onCtrl: setCtrl,
      onTouchSelection: touch ? setSelection : undefined,
    });
    inputApi.current = peerInput;
    // Whether the soft keyboard is up follows the input's focus.
    const focused = () => setKeyboardOpen(document.activeElement === input);
    input.addEventListener('focus', focused);
    input.addEventListener('blur', focused);
    const fitViewport = () => {
      if (closed || !viewport.clientWidth || !viewport.clientHeight) return;
      const next = measure();
      if (!peer) {
        controller.setSurface(next);
        waitForSeed();
        try {
          peer = openPeerTerminal(target, next.cols, next.rows, receive, fail, takeControl);
          if (closed) peer.close();
        } catch {
          fail('Could not attach to the remote terminal.');
        }
        return;
      }
      // A pushed resize must follow the acknowledgement of the prior grid.
      // Remeasure when it lands to coalesce changes while the seed is in flight.
      if (!armed) return;
      // Until the new grid is sent, the current lease and its screen are
      // still valid. A resize that settles back to this grid needs no round trip.
      clearTimeout(resize);
      const current = controller.getSurface();
      if (current.cols === next.cols && current.rows === next.rows) {
        if (
          current.cellWidth !== next.cellWidth ||
          current.cellHeight !== next.cellHeight ||
          current.fontSize !== next.fontSize ||
          current.baseline !== next.baseline ||
          current.fullscreenApp !== next.fullscreenApp
        ) {
          controller.setSurface(next);
          controller.paintCurrent('peer');
        }
        return;
      }
      resize = window.setTimeout(() => {
        if (closed || !peer) return;
        waitForSeed(true);
        controller.setSurface(next);
        void peer
          .resize(next.cols, next.rows)
          .catch(() => fail('Could not resize the remote terminal.'));
      }, 90);
    };
    const observer = new ResizeObserver(fitViewport);
    observer.observe(viewport);
    const unsubscribeSurface = useTerminalStore.subscribe((state, previous) => {
      if (state.terminalSurface !== previous.terminalSurface) fitViewport();
    });
    return () => {
      close();
      canvas.removeEventListener('webglcontextlost', contextLost);
      controllerRef.current = null;
      observer.disconnect();
      unsubscribeSurface();
      peerInput.dispose();
      inputApi.current = null;
      input.removeEventListener('focus', focused);
      input.removeEventListener('blur', focused);
      unsubscribe();
      controller.attach({ canvas: null, viewport: null, spacer: null, input: null });
      // A pending frame or history read can retain this lease after unmount.
      // Drop the screen and scrollback before waiting for its reply.
      pending.length = 0;
      controller.dropSession('peer');
      controller.clear();
      canvas.width = 0;
      input.value = '';
    };
  }, []);

  function followLiveTerminalOutput() {
    const controller = controllerRef.current;
    if (!controller || !ready) return;
    controller.setLiveFollow(true);
    controller.scrollToTail();
    inputApi.current?.focus();
  }

  function scrollToFraction(fraction: number) {
    const controller = controllerRef.current;
    if (!controller || !ready || !metrics?.scrollable) return;
    const row = Math.max(0, Math.round(fraction * metrics.totalRows));
    if (row >= metrics.totalRows - metrics.viewportRows) {
      followLiveTerminalOutput();
    } else if (row !== metrics.offsetRows) {
      controller.setLiveFollow(false);
      controller.scrollBufferedToRow(row);
    }
  }

  const microphone = inputBinding && (
    <SessionMicrophone binding={inputBinding} paste={inputBinding.paste} />
  );
  const panel = (
    <TerminalPanel
      remote
      microphone={microphone}
      docked={docked}
      sessionId={target.sessionId}
      terminalId={target.terminalId}
      terminal={{
        attachViewport: viewportRef,
        terminalScrollSpacerRef: spacerRef,
        canvasRef,
        terminalTextInputRef: inputRef,
        scrollbar: { metrics, scrollToFraction },
        followLiveTerminalOutput,
      }}
      fullscreenApp={fullscreen}
      terminalLiveFollow={following}
      contentReady={ready}
    >
      {selection && (
        <SelectionHandles
          selection={selection}
          move={(side, point) => inputApi.current?.touch?.moveHandle(side, point)}
        />
      )}
      {(!ready || notice) && (
        <Typography className={overlay} variant="caption" tone="muted" role="status">
          {ready ? notice : 'Waiting for the remote screen…'}
        </Typography>
      )}
    </TerminalPanel>
  );
  if (!touch) return panel;
  return (
    <div className={touchColumn}>
      {panel}
      <TerminalKeyBar
        selection={selection}
        onSelectionAction={action => void inputApi.current?.touch?.action(action)}
        ctrl={ctrl}
        keyboardOpen={keyboardOpen}
        onKey={key => inputApi.current?.pressKey(key)}
        onCtrl={() => inputApi.current?.holdCtrl(!ctrl)}
        onKeyboard={() => {
          if (keyboardOpen) canvasRef.current?.focus({ preventScroll: true });
          else controllerRef.current?.focusCanvas();
        }}
      />
    </div>
  );
}

// On touch the key bar sits under the terminal, which shrinks to make room.
const touchColumn = css({
  flex: 1,
  minHeight: 0,
  display: 'flex',
  flexDirection: 'column',
  '& > :first-child': { flex: 1, minHeight: 0 },
});

const overlay = css({
  position: 'absolute',
  top: 'calc(var(--reverie-shell-pad) + 54px)',
  zIndex: 4,
  left: '50%',
  transform: 'translateX(-50%)',
  background: 'var(--surface-2)',
  padding: '6px 10px',
  borderRadius: '10px',
  pointerEvents: 'none',
});
