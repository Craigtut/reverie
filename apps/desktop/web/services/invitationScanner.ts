import { appRuntimeMode } from './runtime';

// Reads a computer's invitation QR code with the camera, through Tauri's
// barcode scanner plugin (registered by the mobile app only). Windowed mode
// shows the camera beneath a transparent page, so the scan screen draws its
// own frame and Cancel. The browser harness has no camera: it pretends to find
// an invitation after a moment, so the screens can still be previewed.

export type CameraAccess = 'granted' | 'denied';

// The invitation alphabet and length the desktop accepts in its paste field.
const INVITATION = /^[A-Za-z0-9_-]{1,683}$/;

export function cleanInvitation(text: string) {
  const compact = text.replace(/\s+/g, '');
  return INVITATION.test(compact) ? compact : null;
}

const plugin = () => import('@tauri-apps/plugin-barcode-scanner');

export async function cameraAccess(): Promise<CameraAccess> {
  if (appRuntimeMode() !== 'tauri') return 'granted';
  const { checkPermissions, requestPermissions } = await plugin();
  let state = await checkPermissions();
  if (state !== 'granted' && state !== 'denied') state = await requestPermissions();
  return state === 'granted' ? 'granted' : 'denied';
}

export async function openCameraSettings() {
  if (appRuntimeMode() !== 'tauri') return;
  const { openAppSettings } = await plugin();
  await openAppSettings();
}

let previewTimer: ReturnType<typeof setTimeout> | undefined;
let previewCancel: (() => void) | undefined;

// Resolves with the code's text, or null when cancelled.
export async function scanInvitation(): Promise<string | null> {
  if (appRuntimeMode() !== 'tauri') {
    return new Promise(resolve => {
      previewCancel = () => resolve(null);
      previewTimer = setTimeout(() => resolve('harness-invitation'), 2500);
    });
  }
  const { scan, Format } = await plugin();
  try {
    const result = await scan({ windowed: true, formats: [Format.QRCode] });
    return result.content;
  } catch (error) {
    // The plugin rejects a scan that cancel() ended.
    if (String(error).toLowerCase().includes('cancel')) return null;
    throw error;
  }
}

export async function cancelScan() {
  if (appRuntimeMode() !== 'tauri') {
    clearTimeout(previewTimer);
    previewCancel?.();
    previewCancel = undefined;
    return;
  }
  const { cancel } = await plugin();
  await cancel().catch(() => {});
}
