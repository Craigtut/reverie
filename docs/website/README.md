# Website

The site at [runreverie.com](https://runreverie.com): the landing page, the user docs and the changelog. It lives in [`apps/website`](../../apps/website) and is a fully prerendered static site served by Cloudflare.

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
├── public/           # Static files: icons, fonts, robots.txt, sitemap.xml, llms.txt, _headers
├── src/
│   ├── brand/        # Palette, theme, site metadata, download links
│   ├── canvas/       # The WebGL stage, CRT post pass, intro, scroll rig and uikit primitives
│   ├── components/   # DOM: the HTML fallback page, site header, docs reader
│   ├── content/      # page.ts, the single source of landing-page copy
│   ├── routes/       # TanStack Router routes
│   └── sections/     # One component per landing-page section, plus the section registry
└── wrangler.jsonc    # Cloudflare Worker (static assets only)
```

## Deployment

[`.github/workflows/website.yml`](../../.github/workflows/website.yml) builds the site on every pull request and push that touches `apps/website`. It deploys in two cases:

- **A release is published.** The release workflow stages a draft. Publishing it ships the app update and deploys the site from the release tag together, so the website changelog goes live with the update. Drafts and prereleases never deploy.
- **Someone runs the workflow by hand** (Actions > Website > Run workflow). Use this to ship a docs fix between releases.

A release build fails if `content/changelog.md` has no entry for the version or `content/site.json` `reviewedFor` does not match it. The release workflow's preflight runs the same check before it builds anything, so a missing website entry is caught at tag time rather than after publishing.

### One-time setup

The deploy job runs in a GitHub environment named `website`, which holds the Cloudflare credentials.

1. In Cloudflare, create an API token from the **Edit Cloudflare Workers** template. Limit it to the account that owns runreverie.com, and to that zone.
2. In the GitHub repository settings, create an environment named `website`. Under deployment branches and tags, allow only `main` and tags matching `v*`.
3. Add two environment secrets: `CLOUDFLARE_API_TOKEN` (the token) and `CLOUDFLARE_ACCOUNT_ID` (the account ID from the Cloudflare dashboard).

Keep both values in the environment, never in the repository. The Worker config holds no account or zone IDs; Wrangler reads them from the environment at deploy time.

### Deploying by hand

With the same two values exported in your shell, `npm run deploy` in `apps/website` builds and deploys. `npx wrangler deploy --dry-run` checks the config without uploading.
