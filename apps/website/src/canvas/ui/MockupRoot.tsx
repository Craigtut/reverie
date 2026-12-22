import type { ComponentProps } from 'react';
import { Root } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';
import { useViewportWidth } from '../useViewport';
import { FONT_FAMILIES } from './fonts';

type RootProps = ComponentProps<typeof Root>;

// Horizontal breathing room so content never sits edge-to-edge on a phone. Only
// bites on mobile: on desktop the section's content is capped by its own
// maxWidth (in SectionFrame) and centered, well inside the gutter. The reduced
// barrel curvature on narrow screens (crtStore.curvatureScaleForWidth) does the
// rest of keeping text off the tube edge.
const GUTTER = 28;

// The top of every in-canvas uikit mockup. It spans the FULL viewport width
// (pixelSize=1, so 1 uikit px = 1 world unit = 1 screen px under the ortho
// camera) and centers its content on the group origin, so a <Section> can place
// it at the viewport center. Spanning the whole viewport, rather than the
// section's design width, is what lets uikit's responsive breakpoints (sm/md/
// lg…) evaluate against the real viewport: they key off THIS Root's width, so a
// narrow-design section can still reflow to its wide arrangement above md. The
// design-width cap lives on an inner content container in SectionFrame.
export function MockupRoot({ children, ...props }: RootProps) {
  const p = usePalette();
  const width = useViewportWidth();
  return (
    <Root
      pixelSize={1}
      anchorX="center"
      anchorY="middle"
      width={width}
      paddingX={GUTTER}
      fontFamilies={FONT_FAMILIES}
      fontFamily="inter"
      color={p.text}
      fontSize={14}
      flexDirection="column"
      alignItems="center"
      {...props}
    >
      {children}
    </Root>
  );
}
