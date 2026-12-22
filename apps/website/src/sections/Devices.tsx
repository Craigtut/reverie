import { Container, Text, Icon } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { HarnessGlyph, type Harness } from '../canvas/ui/HarnessGlyph';
import { StateCellGlyph } from '../canvas/ui/StateCellGlyph';
import type { SessionState } from '../canvas/ui/StateDot';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// Several computers, one set of sessions. Two app windows side by side, a Mac
// and a Windows PC, each sidebar listing its own sessions and the paired
// computer's, the way the app's Recent view groups sessions by device. The
// session that needs an answer is running on the desktop and is answerable
// from the laptop: the cross-device point, shown rather than told.

interface Row {
  harness: Harness;
  title: string;
  state: SessionState;
}

interface DeviceGroup {
  name: string;
  rows: Row[];
}

const DESKTOP: DeviceGroup = {
  name: 'Studio desktop',
  rows: [
    { harness: 'claude', title: 'Session expiry policy', state: 'waiting' },
    { harness: 'codex', title: 'Wire sync retry', state: 'working' },
    { harness: 'cortex', title: 'Quickstart rewrite', state: 'finished' },
  ],
};

const LAPTOP: DeviceGroup = {
  name: 'Travel laptop',
  rows: [
    { harness: 'claude', title: 'Weekly summary', state: 'working' },
    { harness: 'codex', title: 'Shader compile cache', state: 'idle' },
  ],
};

const APPLE_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M16.37 12.62c-.02-2.3 1.88-3.4 1.97-3.46-1.07-1.57-2.74-1.78-3.34-1.8-1.42-.15-2.77.83-3.5.83-.72 0-1.83-.81-3.01-.79-1.55.02-2.98.9-3.78 2.29-1.61 2.8-.41 6.94 1.16 9.21.77 1.11 1.68 2.36 2.88 2.31 1.16-.05 1.59-.75 2.99-.75 1.39 0 1.79.75 3.01.73 1.24-.02 2.03-1.13 2.79-2.25.88-1.29 1.24-2.53 1.26-2.6-.03-.01-2.41-.92-2.43-3.72ZM14.07 5.86c.64-.77 1.07-1.85.95-2.92-.92.04-2.03.61-2.69 1.38-.59.68-1.11 1.77-.97 2.83 1.02.08 2.07-.52 2.71-1.29Z"/></svg>`;
const WINDOWS_SVG = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24"><path fill="currentColor" d="M3 5.1 10.4 4v7.1H3V5.1Zm8.4-1.2L21 2.5v8.6h-9.6V3.9ZM3 12.4h7.4v7.1L3 18.4v-6Zm8.4 0H21v8.6l-9.6-1.4v-7.2Z"/></svg>`;

export function Devices() {
  const COPY = SECTION_COPY.devices;
  return (
    <SectionFrame heading={COPY.heading} body={COPY.body} width={900}>
      <Container
        width="100%"
        maxWidth={820}
        flexDirection="column"
        alignItems="center"
        gap={16}
        md={{ flexDirection: 'row', alignItems: 'flex-start', justifyContent: 'center', gap: 22 }}
      >
        <Window os="mac" label="On your Mac" local={DESKTOP} remote={LAPTOP} />
        <Window os="windows" label="On your PC" local={LAPTOP} remote={DESKTOP} />
      </Container>
    </SectionFrame>
  );
}

function Window({
  os,
  label,
  local,
  remote,
}: {
  os: 'mac' | 'windows';
  label: string;
  local: DeviceGroup;
  remote: DeviceGroup;
}) {
  const p = usePalette();
  return (
    <Container flexDirection="column" alignItems="center" gap={10} width="100%" maxWidth={380}>
      <Container
        width="100%"
        flexDirection="column"
        borderRadius={16}
        backgroundColor={p.surface1}
        borderWidth={1}
        borderColor={p.line}
        overflow="hidden"
      >
        {/* Title bar: traffic lights on the Mac, caption buttons on Windows. */}
        <Container
          flexDirection="row"
          alignItems="center"
          paddingX={12}
          height={30}
          gap={6}
          borderBottomWidth={1}
          borderColor={p.lineFaint}
        >
          {os === 'mac' ? (
            <>
              <Container width={9} height={9} borderRadius={5} backgroundColor="#E0605A" />
              <Container width={9} height={9} borderRadius={5} backgroundColor="#E3B341" />
              <Container width={9} height={9} borderRadius={5} backgroundColor="#61C454" />
              <Container flexGrow={1} />
            </>
          ) : (
            <>
              <Container flexGrow={1} />
              <Container width={9} height={1.5} backgroundColor={p.text3} marginRight={10} />
              <Container
                width={9}
                height={9}
                borderWidth={1.2}
                borderColor={p.text3}
                marginRight={10}
              />
              <Text fontSize={12} color={p.text3}>
                x
              </Text>
            </>
          )}
        </Container>

        <Container flexDirection="column" padding={12} gap={12}>
          <Group group={local} />
          <Container height={1} backgroundColor={p.lineFaint} />
          <Group group={remote} />
        </Container>
      </Container>

      <Container flexDirection="row" alignItems="center" gap={7}>
        <Icon
          text={os === 'mac' ? APPLE_SVG : WINDOWS_SVG}
          width={14}
          height={14}
          color={p.text3}
          flexShrink={0}
        />
        <Text fontSize={12.5} color={p.text3}>
          {label}
        </Text>
      </Container>
    </Container>
  );
}

function Group({ group }: { group: DeviceGroup }) {
  const p = usePalette();
  return (
    <Container flexDirection="column" gap={4}>
      <Container flexDirection="row" alignItems="center" gap={8} paddingX={6} paddingBottom={2}>
        <Container width={12} height={8} borderRadius={2} borderWidth={1.2} borderColor={p.text3} />
        <Text fontSize={12} color={p.text2}>
          {group.name}
        </Text>
        <Container flexGrow={1} />
        <Container width={6} height={6} borderRadius={3} backgroundColor={p.good} />
      </Container>
      {group.rows.map(row => (
        <Container
          key={row.title}
          flexDirection="row"
          alignItems="center"
          gap={9}
          paddingX={8}
          paddingY={6}
          borderRadius={9}
          backgroundColor={row.state === 'waiting' ? p.surface3 : undefined}
        >
          <HarnessGlyph harness={row.harness} size={15} />
          <Text fontSize={13} color={row.state === 'idle' ? p.text3 : p.text} flexGrow={1}>
            {row.title}
          </Text>
          <StateCellGlyph state={row.state} size={15} />
        </Container>
      ))}
    </Container>
  );
}
