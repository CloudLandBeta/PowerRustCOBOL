# Third-Party Notices

This file lists third-party components distributed with PowerRustCOBOL or included in
PowerRustCOBOL binary distributions.

Keep this file updated whenever third-party code, assets, libraries, fonts, templates, or
binary components are added to the repository or to distributed packages.

## Rust dependencies

PowerRustCOBOL uses Rust crates declared in the workspace `Cargo.toml` and member crate
manifests. Each dependency remains under its own license.

Before distributing binary packages, generate or review dependency license metadata using
your preferred Rust license/compliance tooling (for example `cargo license`).

## Current project-level license

PowerRustCOBOL project code is licensed under the Apache License, Version 2.0, unless a
file explicitly states otherwise.

## Representative third-party components

This is not an exhaustive SPDX bill of materials — run license tooling before release.
Entries reflect major external crates in active use as of v1.22.0:

```text
Component: Bulma 0.9.4 (CSS framework)
Homepage: https://bulma.io — https://github.com/jgthms/bulma
License: MIT — Copyright (c) 2022 Jeremy Thomas (full text: crates/cobolt-forms/src/bulma-0.9.4.LICENSE)
File: crates/cobolt-forms/src/bulma-0.9.4.min.css (unmodified), embedded in every binary
Used by: cobolt-forms (the Viewer styles a page that links Bulma with it)

Component: OpenSSL 3
Homepage: https://openssl-library.org — https://github.com/openssl/openssl
License: Apache License 2.0 — Copyright (c) 1998-2026 The OpenSSL Project Authors
Files: linked, unmodified, into the Linux programs of the packages: the long-term release named in
       .github/actions/server-linux-build/action.yml in the Backend runner, Ubuntu 22.04's in the others
Used by: native-tls (HTTPS and encrypted database connections on Linux)

Component: markdownify 0.3.10 (vendored, trimmed)
Homepage: https://github.com/Skardyy/mcat — https://crates.io/crates/markdownify
License: MIT — Copyright (c) 2025 Meron Bossin (full text: crates/markdownify/LICENSE)
Files: crates/markdownify/src — docx.rs, opendoc.rs and error.rs unmodified but for a header and their
       tests (which read fixtures the published crate does not ship); lib.rs and sheets.rs keep only
       `parse_text`, `to_markdown_table` and `parse_csv`. The calamine reader is removed: the published
       crate requires calamine ^0.38, which RUSTSEC-2026-0628 affects.
Used by: cobolt-docs (document import: Word, OpenDocument text and presentations, CSV)

Component: ureq 2.12.1 (vendored)
Homepage: https://github.com/algesten/ureq — https://crates.io/crates/ureq
License: MIT OR Apache-2.0 — Copyright (c) 2019 Martin Algesten (full text: crates/ureq/LICENSE-MIT, LICENSE-APACHE)
Files: crates/ureq/src — unmodified but for the places marked BUG-015 in stream.rs and response.rs (on macOS, the
       answer of a server that closed the connection at once was lost). The features the platform does not use are
       not declared in its Cargo.toml.
Used by: every HTTP and HTTPS request the platform makes (cobolt-runtime, cobolt-server, cobolt-forms and the tools)

Component: calamine 0.40
Homepage: https://github.com/tafia/calamine
License: MIT
Used by: cobolt-docs (document import: Excel and OpenDocument spreadsheets); pure Rust,
         with its compound-file reader cfb 0.17 (MIT)

Component: parquet 60.2.0
Homepage: https://github.com/apache/arrow-rs — https://crates.io/crates/parquet
License: Apache-2.0 — Copyright The Apache Software Foundation
Used by: cobolt-insight-files (Parquet files as a data source); pure Rust, with its compression readers

Component: egui / eframe / egui_extras
Homepage: https://github.com/emilk/egui
License: MIT OR Apache-2.0
Used by: cobolt-ide (desktop UI)

Component: logos
Homepage: https://github.com/maciejhirsz/logos
License: MIT OR Apache-2.0
Used by: cobolt-lexer (COBOL tokeniser)

Component: syntect
Homepage: https://github.com/trishume/syntect
License: MIT
Used by: cobolt-ide (editor syntax highlighting)

Component: rusqlite
Homepage: https://github.com/rusqlite/rusqlite
License: MIT
Used by: cobolt-runtime (SQLite SQL widget backend)

Component: postgres (rust-postgres)
Homepage: https://github.com/sfackler/rust-postgres
License: MIT OR Apache-2.0
Used by: cobolt-runtime (PostgreSQL SQL widget backend)

Component: mysql
Homepage: https://github.com/blackbeam/rust_mysql
License: MIT OR Apache-2.0
Used by: cobolt-runtime (MySQL SQL widget backend)

Component: redb
Homepage: https://github.com/cberner/redb
License: Apache-2.0
Used by: cobolt-runtime (optional indexed-file engine)

Component: bincode
Homepage: https://github.com/bincode-org/bincode
License: MIT OR Apache-2.0
Used by: cobolt-compiler (embedded AST serialisation)

Component: flate2
Homepage: https://github.com/rust-lang/flate2-rs
License: MIT OR Apache-2.0
Used by: cobolt-compiler (AST compression)

Component: mermaid-rs-renderer / resvg / genpdf
Homepage: https://github.com/mermaid-js/mermaid-rs-renderer (and related)
License: varies (MIT / Apache-2.0 per crate — verify before release)
Used by: cobolt-ide (documentation viewer: Mermaid diagrams, PDF export)

Component: rodio 0.22
Homepage: https://github.com/RustAudio/rodio
License: MIT OR Apache-2.0
Used by: cobolt-runtime, feature `audio` (the AUDIO-… built-ins); in rcrun, the IDE
and any built application that plays sound

Component: cpal 0.17
Homepage: https://github.com/RustAudio/cpal
License: Apache-2.0
Used by: rodio (the audio output device)

Component: symphonia 0.5 (symphonia, -core, -metadata, -bundle-mp3, -bundle-flac,
           -codec-vorbis, -codec-pcm, -format-ogg, -format-riff, -utils-xiph)
Homepage: https://github.com/pdeljanov/Symphonia
License: MPL-2.0
Used by: rodio (MP3, FLAC, Vorbis/OGG and WAV decoding)
Notes: Unmodified. MPL-2.0 is a file-level copyleft: its Source Code Form is
       available from the homepage above and from https://crates.io/crates/symphonia
       (each crate of the family under its own name, version 0.5.5).
```

```text
Component: AWS SDK for Rust — credential and signing crates: aws-config 1.8, aws-sigv4 1.4,
           aws-credential-types, aws-runtime, aws-types, aws-smithy-async, -http, -json,
           -observability, -query, -runtime, -runtime-api, -runtime-api-macros, -schema, -types, -xml,
           and the four sign-in clients aws-sdk-sso, aws-sdk-ssooidc, aws-sdk-sts, aws-sdk-signin
Homepage: https://github.com/smithy-lang/smithy-rs — https://github.com/awslabs/aws-sdk-rust
License: Apache-2.0
Used by: cobolt-runtime, feature `aws` (signing the requests to the hosted AWS MCP Server and reading
the AWS sign-in); in rcrun, the IDE and any built application that contains an AWS control
Notes: Unmodified. Built with the SDK's default HTTPS client (hyper + rustls/aws-lc-rs) switched off; the
       product supplies its own over ureq and the operating system's TLS. No AWS service client is linked.

Component: RustCrypto elliptic-curve family — p256 0.13, ecdsa, elliptic-curve, primeorder, crypto-bigint,
           rfc6979, sec1, signature, der, spki, pkcs8, pem-rfc7468, base16ct, base64ct, const-oid; and ff, group
Homepage: https://github.com/RustCrypto — https://github.com/zkcrypto/ff
License: Apache-2.0 OR MIT (ff and group: MIT/Apache-2.0)
Used by: aws-config (the P-256 key of an `aws login` session); pure Rust

Component: The Backend's token and sealed-channel cryptography — jsonwebtoken 12 (feature `rust_crypto`);
           RustCrypto rsa 0.10, p256 0.14, p384 0.14, ecdsa 0.17, elliptic-curve 0.14, primeorder,
           primefield, crypto-bigint 0.7, crypto-primes, rfc6979, sec1 0.8, signature 3, ed25519 3,
           der 0.8, spki 0.8, pkcs1 0.8, pkcs8 0.11, serdect; ff 0.14, group 0.14, wnaf;
           dalek-cryptography curve25519-dalek 5, x25519-dalek 3, ed25519-dalek 3; fiat-crypto 0.3
Homepage: https://github.com/Keats/jsonwebtoken — https://github.com/RustCrypto —
          https://github.com/dalek-cryptography/curve25519-dalek — https://github.com/zkcrypto
License: jsonwebtoken MIT; the RustCrypto crates Apache-2.0 OR MIT (ff, group, wnaf: MIT/Apache-2.0);
         curve25519-dalek, x25519-dalek, ed25519-dalek BSD-3-Clause; fiat-crypto MIT OR Apache-2.0 OR BSD-1-Clause
Used by: cobolt-server (verifying sign-in tokens: RS/PS, ES256/ES384, EdDSA, and HS256 for development
         tokens) and cobolt-wire's sealed channel (X25519), linked by the Backend and by the web player;
         the test kit signs its test tokens and certificate with rsa and p256. Pure Rust: no ring, no aws-lc-rs
Notes: Unmodified. Moved together on 2026-12-12 from jsonwebtoken 11 / rsa 0.9 / p256 0.13 /
       curve25519-dalek 4 (RUSTSEC-2026-0620, RUSTSEC-2023-0071).

Component: time 0.3 (time, time-core, time-macros), deranged, num-conv, powerfmt
Homepage: https://github.com/time-rs/time
License: MIT OR Apache-2.0
Used by: the AWS crates (date and time handling in aws-smithy-types)

Component: arc-swap, base64-simd, vsimd, outref, bytes-utils, regex-lite, xmlparser, http 0.2, http-body 0.4
Homepage: https://crates.io (each under its own name)
License: MIT, or MIT OR Apache-2.0, per crate
Used by: the AWS crates
```

```text
Component: wry 0.57 (web view) and tao 0.35 (window)
Homepage: https://github.com/tauri-apps/wry — https://github.com/tauri-apps/tao
License: wry Apache-2.0 OR MIT; tao Apache-2.0
Used by: cobolt-web-preview (`prc-web-preview`, the headless helper that draws a web form for
         render_form, run_form and the tests). wry only (not tao): cobolt-form-host's insight view
         (feature `insight-view`, spec 117 T40) on macOS and Windows, linked by `rcrun` and by a
         built Desktop application whose form has a Viewer showing an insight; never on Linux
Notes: Unmodified. No TLS or crypto crate comes with them (no ring, no aws-lc-rs on any target).

Component: objc2 0.6, block2 0.6, objc2-foundation 0.3, objc2-app-kit 0.3, objc2-web-kit 0.3 (macOS)
Homepage: https://github.com/madsmtm/objc2
License: objc2, block2, objc2-foundation MIT; objc2-app-kit, objc2-web-kit Zlib OR Apache-2.0 OR MIT
Used by: cobolt-web-preview (WKWebView's snapshot for `render`); the same versions wry uses, so also
         cobolt-form-host's insight view on macOS, through wry

Component: webview2-com 0.39, windows 0.62 (Windows)
Homepage: https://github.com/wravery/webview2-rs — https://github.com/microsoft/windows-rs
License: webview2-com MIT; windows MIT OR Apache-2.0
Used by: cobolt-web-preview (WebView2's CapturePreview for `render`); the same versions wry uses, so
         also cobolt-form-host's insight view on Windows, through wry
Notes: The WebView2 runtime itself is Microsoft's, installed with Windows or Edge; not distributed here,
       neither with PowerRustCOBOL nor with a built application that shows an insight.

Component: webkit2gtk 2.0.2, webkit2gtk-sys, javascriptcore-rs 1.1, soup3 0.5, gtk 0.18, gdk 0.18,
           gio 0.18, glib 0.18, cairo-rs 0.18 and their -sys crates (Linux)
Homepage: https://github.com/tauri-apps/webkit2gtk-rs — https://github.com/gtk-rs/gtk3-rs — https://github.com/gtk-rs/gtk-rs-core
License: MIT
Used by: cobolt-web-preview on Linux (wry's WebKitGTK backend; WebKitGTK's snapshot for `render`).
         cobolt-form-host's insight view is not built on Linux, so no built application links them
Notes: The bindings link the system's WebKitGTK 4.1, libsoup 3, GTK 3 and cairo dynamically (each
       under the LGPL, in its own version; cairo LGPL-2.1 OR MPL-1.1); they are not distributed with PowerRustCOBOL, the
       .deb/.rpm packages name them as dependencies.

Component: option-ext 0.2
Homepage: https://github.com/soc/option-ext
License: MPL-2.0
Used by: dirs-sys, through wry's dirs 7 (cobolt-web-preview; cobolt-form-host's insight view on macOS)
Notes: Unmodified. MPL-2.0 is a file-level copyleft: its Source Code Form is available from
       https://crates.io/crates/option-ext (version 0.2.0).

Component: Default fonts of egui — epaint_default_fonts 0.36 (Hack, NotoEmoji, Ubuntu Light, emoji-icon-font)
Homepage: https://github.com/emilk/egui (crates/epaint_default_fonts)
License: Hack and the DejaVu parts — MIT, with Bitstream Vera Sans Mono under the Bitstream Vera License; NotoEmoji — SIL Open Font License 1.1;
         Ubuntu Light — Ubuntu Font Licence 1.0; emoji-icon-font — MIT
Copyright: Hack — Copyright 2018 Source Foundry Authors; Bitstream Vera Sans Mono — Copyright 2003 Bitstream Inc. ("Bitstream" and "Vera" are
           Reserved Font Names); emoji-icon-font — Copyright (c) 2014 John Slegers; NotoEmoji and Ubuntu Light — the holders named in the font
           files themselves
Used by: cobolt-ide, cobolt-forms (the desktop painter), and the Web Build, which ships Ubuntu Light as the stand-in face (`sbom.cdx.json` lists it)
Notes: Full texts: licenses/OFL-1.1-fonts.txt, licenses/Ubuntu-font-1.0.txt, licenses/Hack-and-DejaVu-fonts.txt, licenses/emoji-icon-font-MIT.txt.
       The fonts are unmodified; none is sold on its own.

Component: Dependencies whose licence has no MIT/Apache-2.0 alternative (WASM-013 T16, approved 2026-11-06)
License and texts:
       Boost Software License 1.0 (BSL-1.0) — licenses/BSL-1.0.txt
         clipboard-win 5.4, error-code 3.3, xxhash-rust 0.8 — Copyright (c) the authors, Douman <douman@gmx.se>
       CC0 1.0 Universal (public-domain dedication) — licenses/CC0-1.0.txt
         base16 0.2 (Thom Chiovoloni), encoding-index-japanese / -korean / -simpchinese / -singlebyte / -tradchinese 1.20141219 and
         encoding_index_tests (Kang Seonghoon)
       Apache-2.0 WITH LLVM-exception — licenses/Apache-2.0-with-LLVM-exception.txt
         wasmtime 48 and its internal crates, cranelift-* 0.135, pulley-* 48, regalloc2 0.15 (The Wasmtime / Cranelift Project Developers),
         target-lexicon 0.12 and 0.13 (Dan Gohman and contributors)
       (MIT OR Apache-2.0) AND NCSA
         libfuzzer-sys 0.4 (The rust-fuzz Project Developers), which embeds LLVM's libFuzzer; its MIT and Apache-2.0 texts are in the crate
         (LICENSE-MIT, LICENSE-APACHE); the NCSA text is the University of Illinois/NCSA Open Source License of the LLVM project, see
         https://llvm.org/LICENSE.txt
Used by: clipboard-win and error-code through arboard (the IDE's clipboard, Windows); xxhash-rust through server_fn (Leptos, the web player);
         base16 through wasm_split_macros; encoding-index-* through encoding and lopdf (a development dependency); wasmtime and the cranelift
         family through cobolt-wasm's `host` feature (the module runner) and through cobolt-runner-engine, which
         prc-runner (the PowerRustCOBOL runner that ships beside the IDE and rcrun, DESKTOP-WASM-001) links, and which the IDE and
         rcrun use to compile a program's module to machine code at Build time; libfuzzer-sys through rav1e and ravif (the image encoder). Whether a
         given binary links one depends on its features: `cargo tree -i <crate>` shows the path.
Notes: Every one is permissive. Redistribution keeps the notices above and the texts in licenses/. Re-check with `cargo deny list` before a release.
```

## Reference data

```text
Component: Unicode CLDR 49.0.0 (Common Locale Data Repository), JSON distribution
Homepage: https://cldr.unicode.org — https://github.com/unicode-org/cldr-json
License: Unicode-3.0 — Copyright © 1991-2026 Unicode, Inc. (full text: assets/insight-reference/geo/LICENSE-Unicode.txt)
Files: assets/insight-reference/geo/countries.csv and subdivisions.csv, built from CLDR's code mappings, territory
       containment, currency data, metazones and primary zones, territory names (en, es, pt, ja, zh, fr, and 26 more
       languages for matching only) and English subdivision names by
       crates/cobolt-insight/examples/build_reference.rs; assets/insight-reference/geo/SOURCES.md lists each file read
       and its SHA-256. Compiled into the Backend through cobolt-insight (enrich::geo).
Used by: cobolt-insight's tier 1 enrichment providers geo.country and geo.subdivision (spec 118 T10)

Component: NAICS 2022 and SIC 1987, the industry codes and titles of the United States Census Bureau
Homepage: https://www.census.gov/naics/
License: public domain (works of the United States government)
Files: assets/insight-reference/industry/naics.csv and sic.csv, built by
       crates/cobolt-insight-files/examples/build_industry.rs; assets/insight-reference/industry/SOURCES.md lists each
       file read and its SHA-256. Compiled into the Backend through cobolt-insight (enrich::industry).
Used by: cobolt-insight's tier 1 enrichment providers industry.naics and industry.sic (spec 118 T11)

Component: Natural Earth (1:50m countries, 1:10m states and provinces, without the large lakes), read 2026-12-26
Homepage: https://www.naturalearthdata.com — https://github.com/nvkelso/natural-earth-vector
License: public domain
Files: assets/insight-reference/geo/boundaries.txt, built by crates/cobolt-insight/examples/build_boundaries.rs, and
       places.txt (the states and provinces with the lakes), built by build_places.rs beside it;
       assets/insight-reference/geo/SOURCES.md lists each file read and its SHA-256
Used by: the Visual Insights map (cobolt-insight, maps::pack) and the enrichment provider geo.coordinates (enrich::place)

Component: IANA time zone database 2026f (iso3166.tab, zone.tab, the compiled zone files for CLDR's older zone IDs)
Homepage: https://www.iana.org/time-zones
License: public domain
Files: countries.csv beside them (the country list's second English names, and each country's time zones)
Used by: geo.country
```

## Template entry

```text
Component:
Homepage:
License:
Copyright:
Used by:
Notes:
```