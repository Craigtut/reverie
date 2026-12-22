import { Container, Text, Icon } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { HarnessGlyph, type Harness } from '../canvas/ui/HarnessGlyph';
import { StateCellGlyph } from '../canvas/ui/StateCellGlyph';
import type { SessionState } from '../canvas/ui/StateDot';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// The phone app, drawn from the real viewer's Home (reverie/apps/desktop/web/
// components/viewer/PhoneLayout.tsx at a 390px width): a large "Home" title,
// the working / attention / ready counts, then the same sections the desktop
// uses. The top card carries the pending command with Deny and Approve, the
// thing you would actually pull your phone out to do. A floating tab bar sits
// over the bottom. Graphic left, copy right, to break the page rhythm.
// (Breadcrumbs use " / " because the MSDF atlas has no middot.)

interface Card {
  harness: Harness;
  title: string;
  crumb: string;
  state: SessionState;
  command?: string;
}

interface Group {
  label: string;
  attention?: boolean;
  cards: Card[];
}

const GROUPS: Group[] = [
  {
    label: 'NEEDS YOUR INPUT',
    attention: true,
    cards: [
      {
        harness: 'claude',
        title: 'Session expiry policy',
        crumb: 'harbor-api / Auth / Studio desktop',
        state: 'waiting',
        command: 'npm run migrate -- --env staging',
      },
    ],
  },
  {
    label: 'READY FOR YOU',
    cards: [
      {
        harness: 'codex',
        title: 'Weekly summary',
        crumb: 'General / Travel laptop',
        state: 'finished',
      },
    ],
  },
  {
    label: 'WORKING',
    cards: [
      {
        harness: 'cortex',
        title: 'Quickstart rewrite',
        crumb: 'atlas-docs / Studio desktop',
        state: 'working',
      },
    ],
  },
];

const HOME_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round"><path d="M4 10.5 12 4l8 6.5V19a1 1 0 0 1-1 1h-4.5v-5h-5v5H5a1 1 0 0 1-1-1z"/></svg>`;
const RECENT_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"><path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3"/><path d="M4.5 4.5v3h3"/><path d="M12 8v4l2.6 1.6"/></svg>`;
const PROJECTS_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><rect x="4.5" y="4.5" width="6" height="6" rx="1"/><rect x="13.5" y="4.5" width="6" height="6" rx="1"/><rect x="4.5" y="13.5" width="6" height="6" rx="1"/><rect x="13.5" y="13.5" width="6" height="6" rx="1"/></svg>`;
const GEAR_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7"><circle cx="12" cy="12" r="3"/><path d="M12 3.5v2.2M12 18.3v2.2M3.5 12h2.2M18.3 12h2.2M6 6l1.6 1.6M16.4 16.4 18 18M6 18l1.6-1.6M16.4 7.6 18 6" stroke-linecap="round"/></svg>`;

const COPY = SECTION_COPY.mobile;

export function MobileTease() {
  return (
    <SectionFrame layout="copy-right" heading={COPY.heading} body={COPY.body} width={760}>
      <Phone />
    </SectionFrame>
  );
}

function Phone() {
  const p = usePalette();
  return (
    <Container
      width={276}
      flexDirection="column"
      padding={10}
      borderRadius={40}
      backgroundColor={p.bgDeep}
      borderWidth={2}
      borderColor={p.lineStrong}
    >
      <Container flexDirection="column" paddingX={8} paddingTop={6} gap={9}>
        {/* status bar */}
        <Container flexDirection="row" alignItems="center" paddingX={6}>
          <Text fontSize={10.5} fontWeight="semi-bold" color={p.text}>
            9:41
          </Text>
          <Container flexGrow={1} />
          <Container flexDirection="row" alignItems="flex-end" gap={1.5} marginRight={6}>
            {[3, 5, 7, 9].map((h, i) => (
              <Container key={i} width={2.5} height={h} borderRadius={1} backgroundColor={p.text} />
            ))}
          </Container>
          <Container
            width={17}
            height={8.5}
            borderRadius={3}
            borderWidth={1}
            borderColor={p.text2}
            padding={1.5}
          >
            <Container width="70%" height="100%" borderRadius={1.5} backgroundColor={p.text} />
          </Container>
        </Container>

        <Text fontSize={22} fontWeight="semi-bold" color={p.text} marginTop={4}>
          Home
        </Text>

        <Container flexDirection="row" alignItems="center" gap={12}>
          <Count n={1} label="Working" color={p.good} />
          <Count n={1} label="Attention" color={p.warn} />
          <Count n={1} label="Ready" color={p.text2} />
        </Container>

        {GROUPS.map(g => (
          <Container key={g.label} flexDirection="column" gap={6} marginTop={2}>
            <Text fontSize={9} letterSpacing={1.2} color={g.attention ? p.warn : p.text3}>
              {g.label}
            </Text>
            {g.cards.map(c => (
              <PhoneCard key={c.title} card={c} />
            ))}
          </Container>
        ))}
      </Container>

      {/* floating tab bar */}
      <Container
        flexDirection="row"
        marginTop={12}
        padding={4}
        borderRadius={24}
        backgroundColor={p.surface2}
        borderWidth={1}
        borderColor={p.line}
      >
        <Tab svg={HOME_SVG} label="Home" active />
        <Tab svg={RECENT_SVG} label="Recent" />
        <Tab svg={PROJECTS_SVG} label="Projects" />
        <Tab svg={GEAR_SVG} label="Settings" />
      </Container>
    </Container>
  );
}

function Count({ n, label, color }: { n: number; label: string; color: string }) {
  const p = usePalette();
  return (
    <Container flexDirection="row" alignItems="center" gap={4}>
      <Text fontSize={11} fontWeight="semi-bold" color={color}>
        {String(n)}
      </Text>
      <Text fontSize={11} color={p.text3}>
        {label}
      </Text>
    </Container>
  );
}

function PhoneCard({ card }: { card: Card }) {
  const p = usePalette();
  const attention = card.state === 'waiting';
  return (
    <Container
      flexDirection="column"
      gap={8}
      padding={10}
      borderRadius={14}
      backgroundColor={attention ? '#2A2117' : p.surface2}
      borderWidth={1}
      borderColor={attention ? 'rgba(229, 162, 78, 0.45)' : p.line}
    >
      <Container flexDirection="row" alignItems="center" gap={8}>
        <HarnessGlyph harness={card.harness} size={16} />
        <Container flexDirection="column" gap={2} flexGrow={1} flexShrink={1}>
          <Text fontSize={12} fontWeight="semi-bold" color={p.text}>
            {card.title}
          </Text>
          <Text fontSize={9.5} color={p.text3}>
            {card.crumb}
          </Text>
        </Container>
        <StateCellGlyph state={card.state} size={15} />
      </Container>
      {card.command ? (
        <Container
          flexDirection="column"
          gap={7}
          padding={8}
          borderRadius={8}
          backgroundColor="#1A1510"
          borderWidth={1}
          borderColor="rgba(229, 162, 78, 0.25)"
        >
          <Text fontFamily="mono" fontSize={9.5} color={p.warn}>
            {card.command}
          </Text>
          <Container flexDirection="row" gap={6}>
            <Pill label="Deny" />
            <Pill label="Approve" approve />
          </Container>
        </Container>
      ) : null}
    </Container>
  );
}

function Pill({ label, approve }: { label: string; approve?: boolean }) {
  const p = usePalette();
  return (
    <Container
      paddingX={9}
      paddingY={4}
      borderRadius={7}
      backgroundColor={approve ? '#24321F' : p.surface3}
      borderWidth={1}
      borderColor={approve ? 'rgba(111, 184, 122, 0.45)' : p.line}
    >
      <Text fontSize={10} color={p.text}>
        {label}
      </Text>
    </Container>
  );
}

function Tab({ svg, label, active }: { svg: string; label: string; active?: boolean }) {
  const p = usePalette();
  return (
    <Container
      flexGrow={1}
      flexBasis={0}
      flexDirection="column"
      alignItems="center"
      gap={2}
      paddingY={5}
      borderRadius={18}
      backgroundColor={active ? p.surface3 : undefined}
    >
      <Icon text={svg} width={15} height={15} color={active ? p.text : p.text3} flexShrink={0} />
      <Text fontSize={8.5} color={active ? p.text : p.text3}>
        {label}
      </Text>
    </Container>
  );
}
