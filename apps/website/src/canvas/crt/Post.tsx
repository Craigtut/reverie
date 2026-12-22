import { useThree, useFrame } from '@react-three/fiber';
import { useEffect, useMemo } from 'react';
import * as THREE from 'three';
import { FullScreenQuad } from 'three/examples/jsm/postprocessing/Pass.js';
import {
  useCrtStore,
  lerpParams,
  BOOT_PRESET,
  curvatureScaleForWidth,
  type CrtParams,
} from './crtStore';
import { FULLSCREEN_VERT, FINAL_FRAG, GRAIN_FRAG, BRIGHT_FRAG, BLUR_FRAG } from './crtShaders';
import { hexToRgb01, DARK } from '../../brand/tokens';
import { intro, bootFx } from '../intro';
import { scroll } from '../scroll';
import { liveWarp, warpNdc } from './warp';
import { signalCanvasLive } from '../ready';
import { perfFlags } from './perfFlags';

function makeRT(w: number, h: number, samples = 0) {
  const rt = new THREE.WebGLRenderTarget(Math.max(1, w), Math.max(1, h), {
    minFilter: THREE.LinearFilter,
    magFilter: THREE.LinearFilter,
    depthBuffer: false,
    stencilBuffer: false,
    type: THREE.UnsignedByteType,
  });
  if (samples) rt.samples = samples;
  return rt;
}

function rawMat(fragmentShader: string, uniforms: Record<string, THREE.IUniform>) {
  return new THREE.RawShaderMaterial({
    glslVersion: THREE.GLSL3,
    vertexShader: FULLSCREEN_VERT,
    fragmentShader,
    uniforms,
    depthTest: false,
    depthWrite: false,
  });
}

// The CRT post-process. Owns the render loop (useFrame priority 1, which disables
// R3F's auto-render): renders the scene to a content target, runs the optional
// grain/flicker pre-pass and the bloom pre-pass, then composites everything
// through the barrel warp to the screen. Params are eased toward the Zustand
// target each frame so boot/glass/section transitions are smooth.
export function Post({ background = DARK.bgDeep }: { background?: string }) {
  const gl = useThree(s => s.gl);
  const scene = useThree(s => s.scene);
  const camera = useThree(s => s.camera);
  const setEvents = useThree(s => s.setEvents);

  // Send the pointer through the same barrel warp as the picture before
  // raycasting, so hitboxes sit under what the user actually sees. This is the
  // stock web compute (offsetX/Y -> NDC) with warpNdc spliced in; see warp.ts.
  useEffect(() => {
    setEvents({
      compute: (event, state) => {
        state.pointer.set(
          (event.offsetX / state.size.width) * 2 - 1,
          -(event.offsetY / state.size.height) * 2 + 1,
        );
        warpNdc(state.pointer);
        state.raycaster.setFromCamera(state.pointer, state.camera);
      },
    });
  }, [setEvents]);

  const ctx = useMemo(() => {
    const ds = gl.getDrawingBufferSize(new THREE.Vector2());
    const w = ds.x;
    const h = ds.y;
    const content = makeRT(w, h, 4);
    const scratch = makeRT(w, h);
    const bloomA = makeRT(Math.floor(w / 2), Math.floor(h / 2));
    const bloomB = makeRT(Math.floor(w / 2), Math.floor(h / 2));

    const finalMat = rawMat(FINAL_FRAG, {
      uContent: { value: null },
      uBloomTex: { value: null },
      uResolution: { value: new THREE.Vector2(w, h) },
      uCurvature: { value: 0 },
      uAberration: { value: 0 },
      uVignette: { value: 0 },
      uScanline: { value: 0 },
      uScanlineScale: { value: 3 },
      uMask: { value: 0 },
      uMaskScale: { value: 3 },
      uBloom: { value: 0 },
      uBrightness: { value: 1 },
      uPowerX: { value: 0 },
      uPowerY: { value: 0 },
      uGlow: { value: 0 },
      uGlowY: { value: 0 },
      // Tube corner radius as a fraction of the short screen edge. Constant, so
      // it's not part of CrtParams; tune here.
      uCorner: { value: 0.02 },
      uBackground: { value: new THREE.Vector3() },
    });
    const grainMat = rawMat(GRAIN_FRAG, {
      uContent: { value: null },
      uResolution: { value: new THREE.Vector2(w, h) },
      uTime: { value: 0 },
      uGrain: { value: 0 },
      uFlicker: { value: 0 },
      uJitter: { value: 0 },
    });
    const brightMat = rawMat(BRIGHT_FRAG, {
      uContent: { value: null },
      uThreshold: { value: 0.6 },
    });
    const blurMat = rawMat(BLUR_FRAG, {
      uContent: { value: null },
      uDirection: { value: new THREE.Vector2() },
    });

    return {
      content,
      scratch,
      bloomA,
      bloomB,
      finalMat,
      grainMat,
      brightMat,
      blurMat,
      quad: new FullScreenQuad(),
      current: { ...BOOT_PRESET } as CrtParams,
      size: new THREE.Vector2(w, h),
    };
  }, [gl]);

  useEffect(
    () => () => {
      ctx.content.dispose();
      ctx.scratch.dispose();
      ctx.bloomA.dispose();
      ctx.bloomB.dispose();
      ctx.finalMat.dispose();
      ctx.grainMat.dispose();
      ctx.brightMat.dispose();
      ctx.blurMat.dispose();
      ctx.quad.dispose();
    },
    [ctx],
  );

  const bg = useMemo(() => hexToRgb01(background), [background]);

  useFrame((state, delta) => {
    const renderer = state.gl;

    // Live MSAA A/B (DebugPanel): reallocate the content target when the flag
    // flips so the change is visible instantly, same frame, same scene.
    const wantSamples = perfFlags.contentMsaa ? 4 : 0;
    if (ctx.content.samples !== wantSamples) {
      ctx.content.samples = wantSamples;
      ctx.content.dispose();
    }

    // Resize the targets if the drawing buffer changed.
    const ds = renderer.getDrawingBufferSize(new THREE.Vector2());
    if (ds.x !== ctx.size.x || ds.y !== ctx.size.y) {
      ctx.size.copy(ds);
      ctx.content.setSize(ds.x, ds.y);
      ctx.scratch.setSize(ds.x, ds.y);
      ctx.bloomA.setSize(Math.max(1, Math.floor(ds.x / 2)), Math.max(1, Math.floor(ds.y / 2)));
      ctx.bloomB.setSize(Math.max(1, Math.floor(ds.x / 2)), Math.max(1, Math.floor(ds.y / 2)));
    }

    // Ease the live params toward the target (frame-rate independent).
    const { target, approach } = useCrtStore.getState();
    const t = Math.min(1, 1 - Math.exp(-approach * delta));
    ctx.current = lerpParams(ctx.current, target, t);
    const p = ctx.current;
    const time = state.clock.elapsedTime;

    // Ease the barrel bulge down on narrow viewports (see crtStore). Used for
    // both the shader sample and the pointer warp so hitboxes still track.
    const curvature = p.curvature * curvatureScaleForWidth(scroll.viewportW);

    // The scripted CRT ignition (dot -> line -> raster). Neutral after boot.
    const fx = bootFx(intro.elapsed);

    // Publish the live warp so pointer events bend with the picture.
    liveWarp.curvature = curvature;
    liveWarp.powerX = fx.powerX;
    liveWarp.powerY = fx.powerY;

    const prevTarget = renderer.getRenderTarget();
    renderer.autoClear = true;

    // 1. Scene -> content target.
    renderer.setRenderTarget(ctx.content);
    renderer.render(scene, camera);

    // 2. Grain/flicker/jitter pre-pass (only when animated).
    let source = ctx.content.texture;
    if (p.grain > 0 || p.flicker > 0 || fx.jitter > 0) {
      const u = ctx.grainMat.uniforms;
      u.uContent.value = ctx.content.texture;
      u.uResolution.value.set(ctx.size.x, ctx.size.y);
      u.uTime.value = time;
      u.uGrain.value = p.grain;
      u.uFlicker.value = p.flicker;
      u.uJitter.value = fx.jitter;
      ctx.quad.material = ctx.grainMat;
      renderer.setRenderTarget(ctx.scratch);
      ctx.quad.render(renderer);
      source = ctx.scratch.texture;
    }

    // 3. Bloom pre-pass: bright extract -> two separable blur iterations (H
    // then V, then again at double step). The final pass adds this AFTER the
    // phosphor mask as glass diffusion, so the radius has to comfortably span
    // a mask triad to refill it, one 5-tap pass is too tight.
    let bloomTex: THREE.Texture = source;
    let bloomAmt = 0;
    if (p.bloom > 0) {
      ctx.brightMat.uniforms.uContent.value = source;
      ctx.brightMat.uniforms.uThreshold.value = p.bloomThreshold;
      ctx.quad.material = ctx.brightMat;
      renderer.setRenderTarget(ctx.bloomA);
      ctx.quad.render(renderer);

      ctx.blurMat.uniforms.uContent.value = ctx.bloomA.texture;
      ctx.blurMat.uniforms.uDirection.value.set(1 / ctx.bloomA.width, 0);
      ctx.quad.material = ctx.blurMat;
      renderer.setRenderTarget(ctx.bloomB);
      ctx.quad.render(renderer);

      ctx.blurMat.uniforms.uContent.value = ctx.bloomB.texture;
      ctx.blurMat.uniforms.uDirection.value.set(0, 1 / ctx.bloomB.height);
      renderer.setRenderTarget(ctx.bloomA);
      ctx.quad.render(renderer);

      ctx.blurMat.uniforms.uContent.value = ctx.bloomA.texture;
      ctx.blurMat.uniforms.uDirection.value.set(2 / ctx.bloomA.width, 0);
      renderer.setRenderTarget(ctx.bloomB);
      ctx.quad.render(renderer);

      ctx.blurMat.uniforms.uContent.value = ctx.bloomB.texture;
      ctx.blurMat.uniforms.uDirection.value.set(0, 2 / ctx.bloomB.height);
      renderer.setRenderTarget(ctx.bloomA);
      ctx.quad.render(renderer);

      bloomTex = ctx.bloomA.texture;
      bloomAmt = p.bloom;
    }

    // 4. Final composite -> screen.
    const u = ctx.finalMat.uniforms;
    u.uContent.value = source;
    u.uBloomTex.value = bloomTex;
    u.uResolution.value.set(ctx.size.x, ctx.size.y);
    u.uCurvature.value = curvature;
    u.uAberration.value = p.aberration;
    u.uVignette.value = p.vignette;
    u.uScanline.value = p.scanline;
    u.uScanlineScale.value = Math.max(1, p.scanlineScale);
    u.uMask.value = p.mask;
    u.uMaskScale.value = Math.max(1, p.maskScale);
    u.uBloom.value = bloomAmt;
    u.uBrightness.value = p.brightness * fx.brightness;
    u.uPowerX.value = fx.powerX;
    u.uPowerY.value = fx.powerY;
    u.uGlow.value = fx.glow;
    u.uGlowY.value = fx.glowY;
    (u.uBackground.value as THREE.Vector3).set(bg[0], bg[1], bg[2]);
    ctx.quad.material = ctx.finalMat;
    renderer.setRenderTarget(null);
    ctx.quad.render(renderer);

    renderer.setRenderTarget(prevTarget);

    // The canvas now owns the screen. Signalled from here, after the composite
    // to the default framebuffer, because this is the first moment anything is
    // actually visible, mounting, context creation, and shader compilation all
    // complete earlier and would lift the boot curtain onto a blank canvas.
    signalCanvasLive();
  }, 1);

  return null;
}
