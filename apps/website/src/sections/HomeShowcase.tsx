import { useEffect } from 'react';
import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { RimPanel } from '../canvas/ui/RimPanel';
import { SessionCard } from '../canvas/ui/SessionCard';
import { Button } from '../canvas/ui/Button';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';
import { useHomeStore, sortByTier, emphasisFor, type HomeSession } from './homeStore';

// The flagship section: the attention-router home, recreated in uikit. Sessions are
// ranked by objective state (waiting → finished → working → idle); the idle
// ones sink to the background. Approving the waiting card resolves it and the
// board lightens, the surface/recede mechanic in one click. A small rotation
// keeps the working strip alive. Laid out copy-left so the page rhythm breaks
// from the centered stack above it. No error card here: the demo shows focus,
// not failure.
const COPY = SECTION_COPY.home;

export function HomeShowcase() {
  const p = usePalette();
  const sessions = useHomeStore(s => s.sessions);
  const approve = useHomeStore(s => s.approve);
  const deny = useHomeStore(s => s.deny);
  const tickWorking = useHomeStore(s => s.tickWorking);
  const reset = useHomeStore(s => s.reset);

  // Keep the working strip alive (and reset to the opening arrangement so the
  // demo loops if a visitor approves everything and scrolls away/back).
  useEffect(() => {
    const id = setInterval(tickWorking, 2600);
    return () => clearInterval(id);
  }, [tickWorking]);

  const ordered = sortByTier(sessions);
  const attention = sessions.filter(
    s => s.state === 'errored' || s.state === 'waiting' || (s.state === 'finished' && s.unread),
  ).length;

  return (
    <SectionFrame layout="copy-left" heading={COPY.heading} body={COPY.body} width={980}>
      <Container flexDirection="column" gap={10} width="100%" maxWidth={560}>
        <RimPanel padding={20} gap={13} width="100%" maxWidth={560}>
          {/* Header */}
          <Container flexDirection="row" justifyContent="space-between" alignItems="center">
            <Container flexDirection="row" alignItems="center" gap={10}>
              <Text fontSize={17} fontWeight="semi-bold" color={p.text}>
                Home
              </Text>
            </Container>
            <Container flexDirection="row" alignItems="center" gap={10}>
              <Text fontSize={12} color={attention > 0 ? p.text2 : p.text3}>
                {attention > 0 ? `${attention} need you` : 'all caught up'}
              </Text>
              <Button label="Reset" variant="ghost" onClick={reset} fontSize={11.5} />
            </Container>
          </Container>

          {/* Tiered session list */}
          <Container flexDirection="column" gap={9}>
            {ordered.map(s => (
              <HomeRow
                key={s.id}
                session={s}
                onApprove={() => approve(s.id)}
                onDeny={() => deny(s.id)}
              />
            ))}
          </Container>
        </RimPanel>

        <Text fontSize={11.5} color={p.text4} textAlign="center">
          This demo is live. Approve the deploy and watch Home update.
        </Text>
      </Container>
    </SectionFrame>
  );
}

function HomeRow({
  session,
  onApprove,
  onDeny,
}: {
  session: HomeSession;
  onApprove: () => void;
  onDeny: () => void;
}) {
  return (
    <SessionCard
      harness={session.harness}
      title={session.title}
      breadcrumb={session.breadcrumb}
      state={session.state}
      caption={session.caption}
      emphasis={emphasisFor(session.state)}
      unread={session.unread}
    >
      {session.state === 'waiting' ? (
        <Container flexDirection="row" gap={8} justifyContent="flex-end">
          <Button label="Deny" variant="default" onClick={onDeny} />
          <Button label="Approve" variant="primary" onClick={onApprove} />
        </Container>
      ) : null}
    </SessionCard>
  );
}
