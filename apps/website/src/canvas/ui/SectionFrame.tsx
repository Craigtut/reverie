import type { ReactNode } from 'react';
import { Container, Text } from '@react-three/uikit';
import { MockupRoot } from './MockupRoot';
import { usePalette } from '../../brand/theme';

// The shared layout for a content section. Three arrangements so the page
// doesn't read as one endless centered stack:
//   center      heading / body stacked over the graphic (default)
//   copy-left   copy column on the left, graphic on the right
//   copy-right  graphic on the left, copy column on the right
// Copy stays short per the voice rules (no mood-words, no generic labels).
//
// Responsive: MockupRoot spans the full viewport, and this frame caps its
// content at `width` via an inner maxWidth container. The copy-left/copy-right
// arrangements are authored mobile-first, a single stacked column, and switch
// to side-by-side at uikit's `md` breakpoint (768px, the same boundary the
// section-height table uses). uikit evaluates that breakpoint against the Root
// width (the viewport), so the reflow tracks the real screen size.
export type SectionLayout = 'center' | 'copy-left' | 'copy-right';

export function SectionFrame({
  heading,
  body,
  // The content design width: the max the section grows to on desktop. Content
  // fills the viewport below this and centers within it above.
  width = 920,
  bodyWidth = 600,
  copyWidth = 320,
  layout = 'center',
  children,
}: {
  heading: string;
  body?: string;
  width?: number;
  bodyWidth?: number;
  copyWidth?: number;
  layout?: SectionLayout;
  children?: ReactNode;
}) {
  const p = usePalette();

  if (layout === 'center') {
    return (
      <MockupRoot>
        <Container
          width="100%"
          maxWidth={width}
          flexDirection="column"
          alignItems="center"
          gap={16}
        >
          <Text
            fontSize={32}
            fontWeight="semi-bold"
            color={p.text}
            textAlign="center"
            width="100%"
            maxWidth={width * 0.82}
            lineHeight={1.16}
            letterSpacing={-0.5}
          >
            {heading}
          </Text>

          {body ? (
            <Text
              fontSize={16}
              color={p.text2}
              textAlign="center"
              maxWidth={bodyWidth}
              lineHeight={1.5}
            >
              {body}
            </Text>
          ) : null}

          {children ? (
            <Container marginTop={18} flexDirection="column" alignItems="center" width="100%">
              {children}
            </Container>
          ) : null}
        </Container>
      </MockupRoot>
    );
  }

  // Copy column: full width when stacked, fixed column at md+. Text is
  // left-aligned on wide, centered while stacked so it reads as a title block
  // above its graphic rather than a ragged column.
  const copy = (
    <Container
      flexDirection="column"
      gap={14}
      width="100%"
      alignItems="center"
      md={{ width: copyWidth, alignItems: 'flex-start', flexShrink: 0 }}
    >
      <Text
        fontSize={30}
        fontWeight="semi-bold"
        color={p.text}
        textAlign="center"
        lineHeight={1.16}
        letterSpacing={-0.5}
        md={{ textAlign: 'left' }}
      >
        {heading}
      </Text>
      {body ? (
        <Text
          fontSize={15.5}
          color={p.text2}
          textAlign="center"
          lineHeight={1.55}
          maxWidth={bodyWidth}
          md={{ textAlign: 'left' }}
        >
          {body}
        </Text>
      ) : null}
    </Container>
  );

  const graphic = (
    <Container flexDirection="column" alignItems="center">
      {children}
    </Container>
  );

  // Author copy-first so the stacked (mobile) order is always copy-on-top over
  // its graphic. The desktop side is then just a flex direction: `row` puts copy
  // on the left (copy-left), `row-reverse` puts the graphic on the left while
  // keeping copy on the right (copy-right).
  return (
    <MockupRoot>
      <Container
        width="100%"
        maxWidth={width}
        flexDirection="column"
        alignItems="center"
        justifyContent="center"
        gap={28}
        md={{ flexDirection: layout === 'copy-left' ? 'row' : 'row-reverse', gap: 52 }}
      >
        {copy}
        {graphic}
      </Container>
    </MockupRoot>
  );
}
