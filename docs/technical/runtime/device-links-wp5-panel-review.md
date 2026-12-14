# WP5 device panel review

Reviewed 2026-12-13. This review covers Settings, the panel controller and their interaction with the disposable native pairing commands.

## Independent checks

Before the fixes, I reproduced two failures in Node 26 with a simulated command sender and a controlled timer. An idle snapshot arriving after Host erased the invitation. The next open snapshot could not restore it. Closing Settings during Review left the native attempt without a cancellation request.

After the fixes, I ran `npm run test:unit -- apps/desktop/web/store/deviceLink.test.ts apps/desktop/web/store/peerDevices.test.ts`. All 16 tests passed.

| Finding | Disposition |
| --- | --- |
| Invitation lost after a stale or failed poll | Fixed. The controller retains the display through both cases. The fixture also checks expiry. |
| Review completed after the panel closed | Fixed. The fixture verifies cancellation of that operation and an empty panel state. |
| Unchanged polls caused repeated renders | Fixed. The fixture checks that equal revisions preserve the same state object. The 500 ms poll still runs while the panel is mounted. |
| A failed legacy peer poll could unmount the panel and cancel pairing | Fixed. The store test checks that link availability survives the failure and updates on the next successful response. I verified the panel selection logic by inspection. |

## Inspection and limits

I checked that the native service publishes host, decision and cancellation status before replying. Settings selects the new panel only when the native controller is available. SSH remains the default.

The fixtures use simulated replies and static React markup. I did not run a native desktop, scan a QR code, exercise an installed identity or test two physical devices. This panel review leaves Gate B and the full WP5 acceptance checks open.
