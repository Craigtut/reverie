import { Container } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { useStateColor, type SessionState } from '../canvas/ui/StateDot';
import { StateCellGlyph } from '../canvas/ui/StateCellGlyph';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// Communicate the surface/recede idea without naming the feeling: a field
// of many sessions at three loudness levels. The ones that need a decision are
// loudest (large, amber-rimmed, pinging); finished-and-waiting sits in the
// middle (lifted, bright settled lattice); working and idle recede (small, the
// green drift barely moving in the background). Every tile carries the
// product's live state glyph, so the states read by motion, not just color.
// No error tile on purpose: this section sells calm, not alarms.
const FIELD: SessionState[] = [
  'idle',
  'working',
  'idle',
  'working',
  'finished',
  'idle',
  'working',
  'waiting',
  'idle',
  'working',
  'idle',
  'working',
  'idle',
  'idle',
  'working',
  'idle',
  'waiting',
  'idle',
  'working',
  'finished',
  'working',
  'idle',
  'idle',
  'working',
];

const COPY = SECTION_COPY.wrangle;

export function Wrangle() {
  return (
    <SectionFrame heading={COPY.heading} body={COPY.body} width={760}>
      <Container
        width="100%"
        maxWidth={620}
        flexDirection="row"
        flexWrap="wrap"
        justifyContent="center"
        alignItems="center"
        gap={12}
      >
        {FIELD.map((state, i) => (
          <Tile key={i} state={state} seed={1 + i * 1.7} />
        ))}
      </Container>
    </SectionFrame>
  );
}

function Tile({ state, seed }: { state: SessionState; seed: number }) {
  const p = usePalette();
  const stateColor = useStateColor(state);

  if (state === 'waiting') {
    // Needs a decision: biggest, lifted surface, rimmed in its status color,
    // glyph pinging, it reads first even in a field of two dozen.
    return (
      <Container
        width={112}
        height={76}
        borderRadius={14}
        backgroundColor={p.surface3}
        borderWidth={1.5}
        borderColor={stateColor}
        padding={10}
        flexDirection="column"
        justifyContent="space-between"
      >
        <StateCellGlyph state={state} size={26} seed={seed} />
        <Container flexDirection="column" gap={4}>
          <Container width={60} height={4} borderRadius={2} backgroundColor={p.lineStrong} />
          <Container width={40} height={4} borderRadius={2} backgroundColor={p.line} />
        </Container>
      </Container>
    );
  }

  if (state === 'finished') {
    // Done and awaiting next steps: middle loudness. Lifted a step and holding
    // the bright settled lattice, but no status rim, present, not urgent.
    return (
      <Container
        width={84}
        height={58}
        borderRadius={12}
        backgroundColor={p.surface2}
        borderWidth={1}
        borderColor={p.lineStrong}
        padding={9}
        flexDirection="column"
        justifyContent="space-between"
      >
        <StateCellGlyph state={state} size={18} seed={seed} />
        <Container width={42} height={3} borderRadius={1.5} backgroundColor={p.line} />
      </Container>
    );
  }

  // The quiet majority: small and receded. Working tiles still breathe (the
  // green presence drifting through the lattice); idle tiles sit still.
  return (
    <Container
      width={56}
      height={40}
      borderRadius={10}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={p.lineFaint}
      padding={7}
    >
      <StateCellGlyph state={state} size={14} seed={seed} />
    </Container>
  );
}
