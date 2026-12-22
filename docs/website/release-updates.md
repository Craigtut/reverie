# Updating the website for a release

The docs and changelog at runreverie.com are built from Markdown in `apps/website/content/`. Publishing a release deploys the site from the release tag (see [Deployment](README.md#deployment)), so the website update belongs in the release commit, before tagging. The release preflight fails if it is missing.

## Where things live

| What | File | Audience |
| --- | --- | --- |
| Page catalog | `apps/website/content/site.json` | Lists every docs and changelog page: URL, sidebar label, group and source file. `reviewedFor` records the last Reverie version the docs were checked against. |
| User guides | `apps/website/content/docs/*.md` | People using Reverie. Steps, labels and limits. |
| Website changelog | `apps/website/content/changelog.md` | Someone deciding whether to update. Outcomes, not mechanics. |
| Technical changelog | `CHANGELOG.md` | Developers and debuggers. The source of truth for what shipped. |
| Landing page copy | `apps/website/src/content/page.ts` | Visitors. Shared by the canvas, the HTML fallback and the structured data. |

## For each release

Do this once per release, patches included, alongside the `CHANGELOG.md` entry and before tagging.

1. Read the new `## [X.Y.Z]` entry in `CHANGELOG.md`. Read the commits since the previous tag when an entry is unclear.
2. Write the website entry at the top of `content/changelog.md` (format below). Never infer a release that is not in the technical changelog, and never fill gaps by counting versions.
3. Check each guide in `site.json` against the release. Update labels, steps, requirements and limits that changed. Match the app's labels exactly; read the UI strings in `apps/desktop/web/components` when unsure.
4. Check the landing page claims in `src/content/page.ts`, the FAQ, `public/llms.txt` and `src/brand/site.ts` (description, feature list, platforms). Remove anything the release made untrue.
5. Set `reviewedFor` in `site.json` to the exact version, even if no guide changed. It records that the review happened.
6. If installer file names changed, check the download links (`src/brand/links.ts`).
7. When a page is added, add it to `public/sitemap.xml`.
8. Preview with `npm run dev` in `apps/website` and open `/changelog` and each changed guide. Run `npm run typecheck` and `npm run build`.

## Changelog format

Give every release its own `## X.Y.Z` heading, newest first. Use the version only: no `v`, brackets or date. The release checks match this heading exactly.

Write for someone deciding whether to update. Say what they can now do, which step they can skip, or which problem they would have recognized is fixed.

Open with a short paragraph when the release needs one: to explain a larger change, or to tell the reader something they must do, such as quit before updating or update both paired computers. Reverie is an app, not a library, so there is no breaking-changes section. Put a required step in that opening paragraph, plainly, where nobody can miss it.

Then use only these sections, each at most once, in this order, and leave out empty ones:

| Section | What belongs here |
| --- | --- |
| `### What's new` | New capabilities and improvements, described as the task someone can now do. |
| `### Fixes` | Problems a user could recognize. Say when the problem happened and what works now. |

Combine related lines into the outcome that shipped. Leave internal names, file paths, protocol details, test notes and release-pipeline changes in the technical changelog. Name the platform when a change only affects one. Keep bullets to one or two sentences.

```markdown
## 0.9.3

Messages between agents reach Claude Code and Codex more reliably. Finish active work and quit Reverie before you install this update.

### Fixes

- Codex receives messages from other agents whether it is idle or working.
```

Before signing off, compare the entry with each line of the technical notes. Would someone who hit a bug know it is fixed? Could someone who skims the entry see the main reason to update?

## Writing guides

- One `#` title per file, unique `##` headings for the outline, `###` for subsections.
- Lead with one or two sentences on what the reader gets, then the steps.
- Plain, concrete, active voice in the second person. No hype words or exclamation marks.
- Put the app's labels in bold, with menu paths as **Settings > Devices > Add a device**.
- Link between guides with ordinary relative links (`[pair your computers](devices.md)`), so the files also read correctly on GitHub.
- Only state what the app does today. Leave out a detail you cannot confirm.

To add a page, add the Markdown file under `content/docs/` and a catalog entry in `site.json` with a `/docs/name` path, a label and a group. The sidebar order follows the catalog.

## Download links

The header and download buttons offer the visitor's platform. `src/brand/links.ts` builds the URLs. While `STABLE_ASSETS` is `false`, every button opens the latest release page on GitHub.

`scripts/release-feed.mjs` uploads each installer a second time under a version-free name, `Reverie_aarch64.dmg` and `Reverie_x64-setup.exe`, alongside the versioned files (the Windows updater feed and signature refer to the versioned name). GitHub redirects `https://github.com/Craigtut/reverie/releases/latest/download/<name>` to the newest copy. v0.9.3 predates this, so once a published release carries both copies, set `STABLE_ASSETS` to `true`.
