// Real content-load progress for the boot loading bar.
//
// The heavy content chunk (every uikit section mockup + the drei Hero) is
// imported lazily while the CRT powers on. This singleton records the moment
// its bytes arrive, so the loading bar can reflect the actual download instead
// of a fixed timer, and the boot -> hero transition can wait for the content to
// be present rather than firing on a stopwatch.
//
// Read/written from the frame loop (intro.tickIntro) and from the lazy import's
// resolution (Stage), so it is a plain mutable singleton like `intro`, no
// React state, no re-renders.

export interface LoadSignal {
  /** The content chunk has downloaded and its module has evaluated. */
  ready: boolean;
  /** Intro-clock seconds at which `ready` first became true. -1 until captured. */
  readyElapsed: number;
  /** bootProgress value captured at the instant content became ready. */
  barAtReady: number;
}

export const loadSignal: LoadSignal = {
  ready: false,
  readyElapsed: -1,
  barAtReady: 0,
};

/** Called when the lazy content chunk resolves. Idempotent. */
export function markContentReady(): void {
  loadSignal.ready = true;
}

/** Reset for a fresh boot (Stage mount / dev HMR). */
export function resetLoadSignal(): void {
  loadSignal.ready = false;
  loadSignal.readyElapsed = -1;
  loadSignal.barAtReady = 0;
}
