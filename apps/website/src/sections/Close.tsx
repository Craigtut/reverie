import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { Button } from '../canvas/ui/Button';
import { usePalette } from '../brand/theme';
import { DOCS, downloadLabel, downloadUrl, PLATFORM_LABEL } from '../brand/links';
import { otherPlatform, usePlatform } from '../brand/platform';
import { SECTION_COPY } from '../content/page';

const COPY = SECTION_COPY.close;

// Close: bookend the hero's promise with availability. The primary button
// matches the visitor's platform, with the other desktop and the docs beside it.
export function Close() {
  const p = usePalette();
  const platform = usePlatform();
  const other = otherPlatform(platform);
  const open = (url: string) => {
    if (typeof window !== 'undefined') window.open(url, '_blank', 'noopener');
  };
  return (
    <SectionFrame heading={COPY.heading} width={760}>
      <Container flexDirection="column" alignItems="center" gap={20}>
        <Text fontSize={16} color={p.text2} textAlign="center" maxWidth={520} lineHeight={1.5}>
          {COPY.body}
        </Text>

        <Container
          flexDirection="row"
          flexWrap="wrap"
          justifyContent="center"
          alignItems="center"
          gap={14}
        >
          <Button
            label={downloadLabel(platform)}
            variant="primary"
            fontSize={15}
            onClick={() => open(downloadUrl(platform))}
          />
          <Button
            label="Read the docs"
            variant="ghost"
            fontSize={14}
            onClick={() => {
              if (typeof window !== 'undefined') window.location.assign(DOCS);
            }}
          />
        </Container>

        <Container
          flexDirection="row"
          gap={4}
          cursor="pointer"
          onClick={() => open(downloadUrl(other))}
        >
          <Text fontSize={13} color={p.text3}>
            {`Also available for ${PLATFORM_LABEL[other]}.`}
          </Text>
          <Text fontSize={13} color={p.text3}>
            No account needed.
          </Text>
        </Container>
      </Container>
    </SectionFrame>
  );
}
