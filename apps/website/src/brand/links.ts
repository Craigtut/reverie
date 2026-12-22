// Public destinations shared by every CTA on the site (hero, close, header,
// fallback, docs).
export const REPO = 'https://github.com/Craigtut/reverie';
export const RELEASES = `${REPO}/releases/latest`;

// Site-internal pages.
export const DOCS = '/docs';
export const CHANGELOG = '/changelog';
export const MOBILE_DOCS = '/docs/mobile';

// Direct installer downloads.
//
// GitHub serves /releases/latest/download/<name> as a redirect to that file on
// the newest release, but only when the name is the same on every release.
// Reverie's installers carry the version (and, on Windows, the session-host
// protocol) in their names, so a fixed URL would 404 on the next release.
//
// The fix: the release workflow (scripts/release-feed.mjs) also uploads each
// installer under a stable, version-free name. Until a published release
// carries those copies, the buttons fall back to the latest-release page, so a
// button is never a dead link. Flip STABLE_ASSETS to true once one does.
const STABLE_ASSETS = false;
const LATEST_DOWNLOAD = `${REPO}/releases/latest/download`;

export type DesktopPlatform = 'mac' | 'windows';

export const PLATFORM_LABEL: Record<DesktopPlatform, string> = {
  mac: 'Mac',
  windows: 'Windows',
};

export const STABLE_NAME: Record<DesktopPlatform, string> = {
  mac: 'Reverie_aarch64.dmg',
  windows: 'Reverie_x64-setup.exe',
};

export function downloadUrl(platform: DesktopPlatform): string {
  return STABLE_ASSETS ? `${LATEST_DOWNLOAD}/${STABLE_NAME[platform]}` : RELEASES;
}

export const downloadLabel = (platform: DesktopPlatform) =>
  `Download for ${PLATFORM_LABEL[platform]}`;
