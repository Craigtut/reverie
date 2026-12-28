# Website

The site at [reverie.superduper.design](https://reverie.superduper.design): the landing page, the user docs and the changelog. It lives in [`apps/website`](../../apps/website) and is a fully prerendered static site served by GitHub Pages.

- [`architecture.md`](architecture.md): how the page is built. One WebGL canvas with a CRT post pass, the Reverie UI rebuilt in uikit, the scroll model and the HTML fallback that carries accessibility and SEO.
- [`release-updates.md`](release-updates.md): what to update on the site for each Reverie release, and the changelog format.

## Working on it

The site is its own npm package with its own lockfile, so the desktop app's dependencies and the site's never constrain each other. Install and run it from its folder:

```bash
cd apps/website
npm ci
npm run dev        # http://localhost:3000
npm run typecheck
npm run build      # prerenders every page into dist/client
```

From the repo root, `npm run dev:website` and `npm run build:website` do the same. Biome formats and lints the site with the rest of the repo (`npm run lint`).

## Layout

```
apps/website/
├── content/          # Markdown docs and changelog, the page catalog (site.json) and the build plugin
├── public/           # Static files: icons, fonts, robots.txt, sitemap.xml, llms.txt
└── src/
    ├── brand/        # Palette, theme, site metadata, download links
    ├── canvas/       # The WebGL stage, CRT post pass, intro, scroll rig and uikit primitives
    ├── components/   # DOM: the HTML fallback page, site header, docs reader
    ├── content/      # page.ts, the single source of landing-page copy
    ├── routes/       # TanStack Router routes
    └── sections/     # One component per landing-page section, plus the section registry
```

## Deployment

[`.github/workflows/website.yml`](../../.github/workflows/website.yml) builds the site on every pull request and push that touches `apps/website`. It deploys in two cases:

- **A release is published.** The release workflow stages a draft. Publishing it ships the app update and deploys the site from the release tag together, so the website changelog goes live with the update. Drafts and prereleases never deploy.
- **Someone runs the workflow by hand** (Actions > Website > Run workflow). Run it from `main` to ship a docs fix between releases.

A release build fails if `content/changelog.md` has no entry for the version or `content/site.json` `reviewedFor` does not match it. The release workflow's preflight runs the same check before it builds anything, so a missing website entry is caught at tag time rather than after publishing.

### GitHub Pages settings

Use **Settings > Pages > GitHub Actions** with the custom domain `reverie.superduper.design`. The `reverie` DNS record is a DNS-only CNAME pointing to `craigtut.github.io`. Enable **Enforce HTTPS** once GitHub issues the certificate.

Restrict the `github-pages` environment to the `main` branch and `v*` tags. The deploy job uses GitHub's short-lived token and the Pages artifact built by the same run. No external deployment credentials are needed.
