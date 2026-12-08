# Spec — Install on This Computer: the installer's questions in an IDE window

- **Status:** done (2.1.91)
- **Folder:** specs/120-install-window-in-the-ide/
- **Author:** Claude (for the operator)   **Date:** 2026-12-08

## 1. Overview

Spec 118 gave a Web package an installer that asks its questions in a terminal, and spec 119 made it ask for
the server's name or IP address. The operator (2026-12-08): *"We can have a command line installer, but the
IDE must offer a modal window for the same purpose (it can use the CLI installer behind the curtains
though)."*

## 2. Goals / Non-goals

Goals: a window in the IDE that installs the open Web project's package on the computer the IDE runs on, by
running the package's own installer, so the window and the command line cannot drift apart.

Non-goals: installing on another computer (copy the package there and use its launcher or script); typing or
storing a password in the IDE; a coding-agent tool that installs without the developer (the window needs the
developer and the system's password prompt).

## 3. Requirements

- R1. *File ▸ Install on This Computer…*, enabled on a Web project, opens a modal window over the package of this
  computer's system in `<project>/dist/backend/` (`<system>/`, or `<os>/` with no Backend). With no package it says
  so and offers Package Project.
- R2. The window reads the installer's facts from its own header (`installer::run::read_script`): project, slug,
  Backend, `wss`, required secrets, default install folder, default server name.
- R3. Its fields are the installer's questions, labelled with the installer's own messages in the IDE's language,
  filled in as the installer would: the last installation's answers (`install.conf`) when readable, otherwise the
  first nginx folder of the installer's list that holds `nginx.conf`, the default install folder, this computer's
  name. Folder and PEM fields have **Choose…**; secrets are typed without being shown and may stay empty when the
  last installation kept them.
- R4. **Install** checks every answer the installer would refuse before it changes anything, with the installer's
  own message under the field, and starts nothing while one is wrong.
- R5. It runs the installer without questions: the answers become its own parameters (`--install-dir`,
  `--server-name`, `--cert`, `--key`, `--env-file`; `-NginxDir` … on Windows).
- R6. As the administrator, through the system's own prompt: `osascript … with administrator privileges` (macOS),
  `pkexec` (Linux), `Start-Process -Verb RunAs` (Windows). The secrets go through a file in a folder only this user
  reads (0700/0600), removed when the run ends.
- R7. The installer's output goes to a log the window reads as it grows (whole lines, without a BOM) and shows,
  also in the Output panel; its exit code to a file. 0: installed, the site's address and **Open the Site**;
  another code: failed, with **Back**; no code: not run (the password was not given), with what the system said.
- R8. `ide_command` `menu` `File/Install on This Computer` opens the window for the developer.
- R9. Strings in the six languages; the Developer's Guide (23.11) and the System KB say it.

## 4. Acceptance criteria

- AC1. The header of every installer (Linux, macOS, Windows; with and without a Backend) is read back exactly.
- AC2. Every refusal of the installer is reproduced in the window with its message; good answers and an update
  without secrets pass.
- AC3. The answers become the installer's parameters, on Unix and on Windows.
- AC4. The shell line of the elevated command, run without elevation on a stand-in installer, passes every word
  intact, writes the output to the log and the exit code to its file, and hands a secrets file of mode 600.
- AC5. The window: no package → Package Project; a package → the suggestions; wrong answers → no start; every
  outcome line in six languages with no unfilled slot.
