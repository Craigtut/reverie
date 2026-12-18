# Saved workspace review

2026-12-15. A fresh GPT-6.3 Astra reviewer inspected mobile preview storage, removal, the shared peer store and the viewer screens. The reviewer reproduced 18 targeted frontend tests and three native cache tests, and looked at the supplied build logs and screenshots. The reviewer did not run a native build or a hardware trial.

## Findings and corrections

- Closed, high priority. Removing the last computer could unmount Settings before an unconfirmed removal or incomplete cleanup warning appeared. The viewer now keeps an unconfirmed device blocked without a preview. The pairing hook also sends removal warnings to the shell, which stays mounted when Settings closes. The store test exercises an unconfirmed last removal. The controller test checks warnings for failed and uncertain writes and incomplete cleanup. The browser harness confirmed that successful last removal reaches first launch.
- Closed, medium priority. The tablet sidebar skipped saved projects with no topics and scanned the session list for every topic. It now includes empty projects, groups sessions once, and mounts rows only for the expanded topic. The tablet render test checks empty projects and collapsed content. The browser harness showed an expanded saved topic at 1120 px.

The follow-up checks were run by the implementer. No release gate is claimed.
