import { copyFileSync, readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const main = fileURLToPath(new URL('src-tauri/gen/android/app/src/main/', import.meta.url));
for (const file of ['MainActivity.kt', 'ProbeVault.kt']) {
  copyFileSync(
    new URL(`android/${file}`, import.meta.url),
    `${main}java/com/muselab/linkprobe/dev/${file}`,
  );
}
const path = `${main}AndroidManifest.xml`;
let xml = readFileSync(path, 'utf8');
for (const permission of ['ACCESS_LOCAL_NETWORK', 'CHANGE_WIFI_MULTICAST_STATE']) {
  if (!xml.includes(`android.permission.${permission}`)) {
    xml = xml.replace(
      '<application',
      `<uses-permission android:name="android.permission.${permission}" />\n    <application`,
    );
  }
}
if (!xml.includes('android:allowBackup=')) {
  xml = xml.replace('<application', '<application android:allowBackup="false"');
}
if (!xml.includes('android:allowBackup="false"') || !xml.includes('android.permission.INTERNET')) {
  throw new Error('Unexpected Android template');
}
writeFileSync(path, xml);
