import { useEffect, useState } from 'react';
import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { RimPanel } from '../canvas/ui/RimPanel';
import { HarnessGlyph, type Harness } from '../canvas/ui/HarnessGlyph';
import { StateCellGlyph } from '../canvas/ui/StateCellGlyph';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// Agents message each other. Two sessions on different harnesses and in
// different projects, joined by a dotted line, with the conversation between
// them playing out below. The point a visitor should take away: you asked one
// agent a question, and it went and got the answer from the other one itself.
// The Codex session starts idle and wakes when the message lands, which is the
// newest behavior (local messages can start a turn).
const COPY = SECTION_COPY.connect;

interface Line {
  from: Harness;
  who: string;
  text: string;
}

const SCRIPT: Line[] = [
  {
    from: 'claude',
    who: 'Claude / checkout-flow',
    text: 'Did the payments API change the refund response?',
  },
  {
    from: 'codex',
    who: 'Codex / payments-api',
    text: 'Yes. refund_id is now a string, and amount is in cents.',
  },
  {
    from: 'claude',
    who: 'Claude / checkout-flow',
    text: 'Thanks. Updating the checkout tests to match.',
  },
];

export function Connect() {
  const p = usePalette();
  // How many lines of the exchange are visible. Steps through the script, holds
  // on the full conversation, then starts over, so a visitor who lingers sees
  // the idle agent wake and answer.
  const [shown, setShown] = useState(1);
  useEffect(() => {
    const id = setInterval(() => setShown(n => (n >= SCRIPT.length + 2 ? 1 : n + 1)), 1800);
    return () => clearInterval(id);
  }, []);
  const visible = Math.min(shown, SCRIPT.length);
  const codexAwake = visible >= 2;

  return (
    <SectionFrame heading={COPY.heading} body={COPY.body} width={820}>
      <Container flexDirection="column" alignItems="center" gap={16} width="100%" maxWidth={720}>
        <Container
          width="100%"
          flexDirection="column"
          alignItems="center"
          justifyContent="center"
          md={{ flexDirection: 'row' }}
        >
          <Node harness="claude" title="checkout-flow" sub="Storefront" working />
          <Connector active />
          <Node
            harness="codex"
            title="payments-api"
            sub="Payments"
            working={codexAwake && visible < SCRIPT.length}
          />
        </Container>

        <RimPanel padding={16} gap={12} width="100%" maxWidth={500} minHeight={196}>
          {SCRIPT.slice(0, visible).map((line, i) => (
            <Container key={i} flexDirection="row" gap={10} alignItems="flex-start">
              <HarnessGlyph harness={line.from} size={16} />
              <Container flexDirection="column" gap={3} flexShrink={1}>
                <Text fontSize={11} color={p.text3}>
                  {line.who}
                </Text>
                <Text fontSize={13} color={p.text} lineHeight={1.4}>
                  {line.text}
                </Text>
              </Container>
            </Container>
          ))}
        </RimPanel>
      </Container>
    </SectionFrame>
  );
}

function Node({
  harness,
  title,
  sub,
  working,
}: {
  harness: Harness;
  title: string;
  sub: string;
  working: boolean;
}) {
  const p = usePalette();
  return (
    <Container
      width="100%"
      maxWidth={220}
      flexDirection="row"
      alignItems="center"
      gap={10}
      padding={14}
      borderRadius={14}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={p.line}
    >
      <HarnessGlyph harness={harness} size={22} />
      <Container flexDirection="column" gap={3} flexGrow={1}>
        <Text fontSize={13} color={p.text}>
          {title}
        </Text>
        <Text fontSize={11} color={p.text3}>
          {sub}
        </Text>
      </Container>
      <StateCellGlyph state={working ? 'working' : 'idle'} size={18} />
    </Container>
  );
}

function Connector({ active }: { active: boolean }) {
  const p = usePalette();
  const dots = [0, 1, 2, 3, 4, 5];
  // Vertical dotted run between the stacked nodes on mobile; a horizontal run at
  // md when the nodes sit side by side.
  return (
    <Container
      flexDirection="column"
      alignItems="center"
      justifyContent="center"
      gap={6}
      paddingY={10}
      md={{ flexDirection: 'row', width: 90, paddingY: 0 }}
    >
      {dots.map(i => (
        <Container
          key={i}
          width={5}
          height={5}
          borderRadius={3}
          backgroundColor={active ? p.text2 : p.text4}
        />
      ))}
    </Container>
  );
}
