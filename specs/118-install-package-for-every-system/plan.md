# Plan — One install package for every system

- **Status:** draft
- **Spec:** ./spec.md   **Date:** 2026-12-07

## 1. Approach

Spec 113 already makes a complete package of one system, and spec 115 already makes it for a system that is
not the machine's. This plan **loops** over the systems, builds the page **once**, and adds three pieces of
text: the questions in the install scripts, the two launchers, and the README.

```mermaid
flowchart LR
    A["Check<br/>(once)"] --> B["Page<br/>(once)"]
    B --> C{"each system<br/>host first, then TARGETS<br/>the list has a runner for"}
    C --> D["Backend + Prove + Zip + Script<br/>(spec 113 / 115, unchanged)<br/>+ launcher"]
    D --> C
    C --> E["README.txt"]
    E --> F["stage → dist/backend/<br/>(swapped only on success)"]
```

## 2. Where each change goes

| Crate | File | Change |
|---|---|---|
| `cobolt-web-bundle` | `install/messages.rs` | the question, confirmation and launcher messages (`q_*`), six languages |
| `cobolt-web-bundle` | `install/unix.rs` | questions when there is no parameter and a terminal; `sudo` with the answers; `NGINX` remembered |
| `cobolt-web-bundle` | `install/windows.rs` | the same in PowerShell; elevation by `Start-Process -Verb RunAs -EncodedCommand` |
| `cobolt-web-bundle` | `install/mod.rs` | `Install::launcher()`: `.command` (macOS), `.cmd` (Windows) |
| `cobolt-web-bundle` | `install/readme.rs` | `README.txt` from facts, six languages |
| `cobolt-project-tools` | `web/package.rs` | `package_web_all`: the loop, the download allowed, the stage and the swap of `dist/backend/` |
| `cobolt-cli` | `main.rs` | `rcrun package` on a Web project calls it; `--target` and `--fetch-runner` refused |
| `cobolt-project-tools` | `tools/ide.rs` | the tool's description and arguments |
| `cobolt-ide` | `web_package.rs`, `app.rs`, `app/mcp_ide_tools/project.rs`, `i18n.rs` | Package Project starts it at once; the Output lines per system; the window of spec 115 and its setting row go |

## 3. Decisions

- **D1 The page is built once.** `package_web_with` is split into what is done once (check, page, headers,
  production settings) and what is done per system (Backend, Prove, zip, script). The per-system part is the
  code of specs 113 and 115, moved, not rewritten.
- **D2 A system other than this machine's is optional; this machine's is not.** Its failure is a note, not a
  failure of the package (R4).
- **D3 Questions are asked as the ordinary user, then the script starts itself with `sudo`.** Nothing is
  asked as root, the questions can be tested without root, and the second run is exactly an unattended run.
- **D4 Windows elevates with `-EncodedCommand`.** The answers are quoted once (`ps_quote`), encoded UTF-16LE
  base64, so no path with spaces or quotes can break the command line; the elevated window pauses at its end.
- **D5 `[web] package_system` is no longer read.** A manifest that has it keeps it (it is saved unchanged); the
  setting row and the window of spec 115 go.
