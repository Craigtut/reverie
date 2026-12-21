// Assemble a fresh release from this run's two build artifacts. Only the NSIS
// filename carries the host protocol, so signing must follow the rename.
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import {
  copyFileSync,
  mkdirSync,
  readFileSync,
  renameSync,
  statSync,
  writeFileSync,
} from 'node:fs';

const {
  GITHUB_REF_NAME: tag,
  GITHUB_REPOSITORY: repository,
  GITHUB_SERVER_URL: server,
} = process.env;
const { version } = JSON.parse(readFileSync('package.json', 'utf8'));
const desktop = 'apps/desktop/src-tauri';
const config = JSON.parse(readFileSync(`${desktop}/tauri.conf.json`, 'utf8'));
assert.equal(config.version, version);
assert.equal(tag, `v${version}`);
assert.ok(repository && server && process.env.TAURI_SIGNING_PRIVATE_KEY?.trim());
assert.ok(process.env.TAURI_SIGNING_PRIVATE_KEY_PASSWORD);
const hooks = readFileSync(`${desktop}/native/installer.nsh`, 'utf8');
const protocols = [...hooks.matchAll(/^!define\s+REVERIE_HOST_PROTOCOL\s+([1-9]\d*)\s*$/gm)];
assert.equal(protocols.length, 1, 'Expected one numeric installer host protocol');

mkdirSync('release');
function stage(source, name) {
  const file = statSync(source);
  assert.ok(file.isFile() && file.size > 0, `Empty or invalid ${source}`);
  renameSync(source, `release/${name}`);
}

const dmg = `Reverie_${version}_aarch64.dmg`;
const archive = 'Reverie_aarch64.app.tar.gz';
stage(`mac/dmg/${dmg}`, dmg);
stage('mac/macos/Reverie.app.tar.gz', archive);
stage('mac/macos/Reverie.app.tar.gz.sig', `${archive}.sig`);

const installer = `Reverie_${version}_x64_host${protocols[0][1]}-setup.exe`;
stage(`windows/Reverie_${version}_x64-setup.exe`, installer);
execFileSync('node_modules/.bin/tauri', [
  'signer',
  'sign',
  '--app-version',
  version,
  `release/${installer}`,
]);

// Catch a release secret that no longer matches the embedded updater key.
// Minisign packets start with the algorithm (2 bytes) and key ID (8 bytes).
function keyId(lines) {
  return Buffer.from(lines[1], 'base64').readBigUInt64LE(2);
}
const updaterKey = Buffer.from(config.plugins.updater.pubkey, 'base64').toString().split('\n');

function entry(name, signedName) {
  const signature = readFileSync(`release/${name}.sig`, 'utf8').trim();
  const lines = Buffer.from(signature, 'base64').toString().split('\n');
  assert.equal(keyId(lines), keyId(updaterKey), `Unexpected updater signing key for ${name}`);
  assert.match(lines[2], /^trusted comment: timestamp:\d+\t/);
  assert.deepEqual(lines[2].split('\t').slice(1), [`file:${signedName}`, `version:${version}`]);
  return { signature, url: `${server}/${repository}/releases/download/${tag}/${name}` };
}

// Retain tauri-action's download names and both platform aliases.
const mac = entry(archive, 'Reverie.app.tar.gz');
const windows = entry(installer, installer);
const feed = {
  version,
  notes: readFileSync('notes.md', 'utf8').trim(),
  pub_date: new Date().toISOString(),
  platforms: {
    'darwin-aarch64': mac,
    'darwin-aarch64-app': mac,
    'windows-x86_64': windows,
    'windows-x86_64-nsis': windows,
  },
};
writeFileSync('release/latest.json', JSON.stringify(feed, null, 2) + '\n');

// Version-free copies for the website's download buttons, which link to
// releases/latest/download/<name>. Copies, not renames: the feed above and the
// installer signature refer to the versioned names.
copyFileSync(`release/${dmg}`, 'release/Reverie_aarch64.dmg');
copyFileSync(`release/${installer}`, 'release/Reverie_x64-setup.exe');
