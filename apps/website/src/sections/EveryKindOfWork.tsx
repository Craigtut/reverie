import { Container, Text } from '@react-three/uikit';
import { SectionFrame } from '../canvas/ui/SectionFrame';
import { HarnessGlyph, type Harness } from '../canvas/ui/HarnessGlyph';
import { StateDot, type SessionState } from '../canvas/ui/StateDot';
import { FolderIcon, GitBranchIcon } from '../canvas/ui/icons';
import { usePalette } from '../brand/theme';
import { SECTION_COPY } from '../content/page';

// Projects: the organizing layer. Deliberately persona-plural (manuscript,
// campaign, ops, code) so it doesn't read as a dev-only tool. Git projects get a
// quiet branch glyph; everything else simply doesn't need one.
interface Project {
  name: string;
  kind: string;
  git?: boolean;
  sessions: { harness: Harness; title: string; state: SessionState }[];
}

const PROJECTS: Project[] = [
  {
    name: 'Novel',
    kind: 'manuscript',
    sessions: [
      { harness: 'claude', title: 'chapter 3 draft', state: 'working' },
      { harness: 'cortex', title: 'character notes', state: 'idle' },
    ],
  },
  {
    name: 'Q3 Branding',
    kind: 'campaign',
    sessions: [
      { harness: 'codex', title: 'logo exploration', state: 'finished' },
      { harness: 'cortex', title: 'competitor scan', state: 'working' },
    ],
  },
  {
    name: 'Home Lab',
    kind: 'ops',
    sessions: [
      { harness: 'cortex', title: 'release pipeline', state: 'finished' },
      { harness: 'claude', title: 'backup script', state: 'idle' },
    ],
  },
  {
    name: 'reverie',
    kind: 'codebase',
    git: true,
    sessions: [
      { harness: 'claude', title: 'refactor-auth', state: 'waiting' },
      { harness: 'codex', title: 'test coverage', state: 'working' },
    ],
  },
];

const COPY = SECTION_COPY.work;

export function EveryKindOfWork() {
  return (
    <SectionFrame heading={COPY.heading} body={COPY.body} width={820}>
      <Container
        width="100%"
        maxWidth={680}
        flexDirection="row"
        flexWrap="wrap"
        justifyContent="center"
        gap={14}
      >
        {PROJECTS.map(proj => (
          <ProjectCard key={proj.name} project={proj} />
        ))}
      </Container>
    </SectionFrame>
  );
}

function ProjectCard({ project }: { project: Project }) {
  const p = usePalette();
  return (
    <Container
      width="100%"
      md={{ width: 326 }}
      flexDirection="column"
      gap={12}
      padding={16}
      borderRadius={16}
      backgroundColor={p.surface1}
      borderWidth={1}
      borderColor={p.line}
    >
      <Container flexDirection="row" alignItems="center" justifyContent="space-between">
        <Container flexDirection="row" alignItems="center" gap={9}>
          <FolderIcon size={17} color={p.text3} />
          <Text fontSize={14} color={p.text}>
            {project.name}
          </Text>
          <Text fontSize={11} color={p.text3}>
            {project.kind}
          </Text>
        </Container>
        {project.git ? <GitBranchIcon size={15} color={p.text3} /> : null}
      </Container>

      {project.sessions.map(s => (
        <Container key={s.title} flexDirection="row" alignItems="center" gap={9}>
          <StateDot state={s.state} size={6} />
          <HarnessGlyph harness={s.harness} size={16} />
          <Text fontSize={12.5} color={p.text2}>
            {s.title}
          </Text>
        </Container>
      ))}
    </Container>
  );
}
