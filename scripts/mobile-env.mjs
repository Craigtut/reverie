#!/usr/bin/env node
// mobile-env.mjs: resolve the Android and Java toolchain, then exec the command
// passed as arguments (e.g. `node scripts/mobile-env.mjs tauri android build`).
//
// Tauri's mobile tooling reads JAVA_HOME, ANDROID_HOME and NDK_HOME. Rather than
// depend on a shell profile, this script fills in any that are unset from the
// usual install locations, in order:
//
//   JAVA_HOME    Android Studio's bundled JBR, Homebrew openjdk@21 or @17,
//                then /usr/libexec/java_home.
//   ANDROID_HOME ANDROID_SDK_ROOT, ~/Library/Android/sdk (Android Studio),
//                then the Homebrew android-commandlinetools share.
//   NDK_HOME     The newest NDK in the SDK whose major version is in
//                PREFERRED_NDK_MAJORS, otherwise the newest installed.
//
// Values already in the environment always win.
import { spawnSync } from 'node:child_process';
import { existsSync, readdirSync } from 'node:fs';
import { homedir } from 'node:os';
import { delimiter, join } from 'node:path';

const PREFERRED_NDK_MAJORS = ['28', '27'];

function firstExisting(paths) {
  return paths.find(path => path && existsSync(path)) ?? null;
}

function brewPrefix(formula) {
  const res = spawnSync('brew', ['--prefix', formula], { encoding: 'utf8' });
  return res.status === 0 && res.stdout ? res.stdout.trim() : null;
}

function resolveJavaHome() {
  const brewJdk = formula => {
    const prefix = brewPrefix(formula);
    return prefix ? join(prefix, 'libexec/openjdk.jdk/Contents/Home') : null;
  };
  const found = firstExisting([
    '/Applications/Android Studio.app/Contents/jbr/Contents/Home',
    brewJdk('openjdk@21'),
    brewJdk('openjdk@17'),
  ]);
  if (found) return found;
  const res = spawnSync('/usr/libexec/java_home', [], { encoding: 'utf8' });
  return res.status === 0 && res.stdout ? res.stdout.trim() : null;
}

function resolveAndroidHome() {
  const brewShare = brewPrefix('android-commandlinetools');
  return firstExisting([
    process.env.ANDROID_SDK_ROOT,
    join(homedir(), 'Library/Android/sdk'),
    brewShare ? join(brewShare, '..', '..', 'share', 'android-commandlinetools') : null,
    '/opt/homebrew/share/android-commandlinetools',
  ]);
}

function resolveNdkHome(androidHome) {
  const ndkRoot = join(androidHome, 'ndk');
  if (!existsSync(ndkRoot)) return null;
  const byVersion = (a, b) => b.localeCompare(a, undefined, { numeric: true });
  const versions = readdirSync(ndkRoot)
    .filter(name => /^\d+\./.test(name))
    .sort(byVersion);
  const preferred = versions.find(v => PREFERRED_NDK_MAJORS.includes(v.split('.')[0]));
  const pick = preferred ?? versions[0];
  return pick ? join(ndkRoot, pick) : null;
}

const env = { ...process.env };
const missing = [];

env.JAVA_HOME ||= resolveJavaHome() ?? '';
if (!env.JAVA_HOME) missing.push('JAVA_HOME (install a JDK 17+: brew install openjdk@17)');

env.ANDROID_HOME ||= resolveAndroidHome() ?? '';
if (!env.ANDROID_HOME) missing.push('ANDROID_HOME (install the Android SDK)');

if (env.ANDROID_HOME) env.NDK_HOME ||= resolveNdkHome(env.ANDROID_HOME) ?? '';
if (!env.NDK_HOME) missing.push('NDK_HOME (sdkmanager "ndk;28.2.13676358")');

// transcribe.cpp uses CMake. Tauri sets the Rust linker, but CMake also
// needs the NDK toolchain and an explicit, portable CPU baseline.
if (env.NDK_HOME) {
  env.CMAKE_TOOLCHAIN_FILE_aarch64_linux_android ||= join(
    env.NDK_HOME,
    'build/cmake/android.toolchain.cmake',
  );
  env.TRANSCRIBE_CMAKE_ARGS ||=
    '-DANDROID_ABI=arm64-v8a -DANDROID_PLATFORM=android-26 -DGGML_NATIVE=OFF -DANDROID_STL=c++_static';
}

const command = process.argv.slice(2);
const androidCommand = command.some(arg => arg === 'android');

if (androidCommand && missing.length > 0) {
  console.error(`[mobile-env] Missing Android toolchain:\n  ${missing.join('\n  ')}`);
  process.exit(1);
}

if (env.JAVA_HOME) env.PATH = [join(env.JAVA_HOME, 'bin'), env.PATH].join(delimiter);
if (env.ANDROID_HOME) {
  env.PATH = [join(env.ANDROID_HOME, 'platform-tools'), env.PATH].join(delimiter);
}

if (command.length === 0) {
  for (const key of ['JAVA_HOME', 'ANDROID_HOME', 'NDK_HOME']) {
    console.log(`${key}=${env[key] || '(unset)'}`);
  }
  process.exit(missing.length > 0 ? 1 : 0);
}

const result = spawnSync(command[0], command.slice(1), {
  stdio: 'inherit',
  env,
  shell: process.platform === 'win32',
});
process.exit(result.status ?? 1);
