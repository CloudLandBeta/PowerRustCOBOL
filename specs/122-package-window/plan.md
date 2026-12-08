# Plan — The Package window

- **Status:** done (2.1.94)
- **Spec:** ./spec.md   **Date:** 2026-12-08

1. `cobolt-project-tools` `web/package.rs`: `PackageOptions::to`, `PACKAGE_MARKER`, `package_destination`,
   `check_destination`; `package_web_all_with` checks the folder at Check, stages beside it and writes the marker.
2. `cobolt-cli`: `--output` for a Web project; `tools/ide.rs`: the tool's `to`; `mcp_ide_tools/project.rs`: passes it.
3. `cobolt-ide` `web_package.rs`: `Run::start(…, to, …)`; `panels/package_modal.rs`: the window's state and drawing;
   `app.rs`: `open_package_modal`, `show_package_modal`, `package_web_all_to`, the messages forwarded, the last answers
   kept, Install on This Computer over the last folder.
4. `i18n.rs`: 14 strings in six languages. Guide 23.11, the tables, the reference text, `chunked.data`, version, CHANGELOG.
