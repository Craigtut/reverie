import { useFrame, useThree } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import * as THREE from 'three';
import { hexToRgb01, DARK } from '../../brand/tokens';
import { intro } from '../intro';

// The signature ambient dot field: a dim lattice of cream dots that breathe very
// slowly behind everything. Quiet by design (per docs/design-vision.md: static-
// dim, no twinkle). Fades in as the hero settles. Full-viewport plane drawn
// first/behind, then warped with everything else by the CRT.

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
uniform vec2 uRes;
uniform float uTime;
uniform float uOpacity;
uniform vec3 uColor;

float hash(vec2 p) {
  return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}

void main() {
  vec2 p = vUv * uRes;
  float spacing = 28.0;
  vec2 cell = mod(p, spacing) - spacing * 0.5;
  vec2 id = floor(p / spacing);

  // Each dot breathes on its own slow phase; a large, slow radial wave adds a
  // faint sense of life across the field.
  float n = hash(id);
  float breathe = 0.5 + 0.5 * sin(uTime * 0.35 + n * 6.2831);
  float wave = 0.5 + 0.5 * sin(uTime * 0.15 - length(vUv - 0.5) * 6.0);

  float d = length(cell);
  float dot = smoothstep(1.5, 0.4, d);
  float a = dot * mix(0.04, 0.14, breathe * 0.7 + wave * 0.3) * uOpacity;
  if (a <= 0.002) discard;
  gl_FragColor = vec4(uColor, a);
}
`;

export function DotField({ color = DARK.dotBright }: { color?: string }) {
  const meshRef = useRef<THREE.Mesh>(null);
  const matRef = useRef<THREE.ShaderMaterial>(null);
  const viewport = useThree(s => s.viewport);
  const size = useThree(s => s.size);
  const rgb = useMemo(() => hexToRgb01(color), [color]);

  const uniforms = useMemo(
    () => ({
      uRes: { value: new THREE.Vector2(size.width, size.height) },
      uTime: { value: 0 },
      uOpacity: { value: 0 },
      uColor: { value: new THREE.Vector3(rgb[0], rgb[1], rgb[2]) },
    }),
    [],
  );

  useFrame(state => {
    const m = matRef.current;
    if (!m) return;
    m.uniforms.uTime.value = state.clock.elapsedTime;
    (m.uniforms.uRes.value as THREE.Vector2).set(size.width, size.height);
    // Fade in with the hero, hold at a low ambient level.
    m.uniforms.uOpacity.value = intro.heroReveal;
  });

  return (
    <mesh
      ref={meshRef}
      position={[0, 0, -5]}
      scale={[viewport.width, viewport.height, 1]}
      renderOrder={-10}
    >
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
