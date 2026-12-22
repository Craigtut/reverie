// The page copy, in one place.
//
// Why this file exists: the visible site is drawn inside a WebGL canvas, which
// a crawler cannot read. The crawlable version of the page is the DOM fallback
// (components/Fallback.tsx). If the two ever drift, the HTML we serve to search
// engines stops describing the page a person sees, which is the definition of
// cloaking, and it is also just wrong. So both read from here.
//
// ASCII only. The in-canvas MSDF atlas has no glyphs for curly quotes, arrows,
// or middots; they render as filled boxes. Use straight quotes and plain
// hyphens in every string below. (Prose that only ever reaches the DOM, like
// the FAQ answers, may use richer punctuation.)

export interface SectionCopy {
  /** Matches the SectionId in sections/registry.ts, and the DOM anchor id. */
  id: string;
  heading: string;
  body?: string;
}

export const HERO = {
  heading: 'One home for\nall your agents.',
  /** The heading as one line, for <h1> and <title>. */
  headingFlat: 'One home for all your agents.',
  body: 'Run a dozen terminal agents at once and always know which one needs your attention.',
} as const;

export const SECTION_COPY: Record<string, SectionCopy> = {
  wrangle: {
    id: 'wrangle',
    heading: 'Direct a dozen agents at once.',
    body:
      'Start as many sessions as you like and let them work. Each one clearly ' +
      'shows its status: working, finished or waiting on you.',
  },
  home: {
    id: 'home',
    heading: 'Know which one needs you.',
    body:
      'Reverie notifies you the moment an agent needs your attention. On ' +
      'Home, the sessions waiting on you come first, and you can approve a ' +
      'command right from its card.',
  },
  work: {
    id: 'work',
    heading: 'Work across many projects at once.',
    body:
      "Sessions are grouped by project, whether that's an app, a novel, a " +
      'client or a campaign. Open one to see what each of its agents is doing. ' +
      'Come back days later and resume any session right where it stopped.',
  },
  harness: {
    id: 'harness',
    heading: 'Bring the harness you already use.',
    body:
      'Reverie runs the Claude Code, Codex and Cortex Code already on your ' +
      'computer, with your own accounts and settings. Mix them in the same ' +
      'project. More are on the way.',
  },
  connect: {
    id: 'connect',
    heading: 'Let your agents talk to each other.',
    body:
      'Ask Claude to check with the Codex session and it will. Agents find ' +
      'each other and trade messages on their own, across projects, so you ' +
      'stop copying text between terminals. A message can even wake an agent ' +
      "that's sitting idle.",
  },
  devices: {
    id: 'devices',
    heading: 'Start a session on your desktop. Check in from your laptop.',
    body:
      'Install Reverie on each computer you use and pair them. Every one shows ' +
      'the sessions running on the others, so you can start agents on one ' +
      'machine and answer them from another.',
  },
  mobile: {
    id: 'mobile',
    heading: 'Steer the fleet from your pocket.',
    body:
      'The Reverie app for iPhone, iPad and Android shows every session on ' +
      'your paired computers. Approve a command, answer a question or type ' +
      'into a live terminal without walking back to your desk.',
  },
  close: {
    id: 'close',
    heading: 'One home for all your agents.',
    body:
      'Free for Mac and Windows. Bring the agents you already use, open a ' + 'project, and go.',
  },
};

/** Page order for the DOM fallback; mirrors SECTIONS in sections/registry.ts. */
export const SECTION_ORDER = [
  'wrangle',
  'home',
  'work',
  'harness',
  'connect',
  'devices',
  'mobile',
] as const;

// Detail the canvas shows as a graphic rather than as prose. A crawler and a
// screen reader get nothing from a mockup, so each section's supporting facts
// are written out once, here, and rendered as a list in the fallback.
export const SECTION_DETAIL: Record<string, string[]> = {
  wrangle: ['Every session shows whether it is working, waiting on you, finished, or idle.'],
  home: [
    'Get a system notification when an agent needs you, and choose which requests you hear about.',
    'Home groups sessions into Needs your input, Ready for you, Your turn, and Working.',
    'Approve or deny a command straight from its card.',
    'On a Mac, start a new task by speaking it instead of typing.',
  ],
  work: [
    'A project can be a codebase, a manuscript, a campaign, or a folder of research.',
    'Git details appear when a project uses git. Git is never required.',
    'Close the window and your agents keep running.',
  ],
  harness: [
    'Runs Claude Code, Codex CLI, and Cortex Code today, with more to come.',
    'Reverie detects the agents already installed on your computer.',
    "Terminal core built on Ghostty's VT engine.",
  ],
  connect: [
    'Turn on Agent messaging in Settings to let agents message each other across your projects.',
    'Agents reply in the same conversation, and you can read every exchange.',
    'Messages to agents on another computer still ask for your approval.',
  ],
  devices: [
    'Start, resume, and take over sessions running on any paired computer.',
    'Computers connect directly over your local network or Tailscale. No Reverie account needed.',
  ],
  mobile: [
    'For iPhone, iPad, and Android.',
    'Build the app from source today. TestFlight and app store releases are coming.',
  ],
};

// The FAQ. These are the questions people actually type into a search box or
// ask an assistant, answered in plain language. This one string set feeds three
// places at once: the in-canvas section, the DOM fallback, and the FAQPage
// structured data. Google requires the rendered answer and the structured one
// to match, and an answer no human can read is worth nothing anyway.
//
// Keep answers to roughly 30 words. They have to fit a two-column canvas
// layout at 12px without turning a section into a wall of text.
export interface Faq {
  q: string;
  a: string;
}

export const FAQ: Faq[] = [
  {
    q: 'What is Reverie?',
    a:
      'A desktop app for Mac and Windows that runs many terminal AI agents at ' +
      'once, like Claude Code and Codex. It shows which ones need you and lets ' +
      'you answer them from one place, even from your phone.',
  },
  {
    q: 'Which agent harnesses does it support?',
    a:
      'Claude Code, Codex CLI, and Cortex Code today, with more on the way. ' +
      'Reverie detects the ones already installed, so you keep the tools you ' +
      'already pay for.',
  },
  {
    q: 'Do my agents run in the cloud?',
    a:
      'No. They run on your own computer, against your own files. Paired ' +
      'computers and phones connect directly to it over your network.',
  },
  {
    q: 'Does it require git or worktrees?',
    a:
      'No. A project is just a folder. Reverie shows git details when a ' +
      'project uses git, but it never requires git or a worktree per agent.',
  },
  {
    q: 'Is it only for developers?',
    a:
      'No. Writers, researchers, designers, and operators run agents against ' +
      'folders of notes and documents. Reverie organizes that the same way it ' +
      'organizes code.',
  },
  {
    q: 'Is there a mobile app?',
    a:
      'Yes, for iPhone, iPad, and Android. For now you build it from source. ' +
      'TestFlight and app store releases are coming.',
  },
  {
    q: 'What does it cost?',
    a: 'Nothing. Reverie is free on every platform and needs no account.',
  },
  {
    q: 'What do I need to run it?',
    a:
      'A Mac with Apple Silicon or a Windows PC (x64), plus at least one ' +
      'agent CLI installed: Claude Code, Codex, or Cortex Code.',
  },
];

/** Section copy for the FAQ, shared by the canvas section and the fallback. */
export const FAQ_SECTION = {
  heading: 'Common questions about Reverie.',
} as const;
