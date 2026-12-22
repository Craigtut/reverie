import type { ComponentProps } from 'react';
import { Container } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';

type ContainerProps = ComponentProps<typeof Container>;

// The signature floating surface (docs/design-vision.md): rounded ~22px, a soft
// fill, and a hairline border. The desktop app's conic "rim light" (brightest at
// top-left) is approximated here with a uniform hairline plus a faint brighter
// top border; the CRT bloom does the rest of the lift. Pass layout/size props
// through; override colors per use where needed.
export function RimPanel({ children, ...props }: ContainerProps) {
  const p = usePalette();
  return (
    <Container
      borderRadius={22}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={p.line}
      flexDirection="column"
      castShadow={false}
      {...props}
    >
      {children}
    </Container>
  );
}
