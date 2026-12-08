# Spec — The installer asks for the server's name or IP address

- **Status:** done (2.1.91)
- **Folder:** specs/119-installer-asks-the-server/
- **Author:** Claude (for the operator)   **Date:** 2026-12-08

## 1. Overview

The package of spec 118 took the server's name from the project's `backend_url`: the page in the zip
reached its Backend at that address, the Backend allowed that origin, and the nginx site answered to
that name. A package was therefore made for **one** server, chosen when packaging, and the installer's
"server name" question could only repeat it — an answer that differed left a page that could not reach
its Backend. While packaging cnd-prc-project to install it on this Mac, the operator said (2026-12-08):
*"the server name/ip address should be asked by the installer"*.

## 2. Goals / Non-goals

Goals: one package installs on any server; the person installing gives the server's name or IP address,
and the installer writes it wherever the page and the Backend need it.

Non-goals: making a certificate (the installer still asks for one); allowing plain `ws://` to another
host (the player refuses it, `cobolt-abi-host` `net.rs`); a project with no Backend (its site already
answers to any name, `_`).

## 3. Requirements

- R1. A Backend project's package names no server. The page and `backend.toml` carry the stand-in host
  `prc-server.invalid` (`cobolt_web_bundle::install::SERVER_PLACEHOLDER`; `.invalid` is reserved by
  RFC 2606, so it can never be a real server). The project's `backend_url` is not used and not checked.
- R2. The installer asks for the server's name or IP address, suggesting this computer's own name
  (`hostname -f`, `[System.Net.Dns]::GetHostName()`). Several names separated by spaces are accepted.
- R3. With a Backend, the first name is the page's host, so it must be a host name or an IPv4 address:
  `_` or a name with `*` is refused with the message `e_host`. Without questions, `--server-name`
  (`-ServerName`) is mandatory on a first install (`e_server`); an update reuses the last answer.
- R4. After unpacking, the installer replaces the stand-in with that host in every text file of the page
  (`config.json`, `index.html`, `_headers`, …) and in `backend.toml`, and in the nginx site. Binary
  files are not touched; `config.json` has no integrity hash, so the page still loads.
- R5. A certificate and its key are required whenever the application has a Backend.
- R6. README.txt, the Output (IDE, `rcrun package`), the Developer's Guide (23.3, 23.11) and the System
  KB say so, in the six languages where the text is translated.

## 4. Acceptance criteria

- AC1. The zip of a real package carries `wss://prc-server.invalid` in `web/config.json` and
  `https://prc-server.invalid` in `backend.toml`, and not the project's own address.
- AC2. The script's replacement step, run on stand-in files, writes `MacBook-Pro.local` into
  `config.json`, `index.html`, `_headers` and `backend.toml` and leaves a binary file untouched.
- AC3. Without questions: no `--server-name` exits 2 with `e_server`; `_`, `*.example.com` and
  `_ app.example.com` each exit 2 with `e_host`.
- AC4. The Windows script holds the same checks and replacement (checked as text).
- AC5. A project whose Backend has neither `[auth]` nor `[identity]` is still refused.
