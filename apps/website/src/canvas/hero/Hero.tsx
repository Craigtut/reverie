import { Text } from '@react-three/drei';
import { useFrame } from '@react-three/fiber';
import { useMemo, useRef } from 'react';
import * as THREE from 'three';
import { DARK, hexToRgb01 } from '../../brand/tokens';
import { downloadLabel, downloadUrl, PLATFORM_LABEL } from '../../brand/links';
import { otherPlatform, usePlatform } from '../../brand/platform';
import { HERO } from '../../content/page';
import { intro } from '../intro';
import { useViewport } from '../useViewport';

// The hero copy + CTA, rendered in-canvas (MSDF text via troika) under the CRT
// glass. The R mark itself is the shared LogoMark in the Stage (it carries over
// from the boot), so the hero only owns the words and the button. Everything
// fades and rises in on intro.heroReveal, lightly staggered.

// Font: troika's built-in default for now. The fontsource Inter woff/woff2 fail
// to parse in this troika build and leave Text permanently suspended (which
// freezes the R3F loop). TODO: ship Inter as a troika-parseable TTF + preloadFont
// so it never suspends. Tracked as a polish item.
const INTER_600 = undefined as unknown as string;
const INTER_400 = undefined as unknown as string;

const clamp01 = (x: number) => (x < 0 ? 0 : x > 1 ? 1 : x);

// Rounded-rect button background: a hairline rim + faint fill, the Reverie
// rim-lit panel language in miniature.
const BTN_FRAG = /* glsl */ `
precision highp float;
varying vec2 vUv;
uniform vec2 uSize;
uniform float uOpacity;
uniform float uRadius;
uniform float uHover;
uniform vec3 uColor;
float sdRoundBox(vec2 p, vec2 b, float r) {
  vec2 q = abs(p) - b + r;
  return min(max(q.x, q.y), 0.0) + length(max(q, vec2(0.0))) - r;
}
void main() {
  vec2 p = (vUv - 0.5) * uSize;
  float d = sdRoundBox(p, uSize * 0.5 - 1.5, uRadius);
  float aa = fwidth(d) + 1e-4;
  float fill = smoothstep(aa, -aa, d);
  float ring = smoothstep(aa, -aa, abs(d) - 1.3);
  float a = (fill * (0.08 + 0.10 * uHover) + ring * (0.8 + 0.2 * uHover)) * uOpacity;
  if (a <= 0.002) discard;
  gl_FragColor = vec4(uColor, a);
}
`;
const BTN_VERT = /* glsl */ `
varying vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = projectionMatrix * modelViewMatrix * vec4(position, 1.0);
}
`;

export function Hero() {
  const groupRef = useRef<THREE.Group>(null);
  const headRef = useRef<any>(null);
  const subRef = useRef<any>(null);
  const ctaLabelRef = useRef<any>(null);
  const hintRef = useRef<any>(null);
  const btnMatRef = useRef<THREE.ShaderMaterial>(null);

  const hoverRef = useRef(false);

  // The button offers the visitor's own platform; the line under it names the
  // other one and downloads that instead.
  const platform = usePlatform();
  const other = otherPlatform(platform);
  const openUrl = (url: string) => {
    if (intro.heroReveal > 0.5 && typeof window !== 'undefined') {
      window.open(url, '_blank', 'noopener');
    }
  };
  const pointer = (on: boolean) => () => {
    document.body.style.cursor = on ? 'pointer' : '';
  };

  // The hero copy is drei text (no uikit breakpoints). Rather than uniformly
  // scaling the whole desktop block down to fit a phone, which made the copy
  // tiny next to the un-scaled R, mobile authors the hero at its own real font
  // sizes and wraps the headline/body to the viewport width. Wide keeps the
  // desktop composition unchanged. Positions are the world-y of each element's
  // middle (origin = viewport center, y up); they're tuned per tier so the
  // stack stays tight under the (now smaller) R.
  const { width, tier } = useViewport();
  const mobile = tier === 'mobile';
  const cfg = mobile
    ? {
        // Lifted ~60px vs. dead-center so the stack sits higher and the top of
        // the page isn't a big empty gap above the R. Keep the R's mobile logoY
        // (LogoMark) lifted by the same amount so it stays over the headline.
        headSize: 33,
        headY: 6,
        headMaxW: Math.max(220, width - 56),
        subSize: 16.5,
        subY: -92,
        subMaxW: Math.max(220, width - 56),
        btnW: 240,
        btnH: 54,
        btnY: -186,
        btnLabel: 16,
        hintSize: 13.5,
        hintY: -236,
      }
    : {
        headSize: 46,
        headY: -46,
        headMaxW: 920,
        subSize: 20,
        subY: -136,
        subMaxW: 450,
        btnW: 250,
        btnH: 54,
        btnY: -222,
        btnLabel: 17,
        hintSize: 14,
        hintY: -300,
      };
  const { btnW, btnH } = cfg;

  const rgb = useMemo(() => hexToRgb01(DARK.text), []);
  const btnUniforms = useMemo(
    () => ({
      uSize: { value: new THREE.Vector2(btnW, btnH) },
      uOpacity: { value: 0 },
      uRadius: { value: 14 },
      uHover: { value: 0 },
      uColor: { value: new THREE.Vector3(rgb[0], rgb[1], rgb[2]) },
    }),
    [],
  );

  useFrame(() => {
    const hr = intro.heroReveal;
    if (groupRef.current) groupRef.current.position.y = (1 - hr) * -18;

    const set = (ref: any, op: number) => {
      const t = ref?.current;
      if (t && t.fillOpacity !== op) {
        t.fillOpacity = op;
        // troika applies fillOpacity on sync; only runs during the ~1s fade.
        t.sync?.();
      }
    };
    set(headRef, clamp01((hr - 0.0) / 0.5));
    set(subRef, clamp01((hr - 0.15) / 0.5));
    set(ctaLabelRef, clamp01((hr - 0.3) / 0.5));
    set(hintRef, clamp01((hr - 0.55) / 0.5));
    if (btnMatRef.current) {
      const u = btnMatRef.current.uniforms;
      u.uOpacity.value = clamp01((hr - 0.3) / 0.5);
      // Keep the rounded-rect shader in sync with the current tier's button size.
      (u.uSize.value as THREE.Vector2).set(cfg.btnW, cfg.btnH);
      // Ease the hover brighten in/out so it feels lit, not switched.
      const target = hoverRef.current ? 1 : 0;
      u.uHover.value += (target - u.uHover.value) * 0.18;
    }
  });

  return (
    <group ref={groupRef}>
      <Text
        ref={headRef}
        font={INTER_600}
        fontSize={cfg.headSize}
        position={[0, cfg.headY, 0]}
        color={DARK.text}
        anchorX="center"
        anchorY="middle"
        textAlign="center"
        maxWidth={cfg.headMaxW}
        lineHeight={1.16}
        letterSpacing={-0.02}
        fillOpacity={0}
      >
        {HERO.heading}
      </Text>

      <Text
        ref={subRef}
        font={INTER_400}
        fontSize={cfg.subSize}
        position={[0, cfg.subY, 0]}
        color={DARK.text2}
        anchorX="center"
        anchorY="middle"
        textAlign="center"
        maxWidth={cfg.subMaxW}
        letterSpacing={-0.01}
        fillOpacity={0}
      >
        {HERO.body}
      </Text>

      {/* CTA button */}
      <group position={[0, cfg.btnY, 0]}>
        <mesh scale={[btnW, btnH, 1]}>
          <planeGeometry args={[1, 1]} />
          <shaderMaterial
            ref={btnMatRef}
            vertexShader={BTN_VERT}
            fragmentShader={BTN_FRAG}
            uniforms={btnUniforms}
            transparent
            depthTest={false}
            depthWrite={false}
          />
        </mesh>
        {/* Invisible hit target: the shader mesh draws the button, this plane
            makes it clickable (R3F raycast) once the hero has revealed. */}
        <mesh
          scale={[btnW, btnH, 1]}
          position={[0, 0, 2]}
          onClick={() => openUrl(downloadUrl(platform))}
          onPointerOver={() => {
            hoverRef.current = true;
            document.body.style.cursor = 'pointer';
          }}
          onPointerOut={() => {
            hoverRef.current = false;
            document.body.style.cursor = '';
          }}
        >
          <planeGeometry args={[1, 1]} />
          <meshBasicMaterial
            transparent
            opacity={0}
            colorWrite={false}
            depthTest={false}
            depthWrite={false}
          />
        </mesh>
        <Text
          ref={ctaLabelRef}
          font={INTER_600}
          fontSize={cfg.btnLabel}
          position={[0, 0, 1]}
          color={DARK.text}
          anchorX="center"
          anchorY="middle"
          letterSpacing={-0.01}
          fillOpacity={0}
        >
          {downloadLabel(platform)}
        </Text>
      </group>

      <Text
        ref={hintRef}
        font={INTER_400}
        fontSize={cfg.hintSize}
        position={[0, cfg.hintY, 0]}
        color={DARK.text2}
        anchorX="center"
        anchorY="middle"
        letterSpacing={0.01}
        fillOpacity={0}
        onClick={() => openUrl(downloadUrl(other))}
        onPointerOver={pointer(true)}
        onPointerOut={pointer(false)}
      >
        {`Also available for ${PLATFORM_LABEL[other]}`}
      </Text>
    </group>
  );
}
