import { create } from 'zustand';
import type { Harness } from '../canvas/ui/HarnessGlyph';
import type { SessionState } from '../canvas/ui/StateDot';

export interface HomeSession {
  id: string;
  harness: Harness;
  title: string;
  breadcrumb: string;
  state: SessionState;
  caption: string;
  unread?: boolean;
}

// The scripted state for the home showcase simulation. Deliberately persona-plural
// (branding, research, ops, code) so the showcase doesn't read as a dev-only
// tool. Approving the waiting card moves it to finished, the surface/recede
// mechanic, demonstrated in one click. Reset restores the opening arrangement.
// No errored session: the marketing page stays away from negative states.
const INITIAL: HomeSession[] = [
  {
    id: 'deploy',
    harness: 'cortex',
    title: 'release pipeline',
    breadcrumb: 'Home Lab / ops',
    state: 'finished',
    caption: 'Staging deploy is green',
    unread: true,
  },
  {
    id: 'auth',
    harness: 'claude',
    title: 'refactor-auth',
    breadcrumb: 'reverie / auth',
    state: 'waiting',
    caption: 'wants to run: npm run deploy',
  },
  {
    id: 'logo',
    harness: 'codex',
    title: 'logo exploration',
    breadcrumb: 'Q3 Branding / identity',
    state: 'finished',
    caption: '4 logo directions ready to review',
    unread: true,
  },
  {
    id: 'scan',
    harness: 'cortex',
    title: 'competitor scan',
    breadcrumb: 'Q3 Branding / research',
    state: 'working',
    caption: 'Reading 12 sources',
  },
  {
    id: 'novel',
    harness: 'claude',
    title: 'chapter 3 draft',
    breadcrumb: 'Novel / manuscript',
    state: 'idle',
    caption: 'Last touched 2 hours ago',
  },
];

// Captions the working strip rotates through, so the home reads as alive.
const WORKING_CAPTIONS = [
  'Reading 12 sources',
  'Drafting a summary',
  'Cross-checking claims',
  'Writing the brief',
];

interface HomeStore {
  sessions: HomeSession[];
  workingCaptionIndex: number;
  approve: (id: string) => void;
  deny: (id: string) => void;
  tickWorking: () => void;
  reset: () => void;
}

const clone = () => INITIAL.map(s => ({ ...s }));

export const useHomeStore = create<HomeStore>(set => ({
  sessions: clone(),
  workingCaptionIndex: 0,
  approve: id =>
    set(st => ({
      sessions: st.sessions.map(s =>
        s.id === id
          ? { ...s, state: 'finished', caption: 'Approved, deploying now', unread: true }
          : s,
      ),
    })),
  deny: id =>
    set(st => ({
      sessions: st.sessions.map(s =>
        s.id === id ? { ...s, state: 'idle', caption: 'Denied, waiting for your next message' } : s,
      ),
    })),
  tickWorking: () =>
    set(st => {
      const next = (st.workingCaptionIndex + 1) % WORKING_CAPTIONS.length;
      return {
        workingCaptionIndex: next,
        sessions: st.sessions.map(s =>
          s.state === 'working' ? { ...s, caption: WORKING_CAPTIONS[next] } : s,
        ),
      };
    }),
  reset: () => set({ sessions: clone(), workingCaptionIndex: 0 }),
}));

// Tier order for the home: attention-demanding states first, idle last. Mirrors
// docs/product/core-experience/home-attention-router.md.
const TIER: Record<SessionState, number> = {
  errored: 0,
  waiting: 1,
  finished: 2,
  working: 3,
  idle: 4,
};

export function sortByTier(sessions: HomeSession[]): HomeSession[] {
  return [...sessions].sort((a, b) => TIER[a.state] - TIER[b.state]);
}

export function emphasisFor(state: SessionState): 'large' | 'medium' | 'thin' {
  if (state === 'errored' || state === 'waiting') return 'large';
  if (state === 'finished') return 'medium';
  return 'thin';
}
