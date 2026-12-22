// GLSL for the CRT post chain, ported from Reverie's apps/desktop/web/terminalCrt.ts
// and adapted for Three render targets (RT textures are bottom-left origin and
// match the fullscreen-quad uv, so no Y reconciliation is needed here, unlike the
// terminal's content FBO). These feed RawShaderMaterial with glslVersion GLSL3,
// so we declare attributes/uniforms/outputs ourselves and Three injects nothing.

// Fullscreen pass: the FullScreenQuad plane spans [-1,1] in XY, so we output
// position directly and pass uv straight through.
export const FULLSCREEN_VERT = /* glsl */ `
precision highp float;
in vec3 position;
in vec2 uv;
out vec2 vUv;
void main() {
  vUv = uv;
  gl_Position = vec4(position.xy, 0.0, 1.0);
}
`;

// True radial Brown-Conrady barrel (the shader.se shape, matching Reverie's
// terminalCrt.ts): every point is pushed out by 1 + k·r² with r² = x² + y², so
// the whole surface bows like a sphere section (edge midpoints curve too, not
// just the corners). Normalized by the corner factor (1 + 2k) so the warped
// image is anchored at the screen corners: the glass fills the whole viewport
// (no bezel inset on the edges) and the bulge instead crops a little content at
// the edge midpoints, real CRT overscan, the raster running past the glass.
const CRT_CURVE = /* glsl */ `
vec2 crtCurve(vec2 uv, float k) {
  vec2 c = uv * 2.0 - 1.0;
  c *= (1.0 + k * dot(c, c)) / (1.0 + 2.0 * k);
  return c * 0.5 + 0.5;
}
`;

// Final composite: barrel warp + chromatic aberration, then the tube optics in
// LINEAR light (phosphor mask, scanlines, glass-diffusion bloom, vignette),
// re-encoded to display space and blended over the rounded bezel. Samples the
// (already grain/flicker'd) content texture.
export const FINAL_FRAG = /* glsl */ `
precision highp float;
in vec2 vUv;
out vec4 outColor;

uniform sampler2D uContent;
uniform sampler2D uBloomTex;
uniform vec2 uResolution;
uniform float uCurvature;
uniform float uAberration;
uniform float uVignette;
uniform float uScanline;
uniform float uScanlineScale;
uniform float uMask;
uniform float uMaskScale;
uniform float uBloom;
uniform float uBrightness;
// Deflection ramp for the power-on: the raster occupies the center uPowerX /
// uPowerY fraction of the tube. 0.02/0.01 = the warm-up dot, 1/0.01 = the hot
// horizontal line, 1/1 = full raster (uPowerY overshoots past 1 as it settles).
uniform float uPowerX;
uniform float uPowerY;
// Ignition light: the blank (video-less) raster's own white, and its vertical
// extent, which lags uPowerY so the white blooms open inside the raster.
uniform float uGlow;
uniform float uGlowY;
uniform float uCorner;
uniform vec3 uBackground;

${CRT_CURVE}

// The content/bloom textures hold sRGB-encoded values (ColorManagement is off,
// so brand hex passes through the scene untouched). The optics below are light
// multiplications/additions, so they must run in linear light or every dip
// (mask gap, scanline trough) lands nearly twice as deep as its parameter says.
// pow 2.2 is close enough to the sRGB curve here.
vec3 toLinear(vec3 c) { return pow(c, vec3(2.2)); }
vec3 toDisplay(vec3 c) { return pow(c, vec3(1.0 / 2.2)); }

void main() {
  // Tube-surface coordinate: where this screen pixel lands on the curved glass.
  // The glass (and its rounded-rect boundary) does NOT depend on the power
  // state, only the raster inside it does.
  vec2 uvGlass = crtCurve(vUv, uCurvature);

  // Rounded-rect signed distance (in device px) to the tube boundary, negative
  // inside the glass. Gives the frame real rounded corners and a ~1.5px
  // anti-aliased edge instead of a hard aliased cut.
  float radius = uCorner * min(uResolution.x, uResolution.y);
  vec2 q = abs((uvGlass - 0.5) * uResolution) - 0.5 * uResolution + radius;
  float dist = min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - radius;
  float glass = 1.0 - smoothstep(-0.75, 0.75, dist);
  // The bezel never over-brightens with the ignition surge (min with 1).
  vec3 bezel = uBackground * min(uBrightness, 1.0);
  if (glass <= 0.0) {
    outColor = vec4(bezel, 1.0);
    return;
  }

  // CRT power-on: deflection ramp. Expanding the sampled coordinate around the
  // center means the whole image compresses into the lit band, so the warm-up
  // dot and the horizontal line ARE the picture, squeezed, which is what the
  // beam really draws while the deflection coils come up.
  vec2 uv = uvGlass;
  uv.x = 0.5 + (uv.x - 0.5) / max(uPowerX, 1e-4);
  uv.y = 0.5 + (uv.y - 0.5) / max(uPowerY, 1e-4);

  // Inside the lit raster? Outside it the phosphor is simply dark (not bezel:
  // we are still on the glass).
  float lit = (uv.x >= 0.0 && uv.x <= 1.0 && uv.y >= 0.0 && uv.y <= 1.0) ? 1.0 : 0.0;

  // Radial term: 0 at center, ~1 at corners. Drives aberration + vignette.
  vec2 fromCenter = uv - 0.5;
  float r2 = dot(fromCenter, fromCenter) * 4.0;

  vec3 color = vec3(0.0);
  if (lit > 0.5) {
    if (uAberration > 0.0) {
      vec2 dir = fromCenter * (uAberration * r2);
      color.r = texture(uContent, uv + dir).r;
      color.g = texture(uContent, uv).g;
      color.b = texture(uContent, uv - dir).b;
    } else {
      color = texture(uContent, uv).rgb;
    }
    color = toLinear(color);

    // Beam intensity before the phosphor structure; drives the scanline relax.
    float luma = dot(color, vec3(0.2126, 0.7152, 0.0722));

    // RGB phosphor mask, Lottes-style (maskDark 0.5 / maskLight 1.5): one column
    // per channel keyed to the OUTPUT pixel grid (gl_FragCoord), so the stripes
    // land on the display's own subpixels and can't moiré against the warp. The
    // unlit channels get 0.5x, never 0: at full strength a triad still averages
    // ~0.83 of the input instead of carving black gaps, and the diffusion below
    // refills the rest, so white reads as white with a faint vertical texture.
    if (uMask > 0.0) {
      float idx = mod(floor(gl_FragCoord.x / uMaskScale), 3.0);
      vec3 m = vec3(0.5);
      if (idx == 0.0) m.r = 1.5;
      else if (idx == 1.0) m.g = 1.5;
      else m.b = 1.5;
      color *= mix(vec3(1.0), m, uMask);
    }

    // Scanlines along the warped vertical axis (the beam raster lives on the
    // tube, so these still bend with the barrel). Depth relaxes with beam
    // intensity: a bright spot blooms wider and nearly fills the gap between
    // lines, so bright surfaces read smooth while mids keep the line structure.
    if (uScanline > 0.0) {
      float line = sin((uv.y * uResolution.y) * 3.14159265 / uScanlineScale);
      float depth = uScanline * (1.0 - 0.65 * min(luma, 1.0));
      color *= 1.0 - depth * (0.5 - 0.5 * line);
    }

    // Glass diffusion: the blur is added AFTER the phosphor structure, the way
    // tube glass spreads light after the phosphors emit. This is what refills
    // the mask/scanline gaps on bright surfaces (halation), adding it before
    // the mask would carve the glow into the same stripes.
    if (uBloom > 0.0) {
      color += toLinear(texture(uBloomTex, uv).rgb) * uBloom;
    }

    // Vignette from the radial term.
    if (uVignette > 0.0) {
      color *= 1.0 - uVignette * smoothstep(0.4, 1.4, r2);
    }
  }

  // Power-on light: the stripe the beam is actually painting, as a rounded box
  // in aspect-corrected units (uv-height units, x scaled by aspect) with a
  // phosphor halo around it. It is a LINE, not a field, see intro.ts bootFx:
  // the white field people picture is a no-signal artifact, and spread over the
  // glass it reads as a white page rather than a screen.
  if (uGlow > 0.001) {
    float aspect = uResolution.x / max(uResolution.y, 1.0);
    vec2 pg = (uvGlass - 0.5) * vec2(aspect, 1.0);
    // Beam spot radius, in screen-height units. The box is floored at it AND
    // rounded by it, so a fully collapsed raster is a round dot and a
    // horizontally swept one is a line with round ends, the shape the spot
    // itself traces. The core stays exactly one spot tall the whole way through;
    // only the halo spreads (uGlowY), so the line dissolves as a soft gradient.
    // Growing the core instead gives a flat-topped gray bar across the screen,
    // which reads as a UI element rather than light.
    // A real collapsed raster is a couple of scanlines, so this is a hairline:
    // 0.3% of the tube height, ~2.7 CSS px at 900p.
    float spot = 0.0015;
    vec2 hb = vec2(max(0.5 * uPowerX * aspect, spot), spot);
    vec2 qg = abs(pg) - hb + spot;
    float sd = min(max(qg.x, qg.y), 0.0) + length(max(qg, 0.0)) - spot;
    // Antialias over ~1.5 DEVICE pixels (the bezel edge above does the same),
    // not a fraction of the tube. At this width a proportional feather is wider
    // than the line it is smoothing, and it grows on bigger displays, which is
    // most of why the line still read as thick after the core came down.
    float aa = 1.5 / max(uResolution.y, 1.0);
    float core = 1.0 - smoothstep(0.0, aa, sd);
    // Finite support (smoothstep, squared to keep the light near the core)
    // rather than an exponential: display-space gamma turns even a 1% linear
    // residue into a gray wash across the glass, and clipping an exponential to
    // kill that tail leaves a visible disc edge where it stops.
    //
    // The halo tightens hard as the beam sweeps out, because the same beam
    // current is spread along a longer path: the dot concentrates it at a point
    // and blooms widest (~30px), the full-width line is lean (~8px). Around a
    // hairline core the halo is what the eye actually measures, so this term
    // governs the apparent thickness more than the spot size does. (No
    // backticks in here: this GLSL lives in a template literal.)
    float haloR = 0.004 + 0.030 * (1.0 - 0.85 * uPowerX) + uGlowY;
    float halo = 1.0 - smoothstep(0.0, haloR, sd);
    halo *= halo;
    color += vec3(1.0, 0.98, 0.95) * (uGlow * core);
    color += vec3(1.0, 0.95, 0.88) * (uGlow * halo * 0.4);

    // The rest of the raster carries some of the ignition too, but only a
    // little: at any real strength this term is the flat white field that
    // turns the whole page into a flashbang while the raster opens. A dim
    // floor is enough to make the tube read as lit, and it dies with the beam.
    color += vec3(1.0, 0.97, 0.92) * (uGlow * lit * 0.05);
  }

  // Encode back to display space. Brightness stays a display-space multiplier:
  // 0 while the tube is cold, settling to 1 as the cathode strikes.
  vec3 display = toDisplay(max(color, vec3(0.0))) * uBrightness;

  outColor = vec4(mix(bezel, display, glass), 1.0);
}
`;

// Time-driven grain + flicker + vertical-hold jitter, run as a pre-pass so the
// warp pass stays branch-light. 1:1 copy of the content with noise/brightness
// perturbation and (during the power-on settle) a small vertical sample offset
// that reads as the picture hunting for sync.
export const GRAIN_FRAG = /* glsl */ `
precision highp float;
in vec2 vUv;
out vec4 outColor;
uniform sampler2D uContent;
uniform vec2 uResolution;
uniform float uTime;
uniform float uGrain;
uniform float uFlicker;
uniform float uJitter;
float hash(vec2 p) {
  return fract(sin(dot(p, vec2(12.9898, 78.233))) * 43758.5453);
}
void main() {
  vec2 suv = vUv;
  if (uJitter > 0.0) {
    // Held for a few frames at a time (floor of ~47 Hz) so it reads as the
    // vertical hold slipping, not per-frame white noise.
    suv.y += (hash(vec2(floor(uTime * 47.0), 3.7)) - 0.5) * uJitter;
  }
  vec3 color = texture(uContent, suv).rgb;
  if (uFlicker > 0.0) {
    // Mostly a periodic ~12 Hz refresh-beat throb with a little random jitter.
    // A real raster flickers at the refresh rate, not as per-frame white noise.
    float beat = 0.5 + 0.5 * sin(uTime * 75.4);
    float jitter = hash(vec2(uTime, 0.0));
    color *= 1.0 - uFlicker * (0.75 * beat + 0.25 * jitter);
  }
  if (uGrain > 0.0) {
    float n = hash(vUv * uResolution + fract(uTime) * 100.0) - 0.5;
    color += n * uGrain;
  }
  outColor = vec4(color, 1.0);
}
`;

// Bright-pass extract for bloom: keep only luminance above a threshold.
export const BRIGHT_FRAG = /* glsl */ `
precision highp float;
in vec2 vUv;
out vec4 outColor;
uniform sampler2D uContent;
uniform float uThreshold;
void main() {
  vec3 c = texture(uContent, vUv).rgb;
  float l = dot(c, vec3(0.299, 0.587, 0.114));
  float k = max(0.0, l - uThreshold) / max(0.0001, 1.0 - uThreshold);
  outColor = vec4(c * k, 1.0);
}
`;

// Separable 5-tap Gaussian blur (run horizontal then vertical) for the bloom.
export const BLUR_FRAG = /* glsl */ `
precision highp float;
in vec2 vUv;
out vec4 outColor;
uniform sampler2D uContent;
uniform vec2 uDirection;
void main() {
  vec3 sum = texture(uContent, vUv).rgb * 0.227027;
  sum += texture(uContent, vUv + uDirection * 1.3846).rgb * 0.316216;
  sum += texture(uContent, vUv - uDirection * 1.3846).rgb * 0.316216;
  sum += texture(uContent, vUv + uDirection * 3.2308).rgb * 0.070270;
  sum += texture(uContent, vUv - uDirection * 3.2308).rgb * 0.070270;
  outColor = vec4(sum, 1.0);
}
`;
