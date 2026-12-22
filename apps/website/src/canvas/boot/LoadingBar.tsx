import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import * as THREE from 'three';
import { hexToRgb01, DARK } from '../../brand/tokens';
import { intro } from '../intro';

// A squared-off, segmented retro loading bar (like an old OS boot meter). A thin
// frame with discrete cells that light up left-to-right as intro.bootProgress
// fills. Sharp corners on purpose. Fades out (intro.loadingOpacity) on the
// transition to the hero.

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
uniform vec2 uSize;
uniform float uProgress;
uniform float uOpacity;
uniform vec3 uColor;

void main() {
  vec2 p = vUv * uSize;
  float border = 2.0;
  float pad = 6.0;

  // Frame ring: inside the plane but outside the padded interior.
  float innerX = step(border, p.x) * step(p.x, uSize.x - border);
  float innerY = step(border, p.y) * step(p.y, uSize.y - border);
  float inner = innerX * innerY;
  float frame = (1.0 - inner);

  // Segmented fill area.
  float segArea =
    step(pad, p.x) * step(p.x, uSize.x - pad) *
    step(pad, p.y) * step(p.y, uSize.y - pad);
  float innerW = uSize.x - 2.0 * pad;
  float localX = (p.x - pad) / innerW;
  float segs = 24.0;
  float cell = fract(localX * segs);
  float isBar = step(0.22, cell);          // gap between cells
  float lit = step(localX, uProgress);     // cells up to progress are lit
  float seg = segArea * isBar;

  float alpha = frame * 0.45 + seg * mix(0.10, 1.0, lit);
  alpha *= uOpacity;
  if (alpha <= 0.002) discard;
  gl_FragColor = vec4(uColor, alpha);
}
`;

export function LoadingBar({
  width = 380,
  height = 22,
  y = -210,
  color = DARK.text,
}: {
  width?: number;
  height?: number;
  y?: number;
  color?: string;
}) {
  const matRef = useRef<THREE.ShaderMaterial>(null);
  const rgb = useMemo(() => hexToRgb01(color), [color]);
  const uniforms = useMemo(
    () => ({
      uSize: { value: new THREE.Vector2(width, height) },
      uProgress: { value: 0 },
      uOpacity: { value: 1 },
      uColor: { value: new THREE.Vector3(rgb[0], rgb[1], rgb[2]) },
    }),
    [],
  );

  useFrame(() => {
    const m = matRef.current;
    if (!m) return;
    m.uniforms.uProgress.value = intro.bootProgress;
    m.uniforms.uOpacity.value = intro.loadingOpacity;
    (m.uniforms.uSize.value as THREE.Vector2).set(width, height);
  });

  return (
    <mesh position={[0, y, 1]} scale={[width, height, 1]}>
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
