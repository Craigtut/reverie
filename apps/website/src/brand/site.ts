// Site identity: the canonical origin and the metadata derived from it.
// Everything that needs an absolute URL (canonical link, og:url, og:image,
// sitemap, JSON-LD @id) resolves through here, so moving the site is one edit.

import { RELEASES, REPO } from './links';
import { HERO, FAQ } from '../content/page';

// Override at build time with VITE_SITE_URL for preview deploys, so a staging
// build never emits a canonical pointing at production (which would ask Google
// to index the wrong host).
const RAW_ORIGIN = import.meta.env?.VITE_SITE_URL || 'https://reverie.superduper.design';

/** Canonical origin, no trailing slash. */
export const SITE_URL = RAW_ORIGIN.replace(/\/+$/, '');

export const SITE_NAME = 'Reverie';

/** Absolute URL for a site-relative path. */
export const abs = (path: string) => `${SITE_URL}${path.startsWith('/') ? path : `/${path}`}`;

export const TITLE = `Reverie - ${HERO.headingFlat}`;

// One sentence, front-loaded with what the thing is and which platform it runs
// on, then the harness names people actually search for. Kept under ~160
// characters so it survives Google's snippet truncation.
export const DESCRIPTION =
  'Reverie is a free Mac and Windows app for running many terminal AI agents ' +
  'at once. Claude Code, Codex, and Cortex side by side, with the ones that ' +
  'need you on top.';

export const OG_IMAGE = abs('/og.png');
export const OG_IMAGE_ALT = 'Reverie: one home for all your agents.';

// ---------------------------------------------------------------------------
// Structured data
// ---------------------------------------------------------------------------
// One @graph rather than three separate <script> blocks, so the nodes can
// reference each other by @id and Google resolves them as one entity cluster
// instead of three unrelated things that happen to share a page.

export function jsonLd(): string {
  const graph = [
    {
      '@type': 'Organization',
      '@id': abs('/#organization'),
      name: SITE_NAME,
      url: SITE_URL,
      logo: abs('/icon-512.png'),
      sameAs: [REPO],
    },
    {
      '@type': 'WebSite',
      '@id': abs('/#website'),
      url: SITE_URL,
      name: SITE_NAME,
      description: DESCRIPTION,
      publisher: { '@id': abs('/#organization') },
      inLanguage: 'en',
    },
    {
      '@type': 'WebPage',
      '@id': abs('/#webpage'),
      url: SITE_URL,
      name: TITLE,
      description: DESCRIPTION,
      isPartOf: { '@id': abs('/#website') },
      about: { '@id': abs('/#app') },
      primaryImageOfPage: OG_IMAGE,
      inLanguage: 'en',
    },
    {
      '@type': 'SoftwareApplication',
      '@id': abs('/#app'),
      name: SITE_NAME,
      description:
        'A desktop app for running many terminal AI agent sessions at once. ' +
        'Sessions are grouped by what needs your attention and by project, ' +
        'agents can message each other, and paired computers and phones can ' +
        'answer any session. Works with Claude Code, Codex CLI, and Cortex Code.',
      url: SITE_URL,
      applicationCategory: 'DeveloperApplication',
      operatingSystem: 'macOS (Apple Silicon), Windows (x64), iOS, Android',
      downloadUrl: RELEASES,
      softwareHelp: REPO,
      image: OG_IMAGE,
      publisher: { '@id': abs('/#organization') },
      // The desktop app is free and needs no account. Stated explicitly
      // because "is it free" is the single most common pre-download question.
      offers: {
        '@type': 'Offer',
        price: '0',
        priceCurrency: 'USD',
        availability: 'https://schema.org/InStock',
      },
      featureList: [
        'Run many terminal AI agent sessions in parallel',
        'Sessions grouped by what needs your attention',
        'Approve or deny agent commands from a card',
        'Sessions organized by project; git optional',
        'Bring your own harness: Claude Code, Codex CLI, Cortex Code',
        'Agents message each other across projects and harnesses',
        'Pair computers to see and control every session from any of them',
        'iPhone, iPad, and Android apps',
        'Native terminal core built on Ghostty',
        'On-device voice input',
      ],
    },
    {
      '@type': 'FAQPage',
      '@id': abs('/#faq'),
      isPartOf: { '@id': abs('/#webpage') },
      mainEntity: FAQ.map(f => ({
        '@type': 'Question',
        name: f.q,
        acceptedAnswer: { '@type': 'Answer', text: f.a },
      })),
    },
  ];

  // Escaped so a stray "</script>" in copy can never break out of the tag.
  return JSON.stringify({ '@context': 'https://schema.org', '@graph': graph }).replace(
    /</g,
    '\\u003c',
  );
}
