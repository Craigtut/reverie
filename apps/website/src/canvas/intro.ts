// The intro choreography, as one mutable singleton the canvas components read
// each frame (in useFrame) instead of via React props, so the boot -> hero
// sequence drives smoothly without re-rendering the tree. The <Director> calls
// tick() once per frame; LogoMark, LoadingBar, and Hero read these fields, and
// the CRT Post reads bootFx() for the power-on.

import { loadSignal } from './boot/loadSignal';

export type Stage = 'boot' | 'transition' | 'hero';

export interface IntroState {
  stage: Stage;
  logoReveal: number; // 0..1 R draw-on during power-up
  logoMorph: number; // 0..1 how much the R breathes (ramps in as it settles)
  logoScale: number; // px size of the R
  logoY: number; // px, world-y of the R (origin center, y up)
  bootProgress: number; // 0..1 loading bar fill
  loadingOpacity: number; // 0..1 loading-bar group fade
  heroReveal: number; // 0..1 headline / sub / CTA fade + rise
  elapsed: number; // seconds since the intro started
  skip: number; // debug: seconds added to the clock to fast-forward the intro
}

// Boot vs hero anchor values for the R, interpolated across the transition.
const LOGO_BOOT_SCALE = 460;
const LOGO_HERO_SCALE = 280;
const LOGO_BOOT_Y = 70;
const LOGO_HERO_Y = 156;

export const intro: IntroState = {
  stage: 'boot',
  logoReveal: 0,
  logoMorph: 0,
  logoScale: LOGO_BOOT_SCALE,
  logoY: LOGO_BOOT_Y,
  bootProgress: 0,
  loadingOpacity: 1,
  heroReveal: 0,
  elapsed: 0,
  skip: 0,
};

const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);
const lerp = (a: number, b: number, t: number) => a + (b - a) * t;
const easeOut = (t: number) => 1 - (1 - t) ** 3;
const easeInOut = (t: number) => (t < 0.5 ? 4 * t * t * t : 1 - (-2 * t + 2) ** 3 / 2);
// Overshoots to ~1.1 then settles back to 1, the raster blooms past full
// height and snaps into place as the high voltage regulates.
const easeOutBack = (t: number) => {
  const c1 = 1.70158;
  const c3 = c1 + 1;
  return 1 + c3 * (t - 1) ** 3 + c1 * (t - 1) ** 2;
};

// ---------------------------------------------------------------------------
// The CRT ignition, modeled on what a real tube does when you flip the switch:
// a beat of nothing while the heater warms, then the phosphor dot ignites at
// center, deflection comes up (the dot sweeps out into the hot horizontal
// line), the vertical coil kicks in and the line snaps open into the full
// raster with an elastic overshoot, jittery until sync locks. The famous slow
// collapse-to-a-line is a power-OFF phenomenon; power-ON is its energetic
// reverse and it is FAST, the whole ignition below runs 0.73s, and the visible
// vertical snap is ~100ms of it.
// ---------------------------------------------------------------------------
const IGNITE = 0.14; // black: the heater warming (do not shorten to zero)
const DOT_DUR = 0.16; // the warm-up dot glowing at center
const LINE_DUR = 0.13; // the dot sweeps out into the horizontal line
const RASTER_DUR = 0.3; // the line snaps open vertically (with overshoot)

// The collapsed raster, as a fraction of the tube. Not zero: the beam spot has
// a real size, which the shader floors these against so a fully collapsed
// raster is a round dot rather than a sliver. DOT_X is small enough that at any
// aspect >= 1 the spot floor is what governs, the shader works in
// screen-height units, so a larger value would stretch the dot into a capsule
// on wide viewports and leave it round on narrow ones. It therefore has to stay
// below the shader's `spot` after aspect scaling; shrink one and check the other.
const DOT_X = 0.001;
const DOT_Y = 0.01;

export interface BootFx {
  powerX: number; // horizontal deflection 0..1 (fraction of tube width lit)
  powerY: number; // vertical deflection 0..1 (overshoots past 1 while settling)
  glow: number; // the hot beam's own light: 1 while collapsed -> 0 as video arrives
  glowY: number; // EXTRA halo spread as the line dissolves; 0 until the snap
  brightness: number; // display multiplier: 0 cold -> 1 nominal
  jitter: number; // vertical-hold sample offset, decaying as sync locks
}

const NEUTRAL: BootFx = { powerX: 1, powerY: 1, glow: 0, glowY: 0, brightness: 1, jitter: 0 };
const COLD: BootFx = {
  powerX: DOT_X,
  powerY: DOT_Y,
  glow: 0,
  glowY: 0,
  brightness: 0,
  jitter: 0,
};

export function bootFx(t: number): BootFx {
  const tI = t - IGNITE;
  if (tI <= 0) return COLD;
  if (tI > 1.2) return NEUTRAL;

  const lineT = clamp01((tI - DOT_DUR) / LINE_DUR);
  const rasterT = clamp01((tI - DOT_DUR - LINE_DUR) / RASTER_DUR);
  const tR = Math.max(0, tI - DOT_DUR - LINE_DUR); // seconds since raster began

  const powerX = DOT_X + (1 - DOT_X) * easeOut(lineT);
  const powerY = rasterT > 0 ? DOT_Y + (1 - DOT_Y) * easeOutBack(rasterT) : DOT_Y;

  // The cathode strikes in ~90ms. It settles to nominal and stops there: the
  // picture behind the boot is near-black, so a surge past 1 never brightened
  // the picture, it only blew the ignition light below out to a white page.
  const strike = easeOut(clamp01(tI / 0.09));
  const brightness = strike * (1 + 0.15 * Math.exp(-tR * 3));

  // The hot beam's own light: full while the raster is a dot/line, gone within
  // ~250ms of the snap. This IS the ignition flash.
  const glow = strike * (tR > 0 ? Math.exp(-tR * 16) : 1);

  // The line does NOT open with the raster. A tube carrying a live signal shows
  // the picture the moment deflection comes up; the white field everyone
  // pictures is what a tube with NO signal does, and stretched across the whole
  // glass it is exactly the wash that made this read as a white page rather
  // than a screen. So the line stays a line and dissolves in place, phosphor
  // persistence of the stripe the beam just painted, while the raster opens
  // behind it, its halo spreading a few percent of the height on the way out.
  // This is EXTRA spread added to the shader's own halo radius, not an absolute
  // extent, and it stays at 0 until the snap. Handing the shader a non-zero
  // floor here padded the halo through the dot and line stages, where the whole
  // point is that the line is a hairline.
  const BAND_MAX = 0.075;
  const glowY = rasterT > 0 ? BAND_MAX * easeOut(clamp01(tR / (RASTER_DUR * 1.2))) : 0;

  // Vertical hold hunting for sync, decaying once the raster is open.
  const jitter = tR > 0 ? 0.008 * Math.exp(-tR * 4) : 0;

  return { powerX, powerY, glow, glowY, brightness, jitter };
}

// Timeline anchors (seconds). The logo starts drawing as the raster settles.
// Every beat is choreographed against the ignition above rather than parked on
// a stopwatch: on a warm cache the bar fills at 1.15 and the R lands at 1.25,
// the finished pose holds a beat to 1.47, and the hero is fully in at 2.15,
// a little over half the 4.0 this used to take.
const REVEAL_START = 0.7;
const REVEAL_DUR = 0.55;
const LOAD_START = 0.7;
// How long the bar takes to ease up to its holding cap while the content chunk
// is still downloading. Not a completion time: the bar only reaches full once
// the bytes actually land (loadSignal.ready), see below.
const LOAD_DUR = 1.6;
const TRANS_DUR = 0.68;

// The bar eases to this cap while content is in flight, so it never reads 100%
// until the download is genuinely done. On arrival it completes from wherever it
// is up to 1.0 over COMPLETE_DUR.
const BAR_CAP = 0.9;
const COMPLETE_DUR = 0.45;
// The signature power-on always plays for at least this long, even on a warm
// cache where the content chunk is already present. A slow connection extends
// the boot past this; it never shortens it. Kept just past the moment the R and
// the bar both land, so the floor reads as a held frame rather than a wait.
const MIN_BOOT_DWELL = 1.35;
// A short beat holding the full bar before the reveal begins.
const SETTLE_AFTER_FULL = 0.12;

// Captured once, when the boot is allowed to hand off to the hero: the moment
// the bar is full, the minimum dwell has elapsed, and content is present. Null
// until then, which is what keeps the intro parked in its boot pose.
let transStart: number | null = null;

// Reset the mutable timeline state for a fresh boot (Stage mount / dev HMR), so
// a remount doesn't inherit a stale transition anchor or load flag.
export function resetIntro() {
  transStart = null;
  loadSignal.ready = false;
  loadSignal.readyElapsed = -1;
  loadSignal.barAtReady = 0;
  intro.bootProgress = 0;
  intro.heroReveal = 0;
  intro.loadingOpacity = 1;
  intro.logoScale = LOGO_BOOT_SCALE;
  intro.logoY = LOGO_BOOT_Y;
  intro.logoMorph = 0;
  intro.stage = 'boot';
}

export function tickIntro(t: number) {
  intro.elapsed = t;

  // R draws on from the stem outward as the tube warms up.
  intro.logoReveal = easeOut(clamp01((t - REVEAL_START) / REVEAL_DUR));

  // Capture the instant the content chunk landed, and the bar value at that
  // instant, so the completion ramp starts from wherever the bar had eased to.
  if (loadSignal.ready && loadSignal.readyElapsed < 0) {
    loadSignal.readyElapsed = t;
    loadSignal.barAtReady = intro.bootProgress;
  }

  // Loading bar: an honest download meter. While the content chunk is in flight
  // it eases toward BAR_CAP and holds there (never a false 100%); once the bytes
  // arrive it completes to full over COMPLETE_DUR from where it had reached.
  if (!loadSignal.ready) {
    intro.bootProgress = Math.min(BAR_CAP, easeInOut(clamp01((t - LOAD_START) / LOAD_DUR)));
  } else {
    // Never before LOAD_START: on a warm cache the chunk can land during the
    // ignition, and a bar that completes before it is on screen is a bar that
    // never appears to run at all.
    const from = Math.max(loadSignal.readyElapsed, LOAD_START);
    const c = clamp01((t - from) / COMPLETE_DUR);
    intro.bootProgress = lerp(loadSignal.barAtReady, 1, c);
  }

  // Arm the boot -> hero handoff once the bar is full, the floor dwell has
  // passed, and content is present. Captured once; from here the reveal runs on
  // its own clock relative to transStart.
  const barFull = intro.bootProgress >= 0.999;
  if (transStart === null && loadSignal.ready && barFull && t >= MIN_BOOT_DWELL) {
    transStart = t + SETTLE_AFTER_FULL;
  }

  // Still booting: hold the pre-transition pose (big centered R, full bar, no
  // hero). This is what a slow connection lingers on while content downloads.
  if (transStart === null) {
    intro.heroReveal = 0;
    intro.loadingOpacity = 1;
    intro.logoScale = LOGO_BOOT_SCALE;
    intro.logoY = LOGO_BOOT_Y;
    intro.logoMorph = 0;
    intro.stage = 'boot';
    return;
  }

  // Transition: R settles smaller/higher, loading fades, hero copy rises in.
  const trans = clamp01((t - transStart) / TRANS_DUR);
  const te = easeInOut(trans);
  intro.heroReveal = te;
  intro.loadingOpacity = 1 - clamp01((t - transStart) / 0.3);
  intro.logoScale = lerp(LOGO_BOOT_SCALE, LOGO_HERO_SCALE, te);
  intro.logoY = lerp(LOGO_BOOT_Y, LOGO_HERO_Y, te);

  // Breathing ramps in as the R settles into the hero.
  intro.logoMorph = clamp01((t - transStart + 0.3) / 1.2);

  intro.stage = trans < 1 ? 'transition' : 'hero';
}
