import { inter } from '@pmndrs/msdfonts/inter';
import { sourceCodePro } from '@pmndrs/msdfonts/source-code-pro';
import type { FontFamilies } from '@react-three/uikit';

// Fonts for the in-canvas uikit UI. uikit ships these MSDF atlases inline via
// @pmndrs/msdfonts (no network fetch), so text renders deterministically under
// the CRT pass. `inter` is the UI face (matches the desktop app); `mono` maps to
// Source Code Pro as a close stand-in for the desktop's JetBrains Mono in the
// terminal mockups. (Self-hosting exact JetBrains Mono via useTTF is a polish
// item.) Register on a mockup's root via fontFamilies={FONT_FAMILIES}.
export const FONT_FAMILIES = {
  inter,
  mono: sourceCodePro,
} as unknown as FontFamilies;
