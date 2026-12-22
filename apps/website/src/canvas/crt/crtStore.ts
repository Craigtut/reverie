import { create } from 'zustand';

// CRT post-process parameters, ported from Reverie's terminalCrt.ts. One shared
// barrel curvature so the convex-glass bulge is constant; the cosmetic layers
// (bloom, scanlines, mask, grain, flicker) differ between the calm always-on
// "glass" look and the cranked "boot" look.
export interface CrtParams {
  curvature: number;
  aberration: number;
  vignette: number;
  scanline: number;
  scanlineScale: number;
  mask: number;
  // Width of one mask channel column in device px. 1 = Lottes-style per-pixel
  // columns (the physically plausible pitch); >1 zooms the triads for effect.
  maskScale: number;
  bloom: number;
  bloomThreshold: number;
  grain: number;
  flicker: number;
  // Overall brightness multiplier for the steady state. 1 = normal. (The boot
  // ignition surge/darkness is scripted separately: intro.ts bootFx multiplies
  // on top of this in the Post.)
  brightness: number;
}

// The always-on site glass. A touch more barrel than Reverie's terminal (this is
// a showpiece, not a place to read code), still calm. The mask/scanline/bloom
// numbers assume the linear-light Lottes-style final pass: the mask is far
// gentler per unit strength than the old binary one (e.g. 0.4 ≈ lit channel
// 1.2x / unlit 0.8x per device-px column), and bloom is linearized and added
// after the mask, so it runs hotter than the old gamma-space add.
// Values hand-tuned in the dev panel (Craig, 2026-07-22).
export const GLASS_PRESET: CrtParams = {
  // Radial barrel: much smaller numbers than the old per-axis form. Reverie's
  // terminal glass is 0.025; a touch stronger here since this is a showpiece.
  curvature: 0.068,
  aberration: 0.004,
  vignette: 0.32,
  scanline: 0.24,
  scanlineScale: 4,
  mask: 0.68,
  maskScale: 1.5,
  bloom: 1.52,
  bloomThreshold: 0.48,
  grain: 0.14,
  flicker: 0.035,
  brightness: 1.3,
};

// The boot-sequence look: same bulge, everything cranked. Heavy bloom,
// scanlines, a strong phosphor mask, grain, a whisper of flicker. Even cranked,
// the Lottes-style mask never carves channels to zero, so bright boot text
// stays readable instead of splitting into rainbow stripes.
export const BOOT_PRESET: CrtParams = {
  curvature: 0.09,
  aberration: 0.004,
  vignette: 0.4,
  scanline: 0.32,
  scanlineScale: 3,
  mask: 0.85,
  maskScale: 1,
  bloom: 1.8,
  bloomThreshold: 0.35,
  grain: 0.06,
  flicker: 0.04,
  brightness: 1,
};

// Barrel curvature multiplier by viewport width. The convex-glass bulge reads as
// a tube on a wide screen, but on a phone the same radial warp bows the edges in
// and shoves content (and text) past the visible edge. So full strength at/above
// the md breakpoint (768), easing down to ~half by ~380px and holding there.
// Applied to the live curvature in Post (both the shader and the pointer warp),
// so it composes with the boot/glass lerp instead of touching the presets.
export function curvatureScaleForWidth(width: number): number {
  const hi = 768;
  const lo = 380;
  const t = (width - lo) / (hi - lo);
  const c = t < 0 ? 0 : t > 1 ? 1 : t;
  return 0.5 + 0.5 * c;
}

export function lerpParams(a: CrtParams, b: CrtParams, t: number): CrtParams {
  const m = (x: number, y: number) => x + (y - x) * t;
  return {
    curvature: m(a.curvature, b.curvature),
    aberration: m(a.aberration, b.aberration),
    vignette: m(a.vignette, b.vignette),
    scanline: m(a.scanline, b.scanline),
    scanlineScale: m(a.scanlineScale, b.scanlineScale),
    mask: m(a.mask, b.mask),
    maskScale: m(a.maskScale, b.maskScale),
    bloom: m(a.bloom, b.bloom),
    bloomThreshold: m(a.bloomThreshold, b.bloomThreshold),
    grain: m(a.grain, b.grain),
    flicker: m(a.flicker, b.flicker),
    brightness: m(a.brightness, b.brightness),
  };
}

interface CrtState {
  // The target the post-process eases toward each frame. Boot / hero / sections
  // set this; the Post component lerps the live params toward it.
  target: CrtParams;
  // How fast to approach the target (per-second exponential factor). Higher =
  // snappier. The boot sequence drives this for fast/slow beats.
  approach: number;
  setTarget: (p: Partial<CrtParams>, approach?: number) => void;
  setPreset: (p: CrtParams, approach?: number) => void;
}

export const useCrtStore = create<CrtState>(set => ({
  // Start on the boot cosmetics; the screen still opens dark because the
  // scripted ignition (intro.ts bootFx) holds brightness at 0 until the tube
  // "warms up".
  target: BOOT_PRESET,
  approach: 3,
  setTarget: (p, approach) =>
    set(s => ({ target: { ...s.target, ...p }, approach: approach ?? s.approach })),
  setPreset: (p, approach) => set(s => ({ target: p, approach: approach ?? s.approach })),
}));
