import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import * as THREE from 'three';
import { hexToRgb01, DARK } from '../brand/tokens';
import { intro } from './intro';
import { scroll } from './scroll';
import { sectionCenterLocalY, sectionHeightPx, type SectionId } from '../sections/registry';
import { tierFor } from './useViewport';

// The thread: continuous streams of light that run down the page and turn the
// gaps between sections into the story itself. Each gap draws N soft filaments
// with comet-shaped packets pouring along them, data/compute flowing into the
// next idea. At each gap the strand count changes to enact the next section:
// one stream fans out into a dozen entering "run a dozen at once", the dozen
// converge back into one entering Home, one splits into four for the project
// cards, and so on.
//
// Authoring notes (why it looks the way it does):
// - Filaments are gaussians of TRUE perpendicular distance (slope-corrected),
//   so diagonal runs keep their width instead of thinning into debris.
// - Packets ride each fiber at its own speed/period/phase (hash by strand), so
//   the field never moves in lockstep and never freezes; scrolling adds shear
//   on top of the always-on motion.
// - The material blends ADDITIVELY and packet heads exceed the CRT bloom
//   threshold, so the existing post chain gives them real glow, and strands
//   sum where they meet, convergence points brighten on their own.

interface GapDef {
  from: SectionId;
  to: SectionId;
  strandsTop: number;
  strandsBot: number;
  spreadTop: number;
  spreadBot: number;
  // Horizontal center of the trunk at each end, to follow side layouts (e.g.
  // Home's mockup sits right of center, Mobile's phone left of center).
  xTop?: number;
  xBot?: number;
  // Distance from each section's center to this segment's start/end.
  padTop?: number;
  padBot?: number;
}

const GAPS: GapDef[] = [
  {
    from: 'hero',
    to: 'wrangle',
    strandsTop: 1,
    strandsBot: 12,
    spreadTop: 0,
    spreadBot: 600,
    padTop: 330,
    padBot: 250,
  },
  {
    from: 'wrangle',
    to: 'home',
    strandsTop: 12,
    strandsBot: 1,
    spreadTop: 600,
    spreadBot: 0,
    xBot: 170,
    padTop: 270,
    padBot: 240,
  },
  {
    from: 'home',
    to: 'work',
    strandsTop: 1,
    strandsBot: 4,
    spreadTop: 0,
    spreadBot: 620,
    xTop: 170,
    padTop: 290,
    padBot: 240,
  },
  {
    from: 'work',
    to: 'harness',
    strandsTop: 4,
    strandsBot: 3,
    spreadTop: 620,
    spreadBot: 460,
    padTop: 270,
    padBot: 230,
  },
  {
    from: 'harness',
    to: 'connect',
    strandsTop: 3,
    strandsBot: 2,
    spreadTop: 460,
    spreadBot: 400,
    padTop: 230,
    padBot: 250,
  },
  {
    from: 'connect',
    to: 'devices',
    strandsTop: 2,
    strandsBot: 3,
    spreadTop: 400,
    spreadBot: 520,
    padTop: 280,
    padBot: 250,
  },
  {
    from: 'devices',
    to: 'mobile',
    strandsTop: 3,
    strandsBot: 1,
    spreadTop: 520,
    spreadBot: 0,
    xBot: -170,
    padTop: 280,
    padBot: 290,
  },
  // A gap must span exactly one section boundary. Listing mobile -> close here
  // while faq sits between them drew the thread straight down through the FAQ
  // columns, over the text.
  {
    from: 'mobile',
    to: 'faq',
    strandsTop: 1,
    strandsBot: 1,
    spreadTop: 0,
    spreadBot: 0,
    xTop: -170,
    padTop: 310,
    padBot: 300,
  },
  {
    from: 'faq',
    to: 'close',
    strandsTop: 1,
    strandsBot: 1,
    spreadTop: 0,
    spreadBot: 0,
    padTop: 300,
    padBot: 200,
  },
];

// All planes share one width; strand x-offsets live in the shader's local px.
const PLANE_W = 820;

const VERT = /* glsl */ `
varying vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
`;

const FRAG = /* glsl */ `
precision highp float;
varying vec2 vUv;
uniform float uTopN;
uniform float uBotN;
uniform float uSpreadTop;
uniform float uSpreadBot;
uniform float uXTop;
uniform float uXBot;
uniform float uW;
uniform float uH;
uniform float uTime;
uniform float uScroll;
uniform float uSeed;
uniform float uOpacity;
uniform vec3 uColor;

float hash1(float n) {
  return fract(sin(n * 127.1 + uSeed * 311.7) * 43758.5453);
}

// Strand i's x among n strands, centered on xc; a single strand sits at xc.
float strandX(float i, float n, float spread, float xc) {
  float f = n > 1.0 ? (i + 0.5) / n - 0.5 : 0.0;
  return xc + f * spread;
}

void main() {
  // Local px: x centered, y = 0 at the segment top growing downward.
  vec2 p = vec2((vUv.x - 0.5) * uW, (1.0 - vUv.y) * uH);
  float t = clamp(p.y / max(uH, 1.0), 0.0, 1.0);
  // One smooth S-curve across the whole travel, no flat holds, no kinks.
  float tEase = t * t * (3.0 - 2.0 * t);
  float dEase = 6.0 * t * (1.0 - t);

  float glow = 0.0;
  float nMax = max(uTopN, uBotN);
  for (int i = 0; i < 12; i++) {
    float fi = float(i);
    if (fi >= nMax) break;
    // A strand beyond one side's count emerges from / merges into that side's
    // trunk center.
    float xt = fi < uTopN ? strandX(fi, uTopN, uSpreadTop, uXTop) : uXTop;
    float xb = fi < uBotN ? strandX(fi, uBotN, uSpreadBot, uXBot) : uXBot;
    float x = mix(xt, xb, tEase);

    // True perpendicular distance to the stream, so diagonal runs keep their
    // width instead of thinning out.
    float slope = (xb - xt) * dEase / max(uH, 1.0);
    float dPerp = abs(p.x - x) / sqrt(1.0 + slope * slope);

    // The fiber: a soft continuous filament.
    float fil = exp(-dPerp * dPerp / 2.6);

    // Packets: comet-shaped pulses (hot head, exponential tail behind) pouring
    // down the fiber. Per-strand speed/period/phase so the field never moves
    // in lockstep; scroll shears it forward on top of the always-on drift.
    float v = 33.0 + 54.0 * hash1(fi * 1.31 + 1.0);
    float per = 90.0 + 90.0 * hash1(fi * 2.17 + 7.0);
    float s = (uTime * v + uScroll * (0.15 + 0.3 * hash1(fi + 3.0)) + hash1(fi * 5.7) * per * 4.0 - p.y) / per;
    float packet = exp(-fract(s) * 5.5);
    // A second, quieter train at a different cadence keeps it from strobing.
    packet += 0.45 * exp(-fract(s * 0.53 + 0.37) * 9.0);

    // The at-rest path is barely-there; the comets carry nearly all the light,
    // so the eye follows the flow, not a printed line.
    glow += fil * (0.045 + 1.6 * packet);
  }

  // Soft handoff at both ends so the streams pour out of / into the sections.
  glow *= smoothstep(0.0, 0.09, t) * smoothstep(1.0, 0.91, t);
  float a = glow * uOpacity;
  if (a <= 0.004) discard;
  gl_FragColor = vec4(uColor, a);
}
`;

function GapSegment({ gap, seed }: { gap: GapDef; seed: number }) {
  const meshRef = useRef<THREE.Mesh>(null);
  const matRef = useRef<THREE.ShaderMaterial>(null);
  const rgb = useMemo(() => hexToRgb01(DARK.text), []);

  const uniforms = useMemo(
    () => ({
      uTopN: { value: gap.strandsTop },
      uBotN: { value: gap.strandsBot },
      uSpreadTop: { value: gap.spreadTop },
      uSpreadBot: { value: gap.spreadBot },
      uXTop: { value: gap.xTop ?? 0 },
      uXBot: { value: gap.xBot ?? 0 },
      uW: { value: PLANE_W },
      uH: { value: 1 },
      uTime: { value: 0 },
      uScroll: { value: 0 },
      uSeed: { value: seed },
      uOpacity: { value: 0 },
      uColor: { value: new THREE.Vector3(rgb[0], rgb[1], rgb[2]) },
    }),
    [],
  );

  useFrame(state => {
    const mesh = meshRef.current;
    const mat = matRef.current;
    if (!mesh || !mat) return;
    const h = scroll.viewportH;
    const w = scroll.viewportW;
    const u = mat.uniforms;
    const mobile = tierFor(w) === 'mobile';

    // On mobile the sections stack and center, so two things change vs. desktop.
    // (1) Placement: the pads scale to the (taller) mobile slots so the segment
    // sits in the seam BETWEEN two sections' content instead of running through
    // it, this is what was landing in the wrong place before. PAD_FRAC is how
    // close to the slot edge each end lands (higher = shorter, more clearance).
    // (2) The fan is kept but tamed: the big 12-wide fan is capped to a few
    // strands, the spread is contained to the screen so it stops spraying light
    // off both edges, and the ±170 side offsets (which followed desktop side
    // layouts) drop to center. The strand-count STORY still reads, one fans to
    // a few, the few converge back, just at a phone-sized scale.
    let padTop: number;
    let padBot: number;
    if (mobile) {
      const PAD_FRAC = 0.86;
      const MAX_STRANDS = 5;
      // Keep the fan within the content column (a margin each side of center).
      const maxSpread = Math.max(0, w - 140);
      padTop = (sectionHeightPx(gap.from, h, w) / 2) * PAD_FRAC;
      padBot = (sectionHeightPx(gap.to, h, w) / 2) * PAD_FRAC;
      u.uTopN.value = Math.min(gap.strandsTop, MAX_STRANDS);
      u.uBotN.value = Math.min(gap.strandsBot, MAX_STRANDS);
      u.uSpreadTop.value = Math.min(gap.spreadTop, maxSpread);
      u.uSpreadBot.value = Math.min(gap.spreadBot, maxSpread);
      u.uXTop.value = 0;
      u.uXBot.value = 0;
    } else {
      padTop = gap.padTop ?? 260;
      padBot = gap.padBot ?? 240;
      u.uTopN.value = gap.strandsTop;
      u.uBotN.value = gap.strandsBot;
      u.uSpreadTop.value = gap.spreadTop;
      u.uSpreadBot.value = gap.spreadBot;
      u.uXTop.value = gap.xTop ?? 0;
      u.uXBot.value = gap.xBot ?? 0;
    }

    // Segment spans from below `from`'s content to above `to`'s heading.
    const yTop = sectionCenterLocalY(gap.from, h, w) - padTop;
    const yBot = sectionCenterLocalY(gap.to, h, w) + padBot;
    const height = yTop - yBot;
    const visible = height > 24;
    mesh.visible = visible;
    if (!visible) return;
    mesh.position.y = (yTop + yBot) / 2;
    mesh.scale.set(PLANE_W, height, 1);
    u.uH.value = height;
    u.uTime.value = state.clock.elapsedTime;
    u.uScroll.value = scroll.px;
    // Additive over near-black: packet heads clear the bloom threshold and the
    // post chain glows them; the base filament stays a quiet fiber. Only exists
    // once the hero has settled; a hair quieter on mobile where it runs closer
    // to the copy.
    u.uOpacity.value = (mobile ? 0.82 : 0.9) * intro.heroReveal;
  });

  return (
    <mesh ref={meshRef} renderOrder={-5} position={[0, 0, -3]}>
      <planeGeometry args={[1, 1]} />
      <shaderMaterial
        ref={matRef}
        vertexShader={VERT}
        fragmentShader={FRAG}
        uniforms={uniforms}
        transparent
        blending={THREE.AdditiveBlending}
        depthTest={false}
        depthWrite={false}
      />
    </mesh>
  );
}

export function Thread() {
  return (
    <>
      {GAPS.map((gap, i) => (
        <GapSegment key={`${gap.from}-${gap.to}`} gap={gap} seed={i + 1} />
      ))}
    </>
  );
}
