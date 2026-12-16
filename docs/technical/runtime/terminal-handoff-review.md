# Independent terminal handoff review

Reviewed the requested desktop, mobile and shared terminal changes on 2026-12-15 against the [terminal design](device-links.md#terminal) and [invariants](device-links-implementation.md#invariants). No blocking lease or ordering issue found.

## Finding at review

Desktop keyboard focus after explicit reclaim needs attention. By inspection, `TerminalSurface` makes the viewport inert during remote control. The restored Full removes the focused Take control button and re-arms input, but the focus effect in `useTerminalSession` depends on navigation, which hasn't changed. Typing can require another click. Restore focus after explicit reclaim only if the same terminal is still selected and the user hasn't focused another control. Verify by typing immediately after reclaim.

## Evidence

- Reproduced all nine tests in `deviceLinkTerminal.test.ts` and ran the supplied Chrome fixture flow without saving screenshots. At 390 × 844 and 1050 × 810, Take control opened a canvas reporting ready.
- By inspection, an ordinary open reports a conflict. Explicit takeover uses a fresh opening instruction with the same grid limits and grant reservation. The desktop runtime checks the run and queues the resize before retiring the old lease. Visibility alone no longer reclaims control. Input and paste are fenced while remote, and the desktop waits for a matching Full to re-arm.
- Supplied logs report passing runtime, device-link and unit tests and a successful mobile check. I did not rerun those suites. The supplied full check stopped at lint and the web build failed in `SessionCard.tsx`, outside this review.

## Missing verification

Exercise a native desktop with a paired device in both directions. Include a second viewer taking over, delayed input and history from the displaced viewer, desktop resize while paused, and reclaim after WebView reload. The fixture bypasses native IPC and the real PTY. The runtime tests inject frames and the link test substitutes a screen. These leave the combined native path and hardware gate open.

## Follow-up verification

The implementer restored keyboard focus after explicit reclaim when the same terminal is ready and focus would otherwise fall back to the document. A Chrome harness check injected the local pause marker and a matching full frame. The fixture received a key immediately after reclaim, ignored typing while paused and left a separately focused input alone. This closes the focus finding in the harness. The native trial remains open.
