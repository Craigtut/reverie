import type * as THREE from 'three';

// The pointer half of the CRT warp.
//
// The final pass displays the pixel at screen uv `vUv` by SAMPLING the rendered
// scene at `crtCurve(vUv)` (see crtShaders.ts). So a button that lives at scene
// position P is painted on screen wherever crtCurve maps back to P, near the
// edges that can be tens of pixels away from where an unwarped raycast thinks it
// is. R3F's default event compute knows nothing about the post-process, so hover
// and click land on the pre-warp geometry and drift from what the user sees.
//
// The fix is to push the pointer through the SAME forward mapping the shader
// uses before raycasting: content = crtCurve(screen). Conveniently the warp is
// defined on `uv * 2 - 1`, which is exactly NDC, and the radial factor depends
// only on r², so it drops straight onto state.pointer with no aspect or
// y-flip reconciliation.
//
// Mirroring shader math in JS is a duplication hazard: if crtCurve or the power
// ramp in crtShaders.ts changes, warpNdc has to change with it.

// Live warp state, written by <Post> each frame (curvature eases between the
// boot and glass presets, and the power ramp squeezes the raster during the
// ignition), read by the event compute below.
export const liveWarp = {
  curvature: 0,
  powerX: 1,
  powerY: 1,
};

// Mirror of crtCurve() + the power-on deflection ramp, in NDC instead of uv.
// Barrel: c *= (1 + k·c·c) / (1 + 2k). Ramp: the raster occupies the center
// power fraction of the tube, so the content coordinate is the glass coordinate
// divided by it.
export function warpNdc(pointer: THREE.Vector2) {
  const { curvature: k, powerX, powerY } = liveWarp;
  const r2 = pointer.x * pointer.x + pointer.y * pointer.y;
  const s = (1 + k * r2) / (1 + 2 * k);
  pointer.set((pointer.x * s) / Math.max(powerX, 1e-4), (pointer.y * s) / Math.max(powerY, 1e-4));
}
