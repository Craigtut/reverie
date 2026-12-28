// Public destinations shared by every CTA on the site (hero, close, header,
// fallback, docs).
export const REPO = 'https://github.com/Craigtut/reverie';
export const RELEASES = `${REPO}/releases/latest`;

// Site-internal pages.
export const DOCS = '/docs';
export const CHANGELOG = '/changelog';
export const MOBILE_DOCS = '/docs/mobile';

// Each release includes version-free installer copies for these links.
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
  return `${LATEST_DOWNLOAD}/${STABLE_NAME[platform]}`;
}

export const downloadLabel = (platform: DesktopPlatform) =>
  `Download for ${PLATFORM_LABEL[platform]}`;
