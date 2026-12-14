# Reconnect and viewer review

I inspected the changing working tree on 2026-12-14 against [the design](device-links.md), [I1 through I14](device-links-implementation.md), [the wire format](device-links-wire.md) and [delivery rules](connections.md). I ran no tests or builds. The loopback and macOS Bonjour results in [the evidence log](device-links-evidence.md#reconnection-and-delivery-audit-2026-12-14) belong to the implementer. I did not reproduce them.

## Open findings by inspection

1. Restored observations can disappear before the first dial (I5, I9). In `pairing/routes.rs`, `restore` adds the observed address as an ordinary manual hint. A subsequent set of 16 distinct multicast addresses evicts it. Withdrawing that set leaves no candidates until the next restore, potentially ten minutes later. Reserve space for the saved observation without counting it as a new success. Test restore, full advertisement and withdrawal in sequence.
2. A Bonjour failure affects every device (I9, I14). In `device-link-bonjour/src/lib.rs`, a single failed resolve exits `Browser::poll`. The Apple thread exits, the service resets discovery and clears the retry deadline, and the next 200 ms tick can start another browser. Isolate lookup failures and preserve backoff after a running browser fails. Simulate one failed lookup alongside a healthy computer and repeated browser errors.
3. Mobile network changes can be missed (I3, I5). The iOS path handler in `links/network.rs` compares only the sorted IP set. A different path with the same addresses leaves the original pairing attempt and discovery generation active. Android's `onLost` clears its local record but waits for another network before notifying Rust. Test loss without replacement, a same-address transition and an unchanged initial callback.
4. A stopped phone node looks like an offline computer. Mobile `peer_state` returns the final diagnostic snapshot as a successful load. The startup controller returns success immediately for `Phase::Ready`, so retry cannot recover it. Check `Status::stopped`, clear the view and tell the user to restart. Test service termination after publication, including the pairing panel.
5. Legacy phone records need a compatibility decision (I4, I10). `reverie-link/src/store.rs` reconstructs the role from device kind. A version 1 desktop record for a dial-only phone now reads as role 3 while keeping its original role 1 transcript digest. Viewer stream limits still apply. Establish whether older phone grants exist and test the chosen upgrade behavior with an old record. New enrollment tests do not exercise this case.

## Coverage and limits

The report codec bounds the set and checks the receive value and connection ID. The service checks the selected link and grant before applying a report. Native candidates share one admission attempt. The reverse dial test checks viewer control, rejected hosting and rejected agent streams. I found no new application replay path, credential output, channel override or raw transport API in this change (I1, I2, I6 to I8, I11 to I13).

Add a test that pauses report delivery across a network change. The reader samples the epoch after parsing, so a frame begun before the change can receive the new epoch. Also test simultaneous cold starts with both route trackers restored, an outstanding operation receipt and a late close from the losing link. Physical iOS discovery, suspension and network transitions remain unverified.

## Follow-up inspection

The five original cases are addressed in the revised source. Saved observations have a protected slot and separate expiry. Failed resolves retry per interface, and a stopped browser keeps its backoff. iOS invalidates on every path update after the first, so even a cost-only update can cancel pairing. Android reports loss immediately. A stopped phone service clears its view and returns restart guidance. The v1 fixture preserves the phone's approved identity, grant and digest while applying viewer permissions in both connection directions.

One related Bonjour issue remains. The `address` callback ignores nonzero errors. A successful poll can therefore keep old IPs and skip the new per-lookup retry. Propagate that failure before collecting addresses and test an error after a successful answer alongside a healthy lookup.

The reader now captures the generation when it reads the first header byte. The simultaneous restore test checks a stable winner after the two-second grace period on existing nodes. It does not exercise two cold starts, a forced collision during admission or receipt recovery. I did not find a split-frame generation test. This follow-up was inspection only.
