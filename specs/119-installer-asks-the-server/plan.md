# Plan — The installer asks for the server's name or IP address

- **Status:** done (2.1.91)
- **Spec:** ./spec.md   **Date:** 2026-12-08

1. `cobolt-web-bundle` `install/mod.rs`: `SERVER_PLACEHOLDER`; message keys `e_server`, `e_host`.
2. `install/messages.rs`: the question reworded, the two messages, six languages.
3. `install/unix.rs`: the default name, the unattended checks, `PAGE_HOST`, the replacement after unzip
   (`grep -rlIF` lists the text files; `sed` with the stand-in escaped), the site template.
4. `install/windows.rs`: the same with `ReadAllText`/`Replace`/`WriteAllText` (UTF-8 without BOM).
5. `install/readme.rs`: what the server needs says the name or IP address and the certificate.
6. `cobolt-project-tools` `web/package.rs`: `check_project` sets the stand-in `backend_url` before
   `production_config`; the script's default server name is empty for a Backend project.
7. Tests in `tests/package_web.rs`, `cobolt-cli/tests/package_target.rs` and the installer's own tests.
8. IDE Output line (six languages), `rcrun package` line, Developer's Guide, System KB reference text and
   `chunked.data`, version and CHANGELOG.
