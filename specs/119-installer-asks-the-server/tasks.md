# Tasks — The installer asks for the server's name or IP address

- **Status:** done (2.1.91)
- **Plan:** ./plan.md   **Spec:** ./spec.md   **Date:** 2026-12-08

Branch: `features`. *Here* = the operator's Mac (aarch64).

- [x] T1 (R2 R3 R4) `install/unix.rs`, `install/messages.rs`, `install/mod.rs`. Verify: the installer's tests (AC2 AC3).
- [x] T2 (R2 R3 R4) `install/windows.rs`. Verify: text test (AC4).
- [x] T3 (R1 R5) `web/package.rs`. Verify: `tests/package_web.rs`, the real package (AC1 AC5).
- [x] T4 (R6) README, Output, guide, KB. Verify: `cobolt-ide` tests, `readme` tests.
