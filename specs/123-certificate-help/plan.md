# Plan — spec 123

- `crates/cobolt-ide/src/panels/cert_help.rs` (new): `Os`, `Block` (heading, text, code), `guide(tr, os, name)` builds the
  blocks with the name in the commands, `CertHelp` is the window (name field, system choice, the blocks, Copy per command).
- `package_modal.rs`: a `cert: Option<CertHelp>` the button opens, shown after the Package window.
- `i18n.rs`: the window's sentences in six languages.
- Tests: the blocks for 3 systems × 6 languages hold no `{slot}` and the name; an IP gives `IP:`; the self-signed command
  run with this Mac's own `openssl` makes a certificate whose alternative name is the one typed.
- Developer's Guide 23.11 (the Package window) says it.
