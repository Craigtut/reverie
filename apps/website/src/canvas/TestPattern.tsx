import { useThree } from '@react-three/fiber';
import { useMemo } from 'react';
import * as THREE from 'three';

// A temporary calibration pattern: a warm grid plus a few bright blocks, sized to
// the viewport. Used only to verify the CRT warp / vignette / bloom / aberration
// before the real boot + hero land. Delete once the hero exists.
const FRAG = /* glsl */ `
varying vec2 vUv;
uniform vec2 uRes;
void main() {
  vec2 uv = vUv;
  vec3 bg = vec3(0.043, 0.039, 0.035);
  vec3 line = vec3(0.937, 0.913, 0.874);

  // Grid lines every ~64px.
  vec2 px = uv * uRes;
  vec2 g = abs(fract(px / 64.0) - 0.5);
  float grid = smoothstep(0.49, 0.5, max(g.x, g.y)) * 0.10;

  vec3 col = mix(bg, line, grid);

  // A few bright blocks to drive bloom + aberration.
  for (int i = 0; i < 3; i++) {
    vec2 c = vec2(0.3 + 0.2 * float(i), 0.5);
    vec2 d = abs(uv - c);
    float block = step(d.x, 0.06) * step(d.y, 0.06);
    col = mix(col, line, block);
  }

  // A centered bright bar.
  float bar = step(abs(uv.y - 0.5), 0.012) * step(abs(uv.x - 0.5), 0.35);
  col = mix(col, line, bar);

  gl_FragColor = vec4(col, 1.0);
}
`;

const VERT = /* glsl */ `
varying vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
`;

export function TestPattern() {
  const size = useThree(s => s.size);
  const viewport = useThree(s => s.viewport);
  const mat = useMemo(
    () =>
      new THREE.ShaderMaterial({
        vertexShader: VERT,
        fragmentShader: FRAG,
        uniforms: { uRes: { value: new THREE.Vector2(size.width, size.height) } },
        depthTest: false,
      }),
    [],
  );
  mat.uniforms.uRes.value.set(size.width, size.height);
  // Size the plane in world units (the ortho frustum is ~2 units, not pixels).
  return (
    <mesh material={mat} scale={[viewport.width, viewport.height, 1]}>
      <planeGeometry args={[1, 1]} />
    </mesh>
  );
}
