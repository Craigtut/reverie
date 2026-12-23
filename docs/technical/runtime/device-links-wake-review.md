# Startup and wake review

2026-12-22. An independent GPT-6.3 Astra reviewer inspected the driver budget, reconnect scheduler, native wake notifications and shared viewer polling changes. The reviewer did not run tests or use a device. The [test results](device-links-evidence.md#startup-and-wake) are the implementer's.

## Finding and follow-up

A completed Retry could leave the viewer busy indefinitely if suspension interrupted the following snapshot read. A fresh foreground poll updated the screen but the command still waited for the lost reply. The shared store now lets a current read finish that refresh. A late reply cannot finish a later command's refresh. The reviewer checked the change and the tests for another retry and a synchronous remount, and closed the finding.

A missing response to the command itself remains distinct from a missing read. The store never resends a command on wake. The reviewer found no change to the overall or per-address limits while draining, or to the single pending dial per peer. This review does not establish physical lock and unlock behavior.
