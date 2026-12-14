# Reconnect review

I reviewed the working tree against [device links](device-links.md), [connections](connections.md) and [I1 through I14](device-links-implementation.md). Both route findings are closed by inspection. The implementer reported that both regression tests failed before the fixes and passed afterward. I did not run tests or reproduce device results.

## Findings

- Corrected, saved routes (I5, I14). A host offline for ten minutes could outlast the only restored hint. `SavedRoutes` now rechecks active pairing IDs and offers saved addresses every ten minutes, as well as on desktop startup, wake and network change. The offline test advances the clock 605 seconds with discovery off and checks that the node accepts a reconnect request. The [desktop test](../../../apps/desktop/src-tauri/src/peers/links/tests/installation.rs) checks actual loopback admission after restart and network change.
- Corrected, persistence. A failed write previously prevented another write of the same address. The tracker now marks the map dirty until the blocking write succeeds. Its regression test restores the missing directory, offers the identical route and verifies the file contents.
- Staggered join (I2 to I4, I8, I9). [Selection](../../../packages/device-link/src/pairing/node/join.rs) bounds native dials to four, cancels and joins the losers, and gives one candidate to the ceremony. The silent first route test checks elapsed time and one enrollment per side.
- Version mismatch (I1, I10). The [preface exchange](../../../packages/device-link/src/pairing/link.rs) allows both validators to see a mismatch, keeps other policy rejections silent and bounds the drain by the original deadline. A rejection cannot reach admission. Tests cover bilateral mismatch and one-sided evidence.
- Removal (I6). The [writer](../../../packages/device-link/src/pairing/trust.rs) permits another removal of the exact fenced ID only after definite failure. File tests cover both staging failures, a lost result and reopening. Settings offers retry for a definite failure and warns about uncertain removal without offering retry.

## Scope and remaining checks

Desktop shutdown waits for binding, the node, route tracking and sessions. A stopped node clears the device projection and Settings asks for restart. I found no new path for invitation persistence, application replay, channel mixing or raw transport access (I7, I11 to I13). I did not verify installed builds, actual wake callbacks, OS file durability or socket release. Add coverage for cancellation with several viable join routes and for Settings after failed versus unknown removal.
