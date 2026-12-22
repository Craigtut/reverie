import { Container, Text } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';

type Variant = 'primary' | 'default' | 'ghost';

// A small uikit button in the Reverie language: a pill with a hairline rim that
// brightens on hover. Primary is the filled near-cream affordance; default is a
// quiet surface; ghost is text-only.
export function Button({
  label,
  onClick,
  variant = 'default',
  fontSize = 12.5,
}: {
  label: string;
  onClick?: () => void;
  variant?: Variant;
  fontSize?: number;
}) {
  const p = usePalette();
  const filled = variant === 'primary';
  const ghost = variant === 'ghost';
  return (
    <Container
      paddingX={ghost ? 6 : 14}
      paddingY={ghost ? 4 : 8}
      borderRadius={10}
      backgroundColor={filled ? p.text : ghost ? undefined : p.surface3}
      borderWidth={ghost ? 0 : 1}
      borderColor={filled ? p.text : p.line}
      hover={{ backgroundColor: filled ? p.text2 : ghost ? p.surface2 : p.surfaceHi }}
      onClick={onClick}
      cursor="pointer"
      alignItems="center"
      justifyContent="center"
      flexShrink={0}
    >
      <Text fontSize={fontSize} color={filled ? p.bg : p.text}>
        {label}
      </Text>
    </Container>
  );
}
