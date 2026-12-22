import type { ReactNode } from 'react';
import { Outlet, createRootRoute, HeadContent, Scripts } from '@tanstack/react-router';
import appCss from '../styles/app.css?url';
import {
  SITE_URL,
  SITE_NAME,
  TITLE,
  DESCRIPTION,
  OG_IMAGE,
  OG_IMAGE_ALT,
  jsonLd,
} from '../brand/site';
import { SiteHeader } from '../components/SiteHeader';
import { usePlatformSync } from '../brand/platform';

// Decide, before first paint, whether the WebGL canvas can run. Inline and
// synchronous on purpose: if this waited for the bundle, every visitor would
// see the fallback page flash before the canvas covered it.
//
// The cheap check here (constructor present) only rules out browsers with no
// WebGL2 at all; index.tsx does the real context creation on mount and drops
// the class again if the GPU refuses. Erring toward canvas-on avoids the flash
// in the common case, and erring back is invisible because nothing has painted
// over the fallback yet.
//
// Only the home page has a canvas; the docs and changelog are plain pages and
// must never enter the canvas-on state (it hides the header and the page).
const CAPABILITY_SCRIPT = `try{if(location.pathname==="/"&&window.WebGL2RenderingContext)document.documentElement.className+=" canvas-on"}catch(e){}`;

export const Route = createRootRoute({
  head: () => ({
    meta: [
      { charSet: 'utf-8' },
      {
        name: 'viewport',
        content: 'width=device-width, initial-scale=1, viewport-fit=cover',
      },
      { title: TITLE },
      { name: 'description', content: DESCRIPTION },
      // Let Google use full-length snippets and large image previews rather
      // than the conservative defaults.
      {
        name: 'robots',
        content: 'index, follow, max-snippet:-1, max-image-preview:large, max-video-preview:-1',
      },
      { name: 'theme-color', content: '#060605' },
      { name: 'apple-mobile-web-app-title', content: SITE_NAME },

      { property: 'og:site_name', content: SITE_NAME },
      { property: 'og:type', content: 'website' },
      { property: 'og:url', content: SITE_URL },
      { property: 'og:title', content: TITLE },
      { property: 'og:description', content: DESCRIPTION },
      { property: 'og:image', content: OG_IMAGE },
      { property: 'og:image:width', content: '1200' },
      { property: 'og:image:height', content: '630' },
      { property: 'og:image:alt', content: OG_IMAGE_ALT },
      { property: 'og:locale', content: 'en_US' },

      { name: 'twitter:card', content: 'summary_large_image' },
      { name: 'twitter:title', content: TITLE },
      { name: 'twitter:description', content: DESCRIPTION },
      { name: 'twitter:image', content: OG_IMAGE },
      { name: 'twitter:image:alt', content: OG_IMAGE_ALT },
    ],
    links: [
      { rel: 'stylesheet', href: appCss },
      // Self-referencing canonical: the page is reachable with tracking params
      // and with/without a trailing slash, and every one of those should
      // consolidate onto the bare origin.
      { rel: 'canonical', href: SITE_URL },
      { rel: 'icon', href: '/favicon.svg', type: 'image/svg+xml' },
      { rel: 'icon', href: '/favicon.ico', sizes: '32x32' },
      { rel: 'apple-touch-icon', href: '/apple-touch-icon.png' },
      { rel: 'manifest', href: '/site.webmanifest' },
      // The fallback page paints with these immediately; without the preload
      // they are only discovered after the stylesheet parses.
      {
        rel: 'preload',
        href: '/fonts/inter-600.woff2',
        as: 'font',
        type: 'font/woff2',
        crossOrigin: 'anonymous',
      },
      {
        rel: 'preload',
        href: '/fonts/inter-400.woff2',
        as: 'font',
        type: 'font/woff2',
        crossOrigin: 'anonymous',
      },
    ],
    scripts: [
      {
        type: 'application/ld+json',
        children: jsonLd(),
      },
    ],
  }),
  component: RootComponent,
});

function RootComponent() {
  return (
    <RootDocument>
      <Outlet />
    </RootDocument>
  );
}

function RootDocument({ children }: Readonly<{ children: ReactNode }>) {
  usePlatformSync();
  return (
    <html lang="en">
      <head>
        <HeadContent />
        {/* biome-ignore lint/security/noDangerouslySetInnerHtml: a constant inline script that must run before first paint. */}
        <script dangerouslySetInnerHTML={{ __html: CAPABILITY_SCRIPT }} />
      </head>
      <body>
        <SiteHeader />
        {children}
        <Scripts />
      </body>
    </html>
  );
}
