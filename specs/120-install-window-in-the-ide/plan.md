# Plan — Install on This Computer

- **Status:** done (2.1.91)
- **Spec:** ./spec.md   **Date:** 2026-12-08

1. `cobolt-web-bundle` `install/run.rs`: `read_script`/`parse_script`, `suggest`, `Answers`, `check` (the
   installer's messages), `arguments`, `shell_line`, `powershell_line`, `elevated`, `installer_for_this_computer`,
   `read_new_lines`. Re-exported by `cobolt-project-tools` as `web::package::installer`.
2. `cobolt-ide` `panels/install_modal.rs`: the window's state (no painting in it), the installing thread
   (`run_installer`), the egui window through `fixed_dialog`.
3. `menu_layout.rs` (`Item::InstallHere` in File after Package Project), `app.rs` (`do_install_here`,
   `show_install_modal`), `agent_kit/coverage.rs` (`ide_command`), `mcp_ide_tools/ide.rs` (the `menu` entry).
4. `i18n.rs`: 19 strings in six languages.
5. Developer's Guide 23.11, `cobolt-compiler` reference text, `chunked.data`, version, CHANGELOG.
