// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The web Preview, on the IDE's side** (WASM-008, WASM-002 R8).
//!
//! A Web or Mobile project is not run by the interpreter: its Build produces a
//! bundle, a small server hands the bundle to a **browser**, and the browser
//! is the Preview (the operator's ruling of 2026-10-23, WASM-008 R12–R16). This
//! module is everything the IDE does around that:
//!
//! 1. a **build job** on a thread of its own, through the
//!    [`WebBuildBackend`] the program linked (the IDE never waits for it);
//! 2. the **development server** that serves the bundle on a loopback port,
//!    with the Preview script that updates the page in place and reports its
//!    console, errors and update times back (`devserver`);
//! 3. the **launcher**: the browser the project names (`preview_browser`), or
//!    the system's default one — the IDE opens no window of its own for the
//!    page, and starts no web-view helper (that one is headless, for the
//!    agents' tools and the tests);
//! 4. a **watcher** over the project's own folders: when a form, a stylesheet,
//!    a program or the Backend changes on disk, the bundle is built again and
//!    the open page takes it in place.
//!
//! What it says goes through [`Note`]s — a message with its facts, not its
//! words — so the Output panel shows it in the language the developer chose,
//! from the `Tr` tables.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_compiler::mobile_devices::DeviceTarget;
use cobolt_compiler::project_kind::{DeviceClass, Isolation, MobilePlatform, Orientation, ProjectKind};
use cobolt_project_tools::web::devbackend::{self, DevBackendPlan};
use cobolt_project_tools::web::devserver::{self, DevBackend, PageEvent, PageStrings, PhoneFrame, ServeOptions, ServerHandle};
use cobolt_project_tools::web::inspector::{Inspector, Proxy};
use cobolt_project_tools::web::presets;
use cobolt_project_tools::web::preview::{self, BrowserChoice};
use cobolt_project_tools::web::{BuildReport, BuildStage, PartSize, PlayerPinError, WebBuildBackend, WebBuildError, WebBuildRequest, WebDiagnostic, WebDiagnosticKind};

use crate::backend_run::{BackendEvent, BackendRun};
use crate::i18n::{Language, Tr};
use crate::panels::run_progress::RunProgress;

/// How often the watcher looks at the project's folders (WASM-008 D6: a
/// change is reported after one more, quiet, look).
pub const WATCH_EVERY: Duration = Duration::from_millis(150);
/// The notes the Preview keeps.
const MAX_NOTES: usize = 300;
/// A page that logs in a loop must not flood the Output panel: this many
/// console and error lines are taken from the page at a time, the rest of
/// that burst is dropped.
const CHATTER_PER_POLL: usize = 40;
/// How long a Preview waits for the Backend it started to say where it
/// listens (the first start of a Backend reads its programs; a few seconds).
pub const BACKEND_WAIT: Duration = Duration::from_secs(60);

/// How long a start waits for the page's port after it stopped the Preview's own server that held it.
const PAGE_PORT_HANDOVER: Duration = Duration::from_secs(2);
/// The Backend's last lines kept while it starts, to say why when it fails.
const BACKEND_TAIL: usize = 8;

// ── What the Preview says ───────────────────────────────────────────────────

/// Something the Preview has to tell the developer: the facts, not the words.
#[derive(Debug, Clone, PartialEq)]
pub enum Note {
    Building,
    NotLinked,
    BuildDone { ms: u64, bytes: u64, files: usize, startup_ms: Option<f64> },
    BuildWarning(WebDiagnostic),
    /// What a refused build could not compile: where, the construct, the alternative.
    BuildRefused(Vec<WebDiagnostic>),
    BuildFailed(String),
    /// The player the bundle carries: its variants, then the parts loaded on first use (WASM-016 R13).
    PlayerSizes(Vec<PartSize>),
    /// The project pins a player the Build cannot use (WASM-016 R11).
    PlayerPin(PlayerPinError),
    /// A Mobile build whose device runner has no package step ends at the bundle.
    PackageNote,
    /// A Mobile build goes on into the Android package, or the iOS simulator's application
    /// (WASM-012 T17); its progress follows as [`Note::DeviceLog`] lines.
    PackageStarted,
    NoBundle,
    Serving { name: String, url: String },
    ServerFailed(String),
    /// The page was opened at `url` in `browser` (empty: the system's default).
    Opened { browser: String, url: String },
    /// The browser the project names could not be started; the default is used.
    BrowserFailed { name: String, why: String },
    /// The application path the project names is not confirmed on this machine.
    BrowserNotConfirmed { path: String },
    /// A rebuild finished this long after the change that caused it.
    Updated { ms: u64 },
    BackendOff,
    /// The Preview starts the project's Backend on `listen` and waits up to `secs` for it.
    BackendStarting { listen: String, secs: u64 },
    /// The Backend listens on `url`; the page is built for it.
    BackendReady { url: String },
    /// The port the project defines is taken by another process: the Backend is not started (no random port is tried).
    BackendPortBusy { port: u16 },
    /// The project defines no port for the Backend: it is not started.
    BackendNoPort,
    /// The port the page is served on (the project's `preview_port`, or its default) is taken by another process:
    /// nothing is started and no other port is tried, so the page's address never changes between runs.
    PagePortBusy { port: u16 },
    /// The manifest's loopback address is taken: no Backend is started.
    BackendTaken { url: String },
    /// The manifest names another machine: no local Backend is started.
    BackendRemote { url: String },
    /// The IDE's Backend listens on `running`, the page is built for `page`.
    BackendMismatch { running: String, page: String },
    /// The Backend ended (exit `code`) before it listened, with its own last lines.
    BackendFailed { code: Option<i32>, why: Vec<String> },
    /// The Backend did not say where it listens within `secs`.
    BackendTimeout { secs: u64 },
    /// A console line of the page, from form `form` (empty: unknown).
    Console { level: String, text: String, form: String },
    /// An uncaught error or a rejected promise of the page.
    PageError { message: String, source: String, line: u32, form: String },
    /// A COBOL run-time error the player recorded: the program unit and its line.
    CobolError { form: String, unit: String, line: u32, code: String, message: String },
    /// The page took a change in place (`how`, what `app.update` answered) in `ms`.
    PageUpdated { how: String, ms: f64 },
    /// The Preview was stopped; an open tab says so at its next polls.
    PreviewStopped,
    /// The project's page moved to another port: the tab open on the old address goes to the new one, and no other
    /// tab is opened.
    TabFollows { from: String, to: String },
    /// The developer cancelled the Run under way, in the progress window.
    RunCancelled,
    /// The served `config.json` carries the development token of the Backend
    /// at `url`, which the player does not send yet (WASM-008 T38; WASM-016).
    TokenUnused { url: String },
    /// A Mobile Preview in the browser at a phone's size (R15): no device
    /// tools (`install`, what was not found) or no device running (`None`).
    NotTheDevice { platform: String, install: Option<String>, width: u32, height: u32 },
    /// The application runs on `device`, served from `url` (R14).
    OnDevice { device: String, url: String },
    /// `device` could not run it. Nothing else is opened: the developer asked for the device
    /// (WASM-012 D-Preview).
    DeviceFailed { device: String, why: String },
    /// A line of the device's log.
    DeviceLog(String),
    /// Several targets and none chosen: the Run on device window opens (WASM-012 T19).
    ChooseDevice,
}

/// What kind of in-place update `app.update` answered (WASM-016 R16).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateKind {
    /// Stylesheets or the theme, every instance and value kept.
    Styles,
    /// A new program module: the application restarted in the same player.
    Program,
    /// New form descriptions: the application restarted in the same player.
    Forms,
    /// The page reloaded (another player, worker or style).
    Reload,
    /// Nothing to take.
    Unchanged,
}

impl UpdateKind {
    /// The kind of `how` (`"stylesheet, stylesheet of MAIN-FORM"`, `"program"`, …).
    pub fn of(how: &str) -> UpdateKind {
        let parts: Vec<&str> = how.split(',').map(str::trim).collect();
        if parts.contains(&"program") {
            UpdateKind::Program
        } else if parts.contains(&"forms") {
            UpdateKind::Forms
        } else if parts.iter().any(|p| *p == "reload" || *p == "unmounted") {
            UpdateKind::Reload
        } else if parts.iter().all(|p| p.is_empty() || *p == "unchanged") {
            UpdateKind::Unchanged
        } else {
            UpdateKind::Styles
        }
    }
}

/// `form: line`, or the line alone when the page could not tell its form.
fn with_form(form: &str, line: String) -> String {
    if form.is_empty() {
        line
    } else {
        format!("{form}: {line}")
    }
}

/// How a note is coloured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    Info,
    Warn,
    Error,
}

/// `template` with each `{}` replaced, in order, by the next of `args`.
fn fill(template: &str, args: &[&str]) -> String {
    let mut out = template.to_owned();
    for a in args {
        out = out.replacen("{}", a, 1);
    }
    out
}

/// A diagnostic of the generator in the language of `tr`: a known kind is said
/// from its `Tr` template with the subject filled in, free text as it is
/// (WASM-010 D6). The location stays in front.
pub fn diagnostic_text(d: &WebDiagnostic, tr: &Tr) -> String {
    // The Build's gate over the project's inputs (WASM-013 T7): an `unsafe` setting is said in the developer's language
    // with its key; a possible secret likewise. A secret that stops the Build keeps the English `file:line: secret (…)`
    // line, like the compiler's own diagnostics.
    if d.kind == WebDiagnosticKind::Other && d.location == "manifest" {
        let mut words = d.message.split_whitespace();
        let key = words.next().unwrap_or_default();
        // The pins are about to expire (WASM-013 T21): `pin-expiring <date> <days>`.
        if key == "pin-expiring" {
            return fill(tr.pk_pin_expiring, &[words.next().unwrap_or_default(), words.next().unwrap_or_default()]);
        }
        if key.contains(".unsafe.") {
            return fill(if d.message.contains("refuses it") { tr.pk_unsafe_refused } else { tr.pk_unsafe_on }, &[key]);
        }
        // Any other line about the manifest (`[security]`, `[mobile.pinning]`) is the generator's own, in English.
    }
    if d.kind == WebDiagnosticKind::Other && d.message.starts_with("possible secret (") {
        return fill(tr.pk_scan_possible, &[&format!("{} ({})", d.location, d.subject)]);
    }
    let template = match d.kind {
        WebDiagnosticKind::Other => None,
        WebDiagnosticKind::BackendOnly => Some(tr.wasm_diag_backend_only),
        WebDiagnosticKind::Unsupported => Some(tr.wasm_diag_unsupported),
        WebDiagnosticKind::UnknownLayer => Some(tr.wasm_diag_unknown_layer),
        WebDiagnosticKind::UnknownLayerProperty => Some(tr.wasm_diag_unknown_layer_property),
        WebDiagnosticKind::LayerWrite => Some(tr.wasm_diag_layer_write),
        WebDiagnosticKind::TooManyHostReads => Some(tr.wasm_diag_too_many_reads),
        WebDiagnosticKind::AcceptIgnored => Some(tr.wasm_warn_accept_ignored),
        WebDiagnosticKind::RedefinesMayDiffer => Some(tr.wasm_warn_redefines),
        WebDiagnosticKind::InstancesOutOfRange => Some(tr.msg_instances_out_of_range),
        WebDiagnosticKind::MultiMemoryOnlyWithWebKit => Some(tr.pk_err_multi_memory_only_with_webkit),
        WebDiagnosticKind::SecretOnForm => Some(tr.wasm_diag_secret_on_form),
        WebDiagnosticKind::UnavailableOnWeb => Some(tr.wasm_diag_unavailable_on_web),
        WebDiagnosticKind::NoAccessibleName => Some(tr.wasm_warn_no_accessible_name),
    };
    let text = match template {
        // The second `{}`, where a template has one, is the alternative (WASM-004 R5).
        Some(t) => fill(t, &[&d.subject, &d.alternative]),
        None => d.message.clone(),
    };
    if d.location.is_empty() {
        text
    } else {
        format!("{}: {text}", d.location)
    }
}

/// A size for people: `812 B`, `12.5 KB`, `1.20 MB`.
pub fn human_bytes(bytes: u64) -> String {
    const K: f64 = 1024.0;
    let v = bytes as f64;
    if bytes < 1024 {
        format!("{bytes} B")
    } else if v < K * K {
        format!("{:.1} KB", v / K)
    } else {
        format!("{:.2} MB", v / (K * K))
    }
}

impl Note {
    pub fn severity(&self) -> Severity {
        match self {
            Note::BuildFailed(_)
            | Note::BuildRefused(_)
            | Note::PlayerPin(_)
            | Note::ServerFailed(_)
            | Note::PageError { .. }
            | Note::CobolError { .. }
            | Note::BackendFailed { .. }
            | Note::BackendPortBusy { .. }
            | Note::BackendNoPort
            | Note::PagePortBusy { .. }
            | Note::BackendTimeout { .. } => {
                Severity::Error
            }
            Note::Console { level, .. } if level == "error" => Severity::Error,
            Note::NotLinked
            | Note::NoBundle
            | Note::BuildWarning(_)
            | Note::BrowserFailed { .. }
            | Note::BrowserNotConfirmed { .. }
            | Note::BackendOff
            | Note::BackendTaken { .. }
            | Note::BackendMismatch { .. }
            | Note::TokenUnused { .. }
            | Note::DeviceFailed { .. } => Severity::Warn,
            Note::Console { level, .. } if level == "warn" => Severity::Warn,
            _ => Severity::Info,
        }
    }

    /// The note, one line at a time, in the language of `tr`.
    pub fn lines(&self, tr: &Tr) -> Vec<String> {
        match self {
            Note::Building => vec![tr.pk_prev_building.to_owned()],
            Note::NotLinked => vec![tr.pk_build_not_linked.to_owned()],
            Note::BuildDone { ms, bytes, files, startup_ms } => {
                let startup = startup_ms.map_or_else(|| tr.pk_build_startup_none.to_owned(), |v| format!("{v:.0} ms"));
                vec![fill(tr.pk_build_done, &[&ms.to_string(), &human_bytes(*bytes), &files.to_string(), &startup])]
            }
            // The budget warning and the missing player are English report
            // lines of the Build; the heading above them is the developer's
            // language (WASM-002 T21).
            Note::BuildWarning(w) if w.message.starts_with(cobolt_project_tools::web::OVER_BUDGET_PREFIX) => {
                vec![tr.web_build_over_budget.to_owned(), format!("  {}", w.message)]
            }
            Note::BuildWarning(w) => vec![fill(tr.pk_build_warning, &[&diagnostic_text(w, tr)])],
            Note::BuildRefused(lines) => {
                let secret = lines.iter().any(|l| l.kind == WebDiagnosticKind::Other && l.message.starts_with("secret ("));
                let unsafe_only = lines.iter().all(|l| l.location == "manifest");
                let mut out = if unsafe_only { Vec::new() } else { vec![(if secret { tr.pk_scan_failed } else { tr.pk_build_refused }).to_owned()] };
                out.extend(lines.iter().map(|l| format!("  {}", diagnostic_text(l, tr))));
                out
            }
            Note::BuildFailed(why) if why.starts_with(cobolt_project_tools::web::PLAYER_UNAVAILABLE_PREFIX) => {
                vec![tr.web_build_player_unavailable.to_owned(), format!("  {why}")]
            }
            Note::BuildFailed(why) => vec![fill(tr.pk_build_failed, &[why])],
            Note::PlayerSizes(sizes) => {
                let list = |parts: bool| {
                    sizes.iter().filter(|p| p.name.starts_with("parts/") == parts).map(|p| format!("{} {}", p.name.trim_start_matches("parts/"), human_bytes(p.bytes))).collect::<Vec<_>>().join(", ")
                };
                let (variants, parts) = (list(false), list(true));
                let mut out = vec![fill(tr.web_build_player_sizes, &[&variants])];
                if !parts.is_empty() {
                    out.push(fill(tr.web_build_player_parts, &[&parts]));
                }
                out
            }
            Note::PlayerPin(PlayerPinError::NotKept { pinned, kept }) => vec![fill(tr.web_build_pin_not_kept, &[pinned, &kept.join(", ")])],
            Note::PlayerPin(PlayerPinError::CannotEmit { pinned, oldest: Some(oldest), .. }) => {
                vec![fill(tr.web_build_pin_cannot_emit, &[pinned, oldest])]
            }
            Note::PlayerPin(PlayerPinError::CannotEmit { pinned, oldest: None, .. }) => vec![fill(tr.web_build_pin_cannot_emit_none, &[pinned])],
            Note::PackageNote => vec![tr.pk_build_package_note.to_owned()],
            Note::PackageStarted => vec![tr.pk_pkg_started.to_owned()],
            Note::NoBundle => vec![tr.pk_prev_no_bundle.to_owned()],
            Note::Serving { name, url } => vec![fill(tr.pk_prev_serving, &[name, url])],
            Note::ServerFailed(why) => vec![fill(tr.pk_prev_server_failed, &[why])],
            Note::Opened { browser, url } if browser.is_empty() => vec![fill(tr.pk_prev_opened_default, &[url])],
            Note::Opened { browser, url } => vec![fill(tr.pk_prev_opened_in, &[url, browser])],
            Note::BrowserFailed { name, why } => vec![fill(tr.pk_prev_browser_failed, &[name, why])],
            Note::BrowserNotConfirmed { path } => vec![fill(tr.pk_prev_browser_not_confirmed, &[path])],
            Note::Updated { ms } => vec![fill(tr.pk_prev_updated, &[&ms.to_string()])],
            Note::BackendOff => vec![tr.pk_prev_backend_off.to_owned()],
            Note::BackendStarting { listen, secs } => vec![fill(tr.pk_prev_backend_starting, &[listen, &secs.to_string()])],
            Note::BackendReady { url } => vec![fill(tr.pk_prev_backend_ready, &[url])],
            Note::BackendPortBusy { port } => vec![fill(tr.pk_prev_backend_port_busy, &[&port.to_string()])],
            Note::BackendNoPort => vec![tr.pk_prev_backend_no_port.to_owned()],
            Note::PagePortBusy { port } => vec![fill(tr.pk_prev_page_port_busy, &[&port.to_string()])],
            Note::BackendTaken { url } => vec![fill(tr.pk_prev_backend_taken, &[url])],
            Note::BackendRemote { url } => vec![fill(tr.pk_prev_backend_remote, &[url])],
            Note::BackendMismatch { running, page } => vec![fill(tr.pk_prev_backend_mismatch, &[running, page])],
            Note::BackendFailed { code, why } => {
                let code = code.map_or_else(|| "-".to_owned(), |c| c.to_string());
                let mut out = vec![fill(tr.pk_prev_backend_failed, &[&code])];
                out.extend(why.iter().map(|l| format!("  {l}")));
                out
            }
            Note::BackendTimeout { secs } => vec![fill(tr.pk_prev_backend_timeout, &[&secs.to_string()])],
            Note::Console { level, text, form } => vec![with_form(form, fill(tr.pk_prev_console, &[level, text]))],
            Note::PageError { message, source, line, form } => {
                vec![with_form(form, fill(tr.pk_prev_error, &[message, source, &line.to_string()]))]
            }
            Note::CobolError { form, unit, line, code, message } => {
                vec![with_form(form, fill(tr.pk_prev_cobol_error, &[code, message, unit, &line.to_string()]))]
            }
            Note::PageUpdated { how, ms } => {
                let ms = format!("{ms:.1}");
                vec![match UpdateKind::of(how) {
                    UpdateKind::Styles => fill(tr.pk_prev_upd_styles, &[&ms, how]),
                    UpdateKind::Program => fill(tr.pk_prev_upd_program, &[&ms]),
                    UpdateKind::Forms => fill(tr.pk_prev_upd_forms, &[&ms]),
                    UpdateKind::Reload => fill(tr.pk_prev_upd_reload, &[&ms]),
                    UpdateKind::Unchanged => fill(tr.pk_prev_upd_unchanged, &[&ms]),
                }]
            }
            Note::PreviewStopped => vec![tr.pk_prev_stopped.to_owned()],
            Note::TabFollows { from, to } => vec![fill(tr.pk_prev_tab_follows, &[from, to])],
            Note::RunCancelled => vec![tr.pk_prev_cancelled.to_owned()],
            Note::TokenUnused { url } => vec![tr.pk_prev_token_unused.replacen("{}", url, 1)],
            Note::NotTheDevice { platform, install, width, height } => vec![
                match install {
                    Some(tool) => tr.pk_prev_not_device_tools.replacen("{}", platform, 1).replacen("{}", tool, 1),
                    None => tr.pk_prev_not_device_none.replacen("{}", platform, 1),
                },
                tr.pk_prev_phone_status.replacen("{}", &width.to_string(), 1).replacen("{}", &height.to_string(), 1),
            ],
            Note::OnDevice { device, url } => vec![tr.pk_prev_on_device.replacen("{}", device, 1).replacen("{}", url, 1)],
            Note::DeviceFailed { device, why } => vec![tr.pk_prev_device_failed.replacen("{}", device, 1).replacen("{}", why, 1)],
            Note::DeviceLog(line) => vec![line.clone()],
            Note::ChooseDevice => vec![tr.pk_prev_choose_device.to_owned()],
        }
    }

    /// The note as one piece of text.
    pub fn text(&self, tr: &Tr) -> String {
        self.lines(tr).join("\n")
    }
}

/// Is `line` a token (a JWT: `eyJ…`, three dotted parts, no space)? The
/// development token `rcrun backend run` prints is never kept or repeated.
pub fn looks_like_a_token(line: &str) -> bool {
    let t = line.trim();
    t.starts_with("eyJ") && t.split('.').count() == 3 && !t.contains(' ')
}

/// The texts the served page shows, in the developer's language (WASM-008 §2.2).
pub fn page_strings(tr: &Tr) -> PageStrings {
    PageStrings {
        stopped: tr.pk_page_stopped.to_owned(),
        errors_title: tr.pk_page_errors_title.to_owned(),
        dismiss: tr.pk_page_dismiss.to_owned(),
        not_the_device: tr.pk_page_not_device.to_owned(),
    }
}

// ── The watcher ─────────────────────────────────────────────────────────────

/// Watches the folders a build reads — the forms (and with them their
/// stylesheets), Common Code, the Backend and the Assets — and the manifest.
///
/// It asks the file system for the paths, sizes and modification times and
/// nothing else, and it waits for the folders to be still for one look before
/// it reports a change, so a save that writes several files is one rebuild.
#[derive(Debug)]
pub struct SourceWatcher {
    roots: Vec<PathBuf>,
    manifest: PathBuf,
    last: u64,
    checked: Option<Instant>,
    pending: Option<Instant>,
}

impl SourceWatcher {
    pub fn new(manifest: &Path, kind: ProjectKind, has_backend: bool) -> Self {
        let dir = manifest.parent().map(Path::to_path_buf).unwrap_or_default();
        let mut folders = vec![kind.forms_folder(), "src", "Assets"];
        if has_backend {
            folders.push(cobolt_compiler::project_kind::BACKEND_FOLDER);
        }
        let mut w = Self {
            roots: folders.into_iter().map(|f| dir.join(f)).collect(),
            manifest: manifest.to_path_buf(),
            last: 0,
            checked: None,
            pending: None,
        };
        w.last = w.fingerprint();
        w
    }

    fn fingerprint(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for r in &self.roots {
            devserver::fingerprint(r).hash(&mut h);
        }
        if let Ok(m) = std::fs::metadata(&self.manifest) {
            m.len().hash(&mut h);
            if let Ok(t) = m.modified().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).map_err(std::io::Error::other)) {
                t.as_nanos().hash(&mut h);
            }
        }
        h.finish()
    }

    /// Look at the folders if [`WATCH_EVERY`] has passed since the last look.
    /// `Some(when)` — when the change was first seen — once they have changed
    /// and been still for one look.
    pub fn poll(&mut self, now: Instant) -> Option<Instant> {
        if self.checked.is_some_and(|c| now.saturating_duration_since(c) < WATCH_EVERY) {
            return None;
        }
        self.checked = Some(now);
        let fp = self.fingerprint();
        if fp != self.last {
            self.last = fp;
            self.pending.get_or_insert(now);
            return None;
        }
        self.pending.take()
    }

    /// Take the folders as they are now as seen, so a write the Preview has
    /// already shown (WASM-007 T23's stylesheet) does not rebuild. Not while a
    /// change is pending: that one still rebuilds, and the write with it.
    pub fn absorb(&mut self) {
        if self.pending.is_none() {
            self.last = self.fingerprint();
        }
    }
}

// ── Devices (WASM-008 R14, D12) ─────────────────────────────────────────────

/// The seam to a device or an emulator: a Mobile Preview runs there first.
/// WASM-012 implements it for Android (`panels::mobile_runner`); without the
/// tools ([`NoDeviceTools`]) every Mobile Preview takes the browser at a
/// phone's size.
pub trait DeviceRunner: Send + Sync {
    /// `Err(tool)`: what is not on this machine to run on `platform`.
    fn detect(&self, platform: MobilePlatform) -> Result<(), String>;
    /// The devices and running emulators of `platform`, then the emulators
    /// that can be started ([`pick_target`] says which one a Run takes).
    fn list(&self, platform: MobilePlatform) -> Vec<DeviceTarget>;
    /// Run the application served at `dev_url` on `device` (a target's id;
    /// an emulator that is not running is started first).
    fn run(&self, device: &str, dev_url: &str) -> Result<(), String>;
    /// The device's log lines since the last call.
    fn log(&self) -> Vec<String>;
    /// Build the project's package (a Mobile Build, WASM-012 T17), off the
    /// UI thread; its progress comes through [`DeviceRunner::log`]. `Err` with
    /// the reason (empty: no package step here).
    fn package(&self) -> Result<(), String> {
        Err(String::new())
    }
    /// A package build or a device run is in progress.
    fn busy(&self) -> bool {
        false
    }
    /// Stop the application where it was started last, off the UI thread;
    /// what happened comes through [`DeviceRunner::log`]. `Err` with the
    /// reason (empty: nothing was started).
    fn stop(&self) -> Result<(), String> {
        Err(String::new())
    }
    /// The device the application was started on last, while it has not
    /// been stopped from here.
    fn started_on(&self) -> Option<String> {
        None
    }
}

/// Which target a Run of a Mobile project goes to without asking (WASM-012
/// D-Preview): the one chosen in this session, while it is listed; else the
/// only one running; else the only one there is (an emulator set up, which
/// the Run starts — there is nothing to choose). `None`: the developer
/// chooses in the Run on device window.
pub fn pick_target<'a>(targets: &'a [DeviceTarget], chosen: Option<&str>) -> Option<&'a DeviceTarget> {
    if let Some(t) = chosen.and_then(|c| targets.iter().find(|t| t.is(c))) {
        return Some(t);
    }
    let mut running = targets.iter().filter(|t| t.running);
    match (running.next(), running.next(), targets) {
        (Some(only), None, _) => Some(only),
        (None, _, [only]) => Some(only),
        _ => None,
    }
}

/// No device tools on this machine (until WASM-012).
pub struct NoDeviceTools;

impl DeviceRunner for NoDeviceTools {
    fn detect(&self, platform: MobilePlatform) -> Result<(), String> {
        Err(device_tool(platform).to_owned())
    }

    fn list(&self, _platform: MobilePlatform) -> Vec<DeviceTarget> {
        Vec::new()
    }

    fn run(&self, _device: &str, _dev_url: &str) -> Result<(), String> {
        Err(String::new())
    }

    fn log(&self) -> Vec<String> {
        Vec::new()
    }
}

/// The tool a platform's devices are reached with (a name, not a sentence).
pub fn device_tool(platform: MobilePlatform) -> &'static str {
    match platform {
        MobilePlatform::Android => "adb",
        MobilePlatform::Ios => "xcrun simctl",
    }
}

/// The platform's name, as its maker writes it.
fn platform_name(platform: MobilePlatform) -> &'static str {
    match platform {
        MobilePlatform::Android => "Android",
        MobilePlatform::Ios => "iOS",
    }
}

// ── The Preview ─────────────────────────────────────────────────────────────

/// What a start asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Intent {
    /// Build the bundle and say how it went.
    Build,
    /// Build, serve and open the page in the browser — Preview and Run alike
    /// (WASM-008 R12; D7: two actions, the same page).
    Show,
}

/// What the Preview needs to know about the project it was started for.
#[derive(Clone)]
pub struct Launch {
    pub manifest: PathBuf,
    /// The project's name, for the *Serving* note.
    pub name: String,
    pub kind: ProjectKind,
    /// A Mobile project's `[mobile]` platform, device and orientation.
    pub platform: Option<MobilePlatform>,
    pub device: Option<DeviceClass>,
    pub orientation: Option<Orientation>,
    /// Where a Mobile Preview runs first (R14).
    pub devices: Arc<dyn DeviceRunner>,
    pub has_backend: bool,
    pub backend: Arc<dyn WebBuildBackend>,
    /// The browser the project names (`preview_browser`, WASM-008 R12, Q7).
    pub browser: BrowserChoice,
    /// A [`BrowserChoice::Path`] the developer confirmed on this machine for
    /// this project (WASM-008 D11); an unconfirmed path is never started.
    pub path_confirmed: bool,
    /// The texts the served page shows, in the developer's language.
    pub page_strings: PageStrings,
    /// The developer's language, for a failed build's lines over the page (R7).
    pub language: Language,
    /// The Backend address the page is built for instead of `[web] backend_url`:
    /// the one the Backend the Preview started reports (the manifest names none).
    pub backend_url: Option<String>,
    /// The port the page is served on: the project's `preview_port`, else the default of its name
    /// ([`cobolt_compiler::project_kind::preview_port_of`]). The same on every run.
    pub page_port: u16,
}

enum JobKind {
    Initial(Intent),
    /// A rebuild after the sources changed at this moment.
    Rebuild(Instant),
}

struct Done {
    outcome: Result<BuildReport, WebBuildError>,
    bundle: Option<PathBuf>,
    isolation: Isolation,
}

struct Job {
    rx: Receiver<Done>,
    kind: JobKind,
    /// The steps the build says it enters, each with the moment it entered it.
    stages: Receiver<(BuildStage, Instant)>,
    /// Set to stop the build at its next step (Cancel, Stop): its result is then not wanted.
    cancel: Arc<AtomicBool>,
}

/// A start waiting for the project's Backend to say where it listens.
struct AwaitBackend {
    intent: Intent,
    deadline: Instant,
    /// Build the page for the address the Backend reports.
    bake: bool,
    /// `[web] backend_url`, to compare with where the Backend listens.
    manifest_url: String,
    /// Its last lines, said when it fails.
    tail: Vec<String>,
}

struct Live {
    server: ServerHandle,
    watcher: SourceWatcher,
}

/// The web Preview of the open project. One at a time.
#[derive(Default)]
pub struct WebPreview {
    launch: Option<Launch>,
    job: Option<Job>,
    live: Option<Live>,
    backend_wait: Option<AwaitBackend>,
    /// A build that was told to stop and has not ended yet: its thread cannot be interrupted inside a step, so it ends
    /// at the next one. Its result is dropped; until it ends no other build starts (two would write the same folders).
    winding_down: Option<Job>,
    /// What the progress window shows: the run under way, or the one that failed and waits to be closed.
    progress: Option<RunProgress>,
    /// A change seen while a build was running: build again when it ends.
    rebuild_after: Option<Instant>,
    notes: Vec<Note>,
    outbox: Vec<Note>,
    /// Where the page was last opened, and in what (the launcher's decision).
    opened: Option<(String, BrowserChoice)>,
    /// The address of the Backend this Preview runs against (it said Ready).
    backend_for: Option<String>,
    /// That Backend's address and token, once both were printed: put into
    /// the served `config.json`, never into the bundle (WASM-008 R6).
    dev_backend: Option<DevBackend>,
    /// The application runs on a device, or its package is being built: the
    /// runner's log is read each poll.
    on_device: bool,
    /// The port the page is served on: the project's own ([`Launch::page_port`]), claimed before the Backend starts so
    /// that it is told the page's origin (WASM-013 R12); `None` until a start that shows the page claims it.
    page_port: Option<u16>,
    /// The target chosen in the Run on device window, per project manifest, for this session of
    /// the IDE (WASM-012 D-Preview): never written to the project, kept across Previews.
    chosen_devices: HashMap<PathBuf, String>,
    /// The targets a Run could not choose among, for the Run on device window.
    device_choice: Option<Vec<DeviceTarget>>,
    /// The Backend inspector (operator, 2026-11-08): when set, the page calls the Backend through its proxy.
    inspector: Option<Arc<Inspector>>,
    proxy: Option<Proxy>,
    /// The server of the page this Preview replaced when the project's page port changed: kept serving until the new
    /// page is, then it sends the tabs open on it there, and goes [`MOVE_GRACE`] later (the deadline, `None` until then).
    moving: Option<(ServerHandle, Option<Instant>)>,
}

/// How long the old server of a moved page stays to send its tabs on: a tab in the background may poll only once a
/// minute.
const MOVE_GRACE: Duration = Duration::from_secs(75);

impl WebPreview {
    /// The Backend inspector the page's calls go through (set once by the IDE).
    pub fn set_inspector(&mut self, inspector: Arc<Inspector>) {
        self.inspector = Some(inspector);
    }

    /// The address the page is to call for the Backend at `real`: the inspector's proxy when there is one,
    /// else `real` itself.
    fn page_backend_url(&mut self, real: &str) -> String {
        let Some(inspector) = self.inspector.clone() else { return real.to_owned() };
        if self.proxy.as_ref().is_none_or(|p| p.target() != real) {
            self.proxy = Proxy::start(inspector, real);
        }
        self.proxy.as_ref().map_or_else(|| real.to_owned(), |p| p.url())
    }

    /// Is a build running? One that was told to stop and has not ended yet still is: its thread writes the folders.
    pub fn building(&self) -> bool {
        self.job.is_some() || self.winding_down.is_some()
    }

    /// Is a bundle being served?
    pub fn serving(&self) -> bool {
        self.live.is_some()
    }

    /// Is there anything running, building, serving or waiting for the Backend?
    pub fn active(&self) -> bool {
        self.building() || self.live.is_some() || self.backend_wait.is_some()
    }

    /// Is a start under way, so that another cannot begin?
    fn busy(&self) -> bool {
        self.building() || self.backend_wait.is_some()
    }

    /// The run the progress window shows, unless the developer closed the window while it went on.
    pub fn progress(&self) -> Option<&RunProgress> {
        self.progress.as_ref().filter(|p| !p.dismissed())
    }

    /// The developer closed the progress window: one of a run that failed goes; one of a run that goes on only hides.
    pub fn dismiss_progress(&mut self) {
        match self.progress.as_mut() {
            Some(p) if matches!(p.phase(), crate::panels::run_progress::Phase::Failed(_)) => self.progress = None,
            Some(p) => p.dismiss(),
            None => {}
        }
    }

    /// The developer cancelled the run under way. The Preview stops as it does for Stop — a build that cannot be
    /// interrupted ends at its next step and its result is dropped — and the answer says whether the Backend this run
    /// started is to be stopped by the caller, who owns it (a Backend that was already running is left running).
    pub fn cancel(&mut self) -> bool {
        let stop_backend = self.progress.as_ref().is_some_and(|p| p.backend_started());
        self.stop();
        self.say(Note::RunCancelled);
        stop_backend
    }

    /// A start that shows the page or builds it has a progress window.
    fn begin_progress(&mut self, launch: &Launch, intent: Intent, with_backend: bool) {
        self.progress = Some(RunProgress::new(&launch.name, intent == Intent::Show, with_backend, Instant::now()));
    }

    /// What the page calls for the Backend while the inspector's proxy is between them.
    pub fn proxy_url(&self) -> Option<String> {
        self.proxy.as_ref().map(|p| p.url())
    }

    /// The port the Preview serves the page on, while it serves.
    pub fn page_port(&self) -> Option<u16> {
        self.page_port
    }

    /// Is a start waiting for the Backend to listen?
    pub fn awaiting_backend(&self) -> bool {
        self.backend_wait.is_some()
    }

    /// The Backend address the page is built for, when it is not the manifest's.
    pub fn baked_backend_url(&self) -> Option<&str> {
        self.launch.as_ref().and_then(|l| l.backend_url.as_deref())
    }

    /// The address being served.
    pub fn url(&self) -> Option<String> {
        self.live.as_ref().map(|l| l.server.url())
    }

    /// The address last opened and the browser it was opened in.
    pub fn opened(&self) -> Option<&(String, BrowserChoice)> {
        self.opened.as_ref()
    }

    /// The notes of this Preview, oldest first.
    pub fn notes(&self) -> &[Note] {
        &self.notes
    }

    /// The notes not yet handed to the Output panel.
    pub fn take_outbox(&mut self) -> Vec<Note> {
        std::mem::take(&mut self.outbox)
    }

    /// The target chosen for the project `manifest` in this session.
    pub fn chosen_device(&self, manifest: &Path) -> Option<&str> {
        self.chosen_devices.get(manifest).map(String::as_str)
    }

    /// Remember `id` as the target of the project `manifest` until the IDE closes.
    pub fn choose_device(&mut self, manifest: &Path, id: &str) {
        self.chosen_devices.insert(manifest.to_path_buf(), id.to_owned());
    }

    /// The targets a Run asked the developer to choose among, once.
    pub fn take_device_choice(&mut self) -> Option<Vec<DeviceTarget>> {
        self.device_choice.take()
    }

    /// The device runner of the Mobile Preview of the project `manifest`, while there is one.
    pub fn devices_for(&self, manifest: &Path) -> Option<Arc<dyn DeviceRunner>> {
        self.launch.as_ref().filter(|l| l.kind == ProjectKind::Mobile && l.manifest == manifest).map(|l| l.devices.clone())
    }

    fn say(&mut self, note: Note) {
        // The progress window is told what the Output panel is: the two cannot disagree.
        if self.progress.as_mut().is_some_and(|p| p.on_note(&note, Instant::now())) {
            self.progress = None;
        }
        self.outbox.push(note.clone());
        self.notes.push(note);
        if self.notes.len() > MAX_NOTES {
            let drop = self.notes.len() - MAX_NOTES;
            self.notes.drain(..drop);
        }
    }

    /// Start: build, then (for [`Intent::Show`]) serve and open. `false` when a
    /// build is already running. A Preview of the same project that is already
    /// serving is **reused**: the same address is opened again, so a tab the
    /// developer has open keeps working (WASM-008 §1 R12).
    pub fn start(&mut self, launch: Launch, intent: Intent) -> bool {
        if self.busy() {
            return false;
        }
        if self.reuse(&launch, intent) {
            return true;
        }
        let served = self.begin(&launch, intent);
        self.begin_progress(&launch, intent, false);
        if !self.claim_page_port(&launch, intent, served) {
            return true;
        }
        self.build(launch, intent);
        true
    }

    /// The page of a start that shows it is served on the project's port, the same on every run: claimed here, once the
    /// server of the Preview this start replaces is gone (`replaced`). A port another program holds refuses the start —
    /// it is said in the Output, nothing is built and no other port is tried. `false` = refused.
    fn claim_page_port(&mut self, launch: &Launch, intent: Intent, replaced: bool) -> bool {
        if intent == Intent::Build {
            return true;
        }
        self.page_port = Some(launch.page_port);
        // A system may keep a port for a moment after the server that held it stopped (Windows, while the browser's last
        // connection to it closes): the Preview's own server is given that moment, a stranger is refused at once.
        let free = if replaced { devbackend::wait_for_loopback_port(launch.page_port, PAGE_PORT_HANDOVER) } else { devbackend::loopback_port_is_free(launch.page_port) };
        if !free {
            self.say(Note::PagePortBusy { port: launch.page_port });
        }
        free
    }

    /// Open the page being served again, when `launch` is the project it serves.
    fn reuse(&mut self, launch: &Launch, intent: Intent) -> bool {
        if intent != Intent::Show || self.live.is_none() {
            return false;
        }
        let same = self.launch.as_ref().is_some_and(|l| l.manifest == launch.manifest);
        if !same {
            return false;
        }
        // The port may have been changed in the project's settings since: the page is then served again, on the new one.
        if self.page_port != Some(launch.page_port) {
            return false;
        }
        // The browser setting may have changed since; the server and the watcher stay.
        if let Some(l) = self.launch.as_mut() {
            l.browser = launch.browser.clone();
            l.path_confirmed = launch.path_confirmed;
            l.page_strings = launch.page_strings.clone();
            l.language = launch.language;
        }
        if let Some(live) = &self.live {
            live.server.set_page_strings(launch.page_strings.clone());
        }
        self.open_page();
        true
    }

    /// A start that shows the page is a new Preview: the old one goes. Answers whether a server was serving on the
    /// port this start claims, which it has just stopped. The old page of the same project on another port (its port
    /// was changed) keeps being served until the new one is, so that the tabs open on it can be sent there.
    fn begin(&mut self, launch: &Launch, intent: Intent) -> bool {
        let mut stopped = false;
        if intent != Intent::Build {
            // An older move is over; a server that holds the port this start claims is handed over like the last one.
            if let Some((old, _)) = self.moving.take() {
                stopped = old.port() == launch.page_port;
            }
            let same = self.launch.as_ref().is_some_and(|l| l.manifest == launch.manifest);
            // A Preview of another project is replaced, not stacked.
            match self.live.take() {
                Some(old) if same && old.server.port() != launch.page_port => self.moving = Some((old.server, None)),
                Some(_) => stopped = true,
                None => {}
            }
            self.notes.clear();
            self.opened = None;
            self.backend_for = None;
            self.dev_backend = None;
            self.on_device = false;
        }
        stopped
    }

    fn build(&mut self, launch: Launch, intent: Intent) {
        self.say(Note::Building);
        self.spawn_build(&launch, JobKind::Initial(intent));
        self.launch = Some(launch);
    }

    /// Start a Preview of a project with a Backend (WASM-008 R6): the Backend
    /// first, then the build, so that the page is built for the address the
    /// Backend really listens on ([`devbackend::plan`] decides it). The IDE's
    /// one Backend is `ide_backend`: when it is already running for this
    /// project it is used as it is; otherwise the Preview starts it there and
    /// waits — for at most [`BACKEND_WAIT`] — for its address, which
    /// [`WebPreview::pump_backend`] hands over. A start that only builds, or a
    /// project without a Backend, is [`WebPreview::start`].
    ///
    /// `None` when a start is already under way; else whether a Backend was
    /// started now (the caller stops it with the Preview).
    pub fn start_with_backend(
        &mut self,
        mut launch: Launch,
        intent: Intent,
        ide_backend: &mut Option<BackendRun>,
        rcrun: &Path,
    ) -> Option<bool> {
        if self.busy() {
            return None;
        }
        let project_dir = launch.manifest.parent().map(Path::to_path_buf).unwrap_or_default();
        let exports = project_dir.join(cobolt_compiler::project_kind::BACKEND_FOLDER).join("exports.toml");
        // The page being served is only reopened while the Backend it was built for still runs: after a Stop (the
        // Backend button, the Backend window) a Run starts the Backend again, and a new Preview, instead of
        // reopening a page that can only say "Connecting to the server…".
        let backend_gone = self.backend_for.is_some() && !ide_backend.as_ref().is_some_and(|r| r.is_running());
        if !backend_gone && self.reuse(&launch, intent) {
            return Some(false);
        }
        if intent == Intent::Build || !exports.is_file() {
            return self.start(launch, intent).then_some(false);
        }
        let manifest_url = WebBuildRequest::from_manifest(&launch.manifest).map(|r| r.web.backend_url).unwrap_or_default();
        launch.backend_url = None;
        let served = self.begin(&launch, intent);
        self.begin_progress(&launch, intent, true);
        // The page's port is the project's, the same on every run, claimed before the Backend starts so that it is
        // told the page's origin and accepts that one and no other.
        if !self.claim_page_port(&launch, intent, served) {
            return Some(false);
        }
        let page_port = launch.page_port;
        let same_project = |run: &BackendRun| std::fs::canonicalize(&run.project_dir).ok() == std::fs::canonicalize(&project_dir).ok();
        // A Backend of this project that was told another page's origin (the port was changed in the project's
        // settings since) is stopped now: it holds the Backend's port, which the plan below must find free again.
        let told_another_page = |run: &BackendRun| run.page_origin.as_deref().and_then(devbackend::page_port_of).is_some_and(|p| p != page_port);
        if let Some(stale) = ide_backend.as_mut().filter(|r| r.is_running() && same_project(r) && told_another_page(r)) {
            stale.stop();
        }
        let plan = devbackend::plan(&manifest_url, devbackend::configured_listen(&project_dir).as_deref(), devbackend::loopback_port_is_free);
        let mut refusal = None;
        let (listen, bake) = match plan {
            // The project's port is the Backend's address: busy or missing, the Backend is not started, and nothing
            // random is tried in its place (the page's address must not change between runs).
            DevBackendPlan::PortBusy { port } => {
                refusal = Some(Note::BackendPortBusy { port });
                (String::new(), true)
            }
            DevBackendPlan::NoPort => {
                refusal = Some(Note::BackendNoPort);
                (String::new(), true)
            }
            DevBackendPlan::Remote { url } => {
                self.say(Note::BackendRemote { url });
                self.build(launch, intent);
                return Some(false);
            }
            DevBackendPlan::Taken { url } => {
                self.say(Note::BackendTaken { url });
                self.build(launch, intent);
                return Some(false);
            }
            DevBackendPlan::Start { listen, bake_reported } => (listen, bake_reported),
        };
        let wait = |intent| AwaitBackend { intent, deadline: Instant::now() + BACKEND_WAIT, bake, manifest_url: manifest_url.clone(), tail: Vec::new() };
        // The Backend the IDE already runs for this project is used as it is: it was told the page's origin it still
        // has (one told another was stopped above), or none at all and accepts any.
        if let Some(run) = ide_backend.as_ref().filter(|r| r.is_running() && same_project(r)) {
            match run.url().map(str::to_owned) {
                Some(url) => self.listening(launch, wait(intent), &url),
                None => {
                    self.say(Note::BackendStarting { listen, secs: BACKEND_WAIT.as_secs() });
                    self.backend_wait = Some(wait(intent));
                    self.launch = Some(launch);
                }
            }
            return Some(false);
        }
        // The project's port is the Backend's address: busy (by another process) or missing, the Backend is not started
        // and nothing random is tried in its place. The Backend this IDE already runs for the project was used above.
        if let Some(note) = refusal {
            self.say(note);
            return Some(false);
        }
        // The Backend accepts the page's origin, the project's port, and no other port of this machine.
        let origin = devbackend::page_origin_of(page_port);
        match BackendRun::spawn_with(rcrun, &project_dir, Some(&listen), Some(&origin)) {
            Ok(run) => {
                if let Some(mut other) = ide_backend.replace(run) {
                    other.stop();
                }
                if let Some(p) = self.progress.as_mut() {
                    p.backend_started_now();
                }
                self.say(Note::BackendStarting { listen, secs: BACKEND_WAIT.as_secs() });
                self.backend_wait = Some(wait(intent));
                self.launch = Some(launch);
                Some(true)
            }
            Err(e) => {
                self.say(Note::BackendFailed { code: None, why: vec![format!("{}: {e}", rcrun.display())] });
                Some(false)
            }
        }
    }

    /// The Backend listens on `url`: build the page for it (or for the
    /// manifest's address, which is then compared with it).
    fn listening(&mut self, mut launch: Launch, wait: AwaitBackend, url: &str) {
        if wait.bake {
            launch.backend_url = Some(self.page_backend_url(url));
        }
        self.backend_for = Some(url.to_owned());
        self.say(Note::BackendReady { url: url.to_owned() });
        if !wait.bake && devbackend::origin(&wait.manifest_url) != devbackend::origin(url) {
            self.say(Note::BackendMismatch { running: url.to_owned(), page: wait.manifest_url.clone() });
        }
        self.build(launch, wait.intent);
    }

    /// Once a frame: read what the IDE's Backend printed, hand the Preview
    /// what it waits for (the address, or the end and its last lines), and
    /// give the events back for the Output panel.
    pub fn pump_backend(&mut self, ide_backend: &mut Option<BackendRun>) -> Vec<BackendEvent> {
        let Some(run) = ide_backend.as_mut() else { return Vec::new() };
        let events = run.poll();
        for event in &events {
            self.on_backend_event(event);
        }
        // The token is printed after the address, maybe in a later poll.
        let wanted = match (&self.backend_for, run.is_running(), run.url(), run.token()) {
            (Some(ours), true, Some(url), Some(token)) if ours == url => Some((url.to_owned(), token.to_owned())),
            _ => None,
        };
        let dev = wanted.map(|(url, token)| DevBackend { url: self.page_backend_url(&url), token });
        if dev != self.dev_backend {
            self.dev_backend = dev;
            if let Some(live) = &self.live {
                live.server.set_dev_backend(self.dev_backend.clone());
            }
            // Never silent: calls will be refused until the player sends the token.
            if let Some(d) = &self.dev_backend {
                self.say(Note::TokenUnused { url: d.url.clone() });
            }
        }
        events
    }

    /// One thing the IDE's Backend did.
    pub fn on_backend_event(&mut self, event: &BackendEvent) {
        // The progress window shows the Backend's last lines for as long as the run goes on, the build included.
        // Never a token, even there: a JWT, `eyJ…` in three dotted parts and no space.
        if let (BackendEvent::Line(line), Some(p)) = (event, self.progress.as_mut()) {
            if !looks_like_a_token(line) {
                p.on_backend_line(line);
            }
        }
        let Some(wait) = self.backend_wait.as_mut() else { return };
        match event {
            BackendEvent::Line(line) => {
                // Never a token, even in a failure's text: a JWT, `eyJ…` in three dotted parts and no space.
                let token = looks_like_a_token(line);
                if !line.trim().is_empty() && !token {
                    wait.tail.push(line.clone());
                    if wait.tail.len() > BACKEND_TAIL {
                        wait.tail.remove(0);
                    }
                }
            }
            BackendEvent::Listening(url) => {
                let wait = self.backend_wait.take().expect("checked above");
                if let Some(launch) = self.launch.clone() {
                    self.listening(launch, wait, url);
                }
            }
            BackendEvent::Exited(code) => {
                let wait = self.backend_wait.take().expect("checked above");
                self.say(Note::BackendFailed { code: *code, why: wait.tail });
            }
        }
    }

    fn spawn_build(&mut self, launch: &Launch, kind: JobKind) {
        let (tx, rx) = mpsc::channel();
        let (stage_tx, stages) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let stop = cancel.clone();
        let backend = launch.backend.clone();
        let manifest = launch.manifest.clone();
        let backend_url = launch.backend_url.clone();
        let spawned = std::thread::Builder::new().name("web-build".into()).spawn(move || {
            let done = match WebBuildRequest::from_manifest(&manifest) {
                Err(e) => Done { outcome: Err(WebBuildError::Failed(e)), bundle: None, isolation: Isolation::Off },
                Ok(mut request) => Done {
                    bundle: Some(backend.bundle_dir(&request)),
                    isolation: request.web.isolation,
                    outcome: {
                        // The player shipped beside this IDE (WASM-016 T14), not a path of the machine that built it.
                        request.player_dir = Some(crate::app::web_player_dir());
                        // The address of the Backend this Preview started (the manifest names none).
                        if let Some(url) = backend_url {
                            request.web.backend_url = url;
                        }
                        // Each step is said as it is entered; a build told to stop ends at the next one.
                        backend.build_with_progress(&request, &|stage| {
                            let _ = stage_tx.send((stage, Instant::now()));
                            !stop.load(Ordering::Relaxed)
                        })
                    },
                },
            };
            let _ = tx.send(done);
        });
        match spawned {
            Ok(_) => {
                // The page being served is told of this build once, at its end, never in mid-write (WASM-008 T47).
                if let Some(live) = &self.live {
                    live.server.build_started();
                }
                self.job = Some(Job { rx, kind, stages, cancel });
            }
            Err(e) => self.say(Note::BuildFailed(e.to_string())),
        }
    }

    /// End everything: the server and the watcher. A build that is still
    /// running finishes on its thread and its result is dropped. A browser tab
    /// left open says, at its next polls, that the Preview has stopped.
    pub fn stop(&mut self) {
        if self.live.take().is_some() | self.moving.take().is_some() {
            self.say(Note::PreviewStopped);
        }
        // A build cannot be interrupted inside a step: it is told to stop at the next one, and until it ends nothing
        // else builds. The progress window of a run says so (Cancelling) and goes when the build has ended.
        if let Some(job) = self.job.take() {
            job.cancel.store(true, Ordering::Relaxed);
            self.winding_down = Some(job);
        }
        self.progress = match (self.progress.take(), self.winding_down.is_some()) {
            (Some(mut p), true) => {
                p.cancel();
                Some(p)
            }
            _ => None,
        };
        self.backend_wait = None;
        self.rebuild_after = None;
        self.backend_for = None;
        self.dev_backend = None;
        self.on_device = false;
    }

    /// Close the Preview (Stop, another project, the IDE closing).
    pub fn close(&mut self) {
        self.stop();
    }

    /// Look at everything that moves: the build, the web view's events, the
    /// sources. `true` while the Preview wants another frame soon.
    pub fn poll(&mut self, now: Instant) -> bool {
        if self.backend_wait.as_ref().is_some_and(|w| now >= w.deadline) {
            self.backend_wait = None;
            self.say(Note::BackendTimeout { secs: BACKEND_WAIT.as_secs() });
        }
        self.poll_winding_down();
        self.poll_moving(now);
        self.poll_job();
        self.poll_events();
        self.poll_device();
        let device_busy = self.on_device && self.launch.as_ref().is_some_and(|l| l.devices.busy());
        let changed = self.live.as_mut().and_then(|l| l.watcher.poll(now));
        if let Some(when) = changed {
            self.rebuild_after.get_or_insert(when);
        }
        if self.job.is_none() {
            if let Some(changed) = self.rebuild_after.take() {
                if let Some(launch) = self.launch.clone() {
                    self.spawn_build(&launch, JobKind::Rebuild(changed));
                }
            }
        }
        // A package being built keeps the frames coming, so its lines show as they come.
        self.active() || device_busy
    }

    /// The build that was told to stop has ended (or its thread is gone): its result is dropped, the window of the
    /// run that was cancelled goes, and a new start may begin.
    fn poll_winding_down(&mut self) {
        let ended = self.winding_down.as_ref().is_some_and(|j| !matches!(j.rx.try_recv(), Err(TryRecvError::Empty)));
        if ended {
            self.winding_down = None;
            self.progress = None;
        }
    }

    /// What the running build said it entered since the last look, handed to the progress window.
    fn drain_stages(&mut self) {
        let Some(job) = self.job.as_ref() else { return };
        while let Ok((stage, at)) = job.stages.try_recv() {
            if let Some(p) = self.progress.as_mut() {
                p.on_stage(stage, at);
            }
        }
    }

    fn poll_job(&mut self) {
        self.drain_stages();
        let Some(job) = self.job.as_ref() else { return };
        let done = match job.rx.try_recv() {
            Ok(done) => done,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Done {
                outcome: Err(WebBuildError::Failed("the build stopped unexpectedly".to_owned())),
                bundle: None,
                isolation: Isolation::Off,
            },
        };
        // The steps it said before it ended come first (it sent them before its result).
        self.drain_stages();
        let Some(Job { kind, .. }) = self.job.take() else { return };
        self.finish(kind, done);
    }

    fn finish(&mut self, kind: JobKind, done: Done) {
        let mut built = false;
        let mut not_linked = false;
        match done.outcome {
            Ok(report) => {
                built = true;
                self.say(Note::BuildDone {
                    ms: report.duration_ms,
                    bytes: report.size.total_bytes,
                    files: report.size.parts.len(),
                    startup_ms: report.startup_ms,
                });
                if !report.player.is_empty() {
                    self.say(Note::PlayerSizes(report.player));
                }
                for w in report.warnings {
                    self.say(Note::BuildWarning(w));
                }
            }
            Err(WebBuildError::NotYetLinked) => {
                not_linked = true;
                self.say(Note::NotLinked);
            }
            Err(WebBuildError::Refused(lines)) => self.say(Note::BuildRefused(lines)),
            Err(WebBuildError::Failed(why)) => self.say(Note::BuildFailed(why)),
            Err(WebBuildError::PlayerPin(e)) => self.say(Note::PlayerPin(e)),
        }
        // R7, AC5: the page keeps the last good bundle (the generator replaces
        // it whole, or not at all) and shows a failed build's lines over it;
        // the next good build takes them away.
        if let (JobKind::Rebuild(_), Some(live)) = (&kind, &self.live) {
            let errors = match (built || not_linked, self.notes.last(), self.launch.as_ref()) {
                (false, Some(note), Some(launch)) => note.lines(&launch.language.tr()),
                _ => Vec::new(),
            };
            live.server.set_build_errors(errors);
        }
        // The build's end is the one change the served page sees (WASM-008 T47).
        if let Some(live) = &self.live {
            if built {
                live.server.notify_changed();
            } else {
                live.server.build_failed();
            }
        }
        match kind {
            // A Build ends here; a Mobile one says where it stops.
            JobKind::Initial(Intent::Build) => {
                let mobile = self.launch.as_ref().filter(|l| l.kind == ProjectKind::Mobile).map(|l| l.devices.clone());
                if let (true, Some(devices)) = (built, mobile) {
                    // The runner knows the project's platform: the Android package, or on a Mac the
                    // iOS simulator's application.
                    match devices.package() {
                        Ok(()) => {
                            self.on_device = true;
                            self.say(Note::PackageStarted);
                        }
                        Err(why) if why.is_empty() => self.say(Note::PackageNote),
                        Err(why) => self.say(Note::DeviceLog(why)),
                    }
                }
            }
            JobKind::Initial(Intent::Show) => {
                // A build that worked is shown. So is the bundle that is already
                // there when no generator is linked — it may have been made
                // somewhere else. A build that failed shows nothing: an old page
                // under a new error would mislead.
                match done.bundle {
                    Some(bundle) if built || not_linked => self.serve(&bundle, done.isolation),
                    Some(_) => {}
                    None => self.say(Note::NoBundle),
                }
            }
            JobKind::Rebuild(changed) => {
                if built {
                    let ms = Instant::now().saturating_duration_since(changed).as_millis().min(u128::from(u64::MAX)) as u64;
                    self.say(Note::Updated { ms });
                }
            }
        }
    }

    /// The old server of a moved page goes at its deadline, or at once when the start that replaced it serves nothing
    /// (it failed, or was refused before building).
    fn poll_moving(&mut self, now: Instant) {
        let gone = match &self.moving {
            Some((_, Some(deadline))) => now >= *deadline,
            Some((_, None)) => self.live.is_none() && !self.building() && self.backend_wait.is_none(),
            None => false,
        };
        if gone {
            self.moving = None;
        }
    }

    fn serve(&mut self, bundle: &Path, isolation: Isolation) {
        let Some(launch) = self.launch.clone() else { return };
        if !bundle.join("index.html").is_file() {
            self.say(Note::NoBundle);
            return;
        }
        let options = ServeOptions { port: self.page_port.unwrap_or(0), isolation, live_reload: true };
        let server = match launch.backend.serve(bundle, &options) {
            Ok(s) => s,
            Err(e) => {
                self.say(Note::ServerFailed(e.to_string()));
                return;
            }
        };
        server.set_page_strings(launch.page_strings.clone());
        server.set_dev_backend(self.dev_backend.clone());
        // Spec 117 T63: a Viewer showing `insight:` frames the version Development serves, from the project's own
        // published versions, as the installed site serves them.
        server.set_insights(launch.manifest.parent().map(Path::to_path_buf));
        self.say(Note::Serving { name: launch.name.clone(), url: server.url() });
        // A Backend this Preview did not arrange (a start without one) is said to be off.
        if launch.has_backend && !self.notes.iter().any(|n| matches!(n, Note::BackendReady { .. } | Note::BackendTaken { .. } | Note::BackendRemote { .. })) {
            self.say(Note::BackendOff);
        }
        // The tabs open on the page this one replaced are sent here; one that goes is the tab of this run (a Mobile
        // project's page is still opened: its phone frame is set up there).
        let to = server.url();
        let followed = self.moving.as_mut().filter(|(_, deadline)| deadline.is_none()).map(|(old, deadline)| {
            *deadline = Some(Instant::now() + MOVE_GRACE);
            (old.url(), old.announce_move(&to))
        });
        // With no tab open on it, the old server has no one to send on: it goes now.
        if followed.as_ref().is_some_and(|(_, open)| !open) {
            self.moving = None;
        }
        let watcher = SourceWatcher::new(&launch.manifest, launch.kind, launch.has_backend);
        self.live = Some(Live { server, watcher });
        match followed {
            Some((from, true)) if launch.kind != ProjectKind::Mobile => {
                self.say(Note::TabFollows { from, to: to.clone() });
                self.opened = Some((to, launch.browser.clone()));
            }
            _ => self.open_page(),
        }
    }

    /// Open the served page in the project's browser (WASM-008 R12): a named
    /// one or a confirmed path, else — and whenever that one cannot be
    /// started — the system's default, said in the Output panel.
    fn open_page(&mut self) {
        let Some(mut url) = self.url() else { return };
        if self.launch.as_ref().is_some_and(|l| l.kind == ProjectKind::Mobile) {
            match self.open_on_device(&url) {
                Some(phone) => url = phone,
                None => return,
            }
        }
        let Some(launch) = self.launch.as_ref() else { return };
        let mut choice = launch.browser.clone();
        if let BrowserChoice::Path(p) = &choice {
            if !launch.path_confirmed {
                self.say(Note::BrowserNotConfirmed { path: p.display().to_string() });
                choice = BrowserChoice::System;
            }
        }
        if choice != BrowserChoice::System {
            match preview::open_in_browser(&url, &choice) {
                Ok(()) => {
                    self.say(Note::Opened { browser: choice.label(), url: url.clone() });
                    self.opened = Some((url, choice));
                    return;
                }
                Err(why) => {
                    self.say(Note::BrowserFailed { name: choice.label(), why });
                    choice = BrowserChoice::System;
                }
            }
        }
        match preview::open_in_browser(&url, &choice) {
            Ok(()) => {
                self.say(Note::Opened { browser: String::new(), url: url.clone() });
                self.opened = Some((url, choice));
            }
            Err(why) => self.say(Note::BrowserFailed { name: String::new(), why }),
        }
    }

    /// A Mobile Preview (R14, R15, D12; WASM-012 D-Preview): with a phone or
    /// an emulator to run on, [`pick_target`]'s target runs the application,
    /// or the Run on device window is asked for when there is no plain
    /// answer (`None` either way; a failed run is said, and nothing else is
    /// opened). With none, the phone page is set up at `[mobile] device` and
    /// `orientation` and its address is answered, to be opened in the
    /// project's browser, and the Output panel says why.
    fn open_on_device(&mut self, url: &str) -> Option<String> {
        let launch = self.launch.as_ref()?;
        let platform = launch.platform.unwrap_or(MobilePlatform::Android);
        let devices = launch.devices.clone();
        let landscape = launch.orientation == Some(Orientation::Landscape);
        let view = presets::default_for(ProjectKind::Mobile, launch.device).viewport(landscape);
        let chosen = self.chosen_devices.get(&launch.manifest).cloned();
        let install = devices.detect(platform).err();
        if install.is_none() {
            let targets = devices.list(platform);
            if !targets.is_empty() {
                match pick_target(&targets, chosen.as_deref()) {
                    Some(target) => match devices.run(&target.id, url) {
                        Ok(()) => {
                            self.on_device = true;
                            self.say(Note::OnDevice { device: target.label.clone(), url: url.to_owned() });
                        }
                        Err(why) => self.say(Note::DeviceFailed { device: target.label.clone(), why }),
                    },
                    None => {
                        self.say(Note::ChooseDevice);
                        self.device_choice = Some(targets);
                    }
                }
                return None;
            }
        }
        let live = self.live.as_ref()?;
        live.server.set_phone(Some(PhoneFrame { width: view.width, height: view.height }));
        let phone = live.server.phone_url();
        self.say(Note::NotTheDevice { platform: platform_name(platform).to_owned(), install, width: view.width, height: view.height });
        Some(phone)
    }

    /// The device's log, at most [`CHATTER_PER_POLL`] lines a poll.
    fn poll_device(&mut self) {
        if !self.on_device {
            return;
        }
        let Some(devices) = self.launch.as_ref().map(|l| l.devices.clone()) else { return };
        for line in devices.log().into_iter().take(CHATTER_PER_POLL) {
            self.say(Note::DeviceLog(line));
        }
    }

    /// What the served page reported (WASM-008 R13, R5, R3): its console
    /// lines, uncaught errors, COBOL run-time errors and in-place update
    /// times, each with its form; at most [`CHATTER_PER_POLL`] a poll, the
    /// rest of a burst dropped.
    fn poll_events(&mut self) {
        let events = match self.live.as_ref() {
            Some(l) => l.server.take_page_events(),
            None => return,
        };
        for event in events.into_iter().take(CHATTER_PER_POLL) {
            self.say(match event {
                PageEvent::Console { level, text, form } => Note::Console { level, text, form },
                PageEvent::Error { message, source, line, form } => Note::PageError { message, source, line, form },
                PageEvent::CobolError { form, unit, line, code, message } => Note::CobolError { form, unit, line, code, message },
                PageEvent::Updated { how, ms, .. } => Note::PageUpdated { how, ms },
            });
        }
    }

    /// The CSS-only fast path (WASM-007 R11, T23; the operator's decision of
    /// 2026-10-31): the stylesheet window's Apply has written form `form`'s
    /// sheet to the project; put it straight into the bundle being served and
    /// count the change, with no Build and no watcher wait, so the open page
    /// takes it at its next poll. `false` when nothing is served, a build is
    /// running, or the sheet would be refused — the normal Build then follows
    /// the write and reports what it finds.
    pub fn apply_form_stylesheet(&mut self, form: &str, css: &str, layers: &[String]) -> bool {
        let started = Instant::now();
        if self.job.is_some() || self.rebuild_after.is_some() {
            return false;
        }
        let Some(live) = self.live.as_mut() else { return false };
        if live.server.apply_form_stylesheet(form, css, layers).is_err() {
            return false;
        }
        live.watcher.absorb();
        let ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        self.say(Note::Updated { ms });
        true
    }
}

/// What other modules' tests use to drive a Preview (the settings' path confirmation).
#[cfg(test)]
pub(crate) mod tests_support {
    pub(crate) use super::tests::open_with;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Language;
    use cobolt_project_tools::web::BundleSize;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prc-ide-preview-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const MANIFEST: &str = "[project]\nname = \"P.project\"\nversion = \"1.0.0\"\nmain = \"\"\nkind = \"web\"\n\n\
        [files]\nforms = [\"webforms/main-form.cfrm\"]\n\n[web]\nmulti_memory = true\n";

    /// A project folder with a manifest and one form.
    fn project(tag: &str) -> PathBuf {
        let dir = scratch(tag);
        std::fs::create_dir_all(dir.join("webforms")).unwrap();
        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form/>").unwrap();
        std::fs::write(dir.join("P.project.toml"), MANIFEST).unwrap();
        dir.join("P.project.toml")
    }

    /// A generator that writes a tiny bundle and counts its builds.
    struct Fake {
        builds: AtomicUsize,
        fail: Mutex<Option<WebBuildError>>,
        write_bundle: bool,
        /// The Backend address of every build, as the generator was asked for it.
        urls: Mutex<Vec<String>>,
    }

    impl Fake {
        fn new() -> Arc<Self> {
            Arc::new(Self { builds: AtomicUsize::new(0), fail: Mutex::new(None), write_bundle: true, urls: Mutex::new(Vec::new()) })
        }
    }

    impl WebBuildBackend for Fake {
        fn name(&self) -> &str {
            "fake"
        }

        fn build(&self, request: &WebBuildRequest) -> Result<BuildReport, WebBuildError> {
            let n = self.builds.fetch_add(1, Ordering::SeqCst) + 1;
            self.urls.lock().unwrap().push(request.web.backend_url.clone());
            if let Some(e) = self.fail.lock().unwrap().clone() {
                return Err(e);
            }
            if self.write_bundle {
                std::fs::create_dir_all(&request.out_dir).unwrap();
                std::fs::write(request.out_dir.join("index.html"), format!("<html><body>build {n}</body></html>")).unwrap();
                std::fs::write(request.out_dir.join("app.css"), "body{}").unwrap();
            }
            Ok(BuildReport {
                bundle_dir: request.out_dir.clone(),
                size: BundleSize { total_bytes: 3000, parts: vec![PartSize { name: "index.html".into(), bytes: 3000 }] },
                startup_ms: Some(12.0),
                warnings: vec!["a warning".into()],
                duration_ms: 3,
                ..BuildReport::default()
            })
        }
    }

    /// A free port for the project of `manifest`, the same every time a test asks for it: a Run again is the same
    /// project on the same port, as the settings make it. Tests that serve side by side have manifests of their own,
    /// so they never ask for the same one.
    fn test_page_port(manifest: &Path) -> u16 {
        static PORTS: Mutex<Vec<(PathBuf, u16)>> = Mutex::new(Vec::new());
        let mut ports = PORTS.lock().unwrap();
        if let Some((_, port)) = ports.iter().find(|(m, _)| m == manifest) {
            return *port;
        }
        let port = devbackend::free_loopback_port().expect("a free port");
        ports.push((manifest.to_path_buf(), port));
        port
    }

    fn launch(manifest: &Path, backend: Arc<dyn WebBuildBackend>) -> Launch {
        Launch {
            manifest: manifest.to_path_buf(),
            name: "P".into(),
            kind: ProjectKind::Web,
            platform: None,
            device: None,
            orientation: None,
            devices: Arc::new(NoDeviceTools),
            has_backend: true,
            backend,
            browser: BrowserChoice::System,
            path_confirmed: false,
            page_strings: page_strings(&Language::English.tr()),
            language: Language::English,
            backend_url: None,
            page_port: test_page_port(manifest),
        }
    }

    fn wait_until(preview: &mut WebPreview, what: &str, mut done: impl FnMut(&WebPreview) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut now = Instant::now();
        while !done(preview) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}; notes: {:?}", preview.notes());
            std::thread::sleep(Duration::from_millis(10));
            now += Duration::from_millis(500);
            preview.poll(now);
        }
    }

    /// A stand-in for the headless helper that leaves a mark if anything starts
    /// it: the interactive Preview never does (WASM-008 R16, AC15).
    #[cfg(unix)]
    fn marking_helper(dir: &Path) -> (PathBuf, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let mark = dir.join("helper-was-started");
        let helper = dir.join("marking-helper");
        std::fs::write(&helper, format!("#!/bin/sh\ntouch '{}'\necho '{{\"event\":\"ready\"}}'\nexit 0\n", mark.display())).unwrap();
        std::fs::set_permissions(&helper, std::fs::Permissions::from_mode(0o755)).unwrap();
        (helper, mark)
    }

    /// Start a Preview of a scratch project whose browser is `choice`, wait for
    /// the page to be opened, and answer what it said.
    pub(crate) fn open_with(choice: BrowserChoice, confirmed: bool) -> Vec<Note> {
        quiet();
        let manifest = project(&format!("open-with-{confirmed}"));
        let mut p = WebPreview::default();
        let mut l = launch(&manifest, Fake::new());
        l.browser = choice;
        l.path_confirmed = confirmed;
        assert!(p.start(l, Intent::Show));
        wait_until(&mut p, "the page to be opened", |p| p.opened().is_some());
        let notes = p.notes().to_vec();
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
        notes
    }

    /// A device runner with the targets `targets` and two log lines, which
    /// writes down what it was asked, in order; a run answers `fail` when set.
    struct FakeDevices {
        calls: Mutex<Vec<String>>,
        log: Mutex<Vec<String>>,
        targets: Vec<DeviceTarget>,
        fail: Option<String>,
    }

    impl FakeDevices {
        fn with(targets: Vec<DeviceTarget>, log: &[&str], fail: Option<&str>) -> Arc<Self> {
            Arc::new(Self {
                calls: Mutex::new(Vec::new()),
                log: Mutex::new(log.iter().map(|l| (*l).to_owned()).collect()),
                targets,
                fail: fail.map(str::to_owned),
            })
        }

        fn calls(&self) -> Vec<String> {
            self.calls.lock().unwrap().clone()
        }
    }

    /// A target named by its id; `emulator` for an emulator's own name.
    fn target(id: &str, running: bool, emulator: Option<&str>) -> DeviceTarget {
        DeviceTarget { id: id.to_owned(), label: id.to_owned(), running, emulator: emulator.map(str::to_owned) }
    }

    impl DeviceRunner for FakeDevices {
        fn detect(&self, platform: MobilePlatform) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("detect {}", platform.as_str()));
            Ok(())
        }

        fn list(&self, platform: MobilePlatform) -> Vec<DeviceTarget> {
            self.calls.lock().unwrap().push(format!("list {}", platform.as_str()));
            self.targets.clone()
        }

        fn run(&self, device: &str, dev_url: &str) -> Result<(), String> {
            self.calls.lock().unwrap().push(format!("run {device} {dev_url}"));
            self.fail.clone().map_or(Ok(()), Err)
        }

        fn log(&self) -> Vec<String> {
            std::mem::take(&mut *self.log.lock().unwrap())
        }
    }

    fn mobile_launch(manifest: &Path, devices: Arc<dyn DeviceRunner>, device: DeviceClass, orientation: Orientation) -> Launch {
        let mut l = launch(manifest, Fake::new());
        l.kind = ProjectKind::Mobile;
        l.platform = Some(MobilePlatform::Android);
        l.device = Some(device);
        l.orientation = Some(orientation);
        l.devices = devices;
        l
    }

    /// AC14, the IDE half: with no device tools a Mobile Preview opens the
    /// phone page at `[mobile] device` and `orientation`, and says why.
    #[test]
    fn a_mobile_preview_without_device_tools_opens_the_phone_page_008() {
        quiet();
        for (device, orientation, w, h) in [(DeviceClass::Phone, Orientation::Portrait, 390, 844), (DeviceClass::Tablet, Orientation::Landscape, 1180, 820)] {
            let manifest = project(&format!("phone-{}-{}", device.as_str(), orientation.as_str()));
            let mut p = WebPreview::default();
            assert!(p.start(mobile_launch(&manifest, Arc::new(NoDeviceTools), device, orientation), Intent::Show));
            wait_until(&mut p, "the phone page to be opened", |p| p.opened().is_some());
            let (opened, _) = p.opened().cloned().unwrap();
            assert!(opened.ends_with(devserver::PHONE_PATH), "{opened}");
            let note = Note::NotTheDevice { platform: "Android".into(), install: Some("adb".into()), width: w, height: h };
            assert!(p.notes().contains(&note), "{:?}", p.notes());
            let page = http_get(&p.url().unwrap(), devserver::PHONE_PATH);
            assert!(page.contains(&format!("width=\"{w}\" height=\"{h}\"")), "{page}");
            assert!(page.contains(Language::English.tr().pk_page_not_device), "the banner: {page}");
            for &lang in Language::ALL {
                let lines = note.lines(&lang.tr());
                assert_eq!(lines.len(), 2, "{lang:?}");
                assert!(lines.iter().all(|l| !l.contains("{}")), "{lang:?} {lines:?}");
                assert!(lines[0].contains("adb") && lines[0].contains("Android") && lines[1].contains(&w.to_string()), "{lang:?} {lines:?}");
            }
            println!("{}: {opened} at {w} x {h}; {}", device.as_str(), note.text(&Language::English.tr()).replace('\n', " / "));
            p.close();
            let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
        }
    }

    /// AC13, the hand-over only (the real device run waits for WASM-012): a
    /// runner with a device gets the development address, no browser is
    /// opened, and the device's log reaches the Output notes. The one target
    /// running is taken without asking (WASM-012 D-Preview, plan case (a)).
    #[test]
    fn a_mobile_preview_hands_the_address_to_a_device_and_reads_its_log_008() {
        quiet();
        let manifest = project("on-device");
        let fake = FakeDevices::with(vec![target("Pixel 8", true, None), target("Pixel_Tablet", false, Some("Pixel_Tablet"))], &["I/chromium: started", "I/chromium: MAIN-FORM shown"], None);
        let mut p = WebPreview::default();
        assert!(p.start(mobile_launch(&manifest, fake.clone(), DeviceClass::Phone, Orientation::Auto), Intent::Show));
        wait_until(&mut p, "the device run", |p| p.notes().iter().any(|n| matches!(n, Note::OnDevice { .. })));
        let url = p.url().unwrap();
        p.poll(Instant::now());
        let calls = fake.calls();
        assert_eq!(calls, ["detect android".to_owned(), "list android".to_owned(), format!("run Pixel 8 {url}")]);
        assert!(p.opened().is_none(), "no browser when a device runs it");
        assert!(p.notes().contains(&Note::OnDevice { device: "Pixel 8".into(), url: url.clone() }));
        assert!(p.notes().contains(&Note::DeviceLog("I/chromium: MAIN-FORM shown".into())), "{:?}", p.notes());
        assert!(!p.notes().iter().any(|n| matches!(n, Note::NotTheDevice { .. })));
        for c in &calls {
            println!("runner: {c}");
        }
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// R3a (WASM-012 T20, D-Preview), cases (d) and (f) of the plan; (a) and
    /// (c) are the two tests above. (d) The device tools are there but there
    /// is no phone and no emulator, not even one to start: the phone page in
    /// the browser, and the note says where an emulator is created. (f) A Web
    /// project never asks the device runner, whatever it has.
    #[test]
    fn a_mobile_preview_with_no_target_and_a_web_preview_take_the_browser_012() {
        quiet();
        let manifest = project("decide-no-target");
        let fake = FakeDevices::with(Vec::new(), &[], None);
        let mut p = WebPreview::default();
        assert!(p.start(mobile_launch(&manifest, fake.clone(), DeviceClass::Phone, Orientation::Portrait), Intent::Show));
        wait_until(&mut p, "the phone page to be opened", |p| p.opened().is_some());
        let note = Note::NotTheDevice { platform: "Android".into(), install: None, width: 390, height: 844 };
        assert!(p.notes().contains(&note), "{:?}", p.notes());
        assert_eq!(*fake.calls.lock().unwrap(), ["detect android", "list android"], "nothing is run");
        for &lang in Language::ALL {
            let lines = note.lines(&lang.tr());
            assert!(lines[0].contains("Android") && lines[0].contains("Device Manager") && !lines[0].contains("{}"), "{lang:?} {lines:?}");
        }
        println!("(d) tools, no target: the browser at 390 x 844; {}", note.lines(&Language::English.tr())[0]);
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());

        let manifest = project("decide-web");
        let fake = FakeDevices::with(vec![target("Pixel 8", true, None)], &[], None);
        let mut l = launch(&manifest, Fake::new());
        l.devices = fake.clone();
        let mut p = WebPreview::default();
        assert!(p.start(l, Intent::Show));
        wait_until(&mut p, "the page to be opened", |p| p.opened().is_some());
        assert!(fake.calls.lock().unwrap().is_empty(), "a Web project asked the device runner: {:?}", fake.calls.lock().unwrap());
        assert!(!p.notes().iter().any(|n| matches!(n, Note::OnDevice { .. } | Note::NotTheDevice { .. })), "{:?}", p.notes());
        println!("(f) a Web project with a device runner holding Pixel 8: the browser, 0 calls to the runner");
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// D-Preview's rule on its own: the session's choice while listed (by id,
    /// or by the emulator's name once that emulator runs), else the only one
    /// running, else the only one there is; otherwise nobody guesses.
    #[test]
    fn a_run_takes_the_chosen_target_else_the_only_one_running_else_the_only_one_set_up_012() {
        let phone = target("R58N12ABC", true, None);
        let emulator = target("emulator-5554", true, Some("Medium_Phone_API_37.0"));
        let startable = target("Pixel_9", false, Some("Pixel_9"));
        let ids = |t: Option<&DeviceTarget>| t.map(|t| t.id.clone());
        let all = [phone.clone(), emulator.clone(), startable.clone()];
        assert_eq!(ids(pick_target(&all, None)), None, "2 running, none chosen: the window");
        assert_eq!(ids(pick_target(&all, Some("Pixel_9"))), Some("Pixel_9".into()));
        assert_eq!(ids(pick_target(&all, Some("Medium_Phone_API_37.0"))), Some("emulator-5554".into()), "the chosen emulator, now running");
        assert_eq!(ids(pick_target(&all, Some("gone"))), None, "a choice no longer listed is not a choice");
        assert_eq!(ids(pick_target(&[phone.clone(), startable.clone()], None)), Some("R58N12ABC".into()), "the only one running");
        assert_eq!(ids(pick_target(std::slice::from_ref(&startable), None)), Some("Pixel_9".into()), "the only emulator set up: the Run starts it (2.0.290)");
        let tablet = target("Tablet", false, Some("Tablet"));
        assert_eq!(ids(pick_target(&[startable.clone(), tablet.clone()], None)), None, "2 emulators to start and none running: the window");
        assert_eq!(ids(pick_target(&[startable.clone(), tablet], Some("Tablet"))), Some("Tablet".into()));
        assert_eq!(ids(pick_target(&[], Some("Pixel_9"))), None);
        println!("pick: 2 running and none chosen -> ask; chosen by id; chosen emulator by name -> its serial; a gone choice -> ask; 1 running -> it; the only one, to start -> it; 2 to start -> ask; 2 to start, 1 chosen -> it; none -> none");
    }

    /// R3a, plan case (b): several targets and none chosen — the Run on
    /// device window is asked for, nothing runs and no browser opens; the
    /// developer's choice is then taken by every later Run of the session
    /// without asking again, and the project's files do not change.
    #[test]
    fn several_targets_ask_the_window_once_and_the_choice_is_kept_for_the_session_012() {
        quiet();
        let manifest = project("decide-several");
        let before = std::fs::read(&manifest).unwrap();
        let targets = vec![target("R58N12ABC", true, None), target("emulator-5554", true, Some("Medium_Phone_API_37.0")), target("Pixel_9", false, Some("Pixel_9"))];
        let fake = FakeDevices::with(targets.clone(), &[], None);
        let mut p = WebPreview::default();
        assert!(p.start(mobile_launch(&manifest, fake.clone(), DeviceClass::Phone, Orientation::Portrait), Intent::Show));
        wait_until(&mut p, "the window to be asked for", |p| p.notes().contains(&Note::ChooseDevice));
        assert_eq!(fake.calls(), ["detect android", "list android"], "nothing is run");
        assert!(p.opened().is_none(), "no browser: there are devices");
        assert_eq!(p.take_device_choice(), Some(targets), "the window gets the list");
        assert_eq!(p.take_device_choice(), None, "once");
        let url = p.url().unwrap();

        // Start on Pixel_9 in the window: the Run goes there, and so does the next one.
        p.choose_device(&manifest, "Pixel_9");
        for _ in 0..2 {
            assert!(p.start(mobile_launch(&manifest, fake.clone(), DeviceClass::Phone, Orientation::Portrait), Intent::Show));
        }
        let calls = fake.calls();
        let expected: [String; 6] = ["detect android".into(), "list android".into(), format!("run Pixel_9 {url}"), "detect android".into(), "list android".into(), format!("run Pixel_9 {url}")];
        assert_eq!(calls[2..], expected);
        assert_eq!(p.notes().iter().filter(|n| **n == Note::ChooseDevice).count(), 1, "asked once: {:?}", p.notes());
        assert!(p.notes().contains(&Note::OnDevice { device: "Pixel_9".into(), url: url.clone() }));
        assert_eq!(p.chosen_device(&manifest), Some("Pixel_9"));
        assert_eq!(std::fs::read(&manifest).unwrap(), before, "the choice is not written to the project");
        for c in &calls {
            println!("runner: {c}");
        }
        println!("(b) 3 targets (2 running), none chosen: the window asked once, 0 runs, no browser; chosen Pixel_9: 2 Runs went there; the manifest unchanged");
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// R3a, plan case (e): the target chosen cannot run the application —
    /// the Output says why and nothing else opens (no browser page that is
    /// not the device).
    #[test]
    fn a_failed_device_run_is_said_and_opens_nothing_else_012() {
        quiet();
        let manifest = project("decide-fails");
        let fake = FakeDevices::with(vec![target("emulator-5554", true, None)], &[], Some("A package is already being built"));
        let mut p = WebPreview::default();
        assert!(p.start(mobile_launch(&manifest, fake.clone(), DeviceClass::Phone, Orientation::Portrait), Intent::Show));
        wait_until(&mut p, "the failed run", |p| p.notes().iter().any(|n| matches!(n, Note::DeviceFailed { .. })));
        assert!(p.opened().is_none(), "no browser after a failed device run: {:?}", p.notes());
        assert!(!p.notes().iter().any(|n| matches!(n, Note::NotTheDevice { .. } | Note::OnDevice { .. })), "{:?}", p.notes());
        let note = Note::DeviceFailed { device: "emulator-5554".into(), why: "A package is already being built".into() };
        assert!(p.notes().contains(&note), "{:?}", p.notes());
        for &lang in Language::ALL {
            let text = note.text(&lang.tr());
            assert!(text.contains("emulator-5554") && text.contains("A package is already being built") && !text.contains("{}"), "{lang:?}: {text}");
        }
        println!("(e) {}; no browser, no phone page", note.text(&Language::English.tr()));
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// No test opens a browser window on the developer's screen.
    fn quiet() {
        std::env::set_var(preview::NO_BROWSER_ENV, "1");
    }

    /// The change count the server answers: `{"version":N}`.
    fn version_of(url: &str) -> u64 {
        let body = http_get(url, "/__prc/version");
        body.trim().trim_start_matches("{\"version\":").trim_end_matches('}').parse().unwrap_or_else(|_| panic!("not a version: {body}"))
    }

    /// The body of the answer to `GET path`.
    fn http_get(url: &str, path: &str) -> String {
        use std::io::{Read, Write};
        let port: u16 = url.trim_end_matches('/').rsplit(':').next().unwrap().parse().unwrap();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out.split_once("\r\n\r\n").map(|(_, body)| body.to_owned()).unwrap_or(out)
    }

    // ── the page's port: the project's, the same on every run ──

    /// The report this fix answers: Run twice gave `http://127.0.0.1:63813/` and then `http://127.0.0.1:51605/`. The page
    /// is served on the project's port every time, stopped and started again as often as it is run.
    #[test]
    fn the_page_is_served_on_the_projects_port_run_after_run() {
        quiet();
        let manifest = project("fixed-port");
        let port = devbackend::free_loopback_port().expect("a free port");
        let fake = Fake::new();
        let mut p = WebPreview::default();
        let (mut urls, mut ms) = (Vec::new(), Vec::new());
        for _ in 0..5 {
            let t = Instant::now();
            let mut ide = None;
            let l = Launch { page_port: port, ..launch(&manifest, fake.clone()) };
            assert!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")).is_some());
            wait_until(&mut p, "the page to be served", |p| p.serving());
            assert_eq!(p.page_port(), Some(port));
            urls.push(p.url().unwrap());
            ms.push(t.elapsed().as_millis());
            p.close();
            assert!(!p.serving());
        }
        let expected = format!("http://127.0.0.1:{port}/");
        assert!(urls.iter().all(|u| *u == expected), "{urls:?}");
        // Run again while the page is served: the same address is opened again, nothing is built or restarted.
        let mut ide = None;
        let l = Launch { page_port: port, ..launch(&manifest, fake.clone()) };
        p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun"));
        wait_until(&mut p, "the page to be served", |p| p.serving());
        let builds = fake.builds.load(Ordering::SeqCst);
        let l = Launch { page_port: port, ..launch(&manifest, fake.clone()) };
        assert_eq!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")), Some(false));
        assert_eq!((p.url().as_deref(), fake.builds.load(Ordering::SeqCst)), (Some(expected.as_str()), builds), "a second Run reuses the served page");
        p.close();
        println!("page served on {expected} in all 5 runs (stopped between them); a run while served reused it; run to served in {ms:?} ms");
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// The port is changed in the project's settings while the page is served: the next Run serves it on the new one,
    /// and the old one is free again.
    #[test]
    fn a_new_page_port_in_the_settings_is_served_at_the_next_run() {
        quiet();
        let manifest = project("changed-port");
        let first = devbackend::free_loopback_port().expect("a free port");
        let second = (0..50).filter_map(|_| devbackend::free_loopback_port()).find(|p| *p != first).expect("another free port");
        let fake = Fake::new();
        let mut p = WebPreview::default();
        let mut ide = None;
        for port in [first, second] {
            let l = Launch { page_port: port, ..launch(&manifest, fake.clone()) };
            assert!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")).is_some());
            wait_until(&mut p, "the page to be served", |p| p.serving() && p.page_port() == Some(port));
            assert_eq!(p.url().unwrap(), format!("http://127.0.0.1:{port}/"));
        }
        assert!(devbackend::loopback_port_is_free(first), "the old port was given back");
        assert!(!devbackend::loopback_port_is_free(second), "the new one is served");
        println!("port {first} served, then {second} after the setting changed; {first} free again");
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// The page's port is changed while a tab is open on it: the old server keeps serving until the new page is, then
    /// sends the tab there (keeping its path and form), opens no other tab, and goes after [`MOVE_GRACE`].
    #[test]
    fn a_tab_open_on_the_old_page_port_follows_the_page_to_the_new_one() {
        quiet();
        let manifest = project("tab-follows");
        let first = devbackend::free_loopback_port().expect("a free port");
        let second = (0..50).filter_map(|_| devbackend::free_loopback_port()).find(|p| *p != first).expect("another free port");
        let fake = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        let l = Launch { page_port: first, ..launch(&manifest, fake.clone()) };
        assert!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")).is_some());
        wait_until(&mut p, "the page to be served", |p| p.serving() && p.page_port() == Some(first));
        let old = p.url().unwrap();
        // The tab: it has read the revision, and holds a long poll on it, as the page's script does.
        let seen: serde_json::Value = serde_json::from_str(&http_get(&old, "/__prc/version?since=0&wait=0")).unwrap();
        let rev = seen["rev"].as_u64().unwrap();
        let tab = {
            let old = old.clone();
            std::thread::spawn(move || http_get(&old, &format!("/__prc/version?since={rev}&wait=25000")))
        };
        let held = Instant::now() + Duration::from_secs(5);
        while !p.live.as_ref().is_some_and(|l| l.server.page_open()) {
            assert!(Instant::now() < held, "the tab's poll never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = p.take_outbox();
        let t = Instant::now();
        let l = Launch { page_port: second, ..launch(&manifest, fake.clone()) };
        assert!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")).is_some());
        assert!(!devbackend::loopback_port_is_free(first), "the old page is still served while the new one builds");
        wait_until(&mut p, "the new page to be served", |p| p.serving() && p.page_port() == Some(second));
        let new = p.url().unwrap();
        let answer: serde_json::Value = serde_json::from_str(&tab.join().unwrap()).unwrap();
        assert_eq!(answer["moved"].as_str(), Some(new.as_str()), "the held poll is answered with the new address: {answer}");
        let ms = t.elapsed().as_millis();
        let notes = p.take_outbox();
        assert!(notes.contains(&Note::TabFollows { from: old.clone(), to: new.clone() }), "{notes:?}");
        assert!(!notes.iter().any(|n| matches!(n, Note::Opened { .. })), "no other tab is opened: {notes:?}");
        // A tab that polls later (one in the background) is told too, until the old server goes.
        let late: serde_json::Value = serde_json::from_str(&http_get(&old, "/__prc/version")).unwrap();
        assert_eq!(late["moved"].as_str(), Some(new.as_str()));
        p.poll(Instant::now() + MOVE_GRACE + Duration::from_secs(1));
        assert!(devbackend::loopback_port_is_free(first), "the old port is given back after the grace");
        for &lang in Language::ALL {
            let text = Note::TabFollows { from: old.clone(), to: new.clone() }.text(&lang.tr());
            assert!(text.contains(&old) && text.contains(&new) && !text.contains("{}"), "{lang:?}: {text}");
        }
        println!("tab on {old} sent to {new} {ms} ms after the Run; no new tab; {first} free after the grace");
        p.close();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    }

    /// The page's port is held by another program: nothing is started (no Backend, no build) and no other port is tried,
    /// for a project with a Backend and for one without.
    #[test]
    fn a_page_port_in_use_is_refused_and_no_random_port_is_tried() {
        quiet();
        let held = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = held.local_addr().unwrap().port();
        let fake = Fake::new();
        // Without a Backend.
        let manifest = project("page-busy");
        let (mut p, mut ide) = (WebPreview::default(), None);
        let l = Launch { page_port: busy, ..launch(&manifest, fake.clone()) };
        let t = Instant::now();
        assert!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")).is_some());
        let refused_in = t.elapsed();
        assert!(p.notes().contains(&Note::PagePortBusy { port: busy }), "{:?}", p.notes());
        assert!(!p.serving() && !p.active() && fake.builds.load(Ordering::SeqCst) == 0, "no server, no build");
        assert_eq!(Note::PagePortBusy { port: busy }.severity(), Severity::Error);
        assert!(refused_in < Duration::from_millis(500), "a stranger's port is refused at once: {refused_in:?}");
        // With a Backend: it is not started either.
        let with = backend_project("page-busy-be", &free_listen(), "");
        let (mut p, mut ide) = (WebPreview::default(), None);
        let l = Launch { page_port: busy, ..launch(&with, fake.clone()) };
        assert_eq!(p.start_with_backend(l, Intent::Show, &mut ide, Path::new("/nonexistent/rcrun")), Some(false));
        assert!(p.notes().contains(&Note::PagePortBusy { port: busy }) && !p.notes().iter().any(|n| matches!(n, Note::BackendStarting { .. })), "{:?}", p.notes());
        assert!(ide.is_none() && !p.awaiting_backend() && fake.builds.load(Ordering::SeqCst) == 0, "no Backend, no build");
        let en = Language::English.tr();
        let said = Note::PagePortBusy { port: busy }.text(&en);
        assert!(said.contains(&busy.to_string()) && said.contains("no other port"), "{said}");
        println!("port {busy} held by another program: refused in {} ms with and without a Backend, nothing started, nothing random tried", refused_in.as_millis());
        drop(held);
    }

    /// The page's port changes in the settings while the Backend runs: that Backend was told the old origin, so it is
    /// stopped (it holds the Backend's port) and started again, on the same port, told the new one.
    #[test]
    fn changing_the_page_port_restarts_the_backend_told_the_new_origin() {
        quiet();
        let rcrun = built_rcrun();
        let listen = free_test_port(8465..8470);
        let manifest = backend_project("page-port-change", &format!("127.0.0.1:{listen}"), "");
        let first = devbackend::free_loopback_port().expect("a free port");
        let second = (0..50).filter_map(|_| devbackend::free_loopback_port()).find(|p| *p != first).expect("another free port");
        let fake = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        let mut pids = Vec::new();
        for (n, port) in [first, second].into_iter().enumerate() {
            let l = Launch { page_port: port, ..launch(&manifest, fake.clone()) };
            let started = p.start_with_backend(l, Intent::Show, &mut ide, &rcrun);
            assert_eq!(started, Some(true), "run {n}: the Backend is started");
            pump_until(&mut p, &mut ide, "the page to be served", 90, |p| p.serving() && !p.awaiting_backend());
            assert_eq!(p.url().unwrap(), format!("http://127.0.0.1:{port}/"));
            assert_eq!(ide.as_ref().unwrap().page_origin.as_deref(), Some(devbackend::page_origin_of(port).as_str()), "run {n}: told the page's origin");
            assert!(get_health(&format!("ws://127.0.0.1:{listen}/ws")).starts_with("HTTP/1.1 200"), "run {n}: the Backend answers");
            pids.push(ide.as_ref().unwrap().pid());
        }
        assert_ne!(pids[0], pids[1], "the second run started the Backend again, told the new origin");
        // The same port, the same Backend: a Run that changes nothing reuses it.
        let l = Launch { page_port: second, ..launch(&manifest, fake.clone()) };
        assert_eq!(p.start_with_backend(l, Intent::Show, &mut ide, &rcrun), Some(false));
        assert_eq!(ide.as_ref().unwrap().pid(), pids[1], "a Run that changes nothing keeps the Backend it has");
        println!("Backend on {listen} told http://127.0.0.1:{first}, then http://127.0.0.1:{second} after the setting changed; a Run with no change reused it");
        p.close();
        ide.take().unwrap().stop();
        let _ = std::fs::remove_dir_all(manifest.parent().unwrap().parent().unwrap());
    }

    // ── notes ──

    #[test]
    fn every_generator_diagnostic_kind_is_said_in_all_six_languages() {
        let kinds = [
            WebDiagnosticKind::BackendOnly,
            WebDiagnosticKind::Unsupported,
            WebDiagnosticKind::UnknownLayer,
            WebDiagnosticKind::UnknownLayerProperty,
            WebDiagnosticKind::LayerWrite,
            WebDiagnosticKind::TooManyHostReads,
            WebDiagnosticKind::AcceptIgnored,
            WebDiagnosticKind::RedefinesMayDiffer,
            WebDiagnosticKind::InstancesOutOfRange,
            WebDiagnosticKind::MultiMemoryOnlyWithWebKit,
            WebDiagnosticKind::SecretOnForm,
            WebDiagnosticKind::UnavailableOnWeb,
            WebDiagnosticKind::NoAccessibleName,
        ];
        let mut said = 0;
        for &lang in Language::ALL {
            let tr = lang.tr();
            for kind in kinds {
                let d = WebDiagnostic { location: "webforms/a.cfrm:7".into(), kind, subject: "SUBJ-9".into(), message: "english".into(), alternative: "ALT-9".into() };
                let text = diagnostic_text(&d, &tr);
                assert!(text.starts_with("webforms/a.cfrm:7: "), "{lang:?} {kind:?}: {text}");
                assert!(text.contains("SUBJ-9") && !text.contains("{}") && !text.contains("english"), "{lang:?} {kind:?}: {text}");
                assert!(!text.to_lowercase().contains("cobolt"), "{lang:?} {kind:?}: {text}");
                if kind == WebDiagnosticKind::UnavailableOnWeb {
                    assert!(text.contains("ALT-9"), "{lang:?}: the alternative is said: {text}");
                }
                said += 1;
            }
            // Free text is said as it is.
            let other = WebDiagnostic::from("a.cfrm:3: EXEC RUST - move it to the Backend");
            assert_eq!(diagnostic_text(&other, &tr), "a.cfrm:3: EXEC RUST - move it to the Backend");
        }
        eprintln!("generator diagnostics: {said} kind × language texts, none empty");
        assert_eq!(said, kinds.len() * Language::ALL.len());
    }

    /// WASM-002 T21: the budget warning and the missing player get the
    /// developer's heading; the English detail follows it.
    #[test]
    fn the_budget_warning_and_the_missing_player_have_a_translated_heading() {
        let over = format!("{} 5100000 bytes, over the budget", cobolt_project_tools::web::OVER_BUDGET_PREFIX);
        let gone = format!("{}: no folder assets/web-player", cobolt_project_tools::web::PLAYER_UNAVAILABLE_PREFIX);
        for &lang in Language::ALL {
            let tr = lang.tr();
            let w = Note::BuildWarning(over.clone().into()).lines(&tr);
            assert_eq!(w, vec![tr.web_build_over_budget.to_owned(), format!("  {over}")], "{lang:?}");
            let f = Note::BuildFailed(gone.clone()).lines(&tr);
            assert_eq!(f, vec![tr.web_build_player_unavailable.to_owned(), format!("  {gone}")], "{lang:?}");
        }
    }

    /// The operator, 2026-11-22: a PowerOficina Preview printed a line for the Backend and none that said
    /// the frontend was being built, served or opened, so the page looked absent for as long as the player
    /// took to start. The three lines that tell that part of the story name the frontend, in each language,
    /// and still carry what they carried (the time, the size, the project and the address).
    #[test]
    fn the_build_and_serve_lines_name_the_frontend_in_every_language() {
        for &lang in Language::ALL {
            let tr = lang.tr();
            let frontend = match lang {
                Language::Japanese => "フロントエンド",
                Language::Chinese => "前端",
                _ => "frontend",
            };
            let building = Note::Building.text(&tr);
            let done = Note::BuildDone { ms: 1326, bytes: 23_360_000, files: 54, startup_ms: Some(364.0) }.text(&tr);
            let serving = Note::Serving { name: "PowerOficina.project".into(), url: "http://127.0.0.1:60269/".into() }.text(&tr);
            for (what, line) in [("building", &building), ("built", &done), ("serving", &serving)] {
                assert!(line.to_lowercase().contains(frontend), "{lang:?} {what}: the line names the frontend: {line}");
            }
            assert!(done.contains("1326") && done.contains("54") && done.contains("364"), "{lang:?}: {done}");
            assert!(serving.contains("PowerOficina.project") && serving.contains("http://127.0.0.1:60269/"), "{lang:?}: {serving}");
        }
    }

    #[test]
    fn every_note_reads_in_all_six_languages_without_a_gap() {
        let notes = vec![
            Note::Building,
            Note::NotLinked,
            Note::BuildDone { ms: 120, bytes: 1_300_000, files: 4, startup_ms: Some(8.4) },
            Note::BuildDone { ms: 5, bytes: 900, files: 1, startup_ms: None },
            Note::BuildWarning("w".into()),
            Note::BuildRefused(vec!["a.cfrm:3: EXEC RUST - move it to the Backend".into()]),
            Note::BuildFailed("boom".into()),
            Note::PackageNote,
            Note::NoBundle,
            Note::Serving { name: "P".into(), url: "http://127.0.0.1:1/".into() },
            Note::ServerFailed("busy".into()),
            Note::Opened { browser: String::new(), url: "http://127.0.0.1:1/".into() },
            Note::Opened { browser: "Firefox".into(), url: "http://127.0.0.1:1/".into() },
            Note::Updated { ms: 180 },
            Note::BrowserFailed { name: "Firefox".into(), why: "Firefox was not found on this computer".into() },
            Note::BrowserNotConfirmed { path: "/Applications/Other.app".into() },
            Note::Opened { browser: "/Applications/Other.app".into(), url: "http://127.0.0.1:1/".into() },
            Note::BackendOff,
            Note::Console { level: "log".into(), text: "hi".into(), form: String::new() },
            Note::PageError { message: "x is not defined".into(), source: "app.js".into(), line: 12, form: "MAIN-FORM".into() },
            Note::BuildWarning(
                format!("{} 5100000 bytes, over the budget of 5000000 bytes", cobolt_project_tools::web::OVER_BUDGET_PREFIX).into(),
            ),
            Note::BuildFailed(format!("{}: no folder assets/web-player", cobolt_project_tools::web::PLAYER_UNAVAILABLE_PREFIX)),
            Note::PlayerSizes(vec![
                PartSize { name: "plain".into(), bytes: 2_846_052 },
                PartSize { name: "threaded".into(), bytes: 2_670_938 },
                PartSize { name: "parts/mermaid".into(), bytes: 2_218_954 },
            ]),
            Note::PlayerPin(PlayerPinError::NotKept { pinned: "1.0.0".into(), kept: vec!["2.0.0".into(), "2.1.0".into()] }),
            Note::PlayerPin(PlayerPinError::CannotEmit { pinned: "1.9.9".into(), abi: 2, description: 1, oldest: Some("2.0.0".into()) }),
            Note::PlayerPin(PlayerPinError::CannotEmit { pinned: "1.9.9".into(), abi: 2, description: 1, oldest: None }),
            Note::BackendStarting { listen: "127.0.0.1:8443".into(), secs: 60 },
            Note::BackendReady { url: "ws://127.0.0.1:8443/ws".into() },
            Note::BackendPortBusy { port: 8443 },
            Note::BackendTaken { url: "ws://127.0.0.1:8750/ws".into() },
            Note::BackendRemote { url: "wss://api.example.com/ws".into() },
            Note::BackendMismatch { running: "ws://127.0.0.1:8443/ws".into(), page: "ws://127.0.0.1:8750/ws".into() },
            Note::BackendFailed { code: Some(1), why: vec!["rcrun backend: no exports.toml".into()] },
            Note::BackendFailed { code: None, why: vec![] },
            Note::BackendTimeout { secs: 60 },
            Note::CobolError { form: "MAIN-FORM".into(), unit: "BTN-OK-CLICK".into(), line: 7, code: "EC-SIZE".into(), message: "size error".into() },
            Note::PageUpdated { how: "stylesheet, stylesheet of MAIN-FORM".into(), ms: 12.25 },
            Note::PageUpdated { how: "program".into(), ms: 80.0 },
            Note::PageUpdated { how: "forms".into(), ms: 40.0 },
            Note::PageUpdated { how: "reload".into(), ms: 3.0 },
            Note::PageUpdated { how: "unchanged".into(), ms: 1.0 },
            Note::PreviewStopped,
            Note::RunCancelled,
            Note::TokenUnused { url: "ws://127.0.0.1:8443/ws".into() },
            Note::NotTheDevice { platform: "Android".into(), install: Some("adb".into()), width: 390, height: 844 },
            Note::NotTheDevice { platform: "iOS".into(), install: None, width: 820, height: 1180 },
            Note::OnDevice { device: "Pixel 8".into(), url: "http://127.0.0.1:5173/".into() },
            Note::DeviceFailed { device: "Pixel 8".into(), why: "offline".into() },
            Note::DeviceLog("I/chromium: hello".into()),
            Note::PackageStarted,
            Note::ChooseDevice,
            Note::BackendNoPort,
            Note::PagePortBusy { port: 24680 },
        ];
        let mut shown = 0;
        for &lang in Language::ALL {
            let tr = lang.tr();
            for n in &notes {
                let text = n.text(&tr);
                assert!(!text.trim().is_empty(), "{lang:?} {n:?}");
                assert!(!text.contains("{}"), "{lang:?} {n:?}: {text}");
                shown += 1;
            }
        }
        // The facts reach the sentence, whatever the language.
        let en = Language::English.tr();
        let done = notes[2].text(&en);
        assert!(done.contains("120 ms") && done.contains("1.24 MB") && done.contains("4 files") && done.contains("8 ms"), "{done}");
        assert!(notes[3].text(&en).contains("not measured"));
        assert!(notes[5].lines(&en).len() == 2 && notes[5].lines(&en)[1].starts_with("  a.cfrm:3"));
        assert_eq!(notes[18].severity(), Severity::Info);
        assert_eq!(Note::Console { level: "error".into(), text: String::new(), form: String::new() }.severity(), Severity::Error);
        // WASM-008 T36: the form leads the page's lines; a COBOL error names its unit and line.
        assert_eq!(notes[19].text(&en), "MAIN-FORM: Page error: x is not defined (app.js:12)");
        let cobol = notes[35].text(&en);
        assert!(cobol.starts_with("MAIN-FORM: ") && cobol.contains("size error") && cobol.contains("(BTN-OK-CLICK:7)") && cobol.contains("EC-SIZE"), "{cobol}");
        assert!(notes[36].text(&en).contains("12.2 ms") && notes[36].text(&en).contains("stylesheet of MAIN-FORM"));
        let kinds: std::collections::BTreeSet<String> = (36..41).map(|i| notes[i].text(&en)).collect();
        assert_eq!(kinds.len(), 5, "one Output line per kind of update");
        assert_eq!(notes[14].severity(), Severity::Warn);
        // WASM-016 T27: the player's sizes, its parts on a line of their own, and the pin's facts in the sentence.
        let sizes = notes[22].lines(&en);
        assert_eq!(sizes, ["Player size: plain 2.71 MB, threaded 2.55 MB", "Loaded on first use: mermaid 2.12 MB"], "{sizes:?}");
        assert!(notes[23].text(&en).contains("1.0.0") && notes[23].text(&en).contains("2.0.0, 2.1.0"));
        assert!(notes[24].text(&en).contains("1.9.9") && notes[24].text(&en).contains("2.0.0"));
        assert_eq!(notes[25].severity(), Severity::Error);
        // The Backend's start: its facts in the sentence, its own words under it.
        assert!(notes[26].text(&en).contains("127.0.0.1:8443") && notes[26].text(&en).contains("60 s"));
        assert!(notes[27].text(&en).contains("ws://127.0.0.1:8443/ws"));
        assert!(notes[28].text(&en).contains("8443") && notes[28].text(&en).contains("no other port") && notes[28].severity() == Severity::Error, "a busy project port refuses the run");
        let failed = notes[32].lines(&en);
        assert!(failed[0].contains("exit 1") && failed[1] == "  rcrun backend: no exports.toml", "{failed:?}");
        assert_eq!(notes[32].severity(), Severity::Error);
        assert_eq!(notes[34].severity(), Severity::Error);
        // The page's port in use: the port is in the sentence and the run is refused, in every language.
        let page_busy = notes.last().unwrap();
        assert!(page_busy.text(&en).contains("24680") && page_busy.text(&en).contains("no other port") && page_busy.severity() == Severity::Error);
        println!("web preview: {shown} note renderings ({} notes x 6 languages), none empty, none with a gap", notes.len());
    }

    #[test]
    fn sizes_are_written_for_people() {
        assert_eq!(human_bytes(0), "0 B");
        assert_eq!(human_bytes(1023), "1023 B");
        assert_eq!(human_bytes(1024), "1.0 KB");
        assert_eq!(human_bytes(12_800), "12.5 KB");
        assert_eq!(human_bytes(1_258_291), "1.20 MB");
    }

    // ── watcher ──

    #[test]
    fn a_change_is_reported_once_the_folders_are_still() {
        let manifest = project("watch");
        let dir = manifest.parent().unwrap().to_path_buf();
        let mut w = SourceWatcher::new(&manifest, ProjectKind::Web, false);
        let t0 = Instant::now();
        assert_eq!(w.poll(t0), None, "nothing changed");
        assert_eq!(w.poll(t0 + Duration::from_millis(100)), None, "too soon to look again");
        assert_eq!(WATCH_EVERY, Duration::from_millis(150), "WASM-008 D6");

        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form changed='yes'/>").unwrap();
        std::fs::write(dir.join("webforms/theme.css"), "body{color:red}").unwrap();
        let t1 = t0 + Duration::from_millis(500);
        assert_eq!(w.poll(t1), None, "seen, but wait for it to settle");
        let t2 = t1 + Duration::from_millis(500);
        assert_eq!(w.poll(t2), Some(t1), "still: reported, with the time it was first seen");
        assert_eq!(w.poll(t2 + Duration::from_millis(500)), None, "and only once");

        // A folder the build does not read is not watched.
        std::fs::create_dir_all(dir.join("dist/web")).unwrap();
        std::fs::write(dir.join("dist/web/index.html"), "x").unwrap();
        assert_eq!(w.poll(t2 + Duration::from_millis(1000)), None);
        assert_eq!(w.poll(t2 + Duration::from_millis(1500)), None);
        // The manifest is.
        std::fs::write(&manifest, format!("{MANIFEST}# edited\n")).unwrap();
        assert_eq!(w.poll(t2 + Duration::from_millis(2000)), None);
        assert!(w.poll(t2 + Duration::from_millis(2500)).is_some());

        // In real time (a watcher of its own: the looks above were at made-up instants): a save is
        // reported after the look that sees it and one quiet look (D6).
        let mut w = SourceWatcher::new(&manifest, ProjectKind::Web, false);
        let _ = w.poll(Instant::now());
        let t = Instant::now();
        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form again='yes'/>").unwrap();
        let reported = loop {
            if let Some(seen) = w.poll(Instant::now()) {
                break seen;
            }
            assert!(t.elapsed() < Duration::from_secs(5), "the change was not reported");
            std::thread::sleep(Duration::from_millis(5));
        };
        let after = t.elapsed();
        assert!(reported >= t);
        println!("watcher: a save reported {} ms after it (looks every {} ms, one quiet look)", after.as_millis(), WATCH_EVERY.as_millis());
        let _ = std::fs::remove_dir_all(dir);
    }

    // ── the whole Preview, with a generator and a helper that are stand-ins ──

    #[test]
    fn a_failed_or_unlinked_build_says_so_and_shows_what_it_can() {
        quiet();
        let manifest = project("fail");
        let dir = manifest.parent().unwrap().to_path_buf();
        let backend = Fake::new();
        *backend.fail.lock().unwrap() = Some(WebBuildError::Refused(vec!["a.cfrm:3: EXEC RUST - move it to the Backend".into()]));
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Build));
        assert!(!p.start(launch(&manifest, backend.clone()), Intent::Build), "one build at a time");
        wait_until(&mut p, "the build", |p| !p.building());
        assert!(matches!(p.notes().last(), Some(Note::BuildRefused(l)) if l.len() == 1), "{:?}", p.notes());
        assert!(!p.serving());

        // Not linked, and no bundle: it says both.
        let mut p = WebPreview::default();
        let unlinked: Arc<dyn WebBuildBackend> = Arc::new(cobolt_project_tools::web::NotYetLinked);
        p.start(launch(&manifest, unlinked.clone()), Intent::Show);
        wait_until(&mut p, "the build", |p| !p.building());
        assert_eq!(p.notes().iter().filter(|n| matches!(n, Note::NotLinked | Note::NoBundle)).count(), 2, "{:?}", p.notes());
        assert!(!p.serving());

        // Not linked, but a bundle is there from somebody else: it is shown.
        std::fs::create_dir_all(dir.join("dist/web")).unwrap();
        std::fs::write(dir.join("dist/web/index.html"), "<html>made elsewhere</html>").unwrap();
        let mut p = WebPreview::default();
        p.start(launch(&manifest, unlinked), Intent::Show);
        wait_until(&mut p, "the server", |p| p.serving());
        assert!(p.notes().contains(&Note::NotLinked));
        assert!(http_get(&p.url().unwrap(), "/").contains("made elsewhere"));
        p.close();
        assert!(!p.serving());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// WASM-007 T23 (the operator's option (a)): Apply's sheet goes straight into the served bundle and is
    /// counted at once — no Build, and the watcher does not rebuild for it; a sheet the Build would refuse
    /// takes the normal path, a Build, which reports it.
    #[test]
    fn an_applied_stylesheet_reaches_the_open_preview_without_a_build() {
        quiet();
        let manifest = project("fastcss");
        let dir = manifest.parent().unwrap().to_path_buf();
        let backend = Fake::new();
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        wait_until(&mut p, "the Preview to be showing", |p| p.serving());
        let root = p.live.as_ref().unwrap().server.root().to_path_buf();
        std::fs::write(root.join("config.json"), r#"{"forms":[{"name":"main-form","url":"forms/main-form.1.json","integrity":"x"}]}"#).unwrap();
        let url = p.url().unwrap();
        let mut now = Instant::now();
        p.poll(now);

        let css = "#LBL-OUT { word-spacing: 7px }\n";
        std::fs::write(dir.join("webforms/main-form.css"), css).unwrap();
        let v = version_of(&url);
        assert!(p.apply_form_stylesheet("main-form", css, &[]), "{:?}", p.notes());
        assert!(version_of(&url) > v, "counted at once");
        assert!(matches!(p.notes().last(), Some(Note::Updated { .. })), "{:?}", p.notes());
        let config: serde_json::Value = serde_json::from_str(&http_get(&url, "/config.json")).unwrap();
        let sheet = config["forms"][0]["css"]["url"].as_str().unwrap().to_owned();
        assert_eq!(http_get(&url, &format!("/{sheet}")), css);
        for _ in 0..6 {
            now += WATCH_EVERY;
            p.poll(now);
        }
        assert!(!p.building());
        assert_eq!(backend.builds.load(Ordering::SeqCst), 1, "no Build for the sheet the Preview already shows");

        // A sheet the Build refuses is not put in place; the watcher's Build follows the write.
        let bad = ".a { background: url(https://evil.example/x) }\n";
        std::fs::write(dir.join("webforms/main-form.css"), bad).unwrap();
        assert!(!p.apply_form_stylesheet("main-form", bad, &[]));
        wait_until(&mut p, "the Build after a refused sheet", |p| !p.building() && p.notes().iter().filter(|n| matches!(n, Note::Updated { .. })).count() == 2);
        assert_eq!(backend.builds.load(Ordering::SeqCst), 2);
        p.close();
        // Nothing is served: nothing to do.
        assert!(!p.apply_form_stylesheet("main-form", css, &[]));
        let _ = std::fs::remove_dir_all(&dir);
        println!("web preview fast path: {sheet} served and counted without a Build (1 build); a refused sheet took the Build (2 builds)");
    }

    #[test]
    fn building_serving_opening_and_rebuilding_on_a_change() {
        quiet();
        let manifest = project("flow");
        let dir = manifest.parent().unwrap().to_path_buf();
        let backend = Fake::new();
        let mut p = WebPreview::default();
        let t = Instant::now();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        wait_until(&mut p, "the Preview to be showing", |p| p.serving());

        let kinds: Vec<&str> = p
            .notes()
            .iter()
            .map(|n| match n {
                Note::Building => "building",
                Note::BuildDone { .. } => "done",
                Note::BuildWarning(_) => "warning",
                Note::Serving { .. } => "serving",
                Note::BackendOff => "backend-off",
                Note::Opened { .. } => "opened",
                _ => "other",
            })
            .collect();
        assert_eq!(kinds, ["building", "done", "warning", "serving", "backend-off", "opened"], "{:?}", p.notes());
        let url = p.url().unwrap();
        let page = http_get(&url, "/");
        assert!(page.contains("build 1") && page.contains("/__prc/livereload.js"), "the page is served with live reload: {page}");
        assert_eq!(p.take_outbox().len(), 6);
        assert!(p.take_outbox().is_empty(), "each note reaches the Output panel once");
        // The served script carries the IDE's texts for the page.
        assert!(http_get(&url, devserver::RELOAD_SCRIPT_PATH).contains(Language::English.tr().pk_page_stopped));

        // A change in a form: the bundle is built again and the page is told.
        let version_before = version_of(&url);
        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form edited='true'/>").unwrap();
        wait_until(&mut p, "the rebuild", |p| p.notes().iter().any(|n| matches!(n, Note::Updated { .. })));
        assert_eq!(backend.builds.load(Ordering::SeqCst), 2);
        assert!(http_get(&url, "/").contains("build 2"), "the new bundle is the one served");
        let version_after = version_of(&url);
        assert!(version_after > version_before, "the page's next poll sees a new version ({version_before} -> {version_after})");

        // R7, AC5: a failed rebuild leaves the last good bundle served and puts its lines on
        // `/__prc/version` for the overlay; the next good build takes them away.
        let version_json = |url: &str| serde_json::from_str::<serde_json::Value>(&http_get(url, "/__prc/version")).unwrap();
        *backend.fail.lock().unwrap() = Some(WebBuildError::Failed("webforms/main-form.cfrm:1: broken on purpose".into()));
        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form broken='true'/>").unwrap();
        wait_until(&mut p, "the failed rebuild", |p| p.notes().iter().any(|n| matches!(n, Note::BuildFailed(_))));
        let errors = version_json(&url)["errors"].clone();
        assert!(errors[0].as_str().unwrap().contains("broken on purpose"), "{errors}");
        assert!(http_get(&url, "/").contains("build 2"), "the last good bundle is still the one served");
        *backend.fail.lock().unwrap() = None;
        std::fs::write(dir.join("webforms/main-form.cfrm"), "<Form fixed='true'/>").unwrap();
        wait_until(&mut p, "the good rebuild", |p| p.notes().iter().filter(|n| matches!(n, Note::Updated { .. })).count() == 2);
        assert_eq!(version_json(&url).get("errors"), None, "a good build takes the errors away");
        assert!(http_get(&url, "/").contains("build 4"));

        p.close();
        assert!(!p.active());
        let _ = std::fs::remove_dir_all(&dir);
        println!("web preview: build -> serve -> browser in {} ms; a form edit rebuilt and republished", t.elapsed().as_millis());
    }

    // ── The progress window of a run ──

    /// A generator that says its steps and holds at the long one until it is let go, the way the generator holds a Run
    /// for most of a minute: what the progress window shows can be looked at while it holds. A build told to stop ends
    /// at the next step, as the generator's does.
    struct Staged {
        inner: Arc<Fake>,
        go: AtomicBool,
        cancelled: AtomicUsize,
    }

    impl Staged {
        fn new() -> Arc<Self> {
            Arc::new(Self { inner: Fake::new(), go: AtomicBool::new(false), cancelled: AtomicUsize::new(0) })
        }
    }

    impl WebBuildBackend for Staged {
        fn name(&self) -> &str {
            "staged"
        }

        fn build(&self, request: &WebBuildRequest) -> Result<BuildReport, WebBuildError> {
            self.build_with_progress(request, &|_| true)
        }

        fn build_with_progress(&self, request: &WebBuildRequest, progress: cobolt_project_tools::web::BuildProgress<'_>) -> Result<BuildReport, WebBuildError> {
            let enter = |stage| {
                if progress(stage) {
                    Ok(())
                } else {
                    self.cancelled.fetch_add(1, Ordering::SeqCst);
                    Err(WebBuildError::Failed(cobolt_project_tools::web::BUILD_CANCELLED.to_owned()))
                }
            };
            enter(BuildStage::Reading)?;
            enter(BuildStage::Generating)?;
            while !self.go.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(5));
            }
            for stage in [BuildStage::Companions, BuildStage::Assets, BuildStage::Bundling, BuildStage::Writing] {
                enter(stage)?;
            }
            self.inner.build(request)
        }
    }

    fn state_of(p: &WebPreview, step: crate::panels::run_progress::Step) -> crate::panels::run_progress::State {
        p.progress().expect("a progress window").rows().iter().find(|r| r.step == step).expect("the row").state
    }

    fn current_step(p: &WebPreview) -> Option<crate::panels::run_progress::Step> {
        p.progress().and_then(|x| x.current())
    }

    /// A Run has a progress window from the moment it starts: it follows the build step by step, a developer who closes
    /// it does not stop the run, and it is gone when the page opens.
    #[test]
    fn a_run_has_a_progress_window_that_follows_the_build_and_goes_when_the_page_opens() {
        use crate::panels::run_progress::{State, Step};
        quiet();
        let manifest = project("progress-flow");
        let backend = Staged::new();
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        assert!(p.progress().is_some(), "the window opens with the run");
        wait_until(&mut p, "the build to reach its long step", |p| current_step(p) == Some(Step::Build(BuildStage::Generating)));
        assert_eq!(state_of(&p, Step::Build(BuildStage::Reading)), State::Done);
        assert_eq!(state_of(&p, Step::Build(BuildStage::Generating)), State::Running);
        assert_eq!(state_of(&p, Step::Build(BuildStage::Writing)), State::Waiting);
        assert_eq!(state_of(&p, Step::Serve), State::Waiting);
        assert!(p.progress().unwrap().rows().iter().all(|r| r.step != Step::Backend), "a run with no Backend has no row for one");

        // The developer closes the window: the run goes on, and nothing is said about it.
        p.dismiss_progress();
        assert!(p.progress().is_none() && p.building(), "closing the window does not stop the run");
        backend.go.store(true, Ordering::SeqCst);
        wait_until(&mut p, "the page to be served", |p| p.serving());
        assert!(p.progress().is_none());
        assert!(!p.notes().contains(&Note::RunCancelled), "{:?}", p.notes());
        p.close();

        // The same run, the window left open: it goes by itself when the page has been opened.
        let manifest = project("progress-flow-again");
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        wait_until(&mut p, "the page to be served", |p| p.serving());
        assert!(p.progress().is_none(), "the page is open: the window goes");
        p.close();
        println!("progress window: opened with the run, followed the build to its long step, closed by the developer without stopping the run, gone when the page opened");
    }

    /// Cancel: the build is told to stop and ends at its next step, its page is not written, nothing else builds until
    /// it has ended, the window says it is cancelling until then, and the next Run goes through.
    #[test]
    fn cancelling_a_run_ends_its_build_at_the_next_step_and_nothing_builds_until_it_has() {
        use crate::panels::run_progress::{Phase, Step};
        quiet();
        let manifest = project("progress-cancel");
        let backend = Staged::new();
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        wait_until(&mut p, "the build to reach its long step", |p| current_step(p) == Some(Step::Build(BuildStage::Generating)));

        assert!(!p.cancel(), "this run started no Backend: there is nothing for the caller to stop");
        assert_eq!(p.progress().map(|x| x.phase().clone()), Some(Phase::Cancelling));
        assert!(p.building() && p.active(), "the build still writes the folders");
        assert!(!p.start(launch(&manifest, backend.clone()), Intent::Show), "no second build while the first winds down");
        assert!(p.take_outbox().contains(&Note::RunCancelled), "the Output panel says the run was cancelled");

        backend.go.store(true, Ordering::SeqCst);
        wait_until(&mut p, "the cancelled build to end", |p| !p.building());
        assert!(p.progress().is_none(), "the window goes when the build has ended");
        assert_eq!(backend.cancelled.load(Ordering::SeqCst), 1);
        assert_eq!(backend.inner.builds.load(Ordering::SeqCst), 0, "a cancelled build writes no page");
        assert!(!p.notes().iter().any(|n| matches!(n, Note::BuildDone { .. } | Note::BuildFailed(_) | Note::Serving { .. } | Note::Opened { .. })), "{:?}", p.notes());
        assert!(!p.serving() && p.url().is_none());

        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show), "the next Run begins");
        wait_until(&mut p, "the next Run's page", |p| p.serving());
        assert_eq!(backend.inner.builds.load(Ordering::SeqCst), 1);
        p.close();
        println!("cancel: the build ended at its next step, wrote no page, blocked a second build while it wound down, and the next Run served its page");
    }

    /// A run that fails keeps its window, which says where and why, until the developer closes it.
    #[test]
    fn a_run_that_fails_keeps_its_window_until_it_is_closed() {
        use crate::panels::run_progress::{Phase, State};
        quiet();
        let manifest = project("progress-fail");
        let backend = Fake::new();
        *backend.fail.lock().unwrap() = Some(WebBuildError::Failed("webforms/main-form.cfrm:1: broken on purpose".into()));
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        wait_until(&mut p, "the failure", |p| p.progress().is_some_and(|x| matches!(x.phase(), Phase::Failed(_))));
        let progress = p.progress().unwrap();
        assert!(matches!(progress.phase(), Phase::Failed(Note::BuildFailed(why)) if why.contains("broken on purpose")), "{:?}", progress.phase());
        assert!(progress.rows().iter().any(|r| r.state == State::Failed), "the step it stopped at is marked");
        assert!(!p.active(), "nothing runs after a failure");
        p.dismiss_progress();
        assert!(p.progress().is_none(), "Close takes the window of a failed run away");
    }

    /// A Build has the window too (it takes as long), without the rows of the page server and the browser, and it goes
    /// when the page is built.
    #[test]
    fn a_build_has_a_progress_window_without_the_browser_rows() {
        use crate::panels::run_progress::Step;
        quiet();
        let manifest = project("progress-build");
        let backend = Staged::new();
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Build));
        let progress = p.progress().expect("the window opens with the build");
        assert!(!progress.shows_page() && progress.rows().iter().all(|r| !matches!(r.step, Step::Serve | Step::Open | Step::Backend)));
        backend.go.store(true, Ordering::SeqCst);
        wait_until(&mut p, "the build to end", |p| !p.building());
        assert!(p.progress().is_none(), "the page is built: the window goes");
        assert!(p.notes().iter().any(|n| matches!(n, Note::BuildDone { .. })));
    }

    /// `POST /__prc/log` as the served Preview script sends it.
    fn post_events(url: &str, body: &str) -> u16 {
        use std::io::{Read, Write};
        let port: u16 = url.trim_end_matches('/').rsplit(':').next().unwrap().parse().unwrap();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        write!(
            s,
            "POST /__prc/log HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nOrigin: http://127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        out.split_whitespace().nth(1).unwrap().parse().unwrap()
    }

    /// WASM-008 T36 (R13, R5, R3; AC12, AC4, AC2): what the page posts becomes
    /// Output lines with the form's name, a COBOL error with its unit and line,
    /// an update with how and how long; a flood is cut at 40 a poll.
    #[test]
    fn page_events_become_output_lines_with_the_form_008() {
        quiet();
        let manifest = project("events");
        let dir = manifest.parent().unwrap().to_path_buf();
        let mut p = WebPreview::default();
        assert!(p.start(launch(&manifest, Fake::new()), Intent::Show));
        wait_until(&mut p, "the Preview to be showing", |p| p.serving());
        let url = p.url().unwrap();
        let _ = p.take_outbox();
        let batch = r#"[{"event":"console","level":"error","text":"boom","form":"MAIN-FORM"},
            {"event":"error","message":"x is not defined","source":"app.js","line":12,"form":"MAIN-FORM"},
            {"event":"cobol-error","form":"ORDERS","unit":"BTN-SAVE-CLICK","line":41,"code":"EC-SIZE","message":"size error on WS-TOTAL"},
            {"event":"updated","how":"stylesheet","ms":18.4,"form":"MAIN-FORM"},
            {"event":"updated","how":"program","ms":95.0,"form":"MAIN-FORM"}]"#;
        assert_eq!(post_events(&url, batch), 204);
        p.poll(Instant::now());
        let en = Language::English.tr();
        let lines: Vec<String> = p.take_outbox().iter().flat_map(|n| n.lines(&en)).collect();
        for l in &lines {
            println!("  output: {l}");
        }
        assert_eq!(lines.len(), 5, "{lines:?}");
        assert!(lines[0].starts_with("MAIN-FORM: ") && lines[0].contains("boom"));
        assert!(lines[1].starts_with("MAIN-FORM: ") && lines[1].contains("x is not defined (app.js:12)"));
        assert!(lines[2].starts_with("ORDERS: ") && lines[2].contains("(BTN-SAVE-CLICK:41)") && lines[2].contains("size error on WS-TOTAL"));
        assert!(lines[3].contains("18.4 ms") && lines[3].contains("stylesheet"));
        assert!(lines[4].contains("95.0 ms") && lines[4].contains("new program"));
        for &lang in Language::ALL {
            for n in p.notes().iter().rev().take(5) {
                let t = n.text(&lang.tr());
                assert!(!t.contains("{}") && !t.trim().is_empty(), "{lang:?}: {t}");
            }
        }

        // A flood: two posts of 40 between two polls; 40 reach the Output panel.
        let forty = format!("[{}]", vec![r#"{"event":"console","level":"log","text":"again","form":"MAIN-FORM"}"#; 40].join(","));
        assert_eq!(post_events(&url, &forty), 204);
        assert_eq!(post_events(&url, &forty), 204);
        p.poll(Instant::now());
        let flood = p.take_outbox().len();
        assert_eq!(flood, CHATTER_PER_POLL, "a flood stays at {CHATTER_PER_POLL} a poll");
        p.poll(Instant::now());
        assert!(p.take_outbox().is_empty(), "the rest of the burst was dropped");
        println!("page events: 5 kinds became 5 Output lines; a burst of 80 gave {flood} lines");
        p.close();
        assert_eq!(p.take_outbox(), vec![Note::PreviewStopped]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// WASM-008 T35 (R12, R16; AC11, AC15): Preview and Run open the browser
    /// the project names, else the system's default; a named browser that is
    /// not there, a path that is missing or not confirmed, falls back to the
    /// default and says so; a second Preview reuses the address; no helper
    /// process is ever started.
    #[cfg(unix)]
    #[test]
    fn preview_opens_the_projects_browser_reuses_its_address_and_starts_no_helper() {
        quiet();
        let manifest = project("browser");
        let dir = manifest.parent().unwrap().to_path_buf();
        let (helper, mark) = marking_helper(&dir);
        std::env::set_var(preview::HELPER_ENV, &helper);
        let backend = Fake::new();
        let run = |choice: BrowserChoice, confirmed: bool| {
            let mut p = WebPreview::default();
            let mut l = launch(&manifest, backend.clone());
            l.browser = choice;
            l.path_confirmed = confirmed;
            assert!(p.start(l, Intent::Show));
            wait_until(&mut p, "the page to be opened", |p| p.opened().is_some() || p.notes().iter().any(|n| matches!(n, Note::ServerFailed(_))));
            p
        };

        let p = run(BrowserChoice::System, false);
        let (url, used) = p.opened().unwrap().clone();
        assert_eq!(used, BrowserChoice::System);
        assert!(p.notes().contains(&Note::Opened { browser: String::new(), url: url.clone() }));
        println!("no setting      -> the system browser at {url}");
        // One Preview serves the project's page at a time (its port is the project's): the one that is done is closed
        // before the next runs, as the IDE does.
        drop(p);

        let firefox = preview::KnownBrowser::Firefox;
        let p = run(BrowserChoice::Named(firefox), false);
        if firefox.is_present() {
            assert_eq!(p.opened().unwrap().1, BrowserChoice::Named(firefox));
            println!("firefox         -> Firefox");
        } else {
            assert_eq!(p.opened().unwrap().1, BrowserChoice::System);
            assert!(p.notes().iter().any(|n| matches!(n, Note::BrowserFailed { name, .. } if name == "Firefox")), "{:?}", p.notes());
            println!("firefox         -> not on this machine: BrowserFailed, then the system browser");
        }
        drop(p);
        if let Some(present) = preview::KnownBrowser::ALL.into_iter().find(|b| b.is_present()) {
            let p = run(BrowserChoice::Named(present), false);
            assert_eq!(p.opened().unwrap().1, BrowserChoice::Named(present));
            assert!(p.notes().iter().any(|n| matches!(n, Note::Opened { browser, .. } if browser == present.name())));
            println!("{:<15} -> {} (present here)", present.id(), present.name());
        }

        let missing = BrowserChoice::Path(PathBuf::from("/definitely/not/a/browser"));
        let p = run(missing.clone(), true);
        assert_eq!(p.opened().unwrap().1, BrowserChoice::System);
        assert!(p.notes().iter().any(|n| matches!(n, Note::BrowserFailed { name, .. } if name == "/definitely/not/a/browser")), "{:?}", p.notes());
        println!("a missing path  -> BrowserFailed naming it, then the system browser");
        drop(p);

        let unconfirmed = BrowserChoice::Path(std::env::current_exe().unwrap());
        let p = run(unconfirmed, false);
        assert_eq!(p.opened().unwrap().1, BrowserChoice::System, "an unconfirmed path is never started");
        assert!(p.notes().iter().any(|n| matches!(n, Note::BrowserNotConfirmed { .. })), "{:?}", p.notes());
        println!("unconfirmed path -> BrowserNotConfirmed, then the system browser");
        drop(p);

        // Preview again: the same address, no new build, no new server.
        let mut p = run(BrowserChoice::System, false);
        let first = p.url().unwrap();
        let builds = backend.builds.load(Ordering::SeqCst);
        assert!(p.start(launch(&manifest, backend.clone()), Intent::Show));
        assert!(!p.building(), "nothing is built again");
        assert_eq!(p.url().unwrap(), first);
        assert_eq!(p.opened().unwrap().0, first, "the same address is opened again");
        assert_eq!(backend.builds.load(Ordering::SeqCst), builds);
        assert_eq!(p.notes().iter().filter(|n| matches!(n, Note::Opened { .. })).count(), 2);
        println!("Preview again   -> {first} reused, {builds} builds in all");

        std::thread::sleep(Duration::from_millis(200));
        assert!(!mark.exists(), "the interactive Preview started the web-view helper");
        std::env::remove_var(preview::HELPER_ENV);
        let _ = std::fs::remove_dir_all(&dir);
        println!("no helper process was started by any Preview (its mark is absent)");
    }

    // ── WASM-008 T47: the acceptance criteria on the real build, in the headless helper ──

    /// The helper the workspace built (`cargo build -p cobolt-web-preview`), beside
    /// the test binaries' folder: `target/<profile>/prc-web-preview`.
    fn built_helper() -> Option<PathBuf> {
        let exe = std::env::current_exe().ok()?;
        let p = exe.parent()?.parent()?.join(preview::HELPER_NAME);
        p.is_file().then_some(p)
    }

    /// The real generator with the repository's committed player (outside an
    /// install `web_player_dir()` is `assets/web-player` of the working folder),
    /// which refuses on purpose while `fail` is set — AC5's stand-in.
    #[derive(Default)]
    struct RealBuild {
        builds: AtomicUsize,
        fail: std::sync::atomic::AtomicBool,
    }

    impl WebBuildBackend for RealBuild {
        fn name(&self) -> &str {
            "generator"
        }

        fn bundle_dir(&self, request: &WebBuildRequest) -> PathBuf {
            cobolt_project_tools::web::generator::GeneratorBackend.bundle_dir(request)
        }

        fn build(&self, request: &WebBuildRequest) -> Result<BuildReport, WebBuildError> {
            self.builds.fetch_add(1, Ordering::SeqCst);
            if self.fail.load(Ordering::SeqCst) {
                return Err(WebBuildError::Refused(vec!["webforms/main-form.wcfrm:3: broken on purpose by the test".into()]));
            }
            let mut request = request.clone();
            request.player_dir = Some(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/web-player"));
            cobolt_project_tools::web::generator::GeneratorBackend.build(&request)
        }
    }

    /// A form with a label, a greeting button and a button whose handler
    /// performs a paragraph that performs itself, 513 levels deep (a COBOL run-time error, with its unit and line;
    /// a subscript past its table no longer stops a module, WASM-PARITY #69).
    fn hello_form(caption: &str) -> String {
        let event = |control: &str, data: &str, body: &str| {
            format!(
                "<Event name=\"onClick\" paragraph=\"{control}--ONCLICK\"><![CDATA[       ENVIRONMENT DIVISION.\n       DATA DIVISION.\n{data}       PROCEDURE DIVISION.\n{body}]]></Event>"
            )
        };
        let greet = event("BTN-GREET", "", "           MOVE \"Hello\" TO LBL-OUT::Caption.\n");
        let fail = event("BTN-ERR", "", "           PERFORM DEEP.\n       DEEP.\n           PERFORM DEEP.\n");
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<Form name="main-form" title="Hello" width="900" height="600" index-base="1" main-form="true">
  <Control id="LBL-OUT" type="Label" x="50" y="40" w="300" h="30"><Property name="Caption">{caption}</Property></Control>
  <Control id="BTN-GREET" type="Button" x="50" y="100" w="120" h="30" tab-order="1"><Property name="Caption">Greet</Property>{greet}</Control>
  <Control id="BTN-ERR" type="Button" x="200" y="100" w="120" h="30" tab-order="2"><Property name="Caption">Fail</Property>{fail}</Control>
</Form>
"#
        )
    }

    /// Poll the Preview and the helper together until `pick` answers.
    fn drive<T>(
        p: &mut WebPreview,
        s: &mut preview::PreviewSession,
        seen: &mut Vec<preview::Event>,
        secs: u64,
        what: &str,
        mut pick: impl FnMut(&[preview::Event], &WebPreview) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            p.poll(Instant::now());
            seen.extend(s.poll());
            if let Some(t) = pick(seen, p) {
                return t;
            }
            assert!(Instant::now() < deadline, "timed out waiting for {what}; notes: {:?}; events: {seen:?}", p.notes());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Poll the Preview alone until `done` (a real build takes seconds, not the 30 s of `wait_until`'s fake clock).
    fn drive_preview(p: &mut WebPreview, secs: u64, what: &str, mut done: impl FnMut(&WebPreview) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(secs);
        while !done(p) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}; notes: {:?}", p.notes());
            p.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// WASM-008 T47 (AC11, AC12, AC5, AC14): the Preview on the real Web Build
    /// (the generator and the committed player), its browser launch decided
    /// with `PRC_PREVIEW_NO_BROWSER`, and the page it serves driven in the
    /// headless helper. Skips with a printed reason when the helper is not
    /// built or there is no web view, unless `PRC_REQUIRE_WEBVIEW=1`.
    #[test]
    fn acceptance_on_the_real_build_in_the_headless_helper_008() {
        use cobolt_project_tools::web::preview::{Emulation, Event, PreviewSession};
        use serde_json::json;
        quiet();
        let require = std::env::var("PRC_REQUIRE_WEBVIEW").as_deref() == Ok("1");
        let Some(helper) = built_helper() else {
            assert!(!require, "PRC_REQUIRE_WEBVIEW=1 and the helper is not built (cargo build -p cobolt-web-preview)");
            println!("skipped: the helper is not built (cargo build -p cobolt-web-preview)");
            return;
        };
        let en = Language::English.tr();

        // ── AC11: the Preview of a Web project opens the browser; a click in the page works ──
        let dir = scratch("t47-web");
        std::fs::create_dir_all(dir.join("webforms")).unwrap();
        let manifest = dir.join("Hello.project.toml");
        std::fs::write(
            &manifest,
            "[project]\nname = \"Hello.project\"\nversion = \"1.0.0\"\nmain = \"\"\nkind = \"web\"\n\n[files]\nforms = [\"webforms/main-form.wcfrm\"]\n\n[web]\nmulti_memory = true\n",
        )
        .unwrap();
        std::fs::write(dir.join("webforms/main-form.wcfrm"), hello_form("Ready")).unwrap();
        std::fs::write(dir.join("webforms/application.css"), ".pr-form-root { letter-spacing: 0px }\n").unwrap();
        let backend = Arc::new(RealBuild::default());
        let mut l = launch(&manifest, backend.clone());
        l.name = "Hello".into();
        l.has_backend = false;
        let mut p = WebPreview::default();
        let t = Instant::now();
        assert!(p.start(l.clone(), Intent::Show));
        drive_preview(&mut p, 300, "the Preview to be opened", |p| p.opened().is_some() || !p.active());
        let (url, choice) = p.opened().cloned().unwrap_or_else(|| panic!("not opened: {:?}", p.notes()));
        assert_eq!(choice, BrowserChoice::System);
        println!("AC11: default -> {:?} ({} ms, real build)", Note::Opened { browser: String::new(), url: url.clone() }.text(&en), t.elapsed().as_millis());
        if let Some(present) = preview::KnownBrowser::ALL.into_iter().find(|b| b.is_present()) {
            let mut named = l.clone();
            named.browser = BrowserChoice::Named(present);
            assert!(p.start(named, Intent::Show), "the same Preview, opened again");
            assert_eq!(p.opened().unwrap().1, BrowserChoice::Named(present));
            println!("AC11: named   -> {}", p.notes().last().unwrap().text(&en));
        }
        let builds_at_open = backend.builds.load(Ordering::SeqCst);

        // A page script that throws, as an application's own script can (the bundle's CSP takes `'self'` only).
        let root = p.live.as_ref().unwrap().server.root().to_path_buf();
        std::fs::write(root.join("thrower.js"), "setTimeout(function () { throw new Error('thrown on purpose by the test'); }, 300);\n").unwrap();
        let index = std::fs::read_to_string(root.join("index.html")).unwrap();
        std::fs::write(root.join("index.html"), index.replacen("</body>", "<script src=\"/thrower.js\"></script></body>", 1)).unwrap();

        let page = format!("{url}?pr-form=main-form");
        let mut s = PreviewSession::start(&page, 900, 600, &Emulation::default(), &helper).unwrap();
        match s.ready(Duration::from_secs(30)) {
            Ok(visible) => assert_eq!(visible, Some(false), "AC15: no window on show"),
            Err(e) => {
                p.close();
                let _ = std::fs::remove_dir_all(&dir);
                assert!(!require, "PRC_REQUIRE_WEBVIEW=1 and no web view: {e}");
                println!("skipped: no web view on this system ({e})");
                return;
            }
        }
        let mut seen: Vec<Event> = Vec::new();
        let (values, _, errors) = s
            .script(vec![json!({"wait": {"control": "BTN-GREET"}}), json!({"click": {"control": "BTN-GREET"}}), json!({"get": {"control": "LBL-OUT", "property": "Caption"}})], 30)
            .unwrap();
        assert_eq!(values, vec![json!("Hello")], "AC11: a scripted click changed the label ({errors:?})");
        println!("AC11: a click on BTN-GREET in the served page set LBL-OUT to \"Hello\"; the Preview itself starts no helper (T35's assertion)");

        // ── AC12: console, uncaught and COBOL errors carry the form; they reach the Output notes ──
        let (_, _, errors) = s.script(vec![json!({"click": {"control": "BTN-ERR"}}), json!({"wait": {"ms": 600}})], 30).unwrap();
        println!("AC12: the page's own errors during the click: {errors:?}");
        let page_events: Vec<PageEvent> = drive(&mut p, &mut s, &mut seen, 30, "the page's error events", |seen, _| {
            let got: Vec<PageEvent> = seen
                .iter()
                .filter_map(|e| match e {
                    Event::Page(pe @ PageEvent::Console { level, .. }) if level == "error" => Some(pe.clone()),
                    Event::Page(pe @ (PageEvent::Error { .. } | PageEvent::CobolError { .. })) => Some(pe.clone()),
                    _ => None,
                })
                .collect();
            let has = |f: &dyn Fn(&PageEvent) -> bool| got.iter().any(f);
            (has(&|e| matches!(e, PageEvent::Console { .. }))
                && has(&|e| matches!(e, PageEvent::Error { message, .. } if message.contains("thrown on purpose")))
                && has(&|e| matches!(e, PageEvent::CobolError { .. })))
            .then_some(got)
        });
        // Inside the helper the Preview script posts over `window.ipc` (T33); in a browser the same JSON
        // goes to `/__prc/log`. It is posted there as the browser would, and read back as Output notes.
        let _ = p.take_outbox();
        let body = format!("[{}]", page_events.iter().map(PageEvent::to_line).collect::<Vec<_>>().join(","));
        assert_eq!(post_events(&url, &body), 204);
        p.poll(Instant::now());
        let lines: Vec<String> = p.take_outbox().iter().flat_map(|n| n.lines(&en)).collect();
        for l in &lines {
            println!("AC12: output: {l}");
        }
        for e in &page_events {
            let (form, kind) = match e {
                PageEvent::Console { form, .. } => (form, "console.error"),
                PageEvent::Error { form, .. } => (form, "thrown error"),
                PageEvent::CobolError { form, .. } => (form, "COBOL run-time error"),
                PageEvent::Updated { form, .. } => (form, "update"),
            };
            assert!(!form.is_empty(), "{kind} carries its form: {e:?}");
            assert!(lines.iter().any(|l| l.starts_with(&format!("{form}: "))), "{kind} reached the Output with its form: {lines:?}");
        }
        let cobol = page_events.iter().find_map(|e| if let PageEvent::CobolError { unit, line, .. } = e { Some((unit.clone(), *line)) } else { None }).unwrap();
        assert!(!cobol.0.is_empty(), "the COBOL error names its unit: {page_events:?}");
        println!("AC12: the COBOL run-time error's unit {:?}, line {}", cobol.0, cobol.1);

        // ── AC12: a property, a class rule and the stylesheet arrive in place — no page reload ──
        let loads = |seen: &[Event]| seen.iter().filter(|e| matches!(e, Event::Loading { .. })).count();
        let mut measured: Vec<(String, String, f64)> = Vec::new();
        let mut in_place = |p: &mut WebPreview, s: &mut PreviewSession, seen: &mut Vec<Event>, kind: &str, change: &dyn Fn(&mut WebPreview)| {
            let from = seen.len();
            change(p);
            let (how, ms) = drive(p, s, seen, 180, kind, |seen, _| {
                seen[from..].iter().find_map(|e| match e {
                    Event::Page(PageEvent::Updated { how, ms, .. }) if how != "unchanged" => Some((how.clone(), *ms)),
                    _ => None,
                })
            });
            // A reload would follow at once: give it the time to show.
            let until = Instant::now() + Duration::from_millis(600);
            while Instant::now() < until {
                seen.extend(s.poll());
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(how != "reload" && how != "unmounted", "{kind}: {how}");
            assert_eq!(loads(&seen[from..]), 0, "{kind}: the page did not load again ({how}); events: {:?}", &seen[from..]);
            measured.push((kind.to_owned(), how, ms));
        };
        let loads_before = loads(&seen);
        for n in 1..=5 {
            let form = dir.join("webforms/main-form.wcfrm");
            in_place(&mut p, &mut s, &mut seen, &format!("property {n}/5"), &|_| std::fs::write(&form, hello_form(&format!("Ready {n}"))).unwrap());
            let (values, _, _) = s.script(vec![json!({"get": {"control": "LBL-OUT", "property": "Caption"}})], 30).unwrap();
            assert_eq!(values, vec![json!(format!("Ready {n}"))], "the new Caption is on the page");
        }
        let css = dir.join("webforms/application.css");
        in_place(&mut p, &mut s, &mut seen, "class rule", &|_| std::fs::write(&css, ".pr-form-root { letter-spacing: 1px }\n").unwrap());
        let sheet = "#LBL-OUT { word-spacing: 7px }\n";
        std::fs::write(dir.join("webforms/main-form.css"), sheet).unwrap();
        in_place(&mut p, &mut s, &mut seen, "stylesheet", &|p| assert!(p.apply_form_stylesheet("main-form", sheet, &[]), "{:?}", p.notes()));
        drop(in_place);
        let (values, _, _) = s.script(vec![json!({"get": {"control": "LBL-OUT", "property": "Caption"}})], 30).unwrap();
        assert_eq!(values, vec![json!("Ready 5")], "the stylesheet restarted nothing");
        for (kind, how, ms) in &measured {
            println!("AC12: {kind:<14} -> updated in place, how = {how:?}, {ms:.1} ms (D6's working 500 ms; Q5 to confirm)");
        }
        assert_eq!(loads(&seen), loads_before, "no reload across the 7 changes");
        let builds_now = backend.builds.load(Ordering::SeqCst);
        println!("AC12: 7 of 7 changes in place, 5 of 5 property changes; {} builds after the first; page loads {}", builds_now - builds_at_open, loads(&seen));

        // ── AC5: a failed build keeps the last good page and draws its errors over it ──
        backend.fail.store(true, Ordering::SeqCst);
        std::fs::write(dir.join("webforms/main-form.wcfrm"), hello_form("Broken")).unwrap();
        drive_preview(&mut p, 120, "the refused build", |p| p.notes().iter().any(|n| matches!(n, Note::BuildRefused(_))));
        let (values, _, errors) = s
            .script(
                vec![
                    json!({"wait": {"control": "preview-errors"}}),
                    json!({"text": {"control": "preview-errors"}}),
                    json!({"get": {"control": "LBL-OUT", "property": "Caption"}}),
                ],
                30,
            )
            .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        let overlay = values[0].as_str().unwrap_or_default().to_owned();
        assert!(overlay.contains(en.pk_page_errors_title) && overlay.contains("broken on purpose by the test"), "AC5: the overlay: {overlay:?}");
        assert_eq!(values[1], json!("Ready 5"), "AC5: the last good bundle is still the page");
        println!("AC5: the overlay read back: {:?}; LBL-OUT still {}", overlay.replace('\n', " | "), values[1]);
        backend.fail.store(false, Ordering::SeqCst);
        s.close();

        // AC14, plan §9: `/__prc/phone` carries the bundle's isolation headers, so a same-origin frame is
        // isolated whenever the bundle is — here a Web bundle served `require-corp`.
        let isolation = WebBuildRequest::from_manifest(&manifest).unwrap().web.isolation;
        assert_ne!(isolation, Isolation::Off);
        let server = &p.live.as_ref().unwrap().server;
        server.set_phone(Some(PhoneFrame { width: 390, height: 844 }));
        let mut s = PreviewSession::start(&server.phone_url(), 600, 1000, &Emulation::default(), &helper).unwrap();
        assert_eq!(s.ready(Duration::from_secs(30)).unwrap(), Some(false));
        let (values, _, errors) = s
            .script(
                vec![
                    json!({"wait": {"control": "phone-frame"}}),
                    json!({"page": {"property": "innerWidth", "frame": "phone-frame"}}),
                    json!({"page": {"property": "crossOriginIsolated", "frame": "phone-frame"}}),
                    json!({"page": {"property": "crossOriginIsolated"}}),
                ],
                30,
            )
            .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        println!("AC14: a {} bundle at /__prc/phone: frame innerWidth {}, crossOriginIsolated {} in the frame, {} around it", isolation.as_str(), values[0], values[1], values[2]);
        assert_eq!(values, vec![json!(390), json!(true), json!(true)], "the frame keeps the bundle's isolation");
        s.close();
        p.close();
        let _ = std::fs::remove_dir_all(&dir);

        // ── AC14: no device → the phone page; the application in its frame at the phone's width, isolated ──
        let dir = scratch("t47-mobile");
        std::fs::create_dir_all(dir.join("mobileforms")).unwrap();
        let manifest = dir.join("Phone.project.toml");
        std::fs::write(
            &manifest,
            "[project]\nname = \"Phone.project\"\nversion = \"1.0.0\"\nmain = \"\"\nkind = \"mobile\"\n\n[files]\nforms = [\"mobileforms/main-form.mcfrm\"]\n\n[mobile]\nplatform = \"android\"\ndevice = \"phone\"\norientation = \"portrait\"\nmulti_memory = true\n",
        )
        .unwrap();
        std::fs::write(dir.join("mobileforms/main-form.mcfrm"), hello_form("Phone")).unwrap();
        let mut l = launch(&manifest, backend.clone());
        l.kind = ProjectKind::Mobile;
        l.has_backend = false;
        l.platform = Some(MobilePlatform::Android);
        l.device = Some(DeviceClass::Phone);
        l.orientation = Some(Orientation::Portrait);
        let mut p = WebPreview::default();
        assert!(p.start(l, Intent::Show));
        drive_preview(&mut p, 300, "the phone page to be opened", |p| p.opened().is_some() || !p.active());
        let (phone, _) = p.opened().cloned().unwrap_or_else(|| panic!("not opened: {:?}", p.notes()));
        assert!(phone.ends_with(devserver::PHONE_PATH), "{phone}");
        let preset = presets::default_for(ProjectKind::Mobile, Some(DeviceClass::Phone)).viewport(false);
        let mut s = PreviewSession::start(&phone, 600, 1000, &Emulation::default(), &helper).unwrap();
        assert_eq!(s.ready(Duration::from_secs(30)).unwrap(), Some(false));
        let (values, _, errors) = s
            .script(
                vec![
                    json!({"wait": {"control": "phone-frame"}}),
                    json!({"page": {"property": "innerWidth", "frame": "phone-frame"}}),
                    json!({"page": {"property": "crossOriginIsolated", "frame": "phone-frame"}}),
                    json!({"page": {"property": "location.pathname", "frame": "phone-frame"}}),
                    json!({"page": {"property": "location.pathname"}}),
                ],
                30,
            )
            .unwrap();
        assert!(errors.is_empty(), "{errors:?}");
        println!("AC14: {phone}: frame innerWidth {}, crossOriginIsolated {}, frame at {}, page at {} (preset {} x {})", values[0], values[1], values[2], values[3], preset.width, preset.height);
        assert_eq!(values[0], json!(preset.width), "AC14: the frame is the preset's CSS width");
        // A Mobile bundle is served without isolation headers (WASM-017: a shell serves none,
        // `WebBuildRequest::from_manifest`); the frame is isolated exactly as the page alone would be.
        let isolated = WebBuildRequest::from_manifest(&manifest).unwrap().web.isolation != Isolation::Off;
        assert_eq!(values[1], json!(isolated), "AC14: the frame keeps the bundle's isolation");
        assert_eq!(values[2], json!("/"), "the application runs in the frame");
        assert_eq!(values[3], json!(devserver::PHONE_PATH));
        assert!(p.notes().iter().any(|n| matches!(n, Note::NotTheDevice { width, .. } if *width == preset.width)), "{:?}", p.notes());
        s.close();
        p.close();
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── the Backend during a Preview (WASM-008 R6) ──

    /// `127.0.0.1:PORT` for a free port: the port a test project defines for its Backend.
    fn free_listen() -> String {
        format!("127.0.0.1:{}", devbackend::free_loopback_port().expect("a free port"))
    }

    /// A Web project with a Backend, made by the IDE's own scaffold; its
    /// `backend.toml` listens on `listen`, its manifest names `backend_url`.
    fn backend_project(tag: &str, listen: &str, backend_url: &str) -> PathBuf {
        let dir = scratch(tag).join("Shop");
        use cobolt_project_tools::create::{create_project_with, CreateRequest, BACKEND_CONFIG};
        create_project_with(&dir, &CreateRequest::new("Shop").template("web")).expect("a Web project");
        std::fs::write(dir.join(BACKEND_CONFIG), format!("[server]\nlisten = \"{listen}\"\n")).unwrap();
        let manifest = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| p.to_string_lossy().ends_with(".project.toml"))
            .expect("a manifest");
        if !backend_url.is_empty() {
            let text = std::fs::read_to_string(&manifest).unwrap();
            let mut doc: toml_edit::DocumentMut = text.parse().unwrap();
            doc["web"]["backend_url"] = toml_edit::value(backend_url);
            std::fs::write(&manifest, doc.to_string()).unwrap();
        }
        manifest
    }

    /// `target/<profile>/rcrun` (built by `cargo build -p cobolt-cli --bin rcrun`).
    fn built_rcrun() -> PathBuf {
        let exe = std::env::current_exe().unwrap();
        let rcrun = exe.parent().and_then(|d| d.parent()).unwrap().join(format!("rcrun{}", std::env::consts::EXE_SUFFIX));
        assert!(rcrun.exists(), "{} is missing: run `cargo build -p cobolt-cli --bin rcrun` first", rcrun.display());
        rcrun
    }

    /// A free port of `range`, a share of the ports these tests may use (8450-8469):
    /// each test its own share, so tests running together never pick the same one.
    fn free_test_port(range: std::ops::Range<u16>) -> u16 {
        range.clone().find(|p| devbackend::loopback_port_is_free(*p)).unwrap_or_else(|| panic!("no free port in {range:?}"))
    }

    /// What the IDE does every frame, until `done`: the Backend's events to the Preview, then the Preview.
    fn pump_until(p: &mut WebPreview, ide: &mut Option<BackendRun>, what: &str, secs: u64, mut done: impl FnMut(&WebPreview) -> bool) -> Vec<BackendEvent> {
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut events = Vec::new();
        while !done(p) {
            assert!(Instant::now() < deadline, "timed out waiting for {what}; notes: {:?}; events: {events:?}", p.notes());
            events.extend(p.pump_backend(ide));
            p.poll(Instant::now());
            std::thread::sleep(Duration::from_millis(20));
        }
        events
    }

    fn get_health(url: &str) -> String {
        use std::io::{Read, Write};
        let port: u16 = url.trim_start_matches("ws://127.0.0.1:").split('/').next().unwrap().parse().unwrap();
        let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        write!(s, "GET /health HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").unwrap();
        let mut raw = String::new();
        let _ = s.read_to_string(&mut raw);
        raw
    }

    /// With the inspector set, the page is built for the proxy's address, not the Backend's, and a call to
    /// the proxy reaches the real Backend and is recorded.
    #[test]
    fn with_the_inspector_the_page_calls_the_proxy_and_the_proxy_calls_the_backend() {
        quiet();
        let rcrun = built_rcrun();
        let manifest = backend_project("be-inspect", &free_listen(), "");
        let backend = Fake::new();
        let inspector = Inspector::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        p.set_inspector(inspector.clone());
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(true));
        pump_until(&mut p, &mut ide, "the page to be served", 90, |p| p.serving());
        let real = ide.as_ref().and_then(|r| r.url()).unwrap().to_owned();
        let proxy = p.proxy_url().expect("a proxy");
        assert_ne!(proxy, real);
        assert_eq!(*backend.urls.lock().unwrap(), [proxy.clone()], "the page is built for the proxy");
        assert!(get_health(&proxy).starts_with("HTTP/1.1 200"), "the proxy reaches the Backend");
        // The page's own way in: a WebSocket with the page's Origin, speaking the Backend's protocol, through the proxy.
        {
            use tungstenite::client::IntoClientRequest;
            let origin = p.url().unwrap().trim_end_matches('/').to_owned();
            let port: u16 = proxy.trim_start_matches("ws://127.0.0.1:").split('/').next().unwrap().parse().unwrap();
            let mut request = proxy.as_str().into_client_request().unwrap();
            request.headers_mut().insert("Origin", origin.parse().unwrap());
            let stream = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let (mut ws, _) = tungstenite::client::client(request, stream).expect("the Backend accepts the page's origin through the proxy");
            ws.send(tungstenite::Message::text("{\"t\":\"hello\",\"protocol\":1,\"contract\":\"\",\"client\":\"test\"}")).unwrap();
            let reply = ws.read().expect("the Backend's hello");
            let tungstenite::Message::Text(reply) = reply else { panic!("a text hello, got {reply:?}") };
            assert!(reply.as_str().contains("\"t\":\"hello\""), "{}", reply.as_str());
            let seen = inspector.entries();
            let texts: Vec<_> = seen.iter().filter(|e| e.kind == cobolt_project_tools::web::inspector::Kind::Text).collect();
            assert_eq!(texts.len(), 2, "the call and the reply were recorded: {seen:?}");
            assert!(seen.iter().any(|e| e.kind == cobolt_project_tools::web::inspector::Kind::Handshake && e.headers.iter().any(|(k, v)| k.eq_ignore_ascii_case("origin") && *v == origin)));
            println!("WebSocket through the proxy with the page's Origin: hello answered ({} bytes), {} entries recorded", reply.as_str().len(), seen.len());
        }
        let seen = inspector.entries();
        assert!(seen.iter().any(|e| e.line.starts_with("GET /health")) && seen.iter().any(|e| e.line.starts_with("HTTP/1.1 200")), "{seen:?}");
        println!("page -> {proxy} -> Backend {real}: {} entries recorded", seen.len());
        ide.take().unwrap().stop();
    }

    /// The manifest names no Backend address: Run starts the Backend on the
    /// port of `backend.toml`, waits for it, and builds the page for the
    /// address it reports; nothing is built before it listens.
    #[test]
    fn a_preview_starts_the_backend_waits_for_it_and_builds_the_page_for_where_it_listens() {
        quiet();
        let rcrun = built_rcrun();
        let port = free_test_port(8450..8455);
        let manifest = backend_project("be-start", &format!("127.0.0.1:{port}"), "");
        let backend = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        let t = Instant::now();
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(true));
        assert!(p.awaiting_backend() && p.active() && ide.is_some());
        assert_eq!(backend.builds.load(Ordering::SeqCst), 0, "nothing is built before the Backend listens");
        assert!(matches!(&p.notes()[0], Note::BackendStarting { listen, .. } if *listen == format!("127.0.0.1:{port}")), "{:?}", p.notes());
        // The progress window opens with the run, at the Backend, and knows that this run started it.
        let progress = p.progress().expect("the progress window opens with the run");
        assert!(progress.backend_started(), "this run started the Backend");
        assert_eq!(progress.current(), Some(crate::panels::run_progress::Step::Backend));
        let events = pump_until(&mut p, &mut ide, "the page to be served", 90, |p| p.serving());
        assert!(p.progress().is_none(), "the page is open: the window of the run goes");
        let url = format!("ws://127.0.0.1:{port}/ws");
        assert!(events.contains(&BackendEvent::Listening(url.clone())), "{events:?}");
        assert_eq!(*backend.urls.lock().unwrap(), [url.clone()], "the page is built for the address the Backend reports");
        assert_eq!(p.baked_backend_url(), Some(url.as_str()));
        assert!(p.notes().contains(&Note::BackendReady { url: url.clone() }));
        assert!(!p.notes().contains(&Note::BackendOff), "{:?}", p.notes());
        assert!(get_health(&url).starts_with("HTTP/1.1 200"), "the Backend answers where the page calls");
        // WASM-013 R12: the Backend was told the page's origin before it started, and the page is served on exactly that port.
        let page_url = p.url().unwrap();
        assert_eq!(ide.as_ref().unwrap().page_origin.as_deref(), Some(page_url.trim_end_matches('/')), "the Backend accepts the origin the page is served from");
        println!("backend listening and the page served {} ms after Run; built for {url}", t.elapsed().as_millis());
        // WASM-008 R6: the served config.json names the Backend and carries its token; the file does not.
        let root = p.live.as_ref().unwrap().server.root().to_path_buf();
        let on_disk = br#"{"backend":{"origins":[],"unsafe_plain_ws":false}}"#;
        std::fs::write(root.join("config.json"), on_disk).unwrap();
        let page = p.url().unwrap();
        let served = |p: &mut WebPreview, ide: &mut Option<BackendRun>| {
            let _ = p.pump_backend(ide);
            serde_json::from_str::<serde_json::Value>(&http_get(&page, "/config.json")).unwrap()
        };
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut config = served(&mut p, &mut ide);
        while config["backend"].get("dev_token").is_none() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(20));
            config = served(&mut p, &mut ide);
        }
        let token = ide.as_ref().and_then(|r| r.token()).expect("the token was printed").to_owned();
        assert_eq!(config["backend"]["dev_token"], serde_json::json!(token), "{config}");
        assert_eq!(config["backend"]["unsafe_plain_ws"], serde_json::json!(true));
        assert_eq!(config["backend"]["origins"], serde_json::json!([url]));
        assert_eq!(std::fs::read(root.join("config.json")).unwrap(), on_disk.to_vec(), "the bundle is not touched");
        let mut stack = vec![root.clone()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                let path = e.path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    assert!(!String::from_utf8_lossy(&std::fs::read(&path).unwrap()).contains(&token), "{} carries the token", path.display());
                }
            }
        }
        let en = Language::English.tr();
        assert!(events.iter().all(|e| !matches!(e, BackendEvent::Line(l) if l.contains(&token))), "a line carried the token");
        assert!(p.notes().iter().all(|n| !n.text(&en).contains(&token)), "a note carried the token");
        assert!(p.notes().contains(&Note::TokenUnused { url: url.clone() }), "why calls will be refused: {:?}", p.notes());
        println!("served config.json carries the development token; config.json on disk byte-identical; no line or note carries it");
        // A rebuild after a change keeps the address.
        std::fs::write(manifest.parent().unwrap().join("webforms/extra.css"), "x{}").unwrap();
        pump_until(&mut p, &mut ide, "a rebuild", 30, |_| backend.builds.load(Ordering::SeqCst) >= 2);
        assert_eq!(backend.urls.lock().unwrap()[1], url, "a rebuild keeps the Backend's address");
        // Stopping the Preview stops the Backend it started (the IDE's rule in `show_web_preview`).
        p.close();
        // A rebuild that was under way is told to stop and ends at its next step: until it has, nothing else may build.
        pump_until(&mut p, &mut ide, "the rebuild that was under way to end", 30, |p| !p.active());
        ide.take().unwrap().stop();
        assert!(devbackend::loopback_port_is_free(port), "port {port} is free again");
    }

    /// Cancel in a run that started the Backend: the Preview stops and says so to the caller, who owns the Backend and
    /// stops it, so a cancelled Run leaves nothing it began; the progress window showed the Backend step done and the
    /// build at its long step, with the Backend's lines under it.
    #[test]
    fn cancelling_a_run_that_started_the_backend_asks_the_caller_to_stop_it() {
        use crate::panels::run_progress::{State, Step};
        quiet();
        let rcrun = built_rcrun();
        let listen = free_listen();
        let port: u16 = listen.rsplit(':').next().and_then(|p| p.parse().ok()).expect("a port");
        let manifest = backend_project("be-cancel", &listen, "");
        let backend = Staged::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(true));
        pump_until(&mut p, &mut ide, "the build to reach its long step", 90, |p| current_step(p) == Some(Step::Build(BuildStage::Generating)));
        assert_eq!(state_of(&p, Step::Backend), State::Done, "the Backend listens: its step is done");
        assert!(p.progress().unwrap().backend_started());

        assert!(p.cancel(), "this run started the Backend: the caller is to stop it");
        ide.take().expect("the IDE's Backend").stop();
        backend.go.store(true, Ordering::SeqCst);
        pump_until(&mut p, &mut ide, "the cancelled build to end", 30, |p| !p.building());
        assert!(p.progress().is_none() && !p.active());
        assert!(devbackend::loopback_port_is_free(port), "the Backend the cancelled run started is stopped: port {port} is free");
        println!("cancel after the Backend started: the Backend row was done, the build held at its long step, Cancel asked for the Backend to be stopped, port {port} is free");
    }

    /// A run that finds the Backend already running started nothing, so Cancel leaves it running.
    #[test]
    fn cancelling_a_run_that_found_the_backend_running_leaves_it_running() {
        use crate::panels::run_progress::{State, Step};
        quiet();
        let rcrun = built_rcrun();
        let listen = free_listen();
        let manifest = backend_project("be-cancel-found", &listen, "");
        let quick = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, quick.clone()), Intent::Show, &mut ide, &rcrun), Some(true));
        pump_until(&mut p, &mut ide, "the first page", 90, |p| p.serving());
        p.close();

        let held = Staged::new();
        assert_eq!(p.start_with_backend(launch(&manifest, held.clone()), Intent::Show, &mut ide, &rcrun), Some(false), "the Backend that runs is used, not started");
        pump_until(&mut p, &mut ide, "the build to reach its long step", 30, |p| current_step(p) == Some(Step::Build(BuildStage::Generating)));
        assert_eq!(state_of(&p, Step::Backend), State::Reused);
        assert!(!p.progress().unwrap().backend_started());
        assert!(!p.cancel(), "this run started no Backend: Cancel leaves the one that was running");
        held.go.store(true, Ordering::SeqCst);
        pump_until(&mut p, &mut ide, "the cancelled build to end", 30, |p| !p.building());
        assert!(ide.as_mut().is_some_and(|r| r.is_running()), "the Backend is still running");
        ide.take().unwrap().stop();
    }

    /// The port of `backend.toml` is taken by another process: the Backend is **not** started and no random port is
    /// tried in its place, so the address a page was built for never changes between runs.
    #[test]
    fn a_configured_port_in_use_is_refused_and_no_random_port_is_tried() {
        quiet();
        let rcrun = built_rcrun();
        let held = std::net::TcpListener::bind(("127.0.0.1", free_test_port(8455..8460))).unwrap();
        let busy = held.local_addr().unwrap().port();
        let manifest = backend_project("be-busy", &format!("127.0.0.1:{busy}"), "");
        let backend = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        assert!(p.notes().contains(&Note::BackendPortBusy { port: busy }), "{:?}", p.notes());
        assert!(ide.is_none() && backend.urls.lock().unwrap().is_empty(), "no Backend, no build");
        assert_eq!(Note::BackendPortBusy { port: busy }.severity(), Severity::Error);
        // A project with no port at all is refused the same way.
        let none = backend_project("be-noport", "127.0.0.1:0", "");
        let mut p = WebPreview::default();
        assert_eq!(p.start_with_backend(launch(&none, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        assert!(p.notes().contains(&Note::BackendNoPort) && ide.is_none(), "{:?}", p.notes());
        println!("port {busy} held by another program: the Backend is not started and nothing random is tried; no port at all: refused too");
        drop(held);
    }

    /// A Backend the IDE already runs for the project is used as it is: no
    /// second start, and the Preview does not own it.
    #[test]
    fn a_backend_already_running_for_the_project_is_used_not_restarted() {
        quiet();
        let rcrun = built_rcrun();
        let manifest = backend_project("be-reuse", &free_listen(), "");
        let mut ide = Some(BackendRun::spawn(&rcrun, manifest.parent().unwrap()).unwrap());
        let deadline = Instant::now() + Duration::from_secs(60);
        while ide.as_ref().unwrap().url().is_none() {
            assert!(Instant::now() < deadline);
            let _ = ide.as_mut().unwrap().poll();
            std::thread::sleep(Duration::from_millis(20));
        }
        let url = ide.as_ref().unwrap().url().unwrap().to_owned();
        let backend = Fake::new();
        let mut p = WebPreview::default();
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        pump_until(&mut p, &mut ide, "the page to be served", 30, |p| p.serving());
        assert_eq!(*backend.urls.lock().unwrap(), [url.clone()]);
        assert!(!p.notes().iter().any(|n| matches!(n, Note::BackendStarting { .. })), "{:?}", p.notes());
        ide.take().unwrap().stop();
    }

    /// After the Backend is stopped (its button, its window) a Run starts it again: the page being
    /// served was built for a Backend that is gone, and reopening it only says "Connecting to the server…".
    #[test]
    fn a_run_after_the_backend_was_stopped_starts_it_again() {
        quiet();
        let rcrun = built_rcrun();
        let manifest = backend_project("be-rerun", &free_listen(), "");
        let backend = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(true));
        pump_until(&mut p, &mut ide, "the page to be served", 90, |p| p.serving());
        let first = ide.as_ref().and_then(|r| r.url()).unwrap().to_owned();
        // Running again while the Backend runs only reopens the page.
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        assert_eq!(backend.urls.lock().unwrap().len(), 1);
        // Stop, as the Backend button does; the Preview stays served.
        ide.take().unwrap().stop();
        assert!(p.serving());
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(true), "the Backend starts again");
        pump_until(&mut p, &mut ide, "the page to be served again", 90, |p| p.serving() && !p.awaiting_backend());
        let second = ide.as_ref().and_then(|r| r.url()).unwrap().to_owned();
        assert!(get_health(&second).starts_with("HTTP/1.1 200"));
        println!("Backend {first} stopped; Run started it again on {second}");
        ide.take().unwrap().stop();
    }

    /// The manifest's address is honoured: elsewhere, nothing is started;
    /// on this machine but taken, nothing is started and nothing moves.
    #[test]
    fn a_manifest_address_is_honoured_as_it_is() {
        quiet();
        let rcrun = PathBuf::from("/nonexistent/rcrun");
        let manifest = backend_project("be-remote", "127.0.0.1:0", "wss://api.example.com/ws");
        let backend = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        assert!(ide.is_none());
        wait_until(&mut p, "the page to be served", |p| p.serving());
        assert_eq!(*backend.urls.lock().unwrap(), ["wss://api.example.com/ws"]);
        assert!(p.notes().contains(&Note::BackendRemote { url: "wss://api.example.com/ws".into() }));
        assert_eq!(p.baked_backend_url(), None);

        let held = std::net::TcpListener::bind(("127.0.0.1", free_test_port(8460..8465))).unwrap();
        let taken = format!("ws://127.0.0.1:{}/ws", held.local_addr().unwrap().port());
        let manifest = backend_project("be-taken", "127.0.0.1:0", &taken);
        let backend = Fake::new();
        let mut p = WebPreview::default();
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &rcrun), Some(false));
        assert!(ide.is_none());
        wait_until(&mut p, "the page to be served", |p| p.serving());
        assert_eq!(*backend.urls.lock().unwrap(), [taken.clone()]);
        assert!(p.notes().contains(&Note::BackendTaken { url: taken }));
        drop(held);
    }

    /// A Backend that cannot start says why, in its own words, and nothing is
    /// built; one that never says where it listens is given up on in time.
    #[cfg(unix)]
    #[test]
    fn a_backend_that_fails_or_never_listens_is_said_and_stops_the_preview() {
        use std::os::unix::fs::PermissionsExt;
        quiet();
        let manifest = backend_project("be-fail", &free_listen(), "");
        let dir = manifest.parent().unwrap().to_path_buf();
        let script = |name: &str, body: &str| {
            let path = dir.join(name);
            std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
            path
        };
        let failing = script("failing-rcrun", "echo 'rcrun backend: backend.toml: server.listen is wrong' >&2\nexit 1");
        let backend = Fake::new();
        let (mut p, mut ide) = (WebPreview::default(), None);
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &failing), Some(true));
        pump_until(&mut p, &mut ide, "the failure", 30, |p| !p.awaiting_backend());
        let failed = p.notes().iter().find_map(|n| if let Note::BackendFailed { code, why } = n { Some((*code, why.clone())) } else { None });
        assert_eq!(failed, Some((Some(1), vec!["rcrun backend: backend.toml: server.listen is wrong".to_owned()])), "{:?}", p.notes());
        assert!(!p.active() && backend.builds.load(Ordering::SeqCst) == 0, "nothing built, nothing left running");

        let silent = script("silent-rcrun", "exec sleep 30");
        let mut p = WebPreview::default();
        let mut ide = None;
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut ide, &silent), Some(true));
        p.poll(Instant::now() + BACKEND_WAIT + Duration::from_millis(1));
        assert!(p.notes().contains(&Note::BackendTimeout { secs: BACKEND_WAIT.as_secs() }), "{:?}", p.notes());
        assert!(!p.active(), "the Preview stops; the IDE then stops the Backend it started");
        ide.take().unwrap().stop();

        let missing = PathBuf::from("/nonexistent/rcrun");
        let mut p = WebPreview::default();
        assert_eq!(p.start_with_backend(launch(&manifest, backend.clone()), Intent::Show, &mut None, &missing), Some(false));
        assert!(p.notes().iter().any(|n| matches!(n, Note::BackendFailed { code: None, why } if why[0].contains("/nonexistent/rcrun"))), "{:?}", p.notes());
        assert_eq!(backend.builds.load(Ordering::SeqCst), 0);
    }

    /// The Run of a real project, by hand: what the IDE's Run does for a Web
    /// project with a Backend — the generator the IDE links, the real
    /// `rcrun backend run`, the development server — kept up until a stop file
    /// appears, so that a browser can look at the page.
    /// `PRC_PROOF_MANIFEST=<manifest> PRC_PROOF_URL_FILE=<file> PRC_PROOF_STOP_FILE=<file>
    /// cargo test -p cobolt-ide --bin cobolt-ide proof_run_for_web -- --ignored --nocapture`
    #[test]
    #[ignore]
    fn proof_run_for_web_starts_the_backend_and_serves_a_page_built_for_it() {
        quiet();
        let manifest = PathBuf::from(std::env::var("PRC_PROOF_MANIFEST").expect("PRC_PROOF_MANIFEST"));
        let url_file = PathBuf::from(std::env::var("PRC_PROOF_URL_FILE").expect("PRC_PROOF_URL_FILE"));
        let stop_file = PathBuf::from(std::env::var("PRC_PROOF_STOP_FILE").expect("PRC_PROOF_STOP_FILE"));
        let en = Language::English.tr();
        // `web_player_dir()` answers `assets/web-player` of the working folder outside an install.
        std::env::set_current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")).unwrap();
        let launch = Launch {
            manifest: manifest.clone(),
            name: "proof".into(),
            kind: ProjectKind::Web,
            platform: None,
            device: None,
            orientation: None,
            devices: Arc::new(NoDeviceTools),
            has_backend: true,
            backend: Arc::new(cobolt_project_tools::web::generator::GeneratorBackend),
            browser: BrowserChoice::System,
            path_confirmed: false,
            page_strings: page_strings(&en),
            language: Language::English,
            backend_url: None,
            page_port: devbackend::free_loopback_port().expect("a free port"),
        };
        let (mut p, mut ide) = (WebPreview::default(), None);
        let t = Instant::now();
        let started = p.start_with_backend(launch, Intent::Show, &mut ide, &built_rcrun());
        println!("start_with_backend -> {started:?}");
        let say = |p: &mut WebPreview, events: Vec<BackendEvent>| {
            for n in p.take_outbox() {
                for l in n.lines(&en) {
                    println!("[{:>6} ms] note: {l}", t.elapsed().as_millis());
                }
            }
            for e in events {
                let text = match e {
                    BackendEvent::Line(l) if looks_like_a_token(&l) => "<development token>".to_owned(),
                    other => format!("{other:?}"),
                };
                println!("[{:>6} ms] backend: {text}", t.elapsed().as_millis());
            }
        };
        let deadline = Instant::now() + Duration::from_secs(300);
        while !p.serving() {
            assert!(p.active(), "the Preview ended: {:?}", p.notes());
            assert!(Instant::now() < deadline, "not served in 300 s: {:?}", p.notes());
            let events = p.pump_backend(&mut ide);
            p.poll(Instant::now());
            say(&mut p, events);
            std::thread::sleep(Duration::from_millis(20));
        }
        let page = p.url().unwrap();
        let baked = p.baked_backend_url().unwrap_or("(the manifest's)").to_owned();
        std::fs::write(&url_file, format!("{page}\n{baked}\n")).unwrap();
        println!("SERVED {page} in {} ms; page built for {baked}; backend {:?}", t.elapsed().as_millis(), ide.as_ref().and_then(|r| r.url()));
        let hold = Instant::now() + Duration::from_secs(900);
        while !stop_file.exists() && Instant::now() < hold {
            let events = p.pump_backend(&mut ide);
            p.poll(Instant::now());
            say(&mut p, events);
            std::thread::sleep(Duration::from_millis(50));
        }
        // What the IDE does on Stop: the Preview closes, the Backend it started stops.
        p.close();
        if started == Some(true) {
            if let Some(mut run) = ide.take() {
                run.stop();
            }
        }
        println!("STOPPED: preview active {}, backend {}", p.active(), if ide.is_some() { "kept (not started by the Preview)" } else { "stopped" });
    }

    /// No English text reaches a widget from this file: every word the
    /// developer reads is a `Tr` field or a fact (a number, an address).
    #[test]
    fn this_file_has_no_literal_text_for_a_widget() {
        let src = include_str!("web_preview.rs");
        let body = src.split("#[cfg(test)]").next().unwrap();
        for (n, line) in body.lines().enumerate() {
            let t = line.trim_start();
            if t.starts_with("//") {
                continue;
            }
            for needle in ["Label::new(\"", "Button::new(\"", ".button(\"", ".label(\"", "on_hover_text(\"", "check(ui, width, &mut self.controls.dark, \""] {
                if let Some(at) = t.find(needle) {
                    let rest = &t[at + needle.len()..];
                    assert!(!rest.chars().next().is_some_and(|c| c.is_alphabetic()), "line {}: a literal word reaches a widget: {t}", n + 1);
                }
            }
        }
    }

    /// WASM-013 T8: an `unsafe` setting and a possible secret are said in each language with their key or place;
    /// a secret that stops the Build keeps the English line and gets the scan's heading.
    #[test]
    fn the_gate_lines_read_in_all_six_languages() {
        use cobolt_project_tools::web::WebDiagnosticKind::Other;
        let on = WebDiagnostic { location: "manifest".into(), kind: Other, subject: String::new(), message: "web.unsafe.plain_ws is on: for development only; a release build refuses it".into(), alternative: String::new() };
        let refused = WebDiagnostic { message: "web.unsafe.plain_ws is on: a release build refuses it; remove it from the manifest".into(), ..on.clone() };
        let possible = WebDiagnostic { location: "webforms/a.wcfrm:7".into(), kind: Other, subject: "high-entropy string".into(), message: "possible secret (high-entropy string); the value is not shown".into(), alternative: String::new() };
        let secret = WebDiagnostic { location: "webforms/a.wcfrm:9".into(), kind: Other, subject: "cloud access key id".into(), message: "secret (cloud access key id); the value is not shown".into(), alternative: String::new() };
        let mut distinct = std::collections::BTreeSet::new();
        for &lang in Language::ALL {
            let tr = lang.tr();
            let a = diagnostic_text(&on, &tr);
            let b = diagnostic_text(&refused, &tr);
            let c = diagnostic_text(&possible, &tr);
            for t in [&a, &b] {
                assert!(t.contains("web.unsafe.plain_ws") && !t.contains("{}"), "{lang:?}: {t}");
            }
            assert!(c.contains("webforms/a.wcfrm:7") && c.contains("high-entropy string") && !c.contains("{}"), "{lang:?}: {c}");
            assert!(!tr.pk_scan_failed.trim().is_empty());
            distinct.insert(a);
            let lines = Note::BuildRefused(vec![secret.clone()]).lines(&tr);
            assert_eq!(lines[0], tr.pk_scan_failed);
            assert!(lines[1].contains("secret (cloud access key id)") && !lines[1].contains("{}"), "{lines:?}");
            assert_eq!(Note::BuildRefused(vec![refused.clone()]).lines(&tr).len(), 1, "an unsafe refusal needs no heading");
        }
        assert_eq!(distinct.len(), Language::ALL.len(), "six different sentences");
        println!("gate lines: unsafe on/refused, possible secret, secret heading read in {} languages", Language::ALL.len());
    }

    /// WASM-013 T21: the pins about to expire are said in each language with the date and the days; any other line about the
    /// manifest (`[security]`, `[mobile.pinning]`) is the generator's own English, and is not mistaken for an `unsafe` key.
    #[test]
    fn the_pin_expiry_warning_reads_in_all_six_languages_and_other_manifest_lines_are_left_alone() {
        use cobolt_project_tools::web::WebDiagnosticKind::Other;
        let line = |m: &str| WebDiagnostic { location: "manifest".into(), kind: Other, subject: String::new(), message: m.into(), alternative: String::new() };
        let expiring = line("pin-expiring 2026-12-05 29");
        let mut distinct = std::collections::BTreeSet::new();
        for &lang in Language::ALL {
            let tr = lang.tr();
            let t = diagnostic_text(&expiring, &tr);
            assert!(t.contains("2026-12-05") && t.contains("29") && !t.contains("{}") && !t.contains("pin-expiring"), "{lang:?}: {t}");
            distinct.insert(t);
            for english in ["[mobile.pinning] pins: at least two different pins are required (the live key and a backup), found 1", "[security] expires: required (a date, YYYY-MM-DD) once [security] is present"] {
                assert_eq!(diagnostic_text(&line(english), &tr), format!("manifest: {english}"), "{lang:?}");
            }
        }
        assert_eq!(distinct.len(), Language::ALL.len(), "six different sentences");
        println!("pin expiry: said in {} languages with the date and the days; [security] and [mobile.pinning] lines kept in English", Language::ALL.len());
    }
}
