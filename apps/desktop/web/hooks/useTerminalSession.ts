import {
  useCallback,
  useEffect,
  useRef,
  useState,
  type ClipboardEvent,
  type CompositionEvent,
  type FormEvent,
  type KeyboardEvent,
  type MouseEvent,
  type UIEvent,
  type WheelEvent,
} from 'react';

import { useDevice } from '../services/device';
import { useTerminalRecovery } from './useTerminalRecovery';
import { listen, type UnlistenFn } from '../services/runtime';
import {
  readClipboardImage,
  readTerminalRows,
  recordRenderMetrics,
  recordTerminalDiagnostics,
  pasteTerminalText,
  resizeTerminal,
  savePastedImage,
  setTerminalFrontendActive,
  setTerminalTheme,
  startSession,
  writeTerminalInput,
} from '../services/terminalApi';
import {
  deriveActiveTerminalClaim,
  getUserHome,
  errorMessage,
  formatDroppedPaths,
  shortId,
  terminalInputForKey,
  terminalInputForKeyUp,
  terminalWheelDeltaPixels,
  wheelRowsPerReport,
} from '../domain';
import type {
  AgentKind,
  CreateSessionRecordRequest,
  RenderMetrics,
  ShellSession,
  StartSessionRequest,
  SessionTerminalBinding,
  TerminalExitPayload,
  TerminalFailedPayload,
  TerminalStreamStartedPayload,
} from '../domain';
import type { TerminalFrame } from '../terminalTypes';
import {
  decodeRowBand,
  decodeTerminalFrame,
  type DecodedTerminalFrame,
} from '../terminal/wireDecode';
import type { TerminalBridgeFramePayload } from '../services/terminalBridge';
import { createSession } from '../services/shellApi';
import {
  SCROLL_FOLLOW_EPSILON_PX,
  terminalSurfaceForBounds,
  terminalSurfaceForFontSize,
} from '../terminalScrollback';
import { DEFAULT_TERMINAL_FONT_SIZE } from '../terminal/terminalMetrics';
import {
  useNavigationStore,
  useOverlayStore,
  useShellStore,
  useTerminalStore,
  useUiStore,
} from '../store';
import { TERMINAL_THEME } from '../themes/terminalTheme';
import { CRT_GLASS_PRESET } from '../terminalCrt';
import {
  openExternalUrl,
  resolveTerminalDocument,
  openTerminalDocument,
} from '../services/openApi';
import { createDocumentGestures } from '../terminal/interaction/documentGestures';
import {
  createTerminalController,
  terminalFrameMatchesSurface,
  type TerminalController,
  type TerminalHistoryRowsRequest,
  type TimedTerminalControllerTraceEvent,
} from '../terminal/terminalController';
import type { TerminalPaintSample, TerminalRow } from '../terminalTypes';
import {
  createTerminalFrameBatchAggregate,
  recordTerminalFrameBatch,
  terminalFrameBatchRenderMetrics,
} from '../terminal/frameCoalescing';
import { createTerminalMetricSamples, type TerminalMetricSamples } from '../terminal/metricSamples';
import { terminalFrameBacklogAction } from '../terminal/frameBacklog';
import {
  buildActionContext,
  buildMenuItems,
  createTerminalInteraction,
  encodeSgrWheelEvent,
  registerDefaultInteractions,
  WheelReportAccumulator,
  resolveTopTarget,
  terminalMouseCellFromClientPoint,
  type ActionContextDeps,
  type ContextMenuContext,
  type InteractionProbe,
  type MenuModel,
  type TerminalInteraction,
} from '../terminal/interaction';

// Register the built-in resolvers + actions once, before any menu is built.
registerDefaultInteractions();

interface TerminalRenderAggregate {
  backend?: string;
  paintTimings: TerminalMetricSamples;
  scrollPaintTimings: TerminalMetricSamples;
  paints: number;
  clears: number;
  rowsPainted: number;
  cellsPainted: number;
  glyphsPainted: number;
  blockGlyphsPainted: number;
  drawCalls: number;
  rectDrawCalls: number;
  glyphDrawCalls: number;
  bufferUploads: number;
  bufferUploadBytes: number;
  glyphAtlasHits: number;
  glyphAtlasMisses: number;
  glyphAtlasUploads: number;
  glyphAtlasResets: number;
  maxRowsPerPaint: number;
  maxCellsPerPaint: number;
}

const TERMINAL_TRACE_LIMIT = 1_000;
const TERMINAL_BACKEND_RESIZE_FLUSH_MS = 16;
// Settle window for committing a new surface geometry. A view/session transition,
// tab-bar reflow, or window-resize drag reports a different viewport size on every
// animation frame; each committed size that crosses a row/column boundary tears
// down and rebuilds the WebGL renderer and invalidates the scrollback cache (the
// remount flap that paints black). Waiting for the size to hold still collapses a
// storm into one commit. The first measure after the viewport mounts bypasses this
// so initial paint stays instant.
const SURFACE_RESIZE_SETTLE_MS = 80;
// For a short grace after the surface viewport mounts, the app is still settling
// its own layout (side panels sizing, the workspace snapshot + font loading), so
// the viewport reports several different sizes spread further apart than
// SURFACE_RESIZE_SETTLE_MS. Each committed size bumps the backend generation (a
// SIGWINCH to the CLI plus a fresh seed frame) and remounts the WebGL renderer:
// the startup resize storm seen in the diagnostics (6+ generations and a renderer
// mount/dispose flap in the first ~2s). During the grace, use a longer settle so
// that churn coalesces into one commit; the normal settle resumes afterward so
// later user-driven resizes stay responsive. The first measure still applies
// immediately (no default-size flash).
const SURFACE_STARTUP_SETTLE_MS = 200;
const SURFACE_STARTUP_GRACE_MS = 1_200;
// How long the active terminal must hold a new screen mode (alternate or not)
// before the grid refits for it. Long enough to ride out a CLI's inline startup
// frame before it enters the alternate screen.
const SCREEN_MODE_SETTLE_MS = 750;
const TERMINAL_DIAGNOSTIC_FLUSH_MS = 500;
const TERMINAL_DIAGNOSTIC_BATCH_LIMIT = 100;
const TERMINAL_SLOW_PAINT_MS = 24;

interface TerminalDebugApi {
  trace: () => TimedTerminalControllerTraceEvent[];
  clear: () => void;
  summary: () => Record<string, unknown>;
  visibleRows: () => Array<{ index: number; text: string }>;
}

function terminalInputArmedForActiveId(
  bindings: Record<string, SessionTerminalBinding>,
  activeTerminalId: string | null,
): boolean {
  if (!activeTerminalId) return false;
  return Object.values(bindings).some(
    binding => binding.terminalId === activeTerminalId && binding.inputArmed,
  );
}

function createTerminalRenderAggregate(): TerminalRenderAggregate {
  return {
    paintTimings: createTerminalMetricSamples(),
    scrollPaintTimings: createTerminalMetricSamples(),
    paints: 0,
    clears: 0,
    rowsPainted: 0,
    cellsPainted: 0,
    glyphsPainted: 0,
    blockGlyphsPainted: 0,
    drawCalls: 0,
    rectDrawCalls: 0,
    glyphDrawCalls: 0,
    bufferUploads: 0,
    bufferUploadBytes: 0,
    glyphAtlasHits: 0,
    glyphAtlasMisses: 0,
    glyphAtlasUploads: 0,
    glyphAtlasResets: 0,
    maxRowsPerPaint: 0,
    maxCellsPerPaint: 0,
  };
}

function recordTerminalPaintSample(
  aggregate: TerminalRenderAggregate,
  sample: TerminalPaintSample,
) {
  aggregate.backend = sample.backend ?? aggregate.backend;
  aggregate.paintTimings.record(sample.elapsedMs);
  if (sample.reason === 'scroll') aggregate.scrollPaintTimings.record(sample.elapsedMs);

  const stats = sample.rendererStats;
  aggregate.paints += stats?.paints ?? 1;
  aggregate.clears += stats?.clears ?? 0;
  aggregate.rowsPainted += stats?.rowsPainted ?? sample.rowsPainted;
  aggregate.cellsPainted += stats?.cellsPainted ?? sample.cellsPainted;
  aggregate.glyphsPainted += stats?.glyphsPainted ?? 0;
  aggregate.blockGlyphsPainted += stats?.blockGlyphsPainted ?? 0;
  aggregate.drawCalls += stats?.drawCalls ?? 0;
  aggregate.rectDrawCalls += stats?.rectDrawCalls ?? 0;
  aggregate.glyphDrawCalls += stats?.glyphDrawCalls ?? 0;
  aggregate.bufferUploads += stats?.bufferUploads ?? 0;
  aggregate.bufferUploadBytes += stats?.bufferUploadBytes ?? 0;
  aggregate.glyphAtlasHits += stats?.glyphAtlasHits ?? 0;
  aggregate.glyphAtlasMisses += stats?.glyphAtlasMisses ?? 0;
  aggregate.glyphAtlasUploads += stats?.glyphAtlasUploads ?? 0;
  aggregate.glyphAtlasResets += stats?.glyphAtlasResets ?? 0;
  aggregate.maxRowsPerPaint = Math.max(
    aggregate.maxRowsPerPaint,
    stats?.maxRowsPerPaint ?? sample.rowsPainted,
  );
  aggregate.maxCellsPerPaint = Math.max(
    aggregate.maxCellsPerPaint,
    stats?.maxCellsPerPaint ?? sample.cellsPainted,
  );
}

function terminalRenderMetrics(aggregate: TerminalRenderAggregate): Partial<RenderMetrics> {
  const paint = aggregate.paintTimings.summary();
  const scrollPaint = aggregate.scrollPaintTimings.summary();
  return {
    rendererBackend: aggregate.backend,
    paintSamples: paint.count,
    scrollPaintSamples: scrollPaint.count,
    avgPaintMs: paint.average,
    p95PaintMs: paint.p95,
    maxPaintMs: paint.max,
    avgScrollPaintMs: scrollPaint.average,
    p95ScrollPaintMs: scrollPaint.p95,
    maxScrollPaintMs: scrollPaint.max,
    rendererPaints: aggregate.paints,
    rendererClears: aggregate.clears,
    rendererRowsPainted: aggregate.rowsPainted,
    rendererCellsPainted: aggregate.cellsPainted,
    rendererGlyphsPainted: aggregate.glyphsPainted,
    rendererBlockGlyphsPainted: aggregate.blockGlyphsPainted,
    rendererDrawCalls: aggregate.drawCalls,
    rendererRectDrawCalls: aggregate.rectDrawCalls,
    rendererGlyphDrawCalls: aggregate.glyphDrawCalls,
    rendererBufferUploads: aggregate.bufferUploads,
    rendererBufferUploadBytes: aggregate.bufferUploadBytes,
    glyphAtlasHits: aggregate.glyphAtlasHits,
    glyphAtlasMisses: aggregate.glyphAtlasMisses,
    glyphAtlasUploads: aggregate.glyphAtlasUploads,
    glyphAtlasResets: aggregate.glyphAtlasResets,
    maxRowsPerPaint: aggregate.maxRowsPerPaint,
    maxCellsPerPaint: aggregate.maxCellsPerPaint,
  };
}

function terminalTraceMetrics(
  trace: readonly TimedTerminalControllerTraceEvent[],
): Partial<RenderMetrics> {
  let rendererMounts = 0;
  let rendererMountStarts = 0;
  let rendererDisposes = 0;
  let terminalSurfaceChanges = 0;
  let terminalLiveRowRequests = 0;
  let terminalBufferCacheMisses = 0;
  let terminalLiveBufferCacheMisses = 0;
  let terminalFullPaints = 0;
  let terminalPartialPaints = 0;
  let maxRendererRows = 0;

  for (const event of trace) {
    if (event.kind === 'renderer_mount') {
      if (event.phase === 'start') rendererMountStarts += 1;
      if (event.phase === 'sync' || event.phase === 'async_resolved') rendererMounts += 1;
      maxRendererRows = Math.max(maxRendererRows, event.rendererRows);
    } else if (event.kind === 'renderer_dispose') {
      if (event.hadRenderer || event.pendingRenderer) rendererDisposes += 1;
    } else if (event.kind === 'surface_change') {
      terminalSurfaceChanges += 1;
    } else if (event.kind === 'history_rows_request') {
      terminalLiveRowRequests += 1;
    } else if (event.kind === 'buffer_cache_miss') {
      terminalBufferCacheMisses += 1;
      terminalLiveBufferCacheMisses += 1;
    } else if (event.kind === 'paint') {
      if (event.fullPaint) terminalFullPaints += 1;
      else terminalPartialPaints += 1;
    }
  }

  return {
    terminalTraceEvents: trace.length,
    rendererMounts,
    rendererMountStarts,
    rendererDisposes,
    terminalSurfaceChanges,
    terminalLiveRowRequests,
    terminalBufferCacheMisses,
    terminalLiveBufferCacheMisses,
    terminalFullPaints,
    terminalPartialPaints,
    maxRendererRows,
  };
}

function terminalTraceCounts(trace: readonly TimedTerminalControllerTraceEvent[]) {
  const counts: Record<string, number> = {};
  for (const event of trace) {
    counts[event.kind] = (counts[event.kind] ?? 0) + 1;
    if (event.kind === 'renderer_mount') {
      const key = `renderer_mount:${event.phase}`;
      counts[key] = (counts[key] ?? 0) + 1;
    } else if (event.kind === 'renderer_dispose') {
      const key = `renderer_dispose:${event.reason}`;
      counts[key] = (counts[key] ?? 0) + 1;
    } else if (event.kind === 'history_rows_request') {
      const key = `history_rows_request:${event.source}`;
      counts[key] = (counts[key] ?? 0) + 1;
    } else if (event.kind === 'buffer_cache_miss') {
      const key = `buffer_cache_miss:${event.mode}`;
      counts[key] = (counts[key] ?? 0) + 1;
    }
  }
  return counts;
}

function terminalTraceEventShouldPersist(event: TimedTerminalControllerTraceEvent) {
  if (event.kind === 'buffer_cache_miss') return true;
  if (event.kind === 'renderer_dispose') return event.hadRenderer || event.pendingRenderer;
  if (event.kind === 'renderer_mount') return event.phase !== 'start';
  return event.kind === 'history_rows_request' && event.source === 'miss';
}

function terminalRowDebugText(row: TerminalRow) {
  return row.cells
    .slice()
    .sort((left, right) => left.col - right.col)
    .map(cell => cell.text)
    .join('')
    .trimEnd();
}

function terminalDebugVisibleRows(controller: TerminalController) {
  return (
    controller.getComposite()?.rows.map(row => ({
      index: row.index,
      text: terminalRowDebugText(row),
    })) ?? []
  );
}

// React binding for the terminal island. Owns the imperative TerminalController,
// wires the canvas/viewport DOM, runs the paint/resize effects, subscribes to the
// backend frame stream, exposes the input/scroll handlers, and drives the
// session launch/activate lifecycle. All terminal-coupled state lives in the
// terminalStore; current values are read via getState() inside callbacks so the
// long-lived event listeners never close over stale React state.
export function useTerminalSession(params: {
  selectedSession: ShellSession | null;
  writeLog: (line: string) => void;
  loadWorkspaceShell: () => Promise<unknown>;
  setBusy: (busy: boolean) => void;
  isTauriRuntime: boolean;
}) {
  const { selectedSession, writeLog, loadWorkspaceShell, setBusy, isTauriRuntime } = params;
  const { platform } = useDevice();

  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const terminalTextInputRef = useRef<HTMLTextAreaElement | null>(null);
  const surfaceViewportRef = useRef<HTMLDivElement | null>(null);
  const terminalScrollSpacerRef = useRef<HTMLDivElement | null>(null);
  const terminalTextComposingRef = useRef(false);
  const terminalWheelHandlerRef = useRef<(event: globalThis.WheelEvent) => void>(() => {});
  const terminalWheelListenerRef = useRef<((event: globalThis.WheelEvent) => void) | null>(null);
  // Paces wheel travel into SGR reports for mouse-tracking apps, per terminal.
  const wheelReportsRef = useRef({
    terminalId: null as string | null,
    accumulator: new WheelReportAccumulator(),
  });
  const terminalInputQueuesRef = useRef<Map<string, Promise<void>>>(new Map());
  // In-flight history-range prefetches, keyed by `terminalId:generation:start:count`,
  // so a band that is still round-tripping is never re-requested every paint (the
  // paint loop asks again until the rows land in the mirror). Cleared per key when
  // the fetch settles. Lives in a ref so the long-lived controller callback always
  // sees the current set without re-creating the controller.
  const inFlightRowFetchesRef = useRef<Set<string>>(new Set());

  const lastLiveFollowRef = useRef(true);
  const renderSampleCollectorsRef = useRef(
    new Map<string, (sample: TerminalPaintSample) => void>(),
  );
  const terminalTraceRef = useRef<TimedTerminalControllerTraceEvent[]>([]);
  const terminalEventDebugRef = useRef({
    frameEventsSeen: 0,
    frameEventsMatched: 0,
    frameEventsMismatched: 0,
    lastFrameTerminalId: null as string | null,
    lastMatchedFrameSeq: null as number | null,
    frameBatches: 0,
    activeFrameBatches: 0,
    framePayloadsIngested: 0,
    lastBatchSize: 0,
    lastBatchActive: false,
  });
  const pendingViewportSizeRef = useRef<{ width: number; height: number } | null>(null);
  const surfaceResizeSettleTimerRef = useRef(0);
  const hasMeasuredSurfaceRef = useRef(false);
  // performance.now() when the surface viewport last (re)mounted, or 0. Used to
  // apply the longer SURFACE_STARTUP_SETTLE_MS during the startup grace so the
  // app's initial layout churn collapses into one surface commit instead of a
  // generation-bump + renderer-remount storm. See applyViewportSizeRef below.
  const surfaceMountedAtRef = useRef(0);
  const pendingBackendResizeRef = useRef<{
    terminalId: string;
    cols: number;
    rows: number;
    // An anchor captured at schedule time. A font-size change must capture the
    // scroll anchor before its new cellHeight lands (see applyTerminalFontSize);
    // when absent the flush computes the anchor live, which is correct for plain
    // viewport resizes where the cell metrics do not change. Wrapped so a
    // deliberately-null captured anchor stays distinct from "not captured".
    capturedAnchor?: { anchor: { id: number; col: number } | null };
  } | null>(null);
  const backendResizeTimerRef = useRef(0);
  // Debounces a live screen-mode change before refitting the grid (see
  // noteActiveScreenMode).
  const screenModeTimerRef = useRef(0);
  const terminalDiagnosticEventsRef = useRef<unknown[]>([]);
  const terminalDiagnosticTimerRef = useRef(0);

  // The controller calls this (synchronously, from the paint loop) when scrolling
  // up lands on rows the mirror does not have yet. We kick off an async
  // history-range prefetch and return true so the controller marks the request
  // issued; the rows are merged later via `controller.mergeLiveRows` when the
  // band lands. Dispatched through a ref so the long-lived controller callback
  // always sees the latest closure without re-creating the controller.
  const requestMissingLiveRowsRef = useRef<
    (request: TerminalHistoryRowsRequest) => boolean | undefined
  >(() => false);

  const controllerRef = useRef<TerminalController | null>(null);
  if (controllerRef.current === null) {
    controllerRef.current = createTerminalController({
      // Local and remote views start with the same device-aligned cell.
      surface: useTerminalStore.getState().terminalSurface,
      // Seed the CRT effect from the persisted setting so a workspace with it on
      // mounts warped instead of flashing flat then warping (the effect below
      // keeps it in sync on every change).
      crt: (useShellStore.getState().shell.workspace.crtEnabled ?? false) ? CRT_GLASS_PRESET : null,
      onScrollbackRowCount: count => useTerminalStore.getState().setScrollbackRowCount(count),
      onLiveFollow: live => {
        lastLiveFollowRef.current = live;
        useTerminalStore.getState().setTerminalLiveFollow(live);
      },
      onMissingLiveRows: request => requestMissingLiveRowsRef.current(request),
      // The resize guard carried rows over from the previous screen; ask the
      // backend for a fresh Full frame so a row the CLI cleared on purpose does
      // not stay stale. Background sessions get a Full seed when activated.
      onResizeGuardExpired: sessionId => {
        const store = useTerminalStore.getState();
        const terminalId = store.sessionTerminalBindings[sessionId]?.terminalId;
        if (!terminalId || store.activeTerminalId !== terminalId) return;
        void setTerminalFrontendActive(terminalId, true).catch(() => {});
      },
      onScrollMetrics: metrics => useTerminalStore.getState().setTerminalScroll(metrics),
      onPaintSample: sample => {
        const activeTerminalId = useTerminalStore.getState().activeTerminalId;
        if (!activeTerminalId) return;
        renderSampleCollectorsRef.current.get(activeTerminalId)?.(sample);
        if (sample.elapsedMs >= TERMINAL_SLOW_PAINT_MS) {
          enqueueTerminalDiagnostic({
            kind: 'slow_paint',
            sample,
          });
        }
      },
      onTrace: event => {
        const trace = terminalTraceRef.current;
        trace.push(event);
        if (trace.length > TERMINAL_TRACE_LIMIT) {
          trace.splice(0, trace.length - TERMINAL_TRACE_LIMIT);
        }
        if (typeof window !== 'undefined') {
          (
            window as unknown as {
              __REVERIE_TERMINAL_TRACE__?: TimedTerminalControllerTraceEvent[];
            }
          ).__REVERIE_TERMINAL_TRACE__ = trace;
        }
        if (terminalTraceEventShouldPersist(event)) {
          enqueueTerminalDiagnostic({
            kind: 'trace',
            event,
          });
        }
      },
    });
  }
  const controller = controllerRef.current;

  function enqueueTerminalDiagnostic(payload: unknown) {
    if (!isTauriRuntime || typeof window === 'undefined') return;
    terminalDiagnosticEventsRef.current.push({
      wallTime: new Date().toISOString(),
      timestampMs: performance.now(),
      selectedSessionId: useNavigationStore.getState().selectedSessionId,
      activeTerminalId: useTerminalStore.getState().activeTerminalId,
      payload,
    });
    if (terminalDiagnosticEventsRef.current.length > TERMINAL_DIAGNOSTIC_BATCH_LIMIT * 5) {
      terminalDiagnosticEventsRef.current.splice(
        0,
        terminalDiagnosticEventsRef.current.length - TERMINAL_DIAGNOSTIC_BATCH_LIMIT * 5,
      );
    }
    if (terminalDiagnosticTimerRef.current !== 0) return;
    terminalDiagnosticTimerRef.current = window.setTimeout(
      flushTerminalDiagnostics,
      TERMINAL_DIAGNOSTIC_FLUSH_MS,
    );
  }

  function flushTerminalDiagnostics() {
    terminalDiagnosticTimerRef.current = 0;
    const batch = terminalDiagnosticEventsRef.current.splice(0, TERMINAL_DIAGNOSTIC_BATCH_LIMIT);
    if (batch.length === 0) return;
    void recordTerminalDiagnostics(batch).catch(error => {
      if (import.meta.env?.DEV) {
        console.warn('Terminal diagnostics write failed', error);
      }
    });
    if (terminalDiagnosticEventsRef.current.length > 0 && typeof window !== 'undefined') {
      terminalDiagnosticTimerRef.current = window.setTimeout(
        flushTerminalDiagnostics,
        TERMINAL_DIAGNOSTIC_FLUSH_MS,
      );
    }
  }

  if (typeof window !== 'undefined') {
    const debugApi: TerminalDebugApi = {
      trace: () => terminalTraceRef.current.slice(),
      clear: () => {
        terminalTraceRef.current.length = 0;
        (
          window as unknown as {
            __REVERIE_TERMINAL_TRACE__?: TimedTerminalControllerTraceEvent[];
          }
        ).__REVERIE_TERMINAL_TRACE__ = terminalTraceRef.current;
      },
      summary: () => {
        const visibleRows = terminalDebugVisibleRows(controller);
        const surface = controller.getSurface();
        const terminalStore = useTerminalStore.getState();
        return {
          surface,
          liveFollow: controller.isLiveFollow(),
          startRow: controller.getStartRow(),
          rowCount: controller.getRowCount(),
          visibleRowCount: visibleRows.length,
          firstVisibleRow: visibleRows[0]?.index ?? null,
          lastVisibleRow: visibleRows.at(-1)?.index ?? null,
          traceLength: terminalTraceRef.current.length,
          traceCounts: terminalTraceCounts(terminalTraceRef.current),
          metrics: terminalTraceMetrics(terminalTraceRef.current),
          activeTerminalId: terminalStore.activeTerminalId,
          sessionTerminalBindings: terminalStore.sessionTerminalBindings,
          events: { ...terminalEventDebugRef.current },
        };
      },
      visibleRows: () => terminalDebugVisibleRows(controller),
    };
    (
      window as unknown as {
        __REVERIE_TERMINAL_DEBUG__?: TerminalDebugApi;
        __REVERIE_TERMINAL_TRACE__?: TimedTerminalControllerTraceEvent[];
      }
    ).__REVERIE_TERMINAL_DEBUG__ = debugApi;
    (
      window as unknown as {
        __REVERIE_TERMINAL_TRACE__?: TimedTerminalControllerTraceEvent[];
      }
    ).__REVERIE_TERMINAL_TRACE__ = terminalTraceRef.current;
  }

  // The input island: pointer-driven selection + the right-click menu. It reads
  // paint state from the controller and writes selection ranges back. The
  // contextmenu callback is dispatched through a ref so it always sees the latest
  // services without recreating the (long-lived) interaction controller.
  const contextMenuHandlerRef = useRef<(context: ContextMenuContext) => void>(() => {});
  const [contextMenu, setContextMenu] = useState<MenuModel | null>(null);
  const [documentPreview, setDocumentPreview] = useState<string | null>(null);
  const interactionRef = useRef<TerminalInteraction | null>(null);
  if (interactionRef.current === null) {
    interactionRef.current = createTerminalInteraction({
      port: controller,
      documents: createDocumentGestures({
        controller,
        session: () => {
          const id = useNavigationStore.getState().selectedSessionId;
          return useShellStore.getState().shell.sessions.find(s => s.id === id) ?? null;
        },
        resolve: hit => resolveTerminalDocument(hit.sessionId, hit.target),
        open: openTerminalDocument,
        notice: message => useOverlayStore.getState().pushToast({ message }),
        preview: setDocumentPreview,
        menu: setContextMenu,
      }),
      onContextMenu: context => contextMenuHandlerRef.current(context),
      onActivateLink: href => {
        void openExternalUrl(href).catch(error =>
          writeLog(`Open link failed: ${errorMessage(error)}`),
        );
      },
      sendMouseInput: input => {
        void sendTerminalInput(input);
      },
    });
  }
  const interaction = interactionRef.current;

  const surfaceMode = useNavigationStore(s => s.surfaceMode);
  const creationMode = useNavigationStore(s => s.creationMode);
  const selectedSessionId = selectedSession?.id ?? null;
  // Reactive scroll metrics for the overlay scrollbar (the controller publishes
  // them, deduped, on every paint).
  const terminalScroll = useTerminalStore(s => s.terminalScroll);
  // The displayed session's terminal binding (its live PTY id + input-armed
  // state), tracked reactively so the active-terminal claim effect below re-runs
  // when this session launches, arms, or exits.
  const selectedBinding = useTerminalStore(s =>
    selectedSessionId ? s.sessionTerminalBindings[selectedSessionId] : undefined,
  );

  // Keep the controller pointed at the live DOM elements (they mount/unmount as
  // the terminal surface shows/hides), and bind/unbind the pointer island to the
  // live canvas alongside it.
  useEffect(() => {
    controller.attach({
      canvas: canvasRef.current,
      input: terminalTextInputRef.current,
      viewport: surfaceViewportRef.current,
      spacer: terminalScrollSpacerRef.current,
    });
    if (canvasRef.current) interaction.attach();
    else interaction.detach();
  });

  // Tear the pointer island's listeners off the canvas on unmount. The attach
  // effect above runs every render (and attach() is idempotent), so it never
  // cleans up on its own; without this, unmounting the terminal surface leaks a
  // pointerdown/contextmenu handler bound to the detached canvas.
  useEffect(() => {
    return () => interaction.detach();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- unmount-only; interaction is a stable ref
  }, []);

  // Keep the terminal colors matched to the active shell theme. On mount and on
  // every light/dark switch: repaint the live canvas with the theme's default
  // fg/bg, and push the same colors to the backend so Ghostty's reported
  // defaults and any CLI that queries terminal colors agree with the shell.
  const theme = useUiStore(s => s.theme);
  useEffect(() => {
    const colors = TERMINAL_THEME[theme] ?? TERMINAL_THEME.dark;
    controller.setThemeColors(colors);
    void setTerminalTheme(colors.foreground, colors.background).catch(error =>
      writeLog(`Set terminal theme failed: ${errorMessage(error)}`),
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps -- controller/writeLog are stable refs
  }, [theme]);

  // Re-derive the terminal grid whenever the persisted font size changes (the
  // workspace setting) or the display's device pixel ratio changes. Both shift
  // the device-aligned cell, so the cell, cols/rows, glyph atlas, and backend
  // PTY size must all be recomputed; applyTerminalFontSize does that and
  // live-applies to any open terminal. The font size lives on the workspace
  // snapshot; absent (a fresh or pre-migration workspace) it falls back to the
  // default. The dpr listener uses matchMedia so a monitor move re-measures.
  const terminalFontSize =
    useShellStore(s => s.shell.workspace.terminalFontSize) ?? DEFAULT_TERMINAL_FONT_SIZE;
  useEffect(() => {
    applyTerminalFontSize(terminalFontSize);
    if (typeof window === 'undefined' || typeof window.matchMedia !== 'function') return;
    const currentScale = () => window.matchMedia(`(resolution: ${window.devicePixelRatio}dppx)`);
    let query = currentScale();
    const onChange = () => {
      // Watch the new scale too, so a second monitor move still remeasures.
      query = currentScale();
      query.addEventListener('change', onChange, { once: true });
      applyTerminalFontSize(terminalFontSize);
    };
    query.addEventListener('change', onChange, { once: true });
    return () => query.removeEventListener('change', onChange);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- controller + refs are stable
  }, [terminalFontSize]);

  // Apply the opt-in CRT post-process to the live renderer whenever the persisted
  // setting changes. The controller toggles it in place (and repaints) so it
  // takes effect on the open terminal without a remount.
  const crtEnabled = useShellStore(s => s.shell.workspace.crtEnabled) ?? false;
  useEffect(() => {
    controller.setCrt(crtEnabled ? CRT_GLASS_PRESET : null);
    // eslint-disable-next-line react-hooks/exhaustive-deps -- controller is stable
  }, [crtEnabled]);

  // Switching the displayed session drops any active selection/hover. Without
  // this, a selection made in session A would pin session B's viewport
  // (shouldAutoFollow stays false) and Copy/Send-to-input would read B at A's
  // coordinates. Keyed on the session id only, so a resize repaint never clears.
  // biome-ignore lint/correctness/useExhaustiveDependencies: session id is the trigger.
  useEffect(() => {
    interaction.resetDocuments();
    setContextMenu(null);
    controller.resetInteraction();
    // eslint-disable-next-line react-hooks/exhaustive-deps -- session id is the trigger
  }, [selectedSessionId]);

  // First paint.
  useEffect(() => {
    controller.paintCurrent(useNavigationStore.getState().selectedSessionId);
    writeLog(
      'Ready. Reverie shell is using the floating-panel UI direction; terminal rendering remains an imperative renderer island.',
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps -- mount only
  }, []);

  // biome-ignore lint/correctness/useExhaustiveDependencies: controller helpers are stable across this hook lifetime.
  useEffect(() => {
    if (surfaceMode !== 'terminal' || creationMode || !selectedSessionId) {
      controller.resetRenderer('terminal_inactive');
      return;
    }
    requestAnimationFrame(() => {
      const sessionId = useNavigationStore.getState().selectedSessionId;
      controller.paintCurrent(sessionId);
      if (sessionId) {
        const binding = useTerminalStore.getState().sessionTerminalBindings[sessionId];
        if (binding) ensureBackendTerminalSurface(binding.terminalId);
        markSessionTerminalContentReadyIfPainted(sessionId);
      }
      controller.focusCanvas();
    });
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [creationMode, selectedSessionId, surfaceMode]);

  // Single source of truth for the terminal "paint + input" claim. activeTerminalId
  // is a singleton (one canvas, one controller): it must always point at the
  // displayed session's terminal and at nothing when no session is displayed.
  // Deriving it from the displayed session here, instead of leaving each
  // navigation/launch/teardown path to maintain it by hand, is what guarantees the
  // claim is RELEASED when you leave a live session for a dashboard. Without this,
  // the session you walked away from kept holding the claim, so its frame stream
  // ingested as the active paint target against an unmounted canvas: a perpetual
  // history-row fetch storm (see terminal-diagnostics) that also left the view
  // black on return. activateSession/launchSession still set the same value a beat
  // earlier for an instant switch; this effect is the authority that adds the
  // missing release and repairs any drift between the claim and what is displayed.
  const claimSyncedTerminalIdRef = useRef<string | null>(null);
  useEffect(() => {
    const claim = deriveActiveTerminalClaim({
      surfaceMode,
      creationMode,
      selectedSessionId,
      binding: selectedBinding,
    });
    const store = useTerminalStore.getState();
    if (store.activeTerminalId !== claim.terminalId) {
      store.setActiveTerminalId(claim.terminalId);
    }
    if (store.terminalInputArmed !== claim.inputArmed) {
      store.setTerminalInputArmed(claim.inputArmed);
    }
    // Refresh the backend's foreground-terminal priority only when the claimed
    // terminal itself changes, not on every input-armed toggle.
    if (claimSyncedTerminalIdRef.current !== claim.terminalId) {
      claimSyncedTerminalIdRef.current = claim.terminalId;
      syncTerminalFrontendActivity(claim.terminalId);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps -- syncTerminalFrontendActivity is a stable closure over refs
  }, [
    surfaceMode,
    creationMode,
    selectedSessionId,
    selectedBinding?.terminalId,
    selectedBinding?.inputArmed,
  ]);

  // Resize the surface to the viewport and tell the backend to match. Bound to
  // the viewport through a callback ref (`attachViewport`) instead of an effect
  // reading `surfaceViewportRef`, because the old effect could run while the ref
  // was still null (viewport height reports 0 for a frame on mount) and then
  // never re-run, leaving the surface stuck at the default size. The callback ref
  // sets the ResizeObserver up exactly when the live node mounts and tears it
  // down on unmount, so resize always tracks. The applied-size closure lives in a
  // ref so the long-lived observer always sees the latest services.
  const applyViewportSizeRef = useRef<(width: number, height: number) => void>(() => {});
  function applyTerminalSurfaceResize(width: number, height: number) {
    // Skip degenerate readings: the viewport reports 0 height for a frame on
    // mount before its grid track resolves. The observer fires again with the
    // real size once layout settles.
    if (!(width > 0) || !(height > 0)) return;
    const previous = controller.getSurface();
    const next = terminalSurfaceForBounds(width, height, previous);
    if (next.cols === previous.cols && next.rows === previous.rows) return;

    controller.setSurface(next);
    useTerminalStore.getState().setTerminalSurface(next);
    controller.paintCurrent(useNavigationStore.getState().selectedSessionId, next);

    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (terminalId) {
      scheduleBackendTerminalResize(terminalId, next.cols, next.rows);
    }
  }

  // Re-derive the whole grid for a new terminal font size. The cell is measured
  // from the font at the current device pixel ratio (terminalSurfaceForFontSize),
  // then re-fit to the live viewport so cols/rows track the new cell. The
  // controller remounts the renderer (the mount key includes font size + cell)
  // and the backend is told the new cols/rows. Live-applies to open terminals.
  function applyTerminalFontSize(fontSize: number) {
    const previous = controller.getSurface();
    // Re-measure the base cell, then carry the new cell into a viewport re-fit.
    // Use the live viewport when present so the grid is exact; otherwise keep the
    // base grid (the resize observer fits it once the viewport is measured).
    const measured = terminalSurfaceForFontSize(fontSize, previous);
    const viewport = surfaceViewportRef.current;
    const next =
      viewport && viewport.clientWidth > 0 && viewport.clientHeight > 0
        ? terminalSurfaceForBounds(viewport.clientWidth, viewport.clientHeight, measured)
        : measured;
    if (
      next.cellWidth === previous.cellWidth &&
      next.cellHeight === previous.cellHeight &&
      next.fontSize === previous.fontSize &&
      next.baseline === previous.baseline &&
      next.cols === previous.cols &&
      next.rows === previous.rows
    ) {
      return;
    }

    // Capture the scroll anchor against the OUTGOING cell metrics. setSurface
    // swaps in the new cellHeight while the viewport's scrollTop is still the old
    // pixel offset, so computing the anchor after (as the debounced flush does by
    // default) would divide old pixels by the new cell and resettle the reflow on
    // the wrong history row for a scrolled-back session. Plain viewport resizes
    // keep cellHeight, so they still let the flush compute the anchor live.
    const anchorBeforeResize = controller.getResizeAnchor();
    controller.setSurface(next);
    useTerminalStore.getState().setTerminalSurface(next);
    controller.paintCurrent(useNavigationStore.getState().selectedSessionId, next);

    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (terminalId) {
      scheduleBackendTerminalResize(terminalId, next.cols, next.rows, {
        anchor: anchorBeforeResize,
      });
    }
  }

  function flushPendingBackendResize() {
    backendResizeTimerRef.current = 0;
    const pending = pendingBackendResizeRef.current;
    pendingBackendResizeRef.current = null;
    if (!pending) return;
    const anchor = pending.capturedAnchor
      ? pending.capturedAnchor.anchor
      : controller.getResizeAnchor();
    void resizeTerminal(pending.terminalId, pending.cols, pending.rows, anchor).catch(error => {
      writeLog(`Terminal resize failed: ${errorMessage(error)}`);
    });
  }

  function scheduleBackendTerminalResize(
    terminalId: string,
    cols: number,
    rows: number,
    capturedAnchor?: { anchor: { id: number; col: number } | null },
  ) {
    pendingBackendResizeRef.current = { terminalId, cols, rows, capturedAnchor };
    if (backendResizeTimerRef.current !== 0) return;
    backendResizeTimerRef.current = window.setTimeout(
      flushPendingBackendResize,
      TERMINAL_BACKEND_RESIZE_FLUSH_MS,
    );
  }

  function ensureBackendTerminalSurface(terminalId: string) {
    const current = controller.getSurface();
    scheduleBackendTerminalResize(terminalId, current.cols, current.rows);
  }

  // Fit the surface to the live viewport synchronously, used right before a spawn
  // so the PTY starts at the final geometry. Without this the PTY spawns at the
  // default surface and is resized (SIGWINCH'd) to the real size moments later
  // once the ResizeObserver delivers, which makes the CLI re-render its first
  // paint and is the leading edge of the startup resize storm. Best-effort: if the
  // viewport has not mounted or still reports 0 size, leave the surface as-is and
  // the settle path corrects it. Marks the surface measured so the observer's first
  // delivery (the same size) goes through the settle instead of an immediate
  // re-commit. Returns true when it changed the surface.
  function fitSurfaceToViewport(): boolean {
    const viewport = surfaceViewportRef.current;
    if (!viewport) return false;
    const width = viewport.clientWidth;
    const height = viewport.clientHeight;
    if (!(width > 0) || !(height > 0)) return false;
    const previous = controller.getSurface();
    const next = terminalSurfaceForBounds(width, height, previous);
    if (next.cols === previous.cols && next.rows === previous.rows) return false;
    controller.setSurface(next);
    useTerminalStore.getState().setTerminalSurface(next);
    hasMeasuredSurfaceRef.current = true;
    return true;
  }

  // Refit the grid for a fullscreen (alternate-screen) app or an inline one: a
  // fullscreen app gets the rows the inline bottom scroll padding would take
  // (see FULLSCREEN_APP_BOTTOM_INSET_PX). With `resizeBackend`, the active
  // terminal is resized to match. Each session's PTY settles at the size for its
  // own mode, so switching between an inline and a fullscreen session resizes
  // only the one being activated, and only if it has not settled yet.
  function applySurfaceScreenMode(fullscreenApp: boolean, resizeBackend: boolean) {
    const previous = controller.getSurface();
    if (Boolean(previous.fullscreenApp) === fullscreenApp) return;
    const flagged = { ...previous, fullscreenApp };
    const viewport = surfaceViewportRef.current;
    const next =
      viewport && viewport.clientWidth > 0 && viewport.clientHeight > 0
        ? terminalSurfaceForBounds(viewport.clientWidth, viewport.clientHeight, flagged)
        : flagged;
    controller.setSurface(next);
    useTerminalStore.getState().setTerminalSurface(next);
    if (!resizeBackend) return;
    controller.paintCurrent(useNavigationStore.getState().selectedSessionId, next);
    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (terminalId && (next.rows !== previous.rows || next.cols !== previous.cols)) {
      scheduleBackendTerminalResize(terminalId, next.cols, next.rows);
    }
  }

  // Follow the active terminal's screen mode as frames arrive. Debounced, so a
  // CLI that paints an inline startup frame before entering the alternate
  // screen (Codex) does not bounce the grid, and a brief mode flip settles
  // before the PTY is resized. The mode is re-read when the timer fires.
  function noteActiveScreenMode(alternateScreen: boolean) {
    const current = Boolean(controller.getSurface().fullscreenApp);
    if (alternateScreen === current) {
      if (screenModeTimerRef.current !== 0) {
        window.clearTimeout(screenModeTimerRef.current);
        screenModeTimerRef.current = 0;
      }
      return;
    }
    if (screenModeTimerRef.current !== 0) return;
    screenModeTimerRef.current = window.setTimeout(() => {
      screenModeTimerRef.current = 0;
      const modes = controller.getLastFrameModes();
      if (modes) applySurfaceScreenMode(Boolean(modes.alternateScreen), true);
    }, SCREEN_MODE_SETTLE_MS);
  }

  function flushSettledViewportSize() {
    if (surfaceResizeSettleTimerRef.current !== 0) {
      window.clearTimeout(surfaceResizeSettleTimerRef.current);
      surfaceResizeSettleTimerRef.current = 0;
    }
    const pending = pendingViewportSizeRef.current;
    pendingViewportSizeRef.current = null;
    if (!pending) return;
    hasMeasuredSurfaceRef.current = true;
    applyTerminalSurfaceResize(pending.width, pending.height);
  }

  applyViewportSizeRef.current = (width: number, height: number) => {
    if (!(width > 0) || !(height > 0)) return;
    pendingViewportSizeRef.current = { width, height };
    // First measure after the viewport (re)mounts applies immediately so the
    // terminal fills the space without a default-size flash. After that, wait for
    // the size to hold still: a transition or resize drag reports a new size every
    // frame, and committing each one churns the WebGL renderer and scrollback cache.
    if (!hasMeasuredSurfaceRef.current) {
      flushSettledViewportSize();
      return;
    }
    if (surfaceResizeSettleTimerRef.current !== 0) {
      window.clearTimeout(surfaceResizeSettleTimerRef.current);
    }
    // Hold longer while the app is still settling its own startup layout, so the
    // burst of distinct sizes coalesces into one commit instead of a generation +
    // renderer-remount per size. Normal responsiveness resumes after the grace.
    const settleMs =
      surfaceMountedAtRef.current > 0 &&
      performance.now() - surfaceMountedAtRef.current < SURFACE_STARTUP_GRACE_MS
        ? SURFACE_STARTUP_SETTLE_MS
        : SURFACE_RESIZE_SETTLE_MS;
    surfaceResizeSettleTimerRef.current = window.setTimeout(flushSettledViewportSize, settleMs);
  };

  const resizeObserverRef = useRef<ResizeObserver | null>(null);
  const attachViewport = useCallback((node: HTMLDivElement | null) => {
    if (surfaceViewportRef.current && terminalWheelListenerRef.current) {
      surfaceViewportRef.current.removeEventListener('wheel', terminalWheelListenerRef.current);
      terminalWheelListenerRef.current = null;
    }
    surfaceViewportRef.current = node;
    resizeObserverRef.current?.disconnect();
    resizeObserverRef.current = null;
    if (surfaceResizeSettleTimerRef.current !== 0) {
      window.clearTimeout(surfaceResizeSettleTimerRef.current);
      surfaceResizeSettleTimerRef.current = 0;
    }
    pendingViewportSizeRef.current = null;
    // A freshly attached viewport (initial mount, or re-entering the terminal view)
    // takes its first measured size immediately; the settle only guards subsequent
    // changes while the node stays mounted.
    hasMeasuredSurfaceRef.current = false;
    if (!node) return;
    // Start the startup-grace clock from when the live node mounts.
    surfaceMountedAtRef.current = typeof performance === 'undefined' ? 0 : performance.now();
    const onWheel = (event: globalThis.WheelEvent) => terminalWheelHandlerRef.current(event);
    node.addEventListener('wheel', onWheel, { passive: false });
    terminalWheelListenerRef.current = onWheel;
    const observer = new ResizeObserver(entries => {
      const entry = entries[0];
      if (!entry) return;
      applyViewportSizeRef.current(entry.contentRect.width, entry.contentRect.height);
    });
    observer.observe(node);
    resizeObserverRef.current = observer;
    // Eager first measure, then one more next frame: the viewport often reports 0
    // height for the first commit before its grid track resolves, so the eager
    // read is skipped and this rAF (plus the observer's own initial delivery)
    // catches the real size once layout settles.
    applyViewportSizeRef.current(node.clientWidth, node.clientHeight);
    requestAnimationFrame(() => applyViewportSizeRef.current(node.clientWidth, node.clientHeight));
  }, []);

  // Reconcile the grid when the app regains focus/visibility or the window
  // resizes. The viewport's own ResizeObserver only fires when its contentRect
  // changes, but WKWebView can keep a stale layout width after sleep/wake, a
  // display or Spaces change, or moving between monitors: the live grid is the
  // only horizontally centered surface (capped to MAX_CONTENT_WIDTH_PX, centered
  // via margin:auto), so a too-wide viewport parks it off to one side until
  // something forces a re-measure. Reading clientWidth on the next frame forces a
  // reflow (nudging the webview's bounds back in sync) and re-fits the grid to the
  // true size; CSS then re-centers it. Mirrors the matchMedia DPR listener above.
  useEffect(() => {
    if (typeof window === 'undefined') return;
    const reconcileViewport = () => {
      requestAnimationFrame(() => {
        const node = surfaceViewportRef.current;
        if (!node) return;
        applyViewportSizeRef.current(node.clientWidth, node.clientHeight);
      });
    };
    const recoverVisibleTerminal = () => {
      if (document.visibilityState === 'hidden') return;
      const activeTerminalId = useTerminalStore.getState().activeTerminalId;
      // Ask for a Full seed in case AppKit resumed delivery before WebKit
      // reported the page visible and the frontend discarded intervening diffs.
      syncTerminalFrontendActivity(activeTerminalId);
      requestAnimationFrame(() => {
        const selectedSessionId = useNavigationStore.getState().selectedSessionId;
        const node = surfaceViewportRef.current;
        if (!node || !selectedSessionId) return;
        controller.paintCurrent(selectedSessionId);
        if (controller.isLiveFollow()) controller.scrollToTail();
      });
    };
    const onFocus = () => {
      reconcileViewport();
      recoverVisibleTerminal();
    };
    const onVisibilityChange = () => {
      if (document.visibilityState !== 'visible') return;
      reconcileViewport();
      recoverVisibleTerminal();
    };
    window.addEventListener('focus', onFocus);
    window.addEventListener('resize', reconcileViewport);
    document.addEventListener('visibilitychange', onVisibilityChange);
    return () => {
      window.removeEventListener('focus', onFocus);
      window.removeEventListener('resize', reconcileViewport);
      document.removeEventListener('visibilitychange', onVisibilityChange);
    };
  }, []);

  useEffect(() => {
    return () => {
      if (surfaceResizeSettleTimerRef.current !== 0) {
        window.clearTimeout(surfaceResizeSettleTimerRef.current);
        surfaceResizeSettleTimerRef.current = 0;
      }
      if (backendResizeTimerRef.current !== 0) {
        window.clearTimeout(backendResizeTimerRef.current);
        backendResizeTimerRef.current = 0;
      }
      if (terminalDiagnosticTimerRef.current !== 0) {
        window.clearTimeout(terminalDiagnosticTimerRef.current);
        terminalDiagnosticTimerRef.current = 0;
      }
      if (surfaceViewportRef.current && terminalWheelListenerRef.current) {
        surfaceViewportRef.current.removeEventListener('wheel', terminalWheelListenerRef.current);
        terminalWheelListenerRef.current = null;
      }
      pendingViewportSizeRef.current = null;
      pendingBackendResizeRef.current = null;
      flushTerminalDiagnostics();
    };
  }, []);

  async function recordMetrics(result: RenderMetrics) {
    try {
      await recordRenderMetrics(result);
    } catch (error) {
      if (isTauriRuntime)
        writeLog(`Unable to record metrics through Tauri: ${errorMessage(error)}`);
    }
  }

  function syncTerminalFrontendActivity(activeTerminalId: string | null) {
    const terminalIds = new Set(
      Object.values(useTerminalStore.getState().sessionTerminalBindings).map(
        binding => binding.terminalId,
      ),
    );
    for (const terminalId of terminalIds) {
      void setTerminalFrontendActive(terminalId, terminalId === activeTerminalId).catch(error => {
        if (isTauriRuntime) writeLog(`Terminal priority update failed: ${errorMessage(error)}`);
      });
    }
  }

  function markSessionTerminalContentReady(sessionId: string) {
    const store = useTerminalStore.getState();
    if (store.terminalContentReadyBySession[sessionId]) return;
    store.setSessionTerminalContentReady(sessionId, true);
    store.setLaunchingSessionId(current => (current === sessionId ? null : current));
  }

  function markSessionTerminalContentReadyIfPainted(sessionId: string) {
    if (!controller.hasRenderableContent(sessionId)) return;
    markSessionTerminalContentReady(sessionId);
  }

  const subscriptions = useRef(new Map<string, () => void>());
  const discoverTerminals = useTerminalRecovery(isTauriRuntime, {
    hasSubscription: sessionId => subscriptions.current.has(sessionId),
    subscribe: attachRuntimeSessionListeners,
    activate: activateSession,
    detach: detachSession,
    resetView: sessionId => controller.seedEmptyView(sessionId),
  });

  async function attachRuntimeSessionListeners(
    terminalId: string,
    session: ShellSession,
    recovering = false,
  ): Promise<{ cleanup: () => void; onFrame: unknown }> {
    controller.tryMountRenderer();
    const interEventTimings = createTerminalMetricSamples();
    let cellsDrawn = 0;
    let framesReceived = 0;
    let droppedFrames = 0;
    let lastEventAt: number | null = null;
    let receiveStarted: number | null = null;
    let startedPayload: TerminalStreamStartedPayload | null = null;
    // Latest backend generation this stream has accepted. A resize bumps the
    // backend generation and is immediately followed by a Full frame; the
    // frontend adopts that generation from the Full frame and drops any frame
    // whose generation is older than the latest. See wire-protocol.md.
    let latestGeneration = 0;
    let pendingTerminalFramePayloads: { frame: TerminalFrame }[] = [];
    let terminalFrameRaf = 0;
    let awaitingFullFrame = recovering;
    let needsSeed = recovering;
    let resyncRequested = false;
    const renderAggregate = createTerminalRenderAggregate();
    const frameBatchAggregate = createTerminalFrameBatchAggregate();
    const unlisteners: UnlistenFn[] = [];
    const store = useTerminalStore.getState();

    const streams = subscriptions.current;
    streams.get(session.id)?.();
    streams.set(session.id, cleanup);
    const current = () => streams.get(session.id) === cleanup;
    function register(unlisten: UnlistenFn) {
      if (current()) unlisteners.push(unlisten);
      else unlisten();
    }

    function cleanup() {
      if (!current()) return;
      streams.delete(session.id);
      if (terminalFrameRaf) {
        cancelAnimationFrame(terminalFrameRaf);
        terminalFrameRaf = 0;
      }
      renderSampleCollectorsRef.current.delete(terminalId);
      for (const unlisten of unlisteners.splice(0)) unlisten();
    }

    function latestPendingFullFrame() {
      for (let index = pendingTerminalFramePayloads.length - 1; index >= 0; index -= 1) {
        const payload = pendingTerminalFramePayloads[index];
        if (payload?.frame.dirty === 'full') return payload;
      }
      return null;
    }

    function requestTerminalFrameResync(
      droppedCount: number,
      requestBackend: boolean,
      preservePendingFull = false,
    ) {
      const pendingFull = preservePendingFull ? latestPendingFullFrame() : null;
      droppedFrames += droppedCount;
      pendingTerminalFramePayloads = pendingFull ? [pendingFull] : [];
      awaitingFullFrame = true;
      if (!pendingFull && terminalFrameRaf) {
        cancelAnimationFrame(terminalFrameRaf);
        terminalFrameRaf = 0;
      }
      if (pendingFull && !terminalFrameRaf) {
        terminalFrameRaf = requestAnimationFrame(paintPendingTerminalFrames);
      }
      // Becoming visible and terminal activation already force a Full seed.
      // Request one for overflow only when this terminal is still on screen.
      if (!requestBackend || resyncRequested) return;
      resyncRequested = true;
      void setTerminalFrontendActive(terminalId, true).catch(error => {
        resyncRequested = false;
        if (isTauriRuntime) {
          writeLog(`Terminal frame resync failed: ${errorMessage(error)}`);
        }
      });
    }

    renderSampleCollectorsRef.current.set(terminalId, sample =>
      recordTerminalPaintSample(renderAggregate, sample),
    );

    function paintPendingTerminalFrames() {
      terminalFrameRaf = 0;
      const payloads = pendingTerminalFramePayloads;
      pendingTerminalFramePayloads = [];
      if (payloads.length === 0) return;

      const frameStarted = performance.now();
      const isActive = useTerminalStore.getState().activeTerminalId === terminalId;
      terminalEventDebugRef.current.frameBatches += 1;
      terminalEventDebugRef.current.lastBatchSize = payloads.length;
      terminalEventDebugRef.current.lastBatchActive = isActive;
      terminalEventDebugRef.current.framePayloadsIngested += payloads.length;
      if (isActive) terminalEventDebugRef.current.activeFrameBatches += 1;
      controller.ingestFrames(
        session.id,
        payloads.map(payload => payload.frame),
        isActive,
      );
      if (
        needsSeed &&
        payloads.some(
          ({ frame }) =>
            frame.dirty === 'full' &&
            (!isActive || terminalFrameMatchesSurface(frame, controller.getSurface())),
        )
      ) {
        needsSeed = false;
        setSessionTerminalInputReady(true);
        // An old WebView may have left this terminal in the foreground even
        // though the restored window opens on a dashboard.
        if (!isActive) {
          void setTerminalFrontendActive(terminalId, false).catch(error =>
            writeLog(`Terminal priority update failed: ${errorMessage(error)}`),
          );
        }
      }
      if (isActive) markSessionTerminalContentReadyIfPainted(session.id);
      const frameEnded = performance.now();
      recordTerminalFrameBatch(frameBatchAggregate, payloads.length, frameEnded - frameStarted);
      for (const payload of payloads) {
        cellsDrawn += payload.frame.rows.reduce((sum, row) => sum + row.cells.length, 0);
      }
    }

    function setSessionTerminalInputReady(inputArmed: boolean) {
      store.setSessionTerminalBindings(current => ({
        ...current,
        [session.id]: { terminalId, inputArmed },
      }));
      if (useTerminalStore.getState().activeTerminalId === terminalId) {
        store.setTerminalInputArmed(inputArmed);
      }
    }

    function clearActiveTerminal() {
      const currentStore = useTerminalStore.getState();
      // A newer terminal may already own this session: a restart relaunches it
      // while this one's exit is still in flight. Only release what this
      // terminal still owns, or the late exit unbinds the live relaunch.
      const binding = currentStore.sessionTerminalBindings[session.id];
      const superseded = Boolean(binding) && binding?.terminalId !== terminalId;
      const nextBindings = { ...currentStore.sessionTerminalBindings };
      if (!superseded) delete nextBindings[session.id];
      const nextActiveTerminalId =
        currentStore.activeTerminalId === terminalId ? null : currentStore.activeTerminalId;
      store.setSessionTerminalBindings(nextBindings);
      store.setActiveTerminalId(nextActiveTerminalId);
      store.setTerminalInputArmed(
        terminalInputArmedForActiveId(nextBindings, nextActiveTerminalId),
      );
      if (!superseded) {
        store.setRunningSessionId(current => (current === session.id ? null : current));
        store.setLaunchingSessionId(current => (current === session.id ? null : current));
        store.clearSessionTerminalContentReady(session.id);
      }
      syncTerminalFrontendActivity(nextActiveTerminalId);
    }

    if (!recovering) {
      register(
        await listen<TerminalStreamStartedPayload>('terminal_stream_started', event => {
          if (!current() || event.payload.terminalId !== terminalId) return;
          startedPayload = event.payload;
          receiveStarted = performance.now();
          setSessionTerminalInputReady(true);
          syncTerminalFrontendActivity(useTerminalStore.getState().activeTerminalId);
          requestAnimationFrame(() => controller.focusCanvas());
          writeLog(
            `Runtime session started: terminal=${shortId(terminalId)} session=${shortId(session.id)} cols=${startedPayload.cols} rows=${startedPayload.rows}.`,
          );
          void loadWorkspaceShell();
        }),
      );
    }

    // Apply the wire-protocol generation rules to one decoded frame, then queue
    // it for the existing rAF-batched ingest path. Shared by both transports
    // (Tauri Channel + harness SSE bridge) so they behave identically.
    function handleDecodedFrame(decoded: DecodedTerminalFrame) {
      if (!current()) return;
      terminalEventDebugRef.current.frameEventsSeen += 1;
      terminalEventDebugRef.current.lastFrameTerminalId = terminalId;

      const terminalActive = useTerminalStore.getState().activeTerminalId === terminalId;
      const canPaint = terminalActive && document.visibilityState !== 'hidden';
      const backlogAction = terminalFrameBacklogAction({
        canPaint,
        awaitingFull: awaitingFullFrame,
        isFull: decoded.dirty === 'full',
        hasPendingFull: pendingTerminalFramePayloads.some(
          payload => payload.frame.dirty === 'full',
        ),
        pendingCount: pendingTerminalFramePayloads.length,
      });
      if (backlogAction === 'resync_preserve_full') {
        // The triggering diff and every queued diff are unsafe to skip across,
        // but the queued Full frame is self-contained and must still get its
        // scheduled paint. Ask for a newer seed without cancelling that paint.
        requestTerminalFrameResync(pendingTerminalFramePayloads.length, canPaint, true);
        return;
      }
      if (backlogAction === 'resync') {
        requestTerminalFrameResync(pendingTerminalFramePayloads.length + 1, canPaint);
        return;
      }
      if (backlogAction === 'drop') {
        droppedFrames += 1;
        return;
      }
      if (backlogAction === 'accept_full') {
        pendingTerminalFramePayloads = [];
        awaitingFullFrame = false;
        resyncRequested = false;
      }

      // Drop a frame older than the latest generation we have accepted. A Full
      // frame adopts (resets to) its generation and rebuilds the mirror; a diff
      // that runs ahead of the current baseline (no Full seen yet) is dropped,
      // never merged across generations.
      if (decoded.generation < latestGeneration) {
        droppedFrames += 1;
        return;
      }
      if (decoded.dirty === 'full') {
        latestGeneration = decoded.generation;
      } else if (decoded.generation > latestGeneration) {
        droppedFrames += 1;
        return;
      }

      // Sync the controller to the backend-adopted generation so history-range
      // requests and the merge gate are stamped with the backend's generation
      // (which starts at 1 and bumps on every resize), not a frontend-only token.
      // Store it per session too: an idle background session may be activated
      // before another frame arrives, and its scroll-back fetches still need the
      // generation that its last frame carried.
      controller.setLiveGeneration(
        latestGeneration,
        session.id,
        useTerminalStore.getState().activeTerminalId === terminalId,
      );

      terminalEventDebugRef.current.frameEventsMatched += 1;
      terminalEventDebugRef.current.lastMatchedFrameSeq = framesReceived;

      const now = performance.now();
      if (receiveStarted === null) receiveStarted = now;
      if (lastEventAt !== null) interEventTimings.record(now - lastEventAt);
      lastEventAt = now;

      framesReceived += 1;
      const alternateScreen = decoded.frame.modes?.alternateScreen;
      if (terminalActive && alternateScreen !== undefined) noteActiveScreenMode(alternateScreen);
      pendingTerminalFramePayloads.push({ frame: decoded.frame });
      if (!terminalFrameRaf) terminalFrameRaf = requestAnimationFrame(paintPendingTerminalFrames);
    }

    // Frame transport. In the desktop app this is a per-session binary Tauri
    // Channel: each `start_session` gets a `Channel<ArrayBuffer>` and the worker
    // streams encoded frames over it (delivered here as ArrayBuffers). In the
    // browser harness there is no Tauri Channel, so frames arrive over the SSE
    // bridge as base64 of the same wire bytes; `terminalBridge` decodes them and
    // hands us a `TerminalBridgeFramePayload` via the JSON-event listen shim.
    let onFrame: unknown;
    if (isTauriRuntime) {
      const { Channel } = await import('@tauri-apps/api/core');
      const frameChannel = new Channel<ArrayBuffer>();
      frameChannel.onmessage = buffer => {
        handleDecodedFrame(decodeTerminalFrame(buffer));
      };
      onFrame = frameChannel;
    } else {
      // Two non-Tauri sources can deliver `terminal_frame`: the SSE bridge
      // (which decodes the binary wire format and sets `generation`/`dirty`),
      // and the in-memory fixture service used by the default harness (which
      // emits a synthetic frame with no generation). Derive both fields so the
      // generation rules apply uniformly: fixtures have no resizes, so they sit
      // at generation 1, and the frame carries its own dirty kind.
      register(
        await listen<Partial<TerminalBridgeFramePayload> & { frame: TerminalFrame }>(
          'terminal_frame',
          event => {
            const payload = event.payload;
            if (payload.terminalId && payload.terminalId !== terminalId) {
              terminalEventDebugRef.current.frameEventsMismatched += 1;
              return;
            }
            handleDecodedFrame({
              generation: payload.generation ?? 1,
              dirty: payload.dirty ?? payload.frame.dirty ?? 'full',
              frame: payload.frame,
            });
          },
        ),
      );
    }

    register(
      await listen<TerminalExitPayload>('terminal_exit', event => {
        const finished = event.payload;
        if (!current() || finished.terminalId !== terminalId) return;

        if (pendingTerminalFramePayloads.length > 0) {
          if (terminalFrameRaf) {
            cancelAnimationFrame(terminalFrameRaf);
            terminalFrameRaf = 0;
          }
          paintPendingTerminalFrames();
        }
        const receiveElapsed = receiveStarted === null ? 0 : performance.now() - receiveStarted;
        cleanup();
        clearActiveTerminal();
        const { avgFrameMs, p95FrameMs, maxFrameMs, ...frameBatchMetrics } =
          terminalFrameBatchRenderMetrics(frameBatchAggregate, framesReceived);
        const interEvents = interEventTimings.summary();
        const result: RenderMetrics = {
          mode: 'Cortex adapter terminal session',
          terminalId,
          frames: finished.framesEmitted,
          framesReceived,
          droppedFrames,
          chunksRead: finished.chunksRead,
          cellsDrawn,
          elapsedMs: receiveElapsed,
          avgFrameMs,
          p95FrameMs,
          maxFrameMs,
          cellsPerSecond: cellsDrawn / Math.max(0.001, receiveElapsed / 1000),
          outputBytes: finished.bytesRead,
          rustElapsedMs: finished.rustElapsedMs,
          totalEmitMs: finished.totalEmitMs,
          avgEmitMs: finished.avgEmitMs,
          maxEmitMs: finished.maxEmitMs,
          avgInterEventMs: interEvents.average,
          p95InterEventMs: interEvents.p95,
          maxInterEventMs: interEvents.max,
          childSuccess: finished.childSuccess,
          targetFrames: startedPayload?.targetFrames ?? undefined,
          ...frameBatchMetrics,
          ...terminalRenderMetrics(renderAggregate),
          ...terminalTraceMetrics(terminalTraceRef.current),
        };
        writeLog(
          `Runtime session exited: terminal=${shortId(terminalId)} received=${result.framesReceived}/${result.frames} chunks=${result.chunksRead}.`,
        );
        void recordMetrics(result);
        void loadWorkspaceShell();
      }),
    );

    register(
      await listen<TerminalFailedPayload>('terminal_failed', event => {
        const failedTerminalId = event.payload?.terminalId;
        if (!current() || failedTerminalId !== terminalId) return;
        cleanup();
        clearActiveTerminal();
        writeLog(`Runtime session failed: ${event.payload?.message || 'terminal session failed'}`);
        void loadWorkspaceShell();
      }),
    );

    return { cleanup, onFrame };
  }

  function activateSession(session: ShellSession): boolean {
    const nav = useNavigationStore.getState();
    const store = useTerminalStore.getState();
    const binding = store.sessionTerminalBindings[session.id];
    nav.setSelectedSessionId(session.id);
    nav.setCreationMode(null);
    nav.setSurfaceMode('terminal');

    controller.setCurrentSession(session.id);
    const view = controller.ensureSessionView(session.id);
    if (!binding) {
      if (view) controller.applyView(view);
      else controller.clear();
      store.setActiveTerminalId(null);
      store.setTerminalInputArmed(false);
      syncTerminalFrontendActivity(null);
      return false;
    }

    store.setActiveTerminalId(binding.terminalId);
    store.setRunningSessionId(session.id);
    store.setTerminalInputArmed(binding.inputArmed);
    syncTerminalFrontendActivity(binding.terminalId);
    ensureBackendTerminalSurface(binding.terminalId);
    if (view) {
      controller.applyView(view);
      // Fit the grid to this session's own screen mode right away.
      applySurfaceScreenMode(Boolean(view.lastFrame?.modes?.alternateScreen), true);
      markSessionTerminalContentReadyIfPainted(session.id);
    } else {
      controller.clear();
    }
    requestAnimationFrame(() => {
      if (controller.isLiveFollow()) controller.scrollToTail();
      controller.focusCanvas();
    });
    return true;
  }

  async function launchSession(
    session: ShellSession,
    options: { manageBusy?: boolean; initialPrompt?: string } = {},
  ) {
    const store = useTerminalStore.getState();
    // The shell and a tab click can race the initial inventory. Check again
    // whenever the local binding is missing, including after a failed attach.
    if (isTauriRuntime && !store.sessionTerminalBindings[session.id]) {
      try {
        const live = await discoverTerminals();
        if (live.has(session.id)) return;
      } catch (error) {
        useOverlayStore.getState().pushToast({
          message: `Couldn't check running terminals: ${errorMessage(error)}`,
        });
        throw error;
      }
    }
    const latest = useTerminalStore.getState();
    const existing = latest.sessionTerminalBindings[session.id];
    if (existing) {
      activateSession(session);
      writeLog(`${session.title} already owns terminal ${shortId(existing.terminalId)}.`);
      return;
    }
    // Listener setup reserves the session before the first asynchronous
    // subscription, including when several different tabs launch at once.
    if (subscriptions.current.has(session.id) || latest.launchingSessionId === session.id) {
      writeLog(`${session.title} is already launching; ignoring duplicate request.`);
      return;
    }

    useNavigationStore.getState().setSurfaceMode('terminal');
    if (options.manageBusy !== false) setBusy(true);
    store.setSessionTerminalContentReady(session.id, false);
    store.setLaunchingSessionId(session.id);
    controller.resetScrollback();
    controller.applyView(controller.seedEmptyView(session.id));
    const terminalId = crypto.randomUUID();
    let cleanup: (() => void) | null = null;
    try {
      const listeners = await attachRuntimeSessionListeners(terminalId, session);
      cleanup = listeners.cleanup;
      if (subscriptions.current.get(session.id) !== cleanup) return;
      // Spawn at the live viewport geometry when it is already measured, so the CLI
      // renders its first frame at the final size instead of being resized off the
      // default moments later (avoids the leading edge of the startup resize storm).
      // Predict the screen mode from the CLI's fullscreen setting, so a
      // fullscreen launch spawns at its final grid instead of being resized once
      // it enters the alternate screen.
      const fullscreenLaunch = (
        useShellStore.getState().shell.workspace.fullscreenAgentKinds ?? []
      ).includes(session.agentKind as AgentKind);
      applySurfaceScreenMode(fullscreenLaunch, false);
      fitSurfaceToViewport();
      const surface = controller.getSurface();
      const request: StartSessionRequest = {
        sessionId: session.id,
        terminalId,
        cols: surface.cols,
        rows: surface.rows,
        // Dispatch delivers the spoken/typed task here: the backend passes it to
        // the CLI as a launch arg where supported, else types it into the PTY
        // once running. Omitted for normal launches.
        ...(options.initialPrompt ? { initialPrompt: options.initialPrompt } : {}),
      };
      store.setSessionTerminalBindings(current => ({
        ...current,
        [session.id]: { terminalId, inputArmed: false },
      }));
      store.setTerminalInputArmed(false);
      store.setActiveTerminalId(terminalId);
      store.setRunningSessionId(session.id);
      writeLog(`Launching ${session.title} as its own terminal session.`);
      // Pass the per-session binary frame Channel (desktop) to the backend; in
      // the harness `onFrame` is undefined and frames arrive over the bridge.
      await startSession(request, listeners.onFrame);
      void loadWorkspaceShell();
    } catch (error) {
      if (cleanup && subscriptions.current.get(session.id) !== cleanup) return;
      subscriptions.current.get(session.id)?.();
      const currentStore = useTerminalStore.getState();
      const nextBindings = { ...currentStore.sessionTerminalBindings };
      delete nextBindings[session.id];
      const nextActiveTerminalId =
        currentStore.activeTerminalId === terminalId ? null : currentStore.activeTerminalId;
      store.setSessionTerminalBindings(nextBindings);
      store.setActiveTerminalId(nextActiveTerminalId);
      store.setTerminalInputArmed(
        terminalInputArmedForActiveId(nextBindings, nextActiveTerminalId),
      );
      store.setRunningSessionId(current => (current === session.id ? null : current));
      store.setLaunchingSessionId(current => (current === session.id ? null : current));
      store.clearSessionTerminalContentReady(session.id);
      syncTerminalFrontendActivity(nextActiveTerminalId);
      writeLog(`Runtime session launch failed: ${errorMessage(error)}`);
      // Surface the failure visibly. A resume that can't find its transcript (a
      // relocated project, a conversation from another machine) otherwise just
      // drops back to the launch button with no explanation of why.
      useOverlayStore
        .getState()
        .pushToast({ message: `Couldn't start ${session.title}: ${errorMessage(error)}` });
      throw error;
    } finally {
      if (options.manageBusy !== false) setBusy(false);
    }
  }

  // Tear down the frontend view + input state bound to a session whose process is
  // being stopped (close/archive or delete). The inverse of launchSession's
  // registration: drop the binding, release the singleton active-terminal claim
  // if it was this session's, and forget the controller's cached buffer so a
  // later resume repaints fresh. The backend PTY is terminated by the caller;
  // doing this synchronously means the canvas and keyboard cannot keep driving
  // the just-closed terminal in the window before the async terminal_exit lands.
  function detachSession(sessionId: string) {
    const store = useTerminalStore.getState();
    const binding = store.sessionTerminalBindings[sessionId];
    subscriptions.current.get(sessionId)?.();
    const releasingActive = Boolean(binding) && store.activeTerminalId === binding?.terminalId;
    const nextBindings = { ...store.sessionTerminalBindings };
    delete nextBindings[sessionId];
    store.setSessionTerminalBindings(nextBindings);
    if (releasingActive) {
      store.setActiveTerminalId(null);
      store.setTerminalInputArmed(false);
      syncTerminalFrontendActivity(null);
    }
    store.setRunningSessionId(current => (current === sessionId ? null : current));
    store.setLaunchingSessionId(current => (current === sessionId ? null : current));
    store.clearSessionTerminalContentReady(sessionId);
    controller.dropSession(sessionId);
  }

  function inputReady() {
    const store = useTerminalStore.getState();
    return Boolean(store.activeTerminalId && store.terminalInputArmed);
  }

  async function sendTerminalInput(input: string) {
    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (!terminalId || !inputReady() || input.length === 0) return;
    // Invariant: only ever drive the terminal bound to the visible (selected)
    // session. activeTerminalId is a singleton; if a teardown/selection race
    // leaves it pointing at another session's terminal, refuse the write rather
    // than send keystrokes to a process the user is not looking at.
    const selectedSessionId = useNavigationStore.getState().selectedSessionId;
    const selectedBinding = selectedSessionId
      ? useTerminalStore.getState().sessionTerminalBindings[selectedSessionId]
      : undefined;
    if (!selectedBinding || selectedBinding.terminalId !== terminalId) return;
    const queues = terminalInputQueuesRef.current;
    const previous = queues.get(terminalId) ?? Promise.resolve();
    const send = async () => {
      try {
        await writeTerminalInput(terminalId, input);
      } catch (error) {
        writeLog(`Terminal input failed: ${errorMessage(error)}`);
      }
    };
    let next = previous.then(send, send);
    next = next.finally(() => {
      if (queues.get(terminalId) === next) {
        queues.delete(terminalId);
      }
    });
    queues.set(terminalId, next);
    await next;
  }

  async function sendTerminalPaste(text: string) {
    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (!terminalId || !inputReady() || text.length === 0) return;
    const selectedSessionId = useNavigationStore.getState().selectedSessionId;
    const selectedBinding = selectedSessionId
      ? useTerminalStore.getState().sessionTerminalBindings[selectedSessionId]
      : undefined;
    if (!selectedBinding || selectedBinding.terminalId !== terminalId) return;
    const queues = terminalInputQueuesRef.current;
    const previous = queues.get(terminalId) ?? Promise.resolve();
    const send = async () => {
      try {
        await pasteTerminalText(terminalId, text);
      } catch (error) {
        writeLog(`Terminal paste failed: ${errorMessage(error)}`);
      }
    };
    let next = previous.then(send, send);
    next = next.finally(() => {
      if (queues.get(terminalId) === next) {
        queues.delete(terminalId);
      }
    });
    queues.set(terminalId, next);
    await next;
  }

  // Prefetch a band of older rows the mirror is missing, straight from
  // libghostty's live buffer (decisions.md D6/D7). The controller calls the
  // synchronous `requestMissingLiveRows` below from its paint loop; this async
  // worker does the actual round-trip and merges the decoded band back into the
  // mirror. Scrolling itself never waits on this: the view keeps moving over the
  // mirror while the top-up lands in the background.
  async function fetchHistoryRowBand(request: TerminalHistoryRowsRequest): Promise<void> {
    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (!terminalId) return;
    // `request.startRow` is the controller's fetch start in buffer-position space.
    // Address the fetch by stable id by adding the live floor (oldest_id); the
    // backend maps the id back to a buffer position, and the band reply is
    // converted back on merge. Below eviction the floor is 0 (decisions.md D8).
    const startPosition = Math.max(0, Math.floor(request.startRow));
    const count = Math.max(1, Math.floor(request.rowCount));
    const startId = startPosition + controller.getOldestId();
    const key = `${terminalId}:${request.generation}:${startId}:${count}`;
    const inFlight = inFlightRowFetchesRef.current;
    if (inFlight.has(key)) return;
    inFlight.add(key);
    try {
      const bytes = await readTerminalRows(terminalId, startId, count, request.generation);
      // The active terminal may have changed while the band round-tripped; the
      // band belongs to the terminal we asked, so drop it if focus moved on
      // (the new session's own prefetch will fill its mirror).
      if (useTerminalStore.getState().activeTerminalId !== terminalId) return;
      const band = decodeRowBand(bytes);
      if (band.rows.length === 0) return;
      // The band rows are contiguous from `band.startId` and 0-indexed within
      // the band, which is exactly the frame shape `mergeLiveRows` expects. The
      // merge is dropped if the generation no longer matches the live mirror (a
      // resize bumped it), so a stale band can never mix rows across generations.
      const frame: TerminalFrame = {
        dirty: 'full',
        cols: controller.getSurface().cols,
        rows: band.rows,
      };
      controller.mergeLiveRows(frame, band.startId, request.totalRows, band.generation);
    } catch (error) {
      writeLog(`History rows fetch failed: ${errorMessage(error)}`);
    } finally {
      inFlight.delete(key);
    }
  }

  // Synchronous entry point the controller calls from its paint loop. Kick off
  // the async prefetch and report the request as issued (true) so the controller
  // does not keep re-tracing a miss; an in-flight band is deduped inside
  // `fetchHistoryRowBand`.
  requestMissingLiveRowsRef.current = request => {
    void fetchHistoryRowBand(request);
    return true;
  };

  async function copySelectionToClipboard(): Promise<boolean> {
    const text = controller.getSelectionText();
    if (!text) return false;
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch (error) {
      writeLog(`Copy failed: ${errorMessage(error)}`);
      return false;
    }
  }

  // Let WebView2 issue the paste event and the shell handle Ctrl+K. Neither
  // shortcut should also send a control byte or a kitty release to the agent.
  function isWindowShortcut(event: KeyboardEvent) {
    if (platform !== 'windows' || !event.ctrlKey || event.metaKey || event.altKey) return false;
    const key = event.key.toLowerCase();
    return key === 'v' || (key === 'k' && !event.shiftKey);
  }

  function handleTerminalKeyDown(event: KeyboardEvent<HTMLCanvasElement | HTMLTextAreaElement>) {
    if (terminalTextComposingRef.current || event.nativeEvent.isComposing) return;

    if (isWindowShortcut(event)) return;

    // Selection-aware shortcuts take precedence while a selection exists. We do
    // not intercept a plain Ctrl-C (that stays SIGINT); copy is Cmd-C (macOS) or
    // Ctrl-Shift-C, matching terminal convention.
    if (controller.hasSelection()) {
      if (event.key === 'Escape') {
        event.preventDefault();
        controller.clearSelection();
        return;
      }
      const isCopyKey = event.key === 'c' || event.key === 'C';
      const copyCombo =
        (event.metaKey && !event.ctrlKey && isCopyKey) ||
        (event.ctrlKey && event.shiftKey && isCopyKey);
      if (copyCombo) {
        event.preventDefault();
        void copySelectionToClipboard();
        return;
      }
    }

    const input = terminalInputForKey(event, controller.getLastFrameModes());
    if (!input || !inputReady()) return;
    event.preventDefault();
    // Typing into the terminal drops any selection (standard terminal behavior),
    // which also lets tail-follow resume instead of staying pinned mid-scroll.
    controller.clearSelection();
    resumeLiveForUserInput();
    void sendTerminalInput(input);
  }

  // Release events are only emitted when the app turned on the kitty protocol's
  // "report event types" flag; otherwise this is a no-op for every keystroke.
  function handleTerminalKeyUp(event: KeyboardEvent<HTMLCanvasElement | HTMLTextAreaElement>) {
    if (terminalTextComposingRef.current || event.nativeEvent.isComposing) return;
    if (isWindowShortcut(event)) return;
    const input = terminalInputForKeyUp(event, controller.getLastFrameModes());
    if (!input || !inputReady()) return;
    event.preventDefault();
    void sendTerminalInput(input);
  }

  function clearTerminalTextInput(event: { currentTarget: HTMLTextAreaElement }) {
    event.currentTarget.value = '';
  }

  function commitTerminalTextInput(text: string) {
    if (!inputReady() || text.length === 0) return;
    controller.clearSelection();
    resumeLiveForUserInput();
    void sendTerminalInput(text);
  }

  function handleTerminalCompositionStart() {
    terminalTextComposingRef.current = true;
  }

  function handleTerminalCompositionEnd(event: CompositionEvent<HTMLTextAreaElement>) {
    terminalTextComposingRef.current = false;
    const text = event.data || event.currentTarget.value;
    clearTerminalTextInput(event);
    commitTerminalTextInput(text);
  }

  function handleTerminalTextInput(event: FormEvent<HTMLTextAreaElement>) {
    if (terminalTextComposingRef.current) return;
    const value = event.currentTarget.value;
    clearTerminalTextInput(event);
    commitTerminalTextInput(value);
  }

  // Send pasted text to the terminal. The backend owns sanitization and
  // bracketed-paste wrapping because it has the live libghostty modes.
  async function pasteTextToTerminal(text: string) {
    if (!inputReady() || !text) return;
    resumeLiveForUserInput();
    await sendTerminalPaste(text);
  }

  // Insert text (a dropped file's quoted path) into a specific session's
  // terminal, which need not be the active one (drag-to-tab routes to another
  // session). Returns whether it reached an armed terminal. The backend applies
  // the live paste mode for both foreground and background terminals.
  async function insertTextIntoSession(sessionId: string, text: string): Promise<boolean> {
    if (!text) return false;
    const store = useTerminalStore.getState();
    const binding = store.sessionTerminalBindings[sessionId];
    if (!binding?.inputArmed) return false;
    try {
      await pasteTerminalText(binding.terminalId, text);
      return true;
    } catch (error) {
      writeLog(`Drop insert failed: ${errorMessage(error)}`);
      return false;
    }
  }

  // Pull an image File off a paste event's clipboard data, if any. Must run
  // synchronously inside the event (clipboardData is only valid during dispatch);
  // the returned File holds a snapshot that stays readable for the async save.
  function imageFileFromClipboard(data: DataTransfer | null): File | null {
    if (!data) return null;
    for (const file of Array.from(data.files)) {
      if (file.type.startsWith('image/')) return file;
    }
    for (const item of Array.from(data.items)) {
      if (item.kind === 'file' && item.type.startsWith('image/')) {
        const file = item.getAsFile();
        if (file) return file;
      }
    }
    return null;
  }

  // Normalize a pasted image File to PNG bytes. A PNG passes through untouched;
  // anything else (TIFF, JPEG) is re-encoded via an offscreen canvas so the CLI
  // always receives a .png. Used only for the DOM-event fallback.
  async function pngBytesFromImageFile(file: File): Promise<number[] | null> {
    if (file.type === 'image/png') {
      return Array.from(new Uint8Array(await file.arrayBuffer()));
    }
    const bitmap = await createImageBitmap(file);
    const canvas = document.createElement('canvas');
    canvas.width = bitmap.width;
    canvas.height = bitmap.height;
    const ctx = canvas.getContext('2d');
    if (!ctx) {
      bitmap.close();
      return null;
    }
    ctx.drawImage(bitmap, 0, 0);
    bitmap.close();
    const blob = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/png'));
    if (!blob) return null;
    return Array.from(new Uint8Array(await blob.arrayBuffer()));
  }

  // Turn a clipboard image into a temp file and insert its quoted path at the
  // prompt, exactly like a dropped image (so it routes to the active session,
  // bracketed-paste aware). Native pasteboard read is primary (sees
  // screenshots/TIFF); the DOM-event blob (`imageFile`) is the fallback.
  // Resolves true when an image was pasted, false when there was none to paste.
  async function pasteClipboardImage(imageFile: File | null): Promise<boolean> {
    if (!inputReady()) return false;
    let path: string | null = null;
    try {
      path = await readClipboardImage();
    } catch (error) {
      writeLog(`Clipboard image read failed: ${errorMessage(error)}`);
    }
    if (!path && imageFile) {
      try {
        const bytes = await pngBytesFromImageFile(imageFile);
        if (bytes) path = await savePastedImage(bytes);
      } catch (error) {
        writeLog(`Clipboard image fallback failed: ${errorMessage(error)}`);
      }
    }
    if (!path) {
      // Only a noteworthy failure when we actually saw an image and could not
      // turn it into a file; a plain text/empty clipboard is silent.
      if (imageFile) writeLog('Clipboard image could not be pasted.');
      return false;
    }
    await pasteTextToTerminal(formatDroppedPaths([path]));
    return true;
  }

  function handleTerminalPaste(event: ClipboardEvent<HTMLCanvasElement | HTMLTextAreaElement>) {
    if (!inputReady()) return;
    // An image on the clipboard wins: convert it to a temp file and paste the
    // path. Grab the File synchronously before the event data goes stale.
    const imageFile = imageFileFromClipboard(event.clipboardData);
    if (imageFile) {
      event.preventDefault();
      void pasteClipboardImage(imageFile);
      return;
    }
    const text = event.clipboardData?.getData('text') ?? '';
    if (!text) return;
    event.preventDefault();
    void pasteTextToTerminal(text);
  }

  function resumeLiveForUserInput() {
    if (controller.isLiveFollow()) return;
    followLiveTerminalOutput();
  }

  // Resolve once the newly-launched session's terminal input is armed, then
  // write the seed prompt into it. Bounded so a session that never arms (launch
  // failure) does not hang the caller.
  function seedPromptWhenArmed(sessionId: string, text: string, timeoutMs = 8000): Promise<void> {
    return new Promise(resolve => {
      const tryWrite = () => {
        const binding = useTerminalStore.getState().sessionTerminalBindings[sessionId];
        if (!binding?.inputArmed) return false;
        void writeTerminalInput(binding.terminalId, text);
        return true;
      };
      if (tryWrite()) {
        resolve();
        return;
      }
      const unsubscribe = useTerminalStore.subscribe(() => {
        if (tryWrite()) {
          unsubscribe();
          resolve();
        }
      });
      window.setTimeout(() => {
        unsubscribe();
        resolve();
      }, timeoutMs);
    });
  }

  // "Ask an agent about this": spin up a new session under the current focus,
  // seeded with the text. The new session inherits the current session's agent
  // kind + cwd so the context matches. The prompt is typed into the new session
  // but not auto-submitted, keeping it explicit/calm.
  async function askAgentAbout(text: string) {
    const focusId =
      useNavigationStore.getState().selectedFocusId ?? selectedSession?.focusId ?? null;
    if (!focusId) {
      writeLog('Ask an agent: select a focus first.');
      return;
    }
    // ShellSession.agentKind is a free string; coerce to the request's enum.
    const agentKind =
      (selectedSession?.agentKind as CreateSessionRecordRequest['agentKind']) ?? 'cortex_code';
    const cwd = selectedSession?.cwd ?? getUserHome();
    const preview = text.replace(/\s+/g, ' ').trim().slice(0, 40);
    const request: CreateSessionRecordRequest = {
      focusId,
      title: preview ? `Ask: ${preview}` : 'Ask an agent',
      agentKind,
      cwd,
      launchPolicyOverride: null,
    };
    try {
      const snapshot = await createSession(request);
      const created = snapshot.sessions[snapshot.sessions.length - 1];
      useShellStore.getState().setShell(snapshot);
      if (!created) return;
      useNavigationStore.getState().setSelectedSessionId(created.id);
      autostartSession(created);
      await seedPromptWhenArmed(created.id, text);
      writeLog(`Asked a new ${agentKind} session about the selection.`);
    } catch (error) {
      writeLog(`Ask an agent failed: ${errorMessage(error)}`);
    }
  }

  // Services the menu actions run against. Built fresh per menu open so values
  // like input-readiness are current.
  function buildMenuActionDeps(): ActionContextDeps {
    return {
      pasteText: pasteTextToTerminal,
      sendInput: sendTerminalInput,
      pasteClipboardImage: () => pasteClipboardImage(null),
      selectAll: () => interaction.selectAll(),
      clearSelection: () => controller.clearSelection(),
      openExternal: href => openExternalUrl(href),
      askAgent: prompt => askAgentAbout(prompt),
      canSendInput: () => inputReady(),
    };
  }

  // Resolve the right-click target and assemble the menu model.
  function buildContextMenu(menuContext: ContextMenuContext) {
    menuContext.event.preventDefault();
    const composite = controller.getComposite();
    if (!composite) {
      setContextMenu(null);
      return;
    }
    const event = menuContext.event;
    const probe: InteractionProbe = {
      link: menuContext.cell ? controller.linkAt(menuContext.cell) : null,
      cell: menuContext.cell,
      frame: composite,
      surface: controller.getSurface(),
      selection: menuContext.selection,
      selectionText: controller.getSelectionText(),
      modifiers: {
        shift: event.shiftKey,
        meta: event.metaKey,
        ctrl: event.ctrlKey,
        alt: event.altKey,
      },
    };
    const target = resolveTopTarget(probe);
    if (!target) {
      setContextMenu(null);
      return;
    }
    const items = buildMenuItems(target, buildActionContext(buildMenuActionDeps()));
    if (items.length === 0) {
      setContextMenu(null);
      return;
    }
    setContextMenu({ open: true, x: event.clientX, y: event.clientY, items });
  }
  contextMenuHandlerRef.current = buildContextMenu;

  function focusTerminalCanvas(event?: MouseEvent<HTMLElement>) {
    event?.preventDefault();
    controller.focusCanvas();
  }

  function handleTerminalScroll(event: UIEvent<HTMLDivElement>) {
    controller.schedulePaintWindow();
    if (controller.isAutoScrolling()) {
      return;
    }
    const viewport = event.currentTarget;
    if (controller.getLastFrameModes()?.alternateScreen) {
      const target = Math.max(0, viewport.scrollHeight - viewport.clientHeight);
      if (Math.abs(viewport.scrollTop - target) > SCROLL_FOLLOW_EPSILON_PX) {
        viewport.scrollTop = target;
      }
      return;
    }
    const following =
      viewport.scrollTop + viewport.clientHeight >=
      viewport.scrollHeight - SCROLL_FOLLOW_EPSILON_PX;
    controller.setLiveFollow(following);
  }

  // Apply a wheel delta to the terminal. Mouse-tracking apps consume the wheel as
  // input; otherwise scroll back through the cached live buffer. Returns whether
  // it consumed the event, so the caller can preventDefault.
  function applyWheelScroll(delta: {
    deltaY: number;
    deltaMode: number;
    clientX?: number;
    clientY?: number;
    shiftKey?: boolean;
    altKey?: boolean;
    ctrlKey?: boolean;
  }): boolean {
    const surface = controller.getSurface();
    const deltaPixels = terminalWheelDeltaPixels(delta, surface);
    if (deltaPixels === 0) return false;
    const terminalId = useTerminalStore.getState().activeTerminalId;
    const modes = controller.getLastFrameModes();
    if (!terminalId) return false;
    const wheelReports = wheelReportsRef.current;
    if (modes?.mouseTracking && !delta.shiftKey) {
      const canvas = controller.getCanvas();
      const cell =
        canvas && delta.clientX !== undefined && delta.clientY !== undefined
          ? terminalMouseCellFromClientPoint(delta.clientX, delta.clientY, canvas, surface)
          : null;
      if (!cell || !inputReady()) return false;
      if (wheelReports.terminalId !== terminalId) {
        wheelReports.terminalId = terminalId;
        wheelReports.accumulator.reset();
      }
      // One report per cell of pointer travel (scaled to the CLI's rows per
      // report), not one per DOM event: a trackpad swipe is dozens of tiny
      // events that would otherwise each scroll the app a full step.
      const reports = wheelReports.accumulator.take({
        deltaPixels,
        pixelsPerReport: surface.cellHeight * wheelRowsPerReport(selectedSession?.agentKind),
        maxReports: surface.rows,
        now: performance.now(),
      });
      if (reports !== 0) {
        const report = encodeSgrWheelEvent({
          cell,
          direction: reports < 0 ? 'up' : 'down',
          modifiers: { alt: delta.altKey, ctrl: delta.ctrlKey },
        });
        void sendTerminalInput(report.repeat(Math.abs(reports)));
      }
      return true;
    }
    wheelReports.accumulator.reset();
    if (modes?.alternateScreen) {
      // Alternate-screen apps without mouse tracking own the whole screen; there
      // is nothing to scroll back into.
      return true;
    }
    controller.scrollBufferedPixels(deltaPixels);
    return true;
  }

  function handleTerminalWheel(event: WheelEvent<HTMLDivElement>) {
    if (applyWheelScroll(event)) event.preventDefault();
  }
  terminalWheelHandlerRef.current = event => {
    if (applyWheelScroll(event)) event.preventDefault();
  };

  // Edge-to-edge scroll target: the shell forwards wheel events that land in the
  // gaps around the terminal (beside the sidebar, the window padding) so hovering
  // anywhere over the stage scrolls the terminal, not just the grid itself.
  function forwardWheel(delta: { deltaY: number; deltaMode: number }) {
    applyWheelScroll(delta);
  }

  // Move the terminal to a scroll position (0 = top, 1 = bottom of content),
  // driven by the overlay scrollbar's thumb, scrolling within the cached live
  // buffer.
  function scrollToFraction(startFraction: number) {
    const metrics = useTerminalStore.getState().terminalScroll;
    if (!metrics?.scrollable) return;
    const terminalId = useTerminalStore.getState().activeTerminalId;
    if (!terminalId) return;
    const target = Math.round(startFraction * metrics.totalRows);
    const clamped = Math.max(0, Math.min(metrics.totalRows - metrics.viewportRows, target));
    const delta = clamped - metrics.offsetRows;
    if (delta === 0) return;
    if (clamped >= Math.max(0, metrics.totalRows - metrics.viewportRows)) {
      followLiveTerminalOutput();
      return;
    }
    if (delta < 0) controller.setLiveFollow(false);
    controller.scrollBufferedToRow(clamped);
  }

  // Jump back to the live tail and re-pin (the jump-to-bottom button + resume on
  // input). Fully frontend-local: the mirror already holds the latest rows, so
  // re-pinning and snapping the viewport to the tail is all it takes, with no
  // backend round-trip (decisions.md D6).
  function followLiveTerminalOutput() {
    controller.setLiveFollow(true);
    requestAnimationFrame(() => {
      controller.scrollToTail();
      controller.focusCanvas();
    });
  }

  // Newly-created sessions launch as soon as the terminal surface mounts.
  function autostartSession(session: ShellSession, options: { initialPrompt?: string } = {}) {
    let attempts = 0;
    let timer: number;
    const tryLaunch = () => {
      // An inventory response can bind this tab while the canvas mounts.
      // Do not steal focus from a later selection or replay a launch prompt.
      if (useTerminalStore.getState().sessionTerminalBindings[session.id]) return;
      if (!canvasRef.current || !surfaceViewportRef.current) {
        attempts += 1;
        if (attempts <= 12) timer = window.setTimeout(tryLaunch, 25);
        else
          writeLog(
            `Autostart session delayed: terminal surface did not mount for ${session.title}.`,
          );
        return;
      }
      controller.paintCurrent(useNavigationStore.getState().selectedSessionId);
      void launchSession(session, { initialPrompt: options.initialPrompt }).catch(error =>
        writeLog(`Autostart session failed: ${errorMessage(error)}`),
      );
    };
    timer = window.setTimeout(tryLaunch, 0);
    return () => window.clearTimeout(timer);
  }

  return {
    canvasRef,
    terminalTextInputRef,
    surfaceViewportRef,
    attachViewport,
    terminalScrollSpacerRef,
    handleTerminalKeyDown,
    handleTerminalKeyUp,
    handleTerminalCompositionStart,
    handleTerminalCompositionEnd,
    handleTerminalTextInput,
    handleTerminalPaste,
    focusTerminalCanvas,
    handleTerminalScroll,
    handleTerminalWheel,
    followLiveTerminalOutput,
    launchSession,
    activateSession,
    autostartSession,
    contextMenu,
    documentPreview,
    closeContextMenu: () => setContextMenu(null),
    forwardWheel,
    scrollbar: {
      metrics: terminalScroll,
      scrollToFraction,
    },
    clearSurface: () => controller.clear(),
    dropSession: (sessionId: string) => controller.dropSession(sessionId),
    detachSession,
    insertTextIntoSession,
  };
}

// The handle returned by useTerminalSession: the DOM refs the React tree binds,
// the input/scroll handlers, and the session lifecycle senders. Components that
// render the terminal surface accept (a slice of) this so the hook stays the
// single owner of the imperative island.
export type TerminalSession = ReturnType<typeof useTerminalSession>;
