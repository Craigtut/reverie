import type { ReactNode } from 'react';
import { Container, Text } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';
import type { SessionState } from './StateDot';
import { StateCellGlyph } from './StateCellGlyph';
import { HarnessGlyph, type Harness } from './HarnessGlyph';

export interface SessionCardProps {
  harness: Harness;
  title: string;
  breadcrumb?: string;
  state: SessionState;
  caption?: string;
  // Visual weight by tier: large (errored / waiting), medium (finished), thin
  // (idle/working strip).
  emphasis?: 'large' | 'medium' | 'thin';
  unread?: boolean;
  // Action row / inline content (e.g. approve-deny, a terminal preview).
  children?: ReactNode;
  onClick?: () => void;
}

// The atom of the home, the connection graph, and the phone dashboard: a session
// row with its harness, identity, live state glyph (the product's dot
// constellation), and an optional caption + actions. Hover lifts it (brighter
// surface) the way the desktop cards do.
export function SessionCard({
  harness,
  title,
  breadcrumb,
  state,
  caption,
  emphasis = 'medium',
  unread = false,
  children,
  onClick,
}: SessionCardProps) {
  const p = usePalette();
  const pad = emphasis === 'large' ? 16 : emphasis === 'thin' ? 10 : 14;
  const titleSize = emphasis === 'large' ? 15 : 14;

  return (
    <Container
      flexDirection="column"
      gap={children ? 12 : 0}
      padding={pad}
      borderRadius={14}
      backgroundColor={p.surface2}
      borderWidth={1}
      borderColor={p.lineFaint}
      hover={{ backgroundColor: p.surface3, borderColor: p.line }}
      onClick={onClick}
      cursor={onClick ? 'pointer' : undefined}
    >
      <Container flexDirection="row" alignItems="center" gap={12}>
        <HarnessGlyph harness={harness} />
        <Container flexDirection="column" gap={2} flexGrow={1}>
          <Container flexDirection="row" alignItems="center" gap={8}>
            <Text fontSize={titleSize} color={p.text}>
              {title}
            </Text>
            {unread ? (
              <Container width={6} height={6} borderRadius={3} backgroundColor={p.good} />
            ) : null}
          </Container>
          {breadcrumb ? (
            <Text fontSize={11.5} color={p.text3}>
              {breadcrumb}
            </Text>
          ) : null}
        </Container>
        <StateCellGlyph state={state} size={emphasis === 'large' ? 22 : 18} />
      </Container>

      {caption ? (
        <Text fontSize={12.5} color={p.text2}>
          {caption}
        </Text>
      ) : null}

      {children}
    </Container>
  );
}
