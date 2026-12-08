# Spec — One install package for every system: double-click installers and a README

- **Status:** done (2.1.90)
- **Folder:** specs/118-install-package-for-every-system/
- **Author:** Claude (for the operator)   **Date:** 2026-12-07

## 1. Overview

**File ▸ Package Project** on a Web project (specs 113 and 115) makes two files for **one** system: a zip
and an install script that the person installing must run from a terminal, with administrator rights and
the nginx folder as a parameter (`sudo bash ./X-install.sh /etc/nginx --cert … --key … --env-file …`).
The operator found this too hard "for the average joe" (2026-12-07): the person who installs an
application is often not the developer, does not know which flags exist, and has no instructions beside
the files.

The operator's answers (2026-12-07), which this spec writes down:

1. Packaging asks nothing. It writes into the open project's **`dist/backend/`**.
2. A runner of another system that is not on this computer is **downloaded and verified automatically**
   (this replaces spec 115 R8, which asked first).
3. The person installing **double-clicks** a launcher; run without parameters, the installer **asks** for
   each value, with a default, the install folder among them. Flags keep working for unattended installs.
4. This **replaces** the single-system Web package at every entry point: the IDE, `rcrun package`, and the
   `package_project` tool.
5. The package holds **what the packaging machine can make**: a Mac makes macOS and Linux, a Windows
   machine Windows and Linux, a Linux machine Linux. A system that is not in the package is named in the
   output and in the README with the way to add it.

## 2. Goals / Non-goals

- **Goals**
  - One command, no question: `dist/backend/` holds `README.txt` and one folder per system, each a complete
    package of spec 113 (the zip, the install script) plus a double-click launcher where the system has one.
  - An installer that a person who has never seen a terminal can finish: it asks, explains, confirms, asks
    for administrator rights itself, and keeps the window open to read the result.
  - A `README.txt` in the language of the package that says, in plain words, what is needed, which folder
    to copy, how to install, how to update, and how to install without questions.
- **Non-goals**
  - A Windows package made on a Mac or Linux (spec 116, draft). When spec 116 adds `windows-x86_64` to
    the systems a package can be made for, this package includes it with no change here.
  - A macOS package made off a Mac (spec 115: the code signature).
  - Installing nginx, issuing certificates, opening the firewall (spec 113's non-goals stand).
  - A graphical installer (a window with fields). The questions are asked in a terminal window.
  - Desktop and Mobile projects: their Package Project is unchanged.

## 3. User stories

- As a COBOL developer, I want Package Project to make the installation of every system my computer can
  make, with no question, so that I hand one folder to whoever installs.
- As the person installing (not a developer), I want to double-click a file, answer a few questions with
  sensible defaults, and have the application running, so that I need no manual.
- As an operator who automates, I want the same installer to take every value as a parameter and never
  ask, so that my scripts keep working.

## 4. Requirements (EARS)

- **R1 (ubiquitous):** Package Project on a Web project shall write `<project>/dist/backend/`: `README.txt`
  and one folder per system in the package. Nothing else is asked of the developer.
- **R2 (ubiquitous):** The systems shall be this machine's own system, then every system of
  `System::TARGETS` that the installer's list of runners has a runner for. A project **with no Backend**
  shall get one folder per operating system, `linux`, `macos` and `windows`, since its package holds no
  executable.
- **R3 (event):** When the runner of a listed system is neither in the folder named (`--runner-dir`,
  `PRC_BACKEND_RUNNER_DIR`) nor in the cache, packaging shall download it and verify it against the list,
  as spec 115 does once it is allowed; no question is asked.
- **R4 (unwanted):** If a system other than this machine's cannot be made (its runner cannot be had or
  does not match the list, its Backend needs Cargo, its settings are refused), the package shall be made
  without it, and the output and the README shall name it with the reason. If **this machine's own
  system** cannot be made, nothing shall be written and the refusal or failure is reported as today.
- **R5 (ubiquitous):** A system folder shall hold the zip and the install script of spec 113, unchanged in
  what they install, and: on macOS `<stem>-install.command`, on Windows `<stem>-install.cmd`; Linux has no
  launcher (the README gives the one command).
- **R6 (event):** When the install script is started **with no parameter from a terminal**, it shall ask,
  in the package's language and in this order: the nginx folder (default: the last installation's, else the
  first standard folder that holds `nginx.conf`), the install folder (default: the last installation's,
  else the system's default), the site name (default: the last installation's, else the host of
  `backend_url`), the certificate and the key when the page uses `wss://`, and, when the Backend reads
  secrets and no earlier installation saved them, the value of each secret, not shown while typed. An
  empty answer keeps the default; an answer that is not valid is said and asked again. It then shows the
  answers and asks to continue; *no* changes nothing.
- **R7 (event):** When the questions are answered and the script is not running with administrator rights,
  it shall start itself again with them (`sudo` on Linux and macOS, the Windows elevation prompt), passing
  the answers as parameters; the secrets travel in a temporary file only that user can read, deleted when
  the installation ends.
- **R8 (ubiquitous):** Started with parameters, or not from a terminal, the install script shall behave
  exactly as spec 113 (usage and exit code 2 when the nginx folder is missing): unattended installs keep
  working.
- **R9 (ubiquitous):** A launcher shall start the installer in its own folder, and the window it runs in
  shall stay open after the installer ends until the person presses Enter.
- **R10 (ubiquitous):** The installer shall remember the nginx folder with the other answers of the last
  installation, so that running it again (an update or a reinstall) proposes every last answer.
- **R11 (ubiquitous):** `README.txt` shall be in the package's language and say: what the server needs; which
  folder is for which system; how to install on each system in the package (the launcher, or the one
  command); that running it again updates and keeps the records, the secrets and the logs; the command
  with every parameter for an unattended install; the systems not in the package and why; where to look
  when something fails.
- **R12 (ubiquitous):** `rcrun package` on a Web project and the `package_project` tool shall make the same
  folder by the same function, and say each system made and each system left out. `--runner-dir` stays;
  `--target` and `--fetch-runner` (and the tool's `target` and `fetch_runner`) are refused naming this change.
- **R13 (unwanted):** If packaging fails, the `dist/backend/` of the last package shall be left as it was.

## 5. Acceptance criteria

- [x] **AC1 (R1 R2 R5)** On this Mac, `rcrun package` of a Web project with a Backend writes `dist/backend/`
  with `README.txt` and `macos-aarch64/` holding the zip, the `.sh` (mode 0755) and the `.command` (mode 0755).
- [x] **AC2 (R2 R3 R4)** With a list of runners naming `linux-x86_64` and that runner in a folder, the package
  also holds `linux-x86_64/` whose zip carries an ELF Backend; with the list naming it and no runner to be
  had, the package is made without it and the README and output name it with the reason.
- [x] **AC3 (R2)** A project with no Backend gets `linux/`, `macos/` and `windows/`, the `.ps1` and `.cmd` in
  `windows/`.
- [x] **AC4 (R6 R7)** The macOS/Linux script, run in a pseudo-terminal with no parameter as an ordinary user,
  asks the questions in order, re-asks an nginx folder without `nginx.conf`, takes the defaults on Enter, does
  not echo a secret, and calls `sudo bash <script>` with the answers as parameters (a stand-in `sudo` records
  them); answering *no* at the confirmation changes nothing and calls nothing.
- [x] **AC5 (R8)** Every refusal test of spec 113 (no parameter without a terminal, a bad folder, …) passes
  unchanged.
- [x] **AC6 (R6 R7 R9)** The Windows script and launcher hold the questions, the elevation through
  `Start-Process -Verb RunAs` with the answers, and the pause; checked as text (no PowerShell here).
- [x] **AC7 (R11)** The README in each of the six languages names every folder of the package, the launcher or
  command of each, the secrets, the unattended command, and each system left out; nothing is left unfilled.
- [x] **AC8 (R13)** A package that fails leaves the earlier `dist/backend/` byte-for-byte as it was.
- [x] **AC9 (R12)** The IDE, `rcrun` and the tool call one function; `--target` is refused naming spec 118.

## 6. Open questions

- None: the operator answered the five above on 2026-12-07.
