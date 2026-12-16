# Mobile connection status review

2026-12-15. A fresh GPT-6.3 Astra reviewer inspected the changes to device snapshots, mobile startup and the viewer screens against the device link and mobile plans.

The reviewer reproduced seven peer store tests and the Rust saved-route restart test. The compact Home screenshot showed the connecting state. The reviewer inspected the other screens in source and did not run mobile builds or a live two-device transition.

## Findings and corrections

- Closed. The tablet sidebar read the raw device phase. Recent and Projects could say Offline while Home showed discovery, and the sidebar omitted automatic retry status and the Retry button. Both tabs now render the viewer's connection panel for unavailable devices. Checked both sidebar tabs in the 1024 px harness with a scheduled retry.
- Closed. A local failed retry message could hide a later suspension, version mismatch or automatic retry. Failures now use a transient toast. The panel reads the current snapshot on every render. Verified the removal of persistent error state by inspection and exercised suspended, incompatible and retrying devices in the screen tests.

The review did not cover unrelated terminal handoff or packaging changes. A physical phone cold start against a paired computer remains unverified.
