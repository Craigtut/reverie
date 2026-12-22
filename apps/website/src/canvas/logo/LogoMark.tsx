import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import * as THREE from 'three';
import { hexToRgb01, DARK } from '../../brand/tokens';
import { intro } from '../intro';
import { scroll } from '../scroll';
import { tierFor } from '../useViewport';
import { useLogoStore } from './logoStore';

// The Reverie mark, rebuilt as a signed-distance field: a set of rounded "blocks"
// (a left trunk plus stacked prongs, the branching monogram) unioned with a
// smooth-min so the seams become liquid "nerve" connections. Each block morphs
// its width and slides horizontally on a slow eased curve while the smooth union
// keeps everything fused, so the mark reads as parallel agents fanning out and
// staying connected. Rendered into the scene so the CRT post warps it like
// everything else.
//
// Uniforms:
//   uMorph  0..1  how much the blocks breathe/slide (0 = still, 1 = full life)
//   uReveal 0..1  draw-on for the boot sequence (0 = hidden, 1 = fully formed)
//   uGoo    px-ish smooth-union radius in local space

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
uniform float uTime;
uniform float uMorph;
uniform float uReveal;
uniform float uGoo;
uniform float uAmp;
uniform float uSpeed;
uniform vec3 uColor;

// 2D rounded-box SDF (negative inside).
float sdRoundBox(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + r;
  return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}

// Smooth minimum: the goo that fuses adjacent blocks.
float smin(float a, float b, float k) {
  float h = clamp(0.5 + 0.5 * (b - a) / k, 0.0, 1.0);
  return mix(b, a, h) - k * h * (1.0 - h);
}

// One block of the mark. Ambient motion only: each block drifts HORIZONTALLY on
// a slow, low-amplitude sine, phase-offset by its position along the ribbon
// (\`order\`) so neighbors slide at different times. The smooth-min keeps the
// seams connected as they drift, so the connectors stretch like liquid while
// every block keeps its exact size (NO scaling, that's the logo's shape).
float block(vec2 p, vec2 base, vec2 ext, float order, float dir) {
  // Compression breathing: each block eases TOWARD the ribbon's spine (\`dir\` is
  // the sign toward center) and back. Because everything moves inward together,
  // the overlapping necks only ever GROW (they never thin into a stretchy
  // bridge), so we can use a much stronger amplitude for visible movement. A
  // small per-block phase offset makes it a gentle compressing wave. comp is
  // 0..1 (0 = the exact logo at rest, 1 = fully compressed).
  float comp = (0.5 - 0.5 * cos(uTime * uSpeed + order * 1.2)) * uMorph;
  float slide = dir * comp * uAmp;
  vec2 c = base + vec2(slide, 0.0);
  // Fixed-ish corner radius matching the SVG's ~2/32 rounding.
  float r = min(min(ext.x, ext.y) * 0.95, 0.15);
  return sdRoundBox(p - c, ext, r);
}

void main() {
  // Local space: [-1,1], y up, square plane.
  vec2 p = (vUv - 0.5) * 2.0;

  float k = uGoo;

  // The actual Reverie mark, traced from branding/Reverie Logo Update.svg on a
  // 32-unit grid (remapped to local: centered, y-up, /14). A continuous Z/S
  // ribbon: a top bar, an 8x8 square upper-right, a middle bar, an 8x8 square
  // lower-right. The two right blocks are PERFECT SQUARES (half 0.286 each axis),
  // nudged slightly left so they overlap the bars' right ends; the smooth-min
  // fuses those overlaps into the clean rounded bends the SVG outline draws.
  // order = position along the ribbon (drives the traveling pulse).
  // dir = +1 for the left-reaching bars (slide right toward the spine), -1 for
  // the right squares (slide left toward the spine), so they compress together.
  float b1 = block(p, vec2(-0.286, 0.643), vec2(0.571, 0.286), 0.00, 1.0);  // top bar
  float b2 = block(p, vec2(0.515, 0.214), vec2(0.286, 0.286), 0.33, -1.0);  // upper square
  float b3 = block(p, vec2(-0.143, -0.214), vec2(0.429, 0.286), 0.66, 1.0); // middle bar
  float b4 = block(p, vec2(0.515, -0.643), vec2(0.286, 0.286), 1.00, -1.0); // lower square

  float d = smin(b1, b2, k);
  d = smin(d, b3, k);
  d = smin(d, b4, k);

  // Antialiased fill.
  float aa = fwidth(d) + 1e-4;
  float fill = smoothstep(aa, -aa, d);

  // Boot draw-on: reveal blocks from the trunk outward (left to right).
  float revealEdge = mix(-0.9, 1.3, uReveal);
  float revealMask = smoothstep(revealEdge + 0.25, revealEdge - 0.05, p.x);
  fill *= revealMask;

  if (fill <= 0.001) discard;
  gl_FragColor = vec4(uColor, fill);
}
`;

export interface LogoMarkProps {
  // Static mode (used for previews): fixed size/morph/reveal.
  size?: number;
  morph?: number;
  reveal?: number;
  goo?: number;
  color?: string;
  position?: [number, number, number];
  // Auto mode: drive size, y, reveal, and morph from the intro choreography.
  auto?: boolean;
}

export function LogoMark({
  size = 360,
  morph = 1,
  reveal = 1,
  goo = 0.11,
  color = DARK.text,
  position = [0, 0, 0],
  auto = false,
}: LogoMarkProps) {
  const meshRef = useRef<THREE.Mesh>(null);
  const matRef = useRef<THREE.ShaderMaterial>(null);
  const rgb = useMemo(() => hexToRgb01(color), [color]);

  const uniforms = useMemo(
    () => ({
      uTime: { value: 0 },
      uMorph: { value: morph },
      uReveal: { value: reveal },
      uGoo: { value: goo },
      uAmp: { value: 0.08 },
      uSpeed: { value: 0.6 },
      uColor: { value: new THREE.Vector3(rgb[0], rgb[1], rgb[2]) },
    }),
    [],
  );

  useFrame(state => {
    const m = matRef.current;
    const mesh = meshRef.current;
    if (!m || !mesh) return;
    m.uniforms.uTime.value = state.clock.elapsedTime;
    if (auto) {
      m.uniforms.uReveal.value = intro.logoReveal;
      m.uniforms.uMorph.value = intro.logoMorph;
      // On mobile the R is 80% size (it dwarfed the copy at full size), and it
      // rides ~60px higher than its scaled position so the whole hero stack sits
      // up near the top instead of leaving a big empty gap there. The lift is
      // kept in sync with the Hero copy's mobile positions (hero/Hero.tsx).
      const mobile = tierFor(scroll.viewportW) === 'mobile';
      const s = intro.logoScale * (mobile ? 0.8 : 1);
      mesh.scale.set(s, s, 1);
      mesh.position.y = mobile ? intro.logoY * 0.82 + 60 : intro.logoY;
    } else {
      m.uniforms.uReveal.value = reveal;
      m.uniforms.uMorph.value = morph;
      mesh.scale.set(size, size, 1);
    }
    // Live-tunable motion params from the debug store.
    const ls = useLogoStore.getState();
    m.uniforms.uGoo.value = ls.goo;
    m.uniforms.uAmp.value = ls.amp;
    m.uniforms.uSpeed.value = ls.speed;
    (m.uniforms.uColor.value as THREE.Vector3).set(rgb[0], rgb[1], rgb[2]);
  });

  return (
    <mesh ref={meshRef} position={position} scale={[size, size, 1]}>
      <planeGeometry args={[1, 1]} />
      <shaderMaterial
        ref={matRef}
        vertexShader={VERT}
        fragmentShader={FRAG}
        uniforms={uniforms}
        transparent
        depthTest={false}
        depthWrite={false}
      />
    </mesh>
  );
}
