# Plan — `[auth] own_sessions = true`

- **Status:** done (2.1.93)
- **Spec:** ./spec.md   **Date:** 2026-12-08

1. `cobolt-server` `config.rs`: `AuthSection::own_sessions`, its two refusals and the new wording of the empty-issuer
   refusal in `resolve`; `Resolved::own_sessions` and `Resolved::own_sessions_refusals(programs)`.
2. `cobolt-server` `standalone.rs`: the refusals after `resolve`, before `--check` answers or the Backend starts.
3. `cobolt-project-tools` `web/package.rs`: `Production::own_sessions`, `own_sessions_check(exports)` in the Check, the
   refusal's wording, the README fact.
4. `cobolt-web-bundle` `install/readme.rs`: `Readme::own_sessions`, rows `h_signin` and `own_sessions`.
5. Guide 23.11 and 24.11, `cobolt-compiler` reference text, `chunked.data`, version, CHANGELOG.
