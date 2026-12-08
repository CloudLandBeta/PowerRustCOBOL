# Tasks — One install package for every system

- **Status:** done (2.1.90)
- **Plan:** ./plan.md   **Spec:** ./spec.md   **Date:** 2026-12-07

Branch: `features`. *Here* = the operator's Mac (aarch64).

- [x] T1 (R6 R7 R8 R10) Questions in `install/unix.rs`, messages in `install/messages.rs`. Verify: the spec 113
  tests unchanged; a pseudo-terminal test with a stand-in `sudo` (AC4).
- [x] T2 (R6 R7 R9) Questions and elevation in `install/windows.rs`. Verify: text checks (AC6).
- [x] T3 (R5 R9) `Install::launcher()`. Verify: `.command` parses with `bash -n`; both name the script.
- [x] T4 (R11) `install/readme.rs`. Verify: six languages, every fact present, nothing unfilled (AC7).
- [x] T5 (R1 R2 R3 R4 R13) `package_web_all`. Verify: the integration tests of `tests/package_web.rs` (AC1 AC2 AC3 AC8).
- [x] T6 (R12) `rcrun package`, the tool's schema. Verify: `tests/package_target.rs`, `tools/ide.rs` tests (AC9).
- [x] T7 (R1 R12) The IDE: Package Project, Output lines, the window and the setting row removed. Verify: `cobolt-ide` tests.
- [x] T8 Developer's Guide, KB, version, CHANGELOG.
- [x] T9 A real package of a Web project on this Mac, and the questions answered in a terminal up to `sudo`.

## Results (2026-12-07, this Mac)

- T1/T3/AC4: the pseudo-terminal test with a stand-in `sudo` (`unix.rs`), and T9 on the real package of a copy of
  PowerOficina made by `rcrun package`: the launcher started the installer, it suggested `/opt/homebrew/etc/nginx`,
  re-asked a folder without `nginx.conf`, kept the defaults on Enter, took the two PEM files, showed the summary, and
  called `sudo bash <script> <nginx> --install-dir … --server-name … --cert … --key …` (8 answers, exit 0, 0.2 s).
- T5/AC1/AC2/AC8: `a_real_package_of_every_system_goes_to_dist_backend` (15.6 s: `macos-aarch64/` with its launcher,
  `linux-x86_64` left out with the failed download named, Windows named, the last package replaced, no stage left);
  `a_refused_package_of_every_system_leaves_the_last_one_as_it_was`.
- T6/AC9: `rcrun package` through the binary with a stand-in Linux runner: `dist/backend` held `README.txt`,
  `macos-aarch64/` (zip, `.sh`, `.command`) and `linux-x86_64/` (zip, `.sh`; the Backend begins with the runner),
  Windows named as not made, exit 0 in 111.9 s; the refusals of `--target`, `--fetch-runner` and a Web `--output`.
- Not run: the Windows installer and launcher (checked as text); the macOS installer as the administrator.
