import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { usePalette } from '../brand/theme';
import { FAQ, FAQ_SECTION } from '../content/page';

// The questions people actually ask, near the bottom where a visitor who
// has read the whole page arrives with them. Two columns of plain Q/A, all
// answers open: no accordion. Hiding seven of eight answers behind a click
// would make the canvas disagree with the FAQPage structured data the page
// emits, and the section is short enough that it does not need the compression.
//
// Copy comes from content/page.ts, the same source the DOM fallback and the
// structured data read, so the three can never diverge.
export function Faq() {
  return (
    <SectionFrame heading={FAQ_SECTION.heading} width={980}>
      <Container
        width="100%"
        maxWidth={920}
        flexDirection="row"
        flexWrap="wrap"
        justifyContent="center"
        gap={26}
      >
        {FAQ.map(item => (
          <Item key={item.q} q={item.q} a={item.a} />
        ))}
      </Container>
    </SectionFrame>
  );
}

function Item({ q, a }: { q: string; a: string }) {
  const p = usePalette();
  return (
    // Two per row at 920 wide. No card, no rule: eight boxes would read as a
    // control panel, and this section is prose. Answers use text2, the same
    // weight SectionFrame gives body copy, text3 is a caption tone and went
    // muddy once the CRT vignette and scanlines landed on top of it.
    <Container width="100%" md={{ width: 434 }} flexDirection="column" gap={6}>
      <Text fontSize={14} fontWeight="semi-bold" color={p.text} lineHeight={1.35}>
        {q}
      </Text>
      <Text fontSize={12.5} color={p.text2} lineHeight={1.55}>
        {a}
      </Text>
    </Container>
  );
}
