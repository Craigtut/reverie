import { useState } from 'react';
import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { HarnessGlyph, HARNESS_NAME, type Harness as HarnessId } from '../canvas/ui/HarnessGlyph';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// Bring your own harness. Three sockets that light up for the harnesses you
// have; click one to toggle detection and watch the socket respond (the swappable
// adapter idea, made tangible). A fourth dim socket signals "more to come".
const HARNESSES: HarnessId[] = ['claude', 'codex', 'cortex'];

const COPY = SECTION_COPY.harness;

export function Harness() {
  const [installed, setInstalled] = useState<Record<HarnessId, boolean>>({
    claude: true,
    codex: true,
    cortex: true,
  });

  return (
    <SectionFrame heading={COPY.heading} body={COPY.body} width={820}>
      <Container width="100%" flexDirection="row" flexWrap="wrap" gap={14} justifyContent="center">
        {HARNESSES.map(h => (
          <Socket
            key={h}
            harness={h}
            on={installed[h]}
            onToggle={() => setInstalled(s => ({ ...s, [h]: !s[h] }))}
          />
        ))}
        <ComingSoon />
      </Container>
    </SectionFrame>
  );
}

function Socket({
  harness,
  on,
  onToggle,
}: {
  harness: HarnessId;
  on: boolean;
  onToggle: () => void;
}) {
  const p = usePalette();
  return (
    <Container
      width={150}
      flexDirection="column"
      alignItems="center"
      gap={12}
      padding={18}
      borderRadius={16}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={on ? p.line : p.lineFaint}
      hover={{ borderColor: p.lineStrong }}
      cursor="pointer"
      onClick={onToggle}
    >
      <HarnessGlyph harness={harness} size={40} />
      <Text fontSize={13} color={on ? p.text : p.text4}>
        {HARNESS_NAME[harness]}
      </Text>
      <Container flexDirection="row" alignItems="center" gap={6}>
        <Container width={7} height={7} borderRadius={4} backgroundColor={on ? p.good : p.text4} />
        <Text fontSize={11} color={on ? p.good : p.text4}>
          {on ? 'detected' : 'not found'}
        </Text>
      </Container>
    </Container>
  );
}

function ComingSoon() {
  const p = usePalette();
  return (
    <Container
      width={150}
      flexDirection="column"
      alignItems="center"
      justifyContent="center"
      gap={10}
      padding={18}
      borderRadius={16}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={p.lineFaint}
    >
      <Container
        width={40}
        height={40}
        borderRadius={8}
        borderWidth={1}
        borderColor={p.line}
        alignItems="center"
        justifyContent="center"
      >
        <Text fontFamily="mono" fontSize={18} color={p.text4}>
          +
        </Text>
      </Container>
      <Text fontSize={12} color={p.text4}>
        more to come
      </Text>
    </Container>
  );
}
