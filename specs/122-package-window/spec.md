# Spec — The Package window: the package folder, its progress and a link to it

- **Status:** done (2.1.94)
- **Folder:** specs/122-package-window/
- **Author:** Claude (for the operator)   **Date:** 2026-12-08

## 1. Overview

Since spec 118, Package Project on a Web project starts at once, asks nothing and always writes `<project>/dist/backend`;
its steps appear only in the Output panel. The operator (2026-12-08): *"When packaging a project to install it in a
remote server, the option should open a modal asking any required parameters, including the package destination folder,
the progress of the packaging process upon confirmation and presenting a link to open the generated files folder."*

## 2. Goals / Non-goals

Goals: a window that asks what the package needs, shows its progress and ends with a link to the folder; the package can
go to any folder that holds nothing else; `rcrun package` and the `package_project` tool take the same folder.

Non-goals: the server's questions (the installer asks them, spec 119); choosing which systems are made (every one this
computer can make, spec 118); a Desktop or Mobile zip (it keeps its save dialog).

## 3. Requirements

- R1. *File ▸ Package Project…* on a Web project opens a modal window: the package folder (with **Choose…**), the language
  of the installer and the README (six), and an optional folder of Backend runners for other systems (with **Choose…**).
- R2. The first time the folder is `<project>/dist/backend` and the language the IDE's; after that, the last answers for
  the same project (for the IDE's run).
- R3. **Package** checks the answers — the folder with the packaging's own `check_destination`, the runners folder must be
  an existing absolute folder — shows each problem under its field and starts nothing while one is wrong.
- R4. Started, the window shows each step as it begins (the Output panel's words), ticks the ones that are over and the
  time so far. Closed, the packaging goes on and the Output panel says each step; *Package Project…* shows the window
  again while it works.
- R5. At the end it shows the result and the package folder as a link that opens it in the system's file manager, with
  **Open the Package Folder** and **Install on This Computer…** (over that folder); a refusal or failure shows why, with
  **Back**.
- R6. `PackageOptions::to` names the folder (`None`: `<project>/dist/backend`). The package becomes that folder, so it
  must be absolute, not go through `..`, have an existing parent, and be a new folder, an empty one, an earlier package's
  (it holds `.prc-package`, which every package now writes) or `<project>/dist/backend`; anything else is refused at the
  Check step, before the page is built, and nothing in it is touched. The package is made beside it (`.<name>.part`) and
  replaces it only once complete.
- R7. `rcrun package --output <folder>` and the tool's `to` name the package folder of a Web project (spec 118 refused
  them), with the same rules.
- R8. *Install on This Computer…* opens over the folder of the project's last package.
- R9. 14 strings in six languages; the Developer's Guide (23.11, the tool and `rcrun` tables) and the System KB's
  reference text say it.

## 4. Acceptance

- AC1 (R6) `web::package` unit test: 5 folders accepted, 8 refused (the project, a folder of photos, `..`, `/`, …).
- AC2 (R6) `package_web` integration: a folder of other files, a relative one, one with no parent and a file refused at
  Check, the files kept, nothing built; (ignored, run) a real package into a new folder, then replaced there, nothing left
  beside it.
- AC3 (R7) `package_target`: `--output` into a folder of other files refused before the build, its files kept.
- AC4 (R1–R5) `panels::package_modal` tests: the suggestions, the wrong answers and the start, the progress and the end in
  six languages.
