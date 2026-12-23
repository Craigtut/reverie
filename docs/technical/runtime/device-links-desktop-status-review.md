# Desktop connection notices

2026-12-21. A fresh GPT-6.3 Astra reviewer inspected the connection notice, saved rows and browser fixtures. They reran all 12 paired workspace tests and reviewed screenshots of both desktop layouts, the phone and the tablet. They found no blocking issues.

The reviewer spotted a break between “Read” and “only” in the narrowest sidebar. The label now stays together. A second screenshot at 220 px confirmed the fix.

The reviewer also flagged gaps in browser coverage. The implementer checked long names and keyboard retry at desktop widths, compared desktop and touch sizing, and verified that expanded saved rows have no interactive controls. These were one-off browser checks. The review did not cover a native pairing attempt.
