# Spec — A Backend whose application checks its own sessions: `[auth] own_sessions = true`

- **Status:** done (2.1.93)
- **Folder:** specs/121-backend-own-sessions/
- **Author:** Claude (for the operator)   **Date:** 2026-12-08

## 1. Overview

Package Project refused cnd-prc-project: its `backend.toml` has neither `[auth]` nor `[identity]`, and a release
Backend refuses to start with no token issuer. The application signs its users in itself: `CNDLOGIN` checks the user
and the password in MySQL and returns a session key, every one of its 80 exported programs is `public = true` and
answers only to a valid key, with the user's permissions. With no issuer the Backend already answers public programs
only, so the application would work; only the settings checks stopped it. The operator chose (2026-12-08) an explicit
setting over a made-up issuer: *"Yes, add it"*.

## 2. Goals / Non-goals

Goals: an application that checks its own sessions says so in one line, and is packaged, installed and started like
any other; a missing `[auth]` by accident is still refused.

Non-goals: checking that each program really checks the session (the Backend cannot know); a session store in the
Backend; changing how tokens are validated.

## 3. Requirements

- R1. `[auth] own_sessions = true` in `backend.toml` (default false). With it a release resolves with no `issuer`.
- R2. `own_sessions` with an `issuer`, or with `[identity]`, is refused, naming both.
- R3. With `own_sessions`, the Backend refuses to start (and `--check` refuses) while a program of `exports.toml` is not
  `public`, naming each: with no token accepted it could never be called.
- R4. The refusal for an empty issuer names `own_sessions = true` as the choice for such an application.
- R5. Package Project accepts `[auth] own_sessions = true`, and its Check applies R3 to `backend/exports.toml` before it
  builds anything; its refusal for neither `[auth]` nor `[identity]` names the setting.
- R6. The package's `README.txt` has a *Signing in* section, in its six languages, saying the application signs its
  users in itself and naming the setting, only when the setting is on.
- R7. The Developer's Guide (23.11, 24.11) and the System KB's reference text say it.

## 4. Acceptance

- AC1 (R1 R2 R4) `cobolt-server` `config_rules`: release with no issuer; three refusals.
- AC2 (R3) the same test: one and two closed programs named; nothing changes with an issuer; `own_sessions_start`: the Backend's own `--check` exits 0 with every export public and 2 with one closed.
- AC3 (R5) `cobolt-project-tools` `web::package`: accepted, the refusal names it, closed exports named, CRLF read.
- AC4 (R6) `cobolt-web-bundle` `install::readme`: the section only when on, in six languages, naming the setting.
- AC5 cnd-prc-project packages with the setting.
