import { Canvas } from '@react-three/fiber';
import { lazy, Suspense, useEffect, useRef } from 'react';
import * as THREE from 'three';
import { DARK } from '../brand/tokens';
import { Post } from './crt/Post';
import { Director } from './Director';
import { DotField } from './hero/DotField';
import { LogoMark } from './logo/LogoMark';
import { LoadingBar } from './boot/LoadingBar';
import { World } from './World';
import { Section } from './Section';
import { Thread } from './Thread';
import { ScrollRig } from './ScrollRig';
import { resetIntro } from './intro';
import { markContentReady } from './boot/loadSignal';

// Match Reverie's raw-WebGL color handling: no Three color management, so the
// authored hex palette appears on screen exactly as written.
THREE.ColorManagement.enabled = false;

// The heavy half of the scene, every uikit section mockup and the drei Hero,
// split into its own chunk and imported lazily, so the boot (this file: three,
// the CRT power-on, the R, the loading bar) paints without waiting on it. The
// import fires when <Suspense> below first renders; markContentReady() flips the
// loading-bar signal the instant those bytes land, and the boot -> hero
// transition waits on that. See canvas/boot/loadSignal.ts and canvas/intro.ts.
const WorldContent = lazy(() =>
  import('./WorldContent').then(m => {
    markContentReady();
    return { default: m.WorldContent };
  }),
);

// The full-screen WebGL stage. Everything visible lives in here so the CRT
// post-process warps it uniformly. The ortho camera is configured so 1 world
// unit = 1 CSS pixel, which keeps layout math intuitive. The dot field and the
// post stay fixed; the <World> holds the hero and every section and scrolls.
export function Stage() {
  const frameRef = useRef<HTMLDivElement>(null);

  // Fresh boot on mount: clear any stale intro/load state (dev HMR, or a canvas
  // retry) so the power-on and loading bar always start from zero.
  useEffect(() => {
    resetIntro();
  }, []);

  // R3F sizes the canvas from a ResizeObserver (react-use-measure). Inside a
  // position:fixed frame it reliably misses its FIRST measurement, so the canvas
  // sticks at its intrinsic 300x150, a black page, and only a later resize
  // event unsticks it. The canvas also doesn't start honoring resizes until its
  // root has initialized (~1s on a cold load, behind the lazy import + three /
  // uikit font work). So nudge it with a resize on a short interval until it
  // measures the real viewport, then stop. Capped so it can never loop forever;
  // genuine window resizes take over once R3F is live.
  useEffect(() => {
    const sized = () => {
      const canvas = frameRef.current?.querySelector('canvas');
      return !!canvas && canvas.height > 150;
    };
    const interval = window.setInterval(() => {
      if (sized()) window.clearInterval(interval);
      else window.dispatchEvent(new Event('resize'));
    }, 150);
    const stop = window.setTimeout(() => window.clearInterval(interval), 6000);
    return () => {
      window.clearInterval(interval);
      window.clearTimeout(stop);
    };
  }, []);

  return (
    // The fixed full-screen frame lives on this plain wrapper, NOT on <Canvas>.
    // R3F applies its own inline styles to the canvas container (position:
    // relative; height:100%), which outrank a .reverie-stage class set on the
    // Canvas, so the class's position:fixed/height:100vh never win and, since
    // Lenis makes <html>/<body> height:auto, height:100% collapses to the
    // canvas's intrinsic 150px and the page looks black. Putting the fixed frame
    // on this wrapper instead lets the class apply cleanly and gives the canvas's
    // default relative 100%/100% a viewport-sized parent to resolve against. (The
    // initial ResizeObserver miss under the fixed frame is handled by the effect
    // above.)
    // aria-hidden: the canvas is pixels, with nothing a screen reader can use.
    // The Fallback DOM underneath is the accessible version of this page and
    // stays in the accessibility tree, so hiding the canvas leaves exactly one
    // readable representation instead of two competing ones.
    <div ref={frameRef} className="reverie-stage" aria-hidden="true">
      <Canvas
        orthographic
        dpr={[1, 2]}
        // Perf step 1 (no visual effect by construction): the default
        // framebuffer only ever receives the final fullscreen composite quad,
        // no geometry edges, so context MSAA/depth/stencil never contribute a
        // pixel. high-performance keeps dual-GPU Macs off the integrated chip.
        gl={{
          antialias: false,
          alpha: false,
          depth: false,
          stencil: false,
          powerPreference: 'high-performance',
        }}
        camera={{ position: [0, 0, 100], zoom: 1, near: 0.1, far: 1000 }}
      >
        <color attach="background" args={[DARK.bgDeep]} />

        {/* Fixed backdrop: ambient field behind everything; does not scroll. */}
        <DotField />

        {/* The scrolling world: the hero, then every section below it. */}
        <World>
          {/* The dotted thread that ties the sections into one continuous story;
            drawn behind the section content, spanning each gap. */}
          <Thread />

          {/* The boot slot. The shared R mark and the retro loading bar are the
            entire visible boot, and they live in this light chunk so the
            power-on paints without waiting on the content bundle. The R carries
            over into the hero; the bar fades out on the transition. */}
          <Section id="hero">
            <LogoMark auto />
            <LoadingBar />
          </Section>

          {/* The heavy content, Hero copy + every section mockup, streams in
            behind the boot as its own lazy chunk (WorldContent) and drives the
            real loading bar. fallback={null}: the boot is what's on screen while
            it loads. */}
          <Suspense fallback={null}>
            <WorldContent />
          </Suspense>
        </World>

        {/* Timeline + scroll + CRT post. */}
        <Director />
        <ScrollRig />
        <Post />
      </Canvas>
    </div>
  );
}
