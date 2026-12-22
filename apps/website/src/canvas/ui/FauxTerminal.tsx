import { Container, Text } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';

export interface TermLine {
  text: string;
  // tone tints the line: 'dim' for system/meta, 'user' for prompts, default body.
  tone?: 'dim' | 'user' | 'body';
}

// An illustrative terminal pane: monospace lines on the terminal surface, with a
// blinking-block caret faked as a filled cell. Static text only, never a real VT
// and never animated in a paint loop (matches the renderer guardrail). The CRT
// post does the rest of the "it's a real terminal" feel.
export function FauxTerminal({
  lines,
  caret = true,
  width,
  height,
}: {
  lines: TermLine[];
  caret?: boolean;
  width?: number;
  height?: number;
}) {
  const p = usePalette();
  const color = (tone?: TermLine['tone']) =>
    tone === 'dim' ? p.text3 : tone === 'user' ? p.text : p.text2;

  return (
    <Container
      width={width}
      height={height}
      flexDirection="column"
      gap={4}
      padding={14}
      borderRadius={10}
      backgroundColor={p.terminalBg}
      borderWidth={1}
      borderColor={p.line}
    >
      {lines.map((l, i) => (
        <Text key={i} fontFamily="mono" fontSize={12} color={color(l.tone)}>
          {l.text}
        </Text>
      ))}
      {caret ? (
        <Container flexDirection="row" alignItems="center" gap={0} marginTop={2}>
          <Container width={7} height={14} backgroundColor={p.text} />
        </Container>
      ) : null}
    </Container>
  );
}
