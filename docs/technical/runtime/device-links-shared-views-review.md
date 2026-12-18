# Shared device views review

2026-12-15. A fresh GPT-6.3 Astra reviewer inspected the shared cache, reset flow and responsive UI. They reproduced 154 frontend tests in seven files and three native preview tests. They inspected earlier desktop IPC and cross-compilation logs. The revised outage test, platform checks and rendered layouts below were verified separately by the implementer.

## Findings and corrections

- Closed, medium. A stale reset could erase current saved names before rejecting a changed roster. Ownership now checks the roster and finishes journal recovery before clearing previews under the same lock. The installation test changes the staged file, verifies a replacement preview survives the stale reset and confirms a fresh reset removes it.
- Closed, medium. The desktop Home indicator and tooltip counted only local sessions. All layouts now use the same Home indicator. Recent still receives just the local count before adding paired sessions. The mixed dashboard test covers a local permission prompt, a remote prompt, a worker and saved names. The browser harness showed matching Home and sidebar counts with remote work alone and with both sources.
- Closed, low. Tablet and first-launch screens nested a main landmark inside the workspace frame. The frame now owns that landmark. Chrome found one main on first launch and across compact, medium and expanded paired layouts.
- Closed. The architecture and mobile plan now describe the shared frame and cache. The retention contract applies to each installation and makes no cross-platform backup guarantee.

No native Windows or physical device trial ran. This review does not close a release gate.
