// Live-toggleable performance experiments, flipped from the DebugPanel so each
// candidate can be A/B'd by eye on the machine that actually lags before it
// becomes the default. Plain mutable singleton (read per frame by the Post),
// not React state.
//
// NOT a candidate, ever: the grain/flicker/jitter pre-pass. Extracting bloom
// from the pre-grained picture is part of the authored look (see the 2026-07-22
// attempts to merge it, every approximation read wrong around bright text).
export const perfFlags = {
  // 4x MSAA on the scene content target. Candidate for removal: everything in
  // the scene antialiases in its own shader (uikit panel SDFs, MSDF text, the
  // SDF logo/buttons/thread/dots), so this SHOULD be pure cost, but it stays
  // ON until confirmed indistinguishable by eye.
  contentMsaa: true,
};
