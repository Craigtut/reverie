import { Container } from '@react-three/uikit';
import { usePalette } from '../../brand/theme';

export type SessionState = 'errored' | 'waiting' | 'finished' | 'working' | 'idle';

// Maps an objective session state to its status color. Status is the only place
// color appears in the monochrome UI (docs/design-vision.md). Used by the dot and
// by anything that tints off state.
export function useStateColor(state: SessionState): string {
  const p = usePalette();
  switch (state) {
    case 'errored':
      return p.bad;
    case 'waiting':
      return p.warn;
    case 'finished':
      return p.good;
    case 'working':
      return p.text2;
    case 'idle':
    default:
      return p.text4;
  }
}

// The small status dot used on session cards and rails. A soft ring on the
// live/attention states; bare for idle.
export function StateDot({ state, size = 8 }: { state: SessionState; size?: number }) {
  const color = useStateColor(state);
  const ring = state === 'waiting' || state === 'errored';
  return (
    <Container
      width={size}
      height={size}
      borderRadius={size / 2}
      backgroundColor={color}
      flexShrink={0}
      borderWidth={ring ? 3 : 0}
      borderColor={color}
    />
  );
}
