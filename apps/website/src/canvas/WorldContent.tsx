import { Suspense } from 'react';
import { Section } from './Section';
import { Hero } from './hero/Hero';
import { Wrangle } from '../sections/Wrangle';
import { HomeShowcase } from '../sections/HomeShowcase';
import { EveryKindOfWork } from '../sections/EveryKindOfWork';
import { Harness } from '../sections/Harness';
import { Connect } from '../sections/Connect';
import { Devices } from '../sections/Devices';
import { MobileTease } from '../sections/MobileTease';
import { Faq } from '../sections/Faq';
import { Close } from '../sections/Close';

// The heavy half of the scene, split out so it can be lazily imported behind the
// boot. Everything here pulls in @react-three/uikit (all nine section mockups)
// or @react-three/drei (the Hero headline), the bulk of the canvas bundle. The
// boot chunk (Stage: CRT power-on, the R, the loading bar) has none of it and so
// paints as soon as three + the shaders land, while these bytes stream in behind
// the curtain and drive the real loading bar (see canvas/boot/loadSignal.ts).
//
// Rendered inside Stage's live <World> group under a <Suspense fallback={null}>,
// so it shares the one WebGL context and the one CRT post-process. Each <Section>
// positions its content at the same scroll slot the boot chunk would have; the
// hero <Section> here holds only the Hero copy, since the R and loading bar live
// in the boot chunk's own hero <Section>.

// Dev-only escape hatch, matching Stage's old behavior: ?nohome skips the uikit
// home mockup (the heaviest single section) for isolating perf.
const qp = typeof window !== 'undefined' ? new URLSearchParams(window.location.search) : null;
const SKIP_HOME = qp?.has('nohome') ?? false;

export function WorldContent() {
  return (
    <>
      {/* Hero copy + CTA (fades in on transition). Own Suspense so font loading
          can't stall the rest of the scene. Shares the hero slot with the boot
          chunk's R + loading bar. */}
      <Section id="hero">
        <Suspense fallback={null}>
          <Hero />
        </Suspense>
      </Section>

      {/* Content sections, in page order. Each <Section> positions its uikit
          mockup at the right scroll slot via the registry. */}
      <Section id="wrangle">
        <Suspense fallback={null}>
          <Wrangle />
        </Suspense>
      </Section>

      {/* The flagship: the attention-router home (uikit). */}
      {!SKIP_HOME ? (
        <Section id="home">
          <Suspense fallback={null}>
            <HomeShowcase />
          </Suspense>
        </Section>
      ) : null}

      <Section id="work">
        <Suspense fallback={null}>
          <EveryKindOfWork />
        </Suspense>
      </Section>

      <Section id="harness">
        <Suspense fallback={null}>
          <Harness />
        </Suspense>
      </Section>

      <Section id="connect">
        <Suspense fallback={null}>
          <Connect />
        </Suspense>
      </Section>

      <Section id="devices">
        <Suspense fallback={null}>
          <Devices />
        </Suspense>
      </Section>

      <Section id="mobile">
        <Suspense fallback={null}>
          <MobileTease />
        </Suspense>
      </Section>

      <Section id="faq">
        <Suspense fallback={null}>
          <Faq />
        </Suspense>
      </Section>

      <Section id="close">
        <Suspense fallback={null}>
          <Close />
        </Suspense>
      </Section>
    </>
  );
}
