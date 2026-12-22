import { useMemo, useRef } from 'react';
import { Content } from '@react-three/uikit';
import { useFrame } from '@react-three/fiber';
import * as THREE from 'three';
import { usePalette } from '../../brand/theme';
import { hexToRgb01, type Palette } from '../../brand/tokens';
import type { SessionState } from './StateDot';

// The product's live state glyph, ported from reverie/apps/desktop/web/
// stateField.ts: a 5x5 dot constellation whose size + glow are a function of a
// per-state motion field, so states read by motion *type*, not just color:
//
//   working   - a soft presence gliding across the lattice (green)
//   waiting   - rhythmic rings pinging outward from a lit core (amber)
//   errored   - the same rings, faster and red
//   finished  - one bloom that settles into an even, bright, still lattice
//   idle      - a dim, still, center-weighted seed
//
// The product renders this on 2D canvases via one shared offscreen GL context;
// here everything already lives in the R3F canvas, so each glyph is a single
// small quad whose fragment shader evaluates the same field per dot. uikit's
// <Content> handles layout sizing, render order, and clipping.

const STATE_CODE: Record<SessionState, number> = {
  working: 1,
  waiting: 2,
  errored: 3,
  finished: 4,
  idle: 5,
};

// Status color per state, same mapping as the product's stateField colors:
// working reads green, waiting amber, errored red; finished and idle stay in
// the neutral text family (the motion, not a hue, is what sets them apart).
// Idle sits one step dimmer than the product so background tiles recede.
function glyphColor(state: SessionState, p: Palette): string {
  switch (state) {
    case 'working':
      return p.good;
    case 'waiting':
      return p.warn;
    case 'errored':
      return p.bad;
    case 'finished':
      return p.text2;
    case 'idle':
    default:
      return p.text3;
  }
}

const REDUCE_MOTION =
  typeof window !== 'undefined' &&
  window.matchMedia?.('(prefers-reduced-motion: reduce)').matches === true;

const VERT = /* glsl */ `
varying vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
`;

// The per-state field is a verbatim port of stateField.ts's vertex field();
// only the drawing differs (per-pixel over one quad instead of instanced dot
// quads, since a 5x5 loop per fragment is nothing at these sizes).
const FRAG = /* glsl */ `
precision highp float;
varying vec2 vUv;
uniform int uState;
uniform float uTime;
uniform float uAge;
uniform float uSeed;
uniform vec3 uColor;

float hash(vec2 p){ return fract(sin(dot(p, vec2(127.1, 311.7))) * 43758.5453); }
float vnoise(vec2 p){
  vec2 i = floor(p); vec2 f = fract(p);
  float a = hash(i), b = hash(i+vec2(1.0,0.0)), c = hash(i+vec2(0.0,1.0)), d = hash(i+vec2(1.0,1.0));
  vec2 u = f*f*(3.0-2.0*f);
  return mix(mix(a,b,u.x), mix(c,d,u.x), u.y);
}

void field(vec2 g, out float s, out float b){
  float r = length(g);
  float core = smoothstep(1.1, 0.0, r);
  if (uState == 1) {            // working: drifting gaussian presence
    vec2 c = 0.52 * vec2(sin(uTime*0.55 + uSeed), sin(uTime*0.43 + uSeed*1.7 + 1.0));
    float d = length(g - c);
    float blob = exp(-d*d / 0.30);
    float n = 0.07 * (vnoise(g*1.6 + uTime*0.35 + uSeed) - 0.5);
    s = clamp(0.10 + 0.90*blob + n, 0.0, 1.0);
    b = clamp(0.14 + 0.86*blob, 0.0, 1.0);
  } else if (uState == 2 || uState == 3) { // waiting / errored: pinging rings
    float speed = uState == 3 ? 4.6 : 3.2;
    float sharp = uState == 3 ? 5.0 : 4.0;
    float pulse = 0.80 + 0.20 * sin(uTime * speed);
    float coreLit = smoothstep(0.72, 0.0, r);
    float wave = 0.5 + 0.5 * sin(r*6.3 - uTime*speed);
    float ring = pow(wave, sharp) * smoothstep(1.25, 0.1, r);
    float m = max(coreLit, ring);
    s = clamp(0.30 + 0.70*m, 0.0, 1.0);
    b = clamp((0.50 + 0.50*m) * pulse, 0.20, 1.0);
  } else if (uState == 4) {     // finished: bloom once, settle to an even lattice
    float settle = smoothstep(0.0, 1.1, uAge);
    float bloomR = uAge * 1.35;
    float bloom = pow(0.5 + 0.5*sin((r - bloomR)*6.0), 6.0) * (1.0 - settle);
    float even = 0.32 + 0.50 * smoothstep(1.5, 0.0, r);
    s = clamp(mix(0.24, even, settle) + bloom*0.5, 0.0, 1.0);
    b = clamp(mix(0.26, even, settle) + bloom*0.5, 0.0, 1.0);
  } else {                      // idle: still, dim, center-weighted seed
    s = 0.18 + 0.48 * core;
    b = 0.13 + 0.40 * core;
  }
}

void main(){
  vec2 p = (vUv - 0.5) * 2.0;
  float acc = 0.0;
  for (int row = 0; row < 5; row++) {
    for (int col = 0; col < 5; col++) {
      vec2 g = vec2(float(col), float(row)) * 0.5 - 1.0;
      float s; float b;
      field(g, s, b);
      // Round the square lattice into a soft disc: corners drop away, edge
      // midpoints dim a touch (same envelope as the product).
      float env = smoothstep(1.5, 0.82, length(g));
      s *= env;
      b *= env;
      float radius = max(0.2 * s, 1e-3);
      float d = length(p - g * 0.66) / radius;
      float disc = smoothstep(0.82, 0.56, d);
      float halo = smoothstep(1.0, 0.5, d) * 0.13;
      acc += clamp(disc + halo, 0.0, 1.0) * b;
    }
  }
  float a = clamp(acc, 0.0, 1.0);
  if (a <= 0.004) discard;
  gl_FragColor = vec4(uColor, a);
}
`;

export function StateCellGlyph({
  state,
  size = 20,
  seed,
}: {
  state: SessionState;
  size?: number;
  // Stable phase offset so a field of glyphs never moves in lockstep. Pass an
  // index when rendering a list; defaults to a random per-mount phase.
  seed?: number;
}) {
  const p = usePalette();
  const seedRef = useRef(seed ?? 1 + Math.random() * 9);
  const prevStateRef = useRef(state);
  // Start "old" so a glyph that mounts already-finished sits settled instead of
  // playing its bloom to an empty room; a live change still plays it.
  const changedAtRef = useRef(-4);
  const rgb = useMemo(() => hexToRgb01(glyphColor(state, p)), [state, p]);

  const material = useMemo(() => {
    const m = new THREE.ShaderMaterial({
      vertexShader: VERT,
      fragmentShader: FRAG,
      uniforms: {
        uState: { value: STATE_CODE[state] },
        uTime: { value: seedRef.current },
        uAge: { value: 4 },
        uSeed: { value: seedRef.current },
        uColor: { value: new THREE.Vector3(1, 1, 1) },
      },
      transparent: true,
      depthWrite: false,
    });
    // uikit's <Content> applies its appearance to every descendant mesh via
    // material.color/.opacity, and ShaderMaterial has neither by default. Give
    // it a color so that write is a no-op instead of a crash (the shader never
    // reads it; state color arrives through uColor).
    (m as unknown as { color: THREE.Color }).color = new THREE.Color(1, 1, 1);
    return m;
    // Initial values only; useFrame keeps the uniforms live.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  useFrame(({ clock }) => {
    const t = clock.elapsedTime;
    if (prevStateRef.current !== state) {
      prevStateRef.current = state;
      changedAtRef.current = t;
    }
    material.uniforms.uState.value = STATE_CODE[state];
    // Reduced motion holds a fixed, calm phase per glyph (the finished bloom is
    // skipped by pinning age past the settle window).
    material.uniforms.uTime.value = REDUCE_MOTION ? seedRef.current : t + seedRef.current;
    material.uniforms.uAge.value = REDUCE_MOTION ? 4 : Math.max(0, t - changedAtRef.current);
    material.uniforms.uColor.value.set(rgb[0], rgb[1], rgb[2]);
  });

  return (
    <Content width={size} height={size} flexShrink={0}>
      <mesh material={material}>
        <planeGeometry args={[1, 1]} />
      </mesh>
    </Content>
  );
}
