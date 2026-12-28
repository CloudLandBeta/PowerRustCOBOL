// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The real web build** (WASM-010 T19, R1, R15; WASM-002's one way from a
//! project to `dist/web`): the WebAssembly generator and the bundler behind
//! [`WebBuildBackend`].
//!
//! For each form: its `.cfrm` is read and its COBOL **regenerated** by
//! `cobolt-codegen` (the generated-code contract: the module is built from
//! the regenerated program, never from a stale or hand-edited `.cbl`), parsed,
//! and given the project's Common Code (`cobolt_compiler::link_common_code`,
//! as Run Form and the desktop build do). `cobolt_wasm::compile_web_project`
//! emits the variants the project asks for; `cobolt_web_bundle::assemble_bundle`
//! puts them with the player, the form descriptions and the assets; the bundle
//! replaces `dist/web` atomically. The start-up figure is the multi-memory (or
//! the only) module's `pr_init` + `pr_open_form(main)` on `wasmtime`, natively:
//! a proxy measured on this machine, not a browser timing (WASM-010 D5).

use std::path::{Path, PathBuf};
use std::time::Instant;

use cobolt_forms::model::{Control, Form};
use cobolt_wasm::module::{FormSpec, SourceLine};
use cobolt_web_bundle::{
    AppStyle, AssetInput, BundleInput, BundleOptions, FormInput, MenuInput, PlayerInput,
    PlayerPartInput, PlayerVariantInput,
};

use super::{
    BuildProgress, BuildReport, BuildStage, BundleSize, PartSize, PlayerPinError, WebBuildBackend, WebBuildError, WebBuildRequest,
    WebDiagnostic, WebDiagnosticKind, BUILD_CANCELLED,
};

/// The generator and the bundler. Linked once where the program starts
/// (`web::link(Arc::new(GeneratorBackend))`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GeneratorBackend;

/// The environment variable naming the folder of the built player, when it is
/// not the repository's `assets/web-player`.
pub const PLAYER_DIR_ENV: &str = "PRC_WEB_PLAYER_DIR";

/// One form, ready for the generator.
struct LoadedForm {
    rel: String,
    form: Form,
    cfrm: String,
    program: cobolt_ast::program::Program,
    lines: Vec<SourceLine>,
    /// The class C method calls of the program as the developer wrote them,
    /// before the lowering replaced them (the backend's programs are made from
    /// these; WASM-005 T11, T14).
    sites: Vec<cobolt_codegen::remote_controls::CallSite>,
    /// The IndexedFile controls whose file the program declares (spec 111):
    /// their verbs run on the backend, and the Build generates their programs.
    indexed: Vec<String>,
}

/// Every control of a form, nested ones included, in the model's order.
fn all_controls(cs: &[Control], out: &mut Vec<Control>) {
    for c in cs {
        out.push(c.clone());
        all_controls(&c.children, out);
    }
}

fn diag(
    location: String,
    kind: WebDiagnosticKind,
    subject: String,
    message: String,
) -> WebDiagnostic {
    WebDiagnostic {
        location,
        kind,
        subject,
        message,
        alternative: String::new(),
    }
}

fn kind_of(k: cobolt_wasm::ErrorKind) -> WebDiagnosticKind {
    use cobolt_wasm::ErrorKind as E;
    match k {
        E::Other => WebDiagnosticKind::Other,
        E::BackendOnly => WebDiagnosticKind::BackendOnly,
        E::Unsupported => WebDiagnosticKind::Unsupported,
        E::UnknownLayer => WebDiagnosticKind::UnknownLayer,
        E::UnknownLayerProperty => WebDiagnosticKind::UnknownLayerProperty,
        E::LayerWrite => WebDiagnosticKind::LayerWrite,
        E::TooManyHostReads => WebDiagnosticKind::TooManyHostReads,
    }
}

fn warning_kind(k: cobolt_wasm::WarningKind) -> WebDiagnosticKind {
    match k {
        cobolt_wasm::WarningKind::AcceptIgnored => WebDiagnosticKind::AcceptIgnored,
        cobolt_wasm::WarningKind::RedefinesMayDiffer => WebDiagnosticKind::RedefinesMayDiffer,
    }
}

/// `webforms/a.cfrm (A ▸ BTN ▸ onClick):8` — where the developer wrote the
/// generated line `gen_line` of `form`, as Check names it.
fn location(form: Option<&LoadedForm>, gen_line: u32) -> String {
    form.map(|f| location_in(&f.rel, &f.lines, gen_line))
        .unwrap_or_default()
}

pub(super) fn location_in(rel: &str, lines: &[SourceLine], gen_line: u32) -> String {
    match lines.iter().find(|l| l.gen_line == gen_line) {
        Some(l) => format!("{rel} ({}):{}", l.site, l.line),
        None if gen_line > 0 => format!("{rel}:{gen_line}"),
        None => rel.to_owned(),
    }
}

/// `cfrm` with `theme="<id>"` on its `<Form>` element, unless the form names a theme of its own.
fn with_theme(cfrm: &str, theme: &str) -> String {
    let Some(at) = cfrm.find("<Form ") else { return cfrm.to_owned() };
    let end = cfrm[at..].find('>').map(|e| at + e).unwrap_or(cfrm.len());
    if cfrm[at..end].contains(" theme=") {
        return cfrm.to_owned();
    }
    // A theme id is a catalogue word (`spatial`, `liquid-glass`): nothing else is written into the markup.
    let id: String = theme.chars().filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')).collect();
    format!("{} theme=\"{id}\"{}", &cfrm[..at + "<Form".len()], &cfrm[at + "<Form".len()..])
}

/// The refusal for a connection string or a key on a web form, named by control and property (never by value) and
/// with the way out: the value belongs to a `[[configuration]]` of `backend/backend.toml` (WASM-005 T13, AC9).
fn secret_on_form_diag(rel: &str, s: &cobolt_codegen::remote_controls::SecretOnForm) -> WebDiagnostic {
    let subject = format!("{}.{}", s.control, s.property);
    diag(
        rel.to_owned(),
        WebDiagnosticKind::SecretOnForm,
        subject.clone(),
        format!(
            "{subject} holds a connection string or a key on a web form: clear it, put the value in a [[configuration]] of backend/backend.toml and name that configuration in {}",
            cobolt_forms::web_class::BACKEND_CONFIG
        ),
    )
}

impl GeneratorBackend {
    /// Read, regenerate and parse every form of the request.
    fn load_forms(
        &self,
        req: &WebBuildRequest,
        warnings: &mut Vec<WebDiagnostic>,
    ) -> Result<Vec<LoadedForm>, WebBuildError> {
        let mut forms = Vec::new();
        let mut refused = Vec::new();
        // Spec 117 T62: each insight's standalone page starts on a form the Build makes, never a file of the project.
        let made: Vec<(String, Option<String>)> = standalone_pages(req)
            .into_iter()
            // Every page that shows an insight asks who is reading it (operator, 2026-12-18): the Backend answers
            // INSIGHT-SERVICE only for a signed-in caller, whether or not the model has policies.
            .map(|p| (format!("insights/{}/page.wcfrm", p.id), Some(cobolt_forms::viewer_insight::standalone_form(&p.form, &p.id, &p.title))))
            .collect();
        for (rel, text) in req.forms.iter().map(|rel| (rel.clone(), None)).chain(made) {
            let rel = &rel;
            let path = req.project_dir.join(rel);
            let cfrm = match text {
                Some(t) => t,
                None => std::fs::read_to_string(&path).map_err(|e| WebBuildError::Failed(format!("cannot read {rel}: {e}")))?,
            };
            let form = cobolt_forms::xml::load_form_from_str(&cfrm)
                .map_err(|e| WebBuildError::Failed(format!("{rel}: {e}")))?;
            // The theme the form is drawn in — its own, else the project's default (`[forms] theme`) — travels
            // with the form, so the page draws what the Form Designer draws (a see-through theme above all).
            let theme = cobolt_forms::theme::resolve_theme_id(form.theme.as_deref(), req.form_theme.as_deref());
            let cfrm = if theme != cobolt_forms::theme::LIQUID_GLASS { with_theme(&cfrm, &theme) } else { cfrm };
            let form = if form.theme.as_deref().map(str::trim).is_none_or(str::is_empty) && theme != cobolt_forms::theme::LIQUID_GLASS {
                cobolt_forms::xml::load_form_from_str(&cfrm).map_err(|e| WebBuildError::Failed(format!("{rel}: {e}")))?
            } else {
                form
            };
            // WASM-017 R2: a form's instances are fixed memory; out of range
            // refuses Check and Build alike, the form named.
            if let Some(problem) = form.instances_problem() {
                refused.push(diag(
                    rel.clone(),
                    WebDiagnosticKind::InstancesOutOfRange,
                    form.name.clone(),
                    problem,
                ));
                continue;
            }
            // WASM-005 T13 (R14, AC9): a connection string or a key belongs to the
            // backend's `[[configuration]]`, named by the control's BackendConfig —
            // never to a form a browser downloads. Checked before anything is
            // generated; named by control and property, never by value.
            for s in cobolt_codegen::remote_controls::secrets_on_form(&form) {
                refused.push(secret_on_form_diag(rel, &s));
            }
            // WASM-005 T15 (operator, 2026-10-30): a grid bound to a RestApi or
            // an AgentAi source waits for a spec of its own; refused here, before
            // the generator, so the form and the grid are what Check names.
            for e in cobolt_codegen::remote_controls::deferred_grid_bindings(&form) {
                refused.push(diag(rel.clone(), WebDiagnosticKind::Other, String::new(), e));
            }
            // WASM-004 R5 (AC4): a control or a ToolBar action that needs the local
            // machine, at its line in the form file.
            refused.extend(super::classes::unavailable_controls(req.kind, rel, &cfrm, &form));
            // WASM-004 T34: a control a screen reader cannot name is a warning, not a refusal.
            warnings.extend(super::classes::unnamed_controls(req.kind, rel, &cfrm, &form));
            let (src, map) = cobolt_codegen::generate_with_map(&form);
            let parsed = cobolt_parser::parse(cobolt_lexer::tokenize(
                &src,
                cobolt_lexer::SourceFormat::Free,
            ));
            let n = src.lines().count() as u32;
            let lines: Vec<SourceLine> = (1..=n)
                .filter_map(|g| {
                    map.resolve(g).map(|(site, l)| SourceLine {
                        gen_line: g,
                        site: site.display_path(&form.name),
                        line: l,
                        column: 0,
                    })
                })
                .collect();
            let errors: Vec<_> = parsed.diagnostics.iter().filter(|d| d.is_error()).collect();
            if !errors.is_empty() || parsed.program.is_none() {
                for d in errors {
                    refused.push(diag(
                        location_in(rel, &lines, d.span.line),
                        WebDiagnosticKind::Other,
                        String::new(),
                        d.message.clone(),
                    ));
                }
                continue;
            }
            // WASM-004 R5: a handler's call of a method a browser cannot make (a Viewer's Print), at its handler line.
            let program = parsed.program.expect("checked above");
            refused.extend(super::classes::unavailable_calls(req.kind, rel, &form, &program, &lines));
            let mut loaded = LoadedForm {
                rel: rel.clone(),
                form,
                cfrm,
                program,
                lines,
                sites: Vec::new(),
                indexed: Vec::new(),
            };
            for w in cobolt_compiler::link_common_code(&path, &mut loaded.program) {
                warnings.push(diag(
                    rel.clone(),
                    WebDiagnosticKind::Other,
                    String::new(),
                    w,
                ));
            }
            // WASM-005 T14: a class C control's method runs on the backend —
            // the call becomes `CALL … WITH WEBSOCKET LINKAGE` to the program
            // the Build generates for it, in the parsed program only.
            loaded.sites = cobolt_compiler::web_remote::class_c_call_sites(&loaded.program, &loaded.form);
            if let Err(errs) = cobolt_compiler::web_remote::lower_class_c_calls(&mut loaded.program, &loaded.form) {
                refused.extend(errs.into_iter().map(|e| {
                    diag(location_in(rel, &loaded.lines, e.line), WebDiagnosticKind::Other, String::new(), e.message)
                }));
                continue;
            }
            // Spec 111: an IndexedFile's verbs run on the backend too.
            loaded.indexed = cobolt_compiler::web_remote_indexed::served_files(&loaded.program, &loaded.form)
                .into_iter()
                .map(|f| f.control)
                .collect();
            if let Err(errs) = cobolt_compiler::web_remote_indexed::lower_indexed_files(&mut loaded.program, &loaded.form) {
                refused.extend(errs.into_iter().map(|e| {
                    diag(location_in(rel, &loaded.lines, e.line), WebDiagnosticKind::Other, String::new(), e.message)
                }));
                continue;
            }
            forms.push(loaded);
        }
        // FormFormat (049 R17, 051 R26; WASM-011 R3): the Desktop Build's own load-path rules on the same map — an open
        // of an `Embedded` form named by a literal, and a menu item whose target's format forbids its path.
        let stems: Vec<String> =
            forms.iter().map(|f| Path::new(&f.rel).file_stem().and_then(|s| s.to_str()).unwrap_or(&f.rel).to_owned()).collect();
        let map = cobolt_compiler::form_formats_map(stems.iter().map(String::as_str).zip(forms.iter().map(|f| &f.form)));
        for (stem, f) in stems.iter().zip(&forms) {
            for d in cobolt_semantic::load_path_errors(&f.program, &map) {
                refused.push(diag(location_in(&f.rel, &f.lines, d.span.line), WebDiagnosticKind::Other, String::new(), d.message));
            }
            let path = req.project_dir.join(&f.rel);
            let dir = path.parent().unwrap_or(&req.project_dir);
            if let Some((file, message)) = cobolt_compiler::menu_load_path_problem(stem, dir, &f.form, &map) {
                refused.push(diag(file, WebDiagnosticKind::Other, String::new(), message));
            }
        }
        // A form of the project may not take the name of an insight's page.
        for p in standalone_pages(req) {
            if let Some(f) = forms.iter().find(|f| f.form.name.eq_ignore_ascii_case(&p.form) && !f.rel.starts_with("insights/")) {
                refused.push(diag(f.rel.clone(), WebDiagnosticKind::Other, f.form.name.clone(), format!("the name {} is the Build's, for the page of the insight {}: rename the form", p.form, p.id)));
            }
        }
        if !refused.is_empty() {
            return Err(WebBuildError::Refused(refused));
        }
        if forms.is_empty() {
            return Err(WebBuildError::Failed(
                "the project has no form to build".into(),
            ));
        }
        main_form_first(req, &mut forms)?;
        Ok(forms)
    }

    /// Steps 1–3 of the Build, shared with Check (WASM-002 R3, T14): read and
    /// regenerate the forms, then run the generator on every variant asked
    /// for. A construct a browser cannot run is a [`WebBuildError::Refused`]
    /// line at the developer's own handler line.
    fn compile(
        &self,
        req: &WebBuildRequest,
        warnings: &mut Vec<WebDiagnostic>,
        progress: BuildProgress<'_>,
    ) -> Result<(Vec<LoadedForm>, cobolt_wasm::WebModules), WebBuildError> {
        // WASM-017 R9, AC7: "multi-memory only" with WebKit in the matrix is
        // refused, never built without the module those browsers need.
        if req.kind == cobolt_compiler::ProjectKind::Web {
            if let Some(p) = req.web.variant_problem() {
                let manifest = req.manifest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                return Err(WebBuildError::Refused(vec![diag(
                    manifest,
                    WebDiagnosticKind::MultiMemoryOnlyWithWebKit,
                    p.browsers.join(", "),
                    p.to_string(),
                )]));
            }
        }
        let forms = self.load_forms(req, warnings)?;
        identity_findings(req, &forms, warnings)?;
        let specs = form_specs(&forms);
        // WASM-017 R8, D3: the project's payload limit is the arena's frame;
        // the batch and answer regions stay as ABI v1 §2 sizes them.
        let defaults = cobolt_wasm::Options::default();
        // WASM-014 T8: what the manifest says about the backend the application was built against.
        let (contract, remote) = backend_remote(&req.project_dir);
        // The long step: nothing below it can be interrupted, so the one chance to stop is here.
        enter(progress, BuildStage::Generating)?;
        let opts = cobolt_wasm::Options {
            name: req.name.clone(),
            arena: cobolt_wasm::module::Arena { frame: req.web.max_payload_bytes, ..defaults.arena },
            contract,
            remote,
            mobile: req.kind == cobolt_compiler::project_kind::ProjectKind::Mobile,
            ..defaults
        };
        let modules = cobolt_wasm::compile_web_project(
            &specs,
            &opts,
            req.variants.multi_memory,
            req.variants.single_memory,
        )
        .map_err(|e| {
            WebBuildError::Refused(
                e.all_kinded()
                    .into_iter()
                    .map(|d| {
                        diag(
                            location(d.form.and_then(|i| forms.get(i)), d.line),
                            kind_of(d.kind),
                            d.subject.clone(),
                            d.message.clone(),
                        )
                    })
                    .collect(),
            )
        })?;
        for w in &modules.warnings {
            // A warning carries its line but not its form; the main form's
            // lines are the first table, so it is named by line alone.
            warnings.push(diag(
                String::new(),
                warning_kind(w.kind),
                w.subject.clone(),
                format!("line {}: {}", w.line, w.message),
            ));
        }
        drop(specs);
        Ok((forms, modules))
    }
}

/// Say that the Build enters `stage`; a progress that answers no ends the Build there.
fn enter(progress: BuildProgress<'_>, stage: BuildStage) -> Result<(), WebBuildError> {
    if progress(stage) {
        Ok(())
    } else {
        Err(WebBuildError::Failed(BUILD_CANCELLED.to_owned()))
    }
}

/// The backend programs of the forms' data controls (WASM-005 T9): a `READ`
/// per DataGrid bound to an indexed file or an SQL query, a `SAVE` when the
/// binding is writable; and one per method call on a class C control (T11).
/// A grid or a call the backend cannot serve refuses Check and Build alike,
/// at its form.
fn backend_programs(
    req: &WebBuildRequest,
    forms: &[LoadedForm],
) -> Result<cobolt_codegen::remote_controls::GeneratedBackend, WebBuildError> {
    let load = |path: &str| {
        let p = Path::new(path);
        let full = if p.is_absolute() { p.to_path_buf() } else { req.project_dir.join(p) };
        cobolt_indexed::load_indexed(&full).map_err(|e| format!("{e:?}"))
    };
    let mut all = cobolt_codegen::remote_controls::GeneratedBackend::default();
    let mut refused = Vec::new();
    for f in forms {
        let serves = |_: &Form, c: &cobolt_forms::Control| f.indexed.iter().any(|i| i.eq_ignore_ascii_case(&c.id));
        match cobolt_codegen::remote_controls::generate_backend_serving(std::slice::from_ref(&f.form), &load, &serves) {
            Ok(mut g) => all.programs.append(&mut g.programs),
            Err(errs) => {
                refused.extend(errs.into_iter().map(|e| diag(f.rel.clone(), WebDiagnosticKind::Other, String::new(), e)))
            }
        }
        // T11: a program per method call on a class C control, refused at
        // the developer's own handler line when the backend cannot serve it.
        match cobolt_codegen::remote_controls::generate_control_programs(&f.form, &f.sites) {
            Ok(mut programs) => all.programs.append(&mut programs),
            Err(errs) => refused.extend(
                errs.into_iter().map(|e| diag(location_in(&f.rel, &f.lines, e.line), WebDiagnosticKind::Other, String::new(), e.message)),
            ),
        }
        // T12: a FileDropZone's files and a Viewer's opened document go to an upload slot with its own limits.
        match cobolt_codegen::remote_controls::generate_slots(&f.form) {
            Ok(mut slots) => all.slots.append(&mut slots),
            Err(errs) => {
                refused.extend(errs.into_iter().map(|e| diag(f.rel.clone(), WebDiagnosticKind::Other, String::new(), e)))
            }
        }
    }
    if refused.is_empty() {
        Ok(all)
    } else {
        Err(WebBuildError::Refused(refused))
    }
}

/// Put the generated backend programs in `backend/generated/`, replacing what
/// an earlier Build left there. Only files a Build generated (they carry its
/// banner) are ever removed or overwritten; anything else in the folder is
/// the developer's and stays.
pub fn write_backend_programs(
    project_dir: &Path,
    generated: &cobolt_codegen::remote_controls::GeneratedBackend,
) -> std::io::Result<()> {
    use cobolt_codegen::remote_controls::{is_generated, EXPORTS_FILE, GENERATED_DIR};
    let dir = project_dir.join("backend").join(GENERATED_DIR);
    let mut wanted: Vec<(String, String)> =
        generated.programs.iter().map(|p| (p.file_name.clone(), p.source.clone())).collect();
    if !generated.is_empty() {
        wanted.push((EXPORTS_FILE.to_owned(), generated.exports_toml()));
    }
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            let ours = std::fs::read_to_string(&path).map(|t| is_generated(&t)).unwrap_or(false);
            if ours && !wanted.iter().any(|(n, _)| *n == name) {
                std::fs::remove_file(&path)?;
            }
        }
    }
    for (name, text) in &wanted {
        let path = dir.join(name);
        if let Ok(old) = std::fs::read_to_string(&path) {
            if !is_generated(&old) {
                return Err(std::io::Error::other(format!(
                    "{} is not a generated file; move it out of backend/{GENERATED_DIR}/, which the Build owns",
                    path.display()
                )));
            }
            if old == *text {
                continue;
            }
        }
        std::fs::create_dir_all(&dir)?;
        std::fs::write(&path, text)?;
    }
    // An emptied folder the Build made goes with its last file.
    if generated.is_empty() && std::fs::read_dir(&dir).is_ok_and(|mut d| d.next().is_none()) {
        let _ = std::fs::remove_dir(&dir);
    }
    Ok(())
}

/// The form specs the generator takes, made by the builder the Desktop Build uses too
/// (`cobolt_compiler::form_spec`, DESKTOP-WASM-001 T28). The first is the main form
/// ([`main_form_first`]).
fn form_specs(forms: &[LoadedForm]) -> Vec<FormSpec<'_>> {
    forms
        .iter()
        .enumerate()
        .map(|(i, f)| cobolt_compiler::form_spec(&f.form, &cobolt_compiler::main_form_guard::form_id(Path::new(&f.rel)), &f.program, i == 0, f.lines.clone()))
        .collect()
}

/// The form marked as the main form goes first, because the application starts at the first. The mark is read as the
/// Desktop Build and `rcrun` read it (`main_form_guard`), so a project where two forms carry it is refused, and one
/// where none does starts at the first form of its list.
fn main_form_first(req: &WebBuildRequest, forms: &mut [LoadedForm]) -> Result<(), WebBuildError> {
    let designation = cobolt_compiler::main_form_guard::read_designation(&req.project_dir, &req.forms).map_err(WebBuildError::Failed)?;
    let Some(main) = designation.map(|d| d.main_form_id) else { return Ok(()) };
    let at = forms.iter().position(|f| req.forms.contains(&f.rel) && cobolt_compiler::main_form_guard::form_id(Path::new(&f.rel)) == main);
    if let Some(at) = at {
        forms[..=at].rotate_right(1);
    }
    Ok(())
}

/// One insight's standalone page (spec 117 T62; plan §10 C2): `/insights/<id>/`, started on the form `form` the Build
/// makes for it, titled `title`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandalonePage {
    pub id: String,
    pub form: String,
    pub title: String,
}

/// The name an insight's own page is titled with (spec 117 T67, found in the Container check, 2026-12-18): the name of
/// the version the highest environment serves (Production, then Test, then Development), as the package chooses its
/// target. Never the draft's: a renamed draft is not published, and its name must not reach a deployed page. The id
/// when no version is live, or the version's insight does not read.
pub fn published_title(project_dir: &Path, id: &str, insight_rel: &str) -> String {
    let Some(dir) = project_dir.join(insight_rel).parent().map(Path::to_path_buf) else { return id.to_string() };
    let live = std::fs::read_to_string(dir.join("state.toml"))
        .ok()
        .and_then(|t| cobolt_insight::state::StateFile::from_toml(&t).ok())
        .map(|r| r.file.live)
        .unwrap_or_default();
    ["production", "test", "development"]
        .iter()
        .find_map(|target| live.get(*target))
        .and_then(|n| std::fs::read_to_string(dir.join("versions").join(cobolt_insight::version::folder_name(*n)).join("insight.cins")).ok())
        .and_then(|t| cobolt_insight::model::insight::Insight::from_json(&t).ok())
        .map(|i| i.name.trim().to_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| id.to_string())
}

/// The standalone pages of a Web project: one for each insight its manifest lists, in that order, titled with the
/// name of a published version ([`published_title`]), never the draft's. None for another kind: a Mobile form shows
/// insights in its own forms.
pub fn standalone_pages(req: &WebBuildRequest) -> Vec<StandalonePage> {
    if req.kind != cobolt_compiler::project_kind::ProjectKind::Web {
        return Vec::new();
    }
    let Ok(view) = cobolt_compiler::project_manifest_view(&req.manifest) else { return Vec::new() };
    view.insights
        .iter()
        .filter_map(|rel| match rel.split(['/', '\\']).collect::<Vec<_>>().as_slice() {
            ["insights", id, "insight.cins"] if !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') => Some((id.to_string(), rel)),
            _ => None,
        })
        .enumerate()
        .map(|(i, (id, rel))| {
            let title = published_title(&req.project_dir, &id, rel);
            StandalonePage { form: cobolt_forms::viewer_insight::standalone_form_name(i + 1), id, title }
        })
        .collect()
}

/// How a missing player is reported; the IDE shows its own heading above a
/// line that starts with it (WASM-002 T21).
pub const PLAYER_UNAVAILABLE_PREFIX: &str = "the web player is not available";

/// The built player (WASM-002 T15): `PRC_WEB_PLAYER_DIR` when it is set, else
/// the bundled-asset pattern the IDE and `rcrun` use for their other assets —
/// `<exe dir>/assets/web-player` if it is a folder, else `assets/web-player` —
/// and, in a clone, the repository's `assets/web-player` (where `build_player`
/// commits it). Shipping it beside an installed IDE is WASM-016 R12's.
pub fn player_dir() -> Result<PathBuf, String> {
    let exe_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf));
    player_dir_from(std::env::var_os(PLAYER_DIR_ENV).map(PathBuf::from), exe_dir)
}

/// [`player_dir`] with its inputs given: the variable's value and the
/// executable's folder. `Err` names every folder looked at, or the folder
/// whose `player-build.json` is missing.
pub fn player_dir_from(env: Option<PathBuf>, exe_dir: Option<PathBuf>) -> Result<PathBuf, String> {
    let candidates: Vec<PathBuf> = match env {
        // Named by the developer: that folder or nothing.
        Some(dir) => vec![dir],
        None => exe_dir
            .map(|d| d.join("assets/web-player"))
            .into_iter()
            .chain([
                PathBuf::from("assets/web-player"),
                Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/web-player"),
            ])
            .collect(),
    };
    let Some(dir) = candidates.iter().find(|d| d.is_dir()) else {
        let tried: Vec<String> = candidates.iter().map(|d| d.display().to_string()).collect();
        return Err(format!(
            "{PLAYER_UNAVAILABLE_PREFIX}: no folder {} (set {PLAYER_DIR_ENV} to the folder build_player wrote)",
            tried.join(", ")
        ));
    };
    let info = dir.join("player-build.json");
    if !info.is_file() {
        return Err(format!(
            "{PLAYER_UNAVAILABLE_PREFIX}: {} is missing",
            info.display()
        ));
    }
    Ok(dir.clone())
}

/// The sizes `build_player` recorded for the player in `dir` (WASM-016 R13):
/// each variant at the record's chosen `opt-level`, then each part
/// (`parts/<name>`), in bytes after `wasm-opt`. Empty when the record says none.
pub fn player_sizes(dir: &Path) -> Vec<PartSize> {
    let Some(rec) = std::fs::read_to_string(dir.join("player-build.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) else {
        return Vec::new();
    };
    let level = rec["profile"]["opt_level"].as_str().unwrap_or("");
    let mut out = Vec::new();
    for m in rec["measurements"].as_array().into_iter().flatten() {
        if m["opt_level"].as_str() == Some(level) {
            if let (Some(name), Some(bytes)) = (m["variant"].as_str(), m["after_wasm_opt_bytes"].as_u64()) {
                out.push(PartSize { name: name.to_owned(), bytes });
            }
        }
    }
    for p in rec["parts"].as_array().into_iter().flatten() {
        if let (Some(name), Some(bytes)) = (p["name"].as_str(), p["after_wasm_opt_bytes"].as_u64()) {
            out.push(PartSize { name: format!("parts/{name}"), bytes });
        }
    }
    out
}

/// One player the IDE keeps: the current one, or an older one under
/// `archive/<version>/` that a project may pin (WASM-016 R11, R12).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeptPlayer {
    pub version: String,
    /// The host-API version it gives a program module.
    pub abi: u32,
    /// The form-description format it reads.
    pub description: u32,
    pub dir: PathBuf,
}

impl KeptPlayer {
    fn read(dir: &Path) -> Option<KeptPlayer> {
        let text = std::fs::read_to_string(dir.join("player-build.json")).ok()?;
        let rec: serde_json::Value = serde_json::from_str(&text).ok()?;
        let v = &rec["versions"];
        Some(KeptPlayer {
            version: v["player"].as_str()?.to_owned(),
            abi: v["abi"].as_u64()? as u32,
            description: v["description"].as_u64()? as u32,
            dir: dir.to_path_buf(),
        })
    }

    /// Can this compiler build for it? It emits one host API and one
    /// description format, the current ones.
    pub fn buildable(&self) -> bool {
        self.abi == cobolt_wasm_abi::ABI_VERSION && self.description == cobolt_web_bundle::DESCRIPTION_VERSION
    }
}

/// The players kept in `dir` (the current player's folder): the current one
/// first, then those of `archive/`, oldest first.
pub fn kept_players(dir: &Path) -> Vec<KeptPlayer> {
    let mut out: Vec<KeptPlayer> = KeptPlayer::read(dir).into_iter().collect();
    let mut old: Vec<KeptPlayer> = std::fs::read_dir(dir.join("archive"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| KeptPlayer::read(&e.path()))
        .collect();
    old.sort_by(|a, b| version_order(&a.version, &b.version));
    out.extend(old);
    out
}

fn version_order(a: &str, b: &str) -> std::cmp::Ordering {
    match (semver::Version::parse(a), semver::Version::parse(b)) {
        (Ok(x), Ok(y)) => x.cmp(&y),
        _ => a.cmp(b),
    }
}

/// The player a Build copies (WASM-016 R11, Q6): the current one in `dir`
/// unless the project pins another; a pin must name a kept player this
/// compiler can still build for.
pub fn select_player(dir: &Path, pin: Option<&str>) -> Result<PathBuf, PlayerPinError> {
    let Some(pinned) = pin.map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(dir.to_path_buf());
    };
    let kept = kept_players(dir);
    let Some(p) = kept.iter().find(|k| k.version == pinned) else {
        let mut versions: Vec<String> = kept.iter().map(|k| k.version.clone()).collect();
        versions.sort_by(|a, b| version_order(a, b));
        return Err(PlayerPinError::NotKept { pinned: pinned.to_owned(), kept: versions });
    };
    if !p.buildable() {
        let oldest = kept.iter().filter(|k| k.buildable()).min_by(|a, b| version_order(&a.version, &b.version)).map(|k| k.version.clone());
        return Err(PlayerPinError::CannotEmit { pinned: pinned.to_owned(), abi: p.abi, description: p.description, oldest });
    }
    Ok(p.dir.clone())
}

fn files_under(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        // A hidden entry (macOS's `.DS_Store`, an editor's swap file) is the machine's, never the player's.
        let mut entries: Vec<_> = rd.flatten().filter(|e| !e.file_name().to_string_lossy().starts_with('.')).map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(base, &p, out);
            } else if let Ok(b) = std::fs::read(&p) {
                out.push((
                    p.strip_prefix(base)
                        .unwrap_or(&p)
                        .to_string_lossy()
                        .replace('\\', "/"),
                    b,
                ));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

fn load_player(dir: &Path) -> PlayerInput {
    let variant = |name: &str| {
        let d = dir.join(name);
        d.is_dir().then(|| PlayerVariantInput {
            files: files_under(&d),
            entry_js: "player.js".into(),
            entry_wasm: "player_bg.wasm".into(),
        })
    };
    let mut parts = Vec::new();
    if let Ok(rd) = std::fs::read_dir(dir.join("parts")) {
        // Only the folders are parts, and a hidden one (`.DS_Store` is a file, but `.git` is not) is not a part.
        let mut names: Vec<_> = rd
            .flatten()
            .filter(|e| e.path().is_dir())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| !n.starts_with('.'))
            .collect();
        names.sort();
        for name in names {
            let files = files_under(&dir.join("parts").join(&name));
            parts.push(PlayerPartInput {
                entry_js: format!("{name}.js"),
                entry_wasm: format!("{name}_bg.wasm"),
                name,
                files,
            });
        }
    }
    PlayerInput {
        plain: variant("plain"),
        threaded: variant("threaded"),
        parts,
        build_info: std::fs::read_to_string(dir.join("player-build.json")).ok(),
        components: Vec::new(),
    }
}

/// Ship only the graphics parts some form needs (WASM-018 T26): the three are large (3, 6 and 8 MB) and a project with no
/// graphics object, or only a Canvas2D, has no use for the others. Each form needs the heaviest part any of its controls
/// asks for (`web_class::graphics_part_of`); the parts that are not graphics (`mermaid`, `pdf`) are not touched.
fn trim_graphics_parts<'a>(player: &mut PlayerInput, forms: impl Iterator<Item = &'a [Control]>) {
    let needed: std::collections::HashSet<&str> = forms.filter_map(cobolt_forms::web_class::graphics_part_of).collect();
    player.parts.retain(|p| !cobolt_forms::web_class::GRAPHICS_PARTS.contains(&p.name.as_str()) || needed.contains(p.name.as_str()));
    // The Visual Insights part (spec 117 T21) goes into an insight's own bundle (T25), never a form's: a form's Viewer
    // frames that bundle's page (T61, M12).
    player.parts.retain(|p| p.name != INSIGHT_PART);
}

/// The player's Visual Insights part.
const INSIGHT_PART: &str = "insight";

/// Write `files` into `out` so that the folder is replaced in one step: a new
/// folder beside it, renamed over the old one (which is removed after). A
/// failure leaves the previous bundle as it was.
fn replace_dir(out: &Path, files: &[cobolt_web_bundle::BundleFile]) -> std::io::Result<()> {
    let parent = out.parent().unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let name = out
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "web".into());
    let fresh = parent.join(format!(".{name}.new-{}", std::process::id()));
    let old = parent.join(format!(".{name}.old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fresh);
    for f in files {
        let p = fresh.join(&f.path);
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d)?;
        }
        std::fs::write(&p, &f.bytes)?;
    }
    let had_old = out.exists();
    if had_old {
        std::fs::rename(out, &old)?;
    }
    if let Err(e) = std::fs::rename(&fresh, out) {
        if had_old {
            let _ = std::fs::rename(&old, out);
        }
        return Err(e);
    }
    if had_old {
        let _ = std::fs::remove_dir_all(&old);
    }
    Ok(())
}

/// `pr_init` + `pr_open_form(main)` of `wasm`, in milliseconds.
/// The address the page opens for the project's `backend_url`: the whole WebSocket address, scheme in lowercase, path
/// kept (`wss://app.example.com/ws`). The page connects to exactly this address and its `connect-src` names it — an
/// installation's nginx hands only `/ws` to the Backend, so an address cut to its origin reached nothing (2.1.96).
/// `cobolt_web_bundle::origin_of` answers http(s) only, so a `wss://` backend went missing from `connect-src` (WASM-003 R23).
/// Any other scheme is passed on whole, for the bundle to refuse by name.
fn backend_origin(url: &str) -> Option<String> {
    let url = url.trim();
    if url.is_empty() {
        return None;
    }
    let Some((scheme, rest)) = url.split_once("://") else { return Some(url.to_owned()) };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    if host.is_empty() || !(scheme.eq_ignore_ascii_case("wss") || scheme.eq_ignore_ascii_case("ws")) {
        return Some(url.to_owned());
    }
    let rest = rest.split('#').next().unwrap_or_default();
    Some(format!("{}://{rest}", scheme.to_ascii_lowercase()))
}

/// The backend's contract version and its exported programs, for the module's manifest (WASM-014 R1, R9) and for the
/// page: from the interface description the Backend's build wrote (`backend/contract/interface.json`) when there is
/// one, else from `backend/exports.toml` and the Build's `backend/generated/exports.toml` (a project whose Backend has
/// not been built yet). Nothing when the project has no Backend.
fn backend_remote(project_dir: &Path) -> (Option<String>, Vec<cobolt_wasm_abi::manifest::RemoteSig>) {
    use cobolt_codegen::remote_controls::{EXPORTS_FILE, GENERATED_DIR};
    use cobolt_wasm_abi::manifest::RemoteSig;
    let backend = project_dir.join("backend");
    let flag = |v: &serde_json::Value, k: &str| v.get(k).and_then(|b| b.as_bool()) == Some(true);
    if let Some(v) = std::fs::read_to_string(backend.join("contract").join("interface.json")).ok().and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok()) {
        if let Some(contract) = v.get("contract").and_then(|c| c.as_str()) {
            let sigs = v
                .get("programs")
                .and_then(|p| p.as_array())
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    Some(RemoteSig {
                        name: p.get("name")?.as_str()?.trim().to_ascii_uppercase(),
                        idempotent: flag(p, "idempotent"),
                        long_running: flag(p, "long_running"),
                        stream: flag(p, "stream"),
                        independent: flag(p, "independent"),
                    })
                })
                .collect();
            return (Some(contract.trim().to_owned()), sigs);
        }
    }
    let (mut contract, mut sigs) = (None, Vec::new());
    for path in [backend.join(EXPORTS_FILE), backend.join(GENERATED_DIR).join(EXPORTS_FILE)] {
        let Some(v) = std::fs::read_to_string(&path).ok().and_then(|t| t.parse::<toml::Value>().ok()) else { continue };
        if contract.is_none() {
            contract = v.get("contract").and_then(|c| c.get("version")).and_then(|x| x.as_str()).map(|s| s.trim().to_owned());
        }
        let toml_flag = |e: &toml::Value, k: &str| e.get(k).and_then(|b| b.as_bool()) == Some(true);
        for e in v.get("export").and_then(|e| e.as_array()).into_iter().flatten() {
            if let Some(p) = e.get("program").and_then(|p| p.as_str()) {
                sigs.push(RemoteSig {
                    name: p.trim().to_ascii_uppercase(),
                    idempotent: toml_flag(e, "idempotent"),
                    long_running: toml_flag(e, "long_running"),
                    stream: toml_flag(e, "stream"),
                    independent: toml_flag(e, "independent"),
                });
            }
        }
    }
    (contract, sigs)
}

/// The Backend's contract version and the programs it declares `idempotent`, the form the page's configuration
/// carries (WASM-014 R2, R9); derived from [`backend_remote`], so the page and the manifest cannot disagree.
fn backend_contract(project_dir: &Path) -> (Option<String>, Vec<String>) {
    let (contract, sigs) = backend_remote(project_dir);
    (contract, sigs.into_iter().filter(|s| s.idempotent).map(|s| s.name).collect())
}

/// The `connect-src` directive of a policy, as written (`connect-src 'self' wss://…`).
fn connect_src(policy: &str) -> String {
    policy.split(';').map(str::trim).find(|d| d.starts_with("connect-src")).unwrap_or_default().to_owned()
}

fn measure_startup(wasm: &[u8]) -> Option<f64> {
    let t = Instant::now();
    let mut host = cobolt_wasm::host::FormHost::new(wasm).ok()?;
    let (inst, _) = host.open_form(0, -1);
    (inst >= 0).then(|| t.elapsed().as_secs_f64() * 1000.0)
}

/// The stylesheets a bundle carries (WASM-007 R4, Q2, Q3, Q5), read as the files hold them.
struct Sheets {
    /// Each form's own sheet beside it, by form name.
    forms: std::collections::BTreeMap<String, String>,
    /// The project stylesheet (`[web] stylesheet`), when the file exists.
    app: Option<String>,
    /// `theme.css`: the project's whole-theme file (`[web] theme_file`). Without one the bundle carries
    /// none and the player keeps the theme it adopts at mount, as before the file existed: a built-in web
    /// theme other than Liquid Glass on every page would change the look of pages built today, which no
    /// browser run has measured yet (WASM-007 T19, T28).
    theme: Option<String>,
}

fn browsers_of(b: &cobolt_compiler::project_kind::BrowserMatrix) -> cobolt_forms::stylesheet_lint::Browsers {
    cobolt_forms::stylesheet_lint::Browsers {
        chromium: b.chromium,
        firefox: b.firefox,
        safari: b.safari,
        ios_webview: b.ios_webview,
        android_webview: b.android_webview,
    }
}

/// Read and check the stylesheets (WASM-007 R13, R16): an error in one stops Check and Build, named by
/// its project file and line; a form whose sheet would be the project stylesheet is refused.
fn stylesheets(req: &WebBuildRequest, forms: &[LoadedForm]) -> Result<Sheets, WebBuildError> {
    let rel_of = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let read = |rel: &str| -> Result<Option<String>, WebBuildError> {
        match std::fs::read(req.project_dir.join(rel)) {
            Ok(bytes) => String::from_utf8(bytes).map(Some).map_err(|_| WebBuildError::Failed(format!("{rel}: a stylesheet must be UTF-8 text"))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(WebBuildError::Failed(format!("cannot read {rel}: {e}"))),
        }
    };
    let app_rel = req.web.stylesheet.replace('\\', "/");
    let mut problems = Vec::new();
    let mut checked: Vec<(String, String, Vec<String>)> = Vec::new();
    let mut sheets = Sheets { forms: Default::default(), app: None, theme: None };
    for f in forms {
        let rel = rel_of(&cobolt_forms::web_themes::stylesheet_beside(Path::new(&f.rel)));
        if rel.eq_ignore_ascii_case(&app_rel) {
            problems.push(format!(
                "{}: the form's stylesheet would be {rel}, which is the project stylesheet; rename the form or set [web] stylesheet to another file",
                f.rel
            ));
            continue;
        }
        if let Some(css) = read(&rel)? {
            checked.push((rel, css.clone(), f.form.layers.iter().map(|l| l.name.clone()).collect()));
            sheets.forms.insert(f.form.name.clone(), css);
        }
    }
    if let Some(css) = read(&app_rel)? {
        checked.push((app_rel.clone(), css.clone(), Vec::new()));
        sheets.app = Some(css);
    }
    if let Some(rel) = &req.web.theme_file {
        let rel = rel.replace('\\', "/");
        let css = read(&rel)?.ok_or_else(|| WebBuildError::Failed(format!("[web] theme_file names {rel}, which does not exist")))?;
        checked.push((rel, css.clone(), Vec::new()));
        sheets.theme = Some(css);
    }
    // The origins a sheet may load from are the bundle's own (`BundleOptions::image_origins`, the
    // policy's extra image and font origins); the Build sets none of them yet.
    let allowed = cobolt_web_bundle::stylesheet_origins(&BundleOptions::default());
    for (rel, css, layers) in &checked {
        problems.extend(cobolt_web_bundle::stylesheet_errors(rel, css, &allowed, browsers_of(&req.web.browsers), layers));
    }
    if problems.is_empty() {
        Ok(sheets)
    } else {
        Err(WebBuildError::Failed(format!("the stylesheets have errors:\n  {}", problems.join("\n  "))))
    }
}

/// The sign-in rules of the forms, `[web]` and the backend's `[identity]` (WASM-009 T23): an error
/// refuses the Check and the Build, a warning is reported with the others.
fn identity_findings(req: &WebBuildRequest, forms: &[LoadedForm], warnings: &mut Vec<WebDiagnostic>) -> Result<(), WebBuildError> {
    let refs: Vec<&Form> = forms.iter().map(|f| &f.form).collect();
    let toml = std::fs::read_to_string(req.project_dir.join("backend").join("backend.toml")).ok();
    let manifest = req.manifest.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let mut errors = Vec::new();
    let pages = standalone_pages(req);
    for mut f in cobolt_compiler::identity_rules::identity_rules(&refs, &req.web, toml.as_deref()) {
        let form = f.subject.split(" ▸ ").next().unwrap_or("");
        // The Build's own form of an insight's page is not the developer's to fix: say which insight, and why.
        if let Some(p) = pages.iter().find(|p| p.form.eq_ignore_ascii_case(form) && f.message.contains("no sign-in form")) {
            f.message = format!(
                "the insight {} has a page of its own (/insights/{}/), which asks who is reading it: the Backend reads an insight's data only for a signed-in user. The project has no sign-in form: add a form with an Authentication control, or name one in web.sign_in_form",
                p.id, p.id
            );
        }
        let location = forms.iter().find(|l| l.form.name.eq_ignore_ascii_case(form)).map(|l| l.rel.replace('\\', "/")).unwrap_or_else(|| manifest.clone());
        let d = diag(location, WebDiagnosticKind::Other, f.subject, f.message);
        if f.error {
            errors.push(d);
        } else {
            warnings.push(d);
        }
    }
    // Operator, 2026-12-18: a form of the developer's that shows an insight asks who is reading it, as the insight's own
    // page does. Without it, its visuals would fail for every reader who had not signed in elsewhere first.
    let mut shown_anywhere = !pages.is_empty();
    if !req.kind.is_desktop() {
        for l in forms.iter().filter(|l| !pages.iter().any(|p| p.form.eq_ignore_ascii_case(&l.form.name))) {
            let shown = super::classes::insights_shown(&l.cfrm, &l.form);
            shown_anywhere |= !shown.is_empty();
            if let Some((line, insight)) = shown.first().filter(|_| !l.form.requires_sign_in) {
                errors.push(diag(
                    format!("{}:{line}", l.rel.replace('\\', "/")),
                    WebDiagnosticKind::Other,
                    format!("{} ▸ insight {insight}", l.form.name),
                    format!(
                        "the form `{}` shows the insight {insight}, and the Backend reads an insight's data only for a signed-in user: set the form's RequiresSignIn",
                        l.form.name
                    ),
                ));
            }
        }
    }
    // An application that checks its own sessions accepts no token, so INSIGHT-SERVICE could never be called.
    let own_sessions = toml.as_deref().and_then(|t| t.parse::<toml::Table>().ok()).and_then(|d| d.get("auth")?.get("own_sessions")?.as_bool()).unwrap_or(false);
    if own_sessions && shown_anywhere {
        errors.push(diag(
            "backend/backend.toml".to_string(),
            WebDiagnosticKind::Other,
            "auth.own_sessions".to_string(),
            "the project shows insights, and backend.toml says auth.own_sessions = true: the Backend reads an insight's data only for a user an identity provider signed in, and an application that checks its own sessions accepts no token. Name an identity provider ([identity] or [auth] issuer), or take the insights out of the project".to_string(),
        ));
    }
    if errors.is_empty() {
        Ok(())
    } else {
        Err(WebBuildError::Refused(errors))
    }
}

/// The project's forms and copybooks searched for the backend's identity secrets by value (WASM-009
/// D14): a form is published in the bundle and a copybook is committed with the project, so neither
/// may hold one. Fails naming the file, the line and the setting, never the value.
fn known_secrets_in_sources(req: &WebBuildRequest, known: &cobolt_web_bundle::secrets::KnownSecrets) -> Result<(), WebBuildError> {
    if known.0.is_empty() {
        return Ok(());
    }
    let copybooks = req.sources.iter().chain(&req.backend).filter(|p| p.to_ascii_lowercase().ends_with(".cpy"));
    let mut found = Vec::new();
    for rel in req.forms.iter().chain(copybooks) {
        if let Ok(text) = std::fs::read_to_string(req.project_dir.join(rel)) {
            found.extend(cobolt_web_bundle::secrets::scan_values(&rel.replace('\\', "/"), &text, known).iter().map(|f| f.to_string()));
        }
    }
    if found.is_empty() {
        Ok(())
    } else {
        Err(WebBuildError::Failed(found.join("\n")))
    }
}

/// The manifest's `[security]` table as the text it writes, when the table has anything in it.
fn security_txt_of(req: &WebBuildRequest) -> Option<cobolt_web_bundle::SecurityTxt> {
    let s = req.security.as_ref()?;
    let t = cobolt_web_bundle::SecurityTxt { contact: s.contact.clone(), policy: s.policy.clone(), expires: s.expires.clone(), preferred_languages: s.preferred_languages.clone() };
    (!t.is_empty()).then_some(t)
}

/// Before any generation (WASM-013 T7, R7, R11): the `unsafe` settings against the profile, then the secret scan over the
/// project's own inputs — forms, Common Code and copybooks, stylesheets, text assets and `backend/backend.toml`. The
/// Backend's COBOL is not scanned (it is where secrets belong: read from the environment). A refusal names the file, the
/// line and the pattern, never the value; a possible secret (entropy) and an `unsafe` setting in Development are warnings.
fn gate_inputs(req: &WebBuildRequest, warnings: &mut Vec<WebDiagnostic>) -> Result<(), WebBuildError> {
    use cobolt_web_bundle::secrets::{is_text_path, scan_project, Severity, DEFAULT_ENTROPY_LEN};
    let (unsafe_warnings, unsafe_refusals) = req.unsafe_problems();
    for w in unsafe_warnings {
        warnings.push(diag("manifest".into(), WebDiagnosticKind::Other, String::new(), w));
    }
    if !unsafe_refusals.is_empty() {
        return Err(WebBuildError::Refused(unsafe_refusals.into_iter().map(|m| diag("manifest".into(), WebDiagnosticKind::Other, String::new(), m)).collect()));
    }
    // `[mobile.pinning]` (WASM-013 R14, T21): off when the table is absent. Present, it needs two different pins and an
    // `expires` that has not passed, and it warns within 30 days of that date.
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    if let (cobolt_compiler::ProjectKind::Mobile, Some(pinning)) = (req.kind, &req.pinning) {
        let (pin_warnings, pin_errors) = pinning.check(now);
        for w in pin_warnings {
            warnings.push(diag("manifest".into(), WebDiagnosticKind::Other, String::new(), w));
        }
        if !pin_errors.is_empty() {
            return Err(WebBuildError::Refused(pin_errors.into_iter().map(|m| diag("manifest".into(), WebDiagnosticKind::Other, String::new(), m)).collect()));
        }
    }
    // `[security]` (WASM-013 Q4): an incomplete table, or an `expires` that has passed, is the developer's to fix
    // before the Build, so Check says it too.
    if let Some(t) = security_txt_of(req) {
        if let Err(problems) = t.render(now) {
            return Err(WebBuildError::Refused(problems.into_iter().map(|m| diag("manifest".into(), WebDiagnosticKind::Other, String::new(), m)).collect()));
        }
    }
    if req.web.unsafe_.skip_secret_scan {
        return Ok(());
    }
    let mut rels: Vec<String> = req.forms.iter().chain(&req.sources).chain(&req.assets).cloned().collect();
    rels.push(req.web.stylesheet.clone());
    rels.extend(req.web.theme_file.clone());
    rels.push("backend/backend.toml".into());
    rels.sort();
    rels.dedup();
    let files: Vec<(String, String)> = rels
        .iter()
        .map(|r| r.replace('\\', "/"))
        .filter(|r| is_text_path(r))
        .filter_map(|r| std::fs::read_to_string(req.project_dir.join(&r)).ok().map(|t| (r, t)))
        .collect();
    let mut refused = Vec::new();
    for f in scan_project(&files, DEFAULT_ENTROPY_LEN) {
        let location = format!("{}:{}", f.file, f.line);
        // `backend/backend.toml` is where a backend's settings live (WASM-003 R17): a literal secret there is the
        // developer's to fix before a release — a warning in Development, a refusal in Release (the backend itself refuses
        // it at start, WASM-013 G4) — while the same shape anywhere that reaches the bundle is always a refusal.
        let in_backend_toml = f.file == "backend/backend.toml" && req.profile == super::BuildProfile::Development;
        if f.severity == Severity::Error && !in_backend_toml {
            refused.push(diag(location, WebDiagnosticKind::Other, f.pattern.to_owned(), format!("secret ({}); the value is not shown", f.pattern)));
        } else {
            warnings.push(diag(location, WebDiagnosticKind::Other, f.pattern.to_owned(), format!("possible secret ({}); the value is not shown", f.pattern)));
        }
    }
    if refused.is_empty() {
        return Ok(());
    }
    // The scan refuses before the forms are compiled, so the refusal that names the control and the property, and says
    // where the value belongs (WASM-005 T13, AC9), would never be reached for a form this scan stops: it is said here
    // as well, first, for each form the scan found something in (found by the T25 sweep of 2.0.277).
    let mut named = Vec::new();
    for rel in &req.forms {
        let rel = rel.replace('\\', "/");
        if !refused.iter().any(|d| d.location.split(':').next() == Some(rel.as_str())) {
            continue;
        }
        let Some(text) = files.iter().find(|(f, _)| *f == rel).map(|(_, t)| t) else { continue };
        let Ok(form) = cobolt_forms::xml::load_form_from_str(text) else { continue };
        named.extend(cobolt_codegen::remote_controls::secrets_on_form(&form).iter().map(|s| secret_on_form_diag(&rel, s)));
    }
    named.extend(refused);
    Err(WebBuildError::Refused(named))
}

impl WebBuildBackend for GeneratorBackend {
    fn name(&self) -> &str {
        "cobolt-wasm"
    }

    fn check(&self, req: &WebBuildRequest) -> Result<(), WebBuildError> {
        self.check_with_warnings(req).map(|_| ())
    }

    fn check_with_warnings(&self, req: &WebBuildRequest) -> Result<Vec<WebDiagnostic>, WebBuildError> {
        // The same steps as the Build up to the generator; the bytes are
        // discarded, nothing is written (WASM-002 R3: Check and Build agree).
        let mut warnings = Vec::new();
        gate_inputs(req, &mut warnings)?;
        let (forms, _) = self.compile(req, &mut warnings, &|_| true)?;
        stylesheets(req, &forms)?;
        backend_programs(req, &forms)?;
        // WASM-009 D14: what Build refuses, Check says.
        let identity = cobolt_compiler::backend_build::identity_for_build(&req.project_dir.join("backend"));
        known_secrets_in_sources(req, &cobolt_web_bundle::secrets::KnownSecrets(identity.secrets))?;
        Ok(warnings)
    }

    fn build(&self, req: &WebBuildRequest) -> Result<BuildReport, WebBuildError> {
        self.build_with_progress(req, &|_| true)
    }

    fn build_with_progress(&self, req: &WebBuildRequest, progress: BuildProgress<'_>) -> Result<BuildReport, WebBuildError> {
        let started = Instant::now();
        let mut warnings: Vec<WebDiagnostic> = Vec::new();
        enter(progress, BuildStage::Reading)?;
        gate_inputs(req, &mut warnings)?;
        let (forms, modules) = self.compile(req, &mut warnings, progress)?;
        enter(progress, BuildStage::Companions)?;
        let mut sheets = stylesheets(req, &forms)?;
        // WASM-005 T9: the backend end of the forms' data controls, regenerated
        // on every Build like the forms' own programs.
        let backend = backend_programs(req, &forms)?;
        write_backend_programs(&req.project_dir, &backend).map_err(|e| {
            WebBuildError::Failed(format!("cannot write backend/{}: {e}", cobolt_codegen::remote_controls::GENERATED_DIR))
        })?;
        // WASM-009 T15: the identity programs follow the backend's `[identity]` section.
        cobolt_compiler::backend_build::regenerate_identity(&req.project_dir.join("backend")).map_err(|e| WebBuildError::Failed(e.to_string()))?;
        // Spec 117 T19: the Visual Insights service and its data programs follow the project's data sources.
        cobolt_compiler::backend_build::regenerate_insights(&req.project_dir).map_err(|e| WebBuildError::Failed(e.to_string()))?;
        // WASM-009 D9, D14: the page's reCAPTCHA site key comes from the backend, and no form or
        // copybook may hold one of the backend's identity secrets (the bundle is searched too).
        let identity = cobolt_compiler::backend_build::identity_for_build(&req.project_dir.join("backend"));
        let page_flow = identity.page_flow();
        let known_secrets = cobolt_web_bundle::secrets::KnownSecrets(identity.secrets);
        known_secrets_in_sources(req, &known_secrets)?;
        enter(progress, BuildStage::Assets)?;
        let player = match &req.player_dir {
            Some(dir) => player_dir_from(Some(dir.clone()), None),
            None => player_dir(),
        }
        .map_err(WebBuildError::Failed)?;
        let player = select_player(&player, req.web.player.as_deref()).map_err(WebBuildError::PlayerPin)?;
        let mut menus = Vec::new();
        for f in &forms {
            let dir = req.project_dir.join(&f.rel);
            let dir = dir.parent().unwrap_or(&req.project_dir);
            let mut controls = Vec::new();
            all_controls(&f.form.controls, &mut controls);
            for c in controls {
                let p = cobolt_forms::menu::menu_yaml_path(dir, &c.id);
                if let Ok(yaml) = std::fs::read_to_string(&p) {
                    menus.push(MenuInput {
                        form: f.form.name.clone(),
                        control: c.id.clone(),
                        yaml,
                    });
                }
            }
        }
        let mut assets: Vec<AssetInput> = req
            .assets
            .iter()
            .filter_map(|rel| {
                std::fs::read(req.project_dir.join(rel))
                    .ok()
                    .map(|bytes| AssetInput {
                        path: rel.replace('\\', "/"),
                        bytes,
                    })
            })
            .collect();
        // WASM-018 T27 (Q7): every font the project references ships with the bundle.
        let font_outcome = project_fonts(req, &forms, &assets, &mut warnings)?;
        for (path, bytes) in &font_outcome.files {
            assets.push(AssetInput { path: path.clone(), bytes: bytes.clone() });
        }
        use cobolt_compiler::project_kind::Isolation;
        let (backend_contract, backend_idempotent) = backend_contract(&req.project_dir);
        let shows_insights = cobolt_compiler::project_manifest_view(&req.manifest).is_ok_and(|v| !v.insights.is_empty());
        let options = BundleOptions {
            // One mapping, shared with the test fixtures (WASM-011 R1).
            style: AppStyle::from_name(req.web.style.as_str()).unwrap_or_default(),
            title: req.name.clone(),
            // `[project] locale` (2.0.432): the language of the page and of the player's own texts, and the country
            // whose holy days a date field's calendar marks. A project that names none stays in English, as before.
            locale: {
                let named = cobolt_compiler::project_locale(&req.manifest);
                if named.is_empty() {
                    BundleOptions::default().locale
                } else {
                    named
                }
            },
            isolation: match req.web.isolation {
                Isolation::Off => cobolt_web_bundle::Isolation::Off,
                Isolation::RequireCorp => cobolt_web_bundle::Isolation::RequireCorp,
                Isolation::Credentialless => cobolt_web_bundle::Isolation::Credentialless,
            },
            backend_origins: backend_origin(&req.web.backend_url).into_iter().collect(),
            max_frame: Some(req.web.max_payload_bytes),
            // The project's `loading_effect` (2.0.413): what a control marked `LoadingEffect` shows while a call is in flight.
            loading_effect: cobolt_web_bundle::LoadingEffect::from_name(req.web.loading_effect.as_str()).unwrap_or_default(),
            backend_contract,
            backend_idempotent,
            // `[links] schemes` (WASM-006 R7): the same reader the desktop hosts publish from.
            link_schemes: cobolt_compiler::project_link_schemes(&req.manifest),
            // A see-through theme (Spatial), or a main form whose own face is translucent, needs
            // something behind it: the same stand-in for a desktop its pictures are drawn over.
            backdrop: {
                let main = forms.iter().find(|f| f.form.main_form).or(forms.first());
                let theme = cobolt_forms::theme::resolve_theme_id(
                    main.and_then(|f| f.form.theme.as_deref()),
                    req.form_theme.as_deref(),
                );
                (cobolt_forms::theme::is_see_through(&theme) || main.is_some_and(|f| cobolt_forms::theme::lets_the_desktop_show(&f.form))).then(|| {
                    let (r, g, b) = cobolt_forms::theme::SEE_THROUGH_BACKDROP_RGB;
                    format!("#{r:02X}{g:02X}{b:02X}")
                })
            },
            theme: sheets.theme.take(),
            browsers: browsers_of(&req.web.browsers),
            // Spec 117 T60: the deployment kit's nginx sites serve the insights the project lists.
            insights: shows_insights,
            // Spec 117 T62: each insight's page, at `/insights/<id>/`, on the form made for it.
            insight_pages: standalone_pages(req)
                .into_iter()
                .map(|p| cobolt_web_bundle::InsightPage { id: p.id, form: p.form, title: p.title })
                .collect(),
            recaptcha_site_key: identity.site_key.unwrap_or_default(),
            // An Authentication control whose `Mode` is `Auto` shows the provider's page or its own screens, as the Backend
            // signs in (BUG-030).
            auth_flow: page_flow.into(),
            sign_in_form: req.web.sign_in_form.clone(),
            known_secrets,
            // WASM-013 R11: the profile and the `unsafe` settings reach the bundle, whose own checks stay as they are.
            release: req.profile == super::BuildProfile::Release,
            unsafe_plain_ws: req.web.unsafe_.plain_ws,
            skip_secret_scan: req.web.unsafe_.skip_secret_scan,
            security: security_txt_of(req),
            csp: cobolt_web_bundle::csp::CspOptions {
                report_only: req.web.unsafe_.csp_report_only,
                // Spec 117 M12: on a phone, the shell answers an insight's page at an address of its own.
                extra_frame: if shows_insights && req.kind == cobolt_compiler::project_kind::ProjectKind::Mobile {
                    cobolt_forms::viewer_insight::MOBILE_FRAME_ORIGINS.map(str::to_string).to_vec()
                } else {
                    Vec::new()
                },
                ..BundleOptions::default().csp
            },
            ..BundleOptions::default()
        };
        let program_multi = modules.multi.as_ref().map(|c| c.wasm.clone());
        let program_single = modules.single.as_ref().map(|c| c.wasm.clone());
        let input = BundleInput {
            project: req.name.clone(),
            program_multi,
            program_single,
            forms: forms
                .iter()
                .map(|f| FormInput {
                    name: f.form.name.clone(),
                    cfrm: f.cfrm.clone(),
                    stylesheet: sheets.forms.remove(&f.form.name),
                })
                .collect(),
            stylesheet: sheets.app.take(),
            menus,
            assets,
            player: {
                let mut p = load_player(&player);
                trim_graphics_parts(&mut p, forms.iter().map(|f| f.form.controls.as_slice()));
                p
            },
            options,
        };
        enter(progress, BuildStage::Bundling)?;
        let bundle = cobolt_web_bundle::assemble_bundle(&input)
            .map_err(|e| WebBuildError::Failed(e.to_string()))?;
        for w in &bundle.report.warnings {
            warnings.push(WebDiagnostic::from(w.clone()));
        }
        // Spec 117 M12: an application on a phone has no site to load an insight's page from, so its bundle carries them.
        let mut files = bundle.files;
        files.extend(app_insights(req, &forms, &mut warnings)?);
        enter(progress, BuildStage::Writing)?;
        replace_dir(&req.out_dir, &files).map_err(|e| {
            WebBuildError::Failed(format!("cannot write {}: {e}", req.out_dir.display()))
        })?;
        let startup_ms = modules
            .multi
            .as_ref()
            .or(modules.single.as_ref())
            .and_then(|c| measure_startup(&c.wasm));
        Ok(BuildReport {
            bundle_dir: req.out_dir.clone(),
            size: BundleSize::of_dir(&req.out_dir),
            startup_ms,
            warnings,
            duration_ms: started.elapsed().as_millis() as u64,
            connect_src: connect_src(&bundle.report.csp_meta),
            player: player_sizes(&player),
            budget: Some(bundle.report.budget),
            fonts: font_outcome.shipped,
            secret_scan: bundle.report.secret_scan.as_ref().map(|s| super::SecretScan { scanned_files: s.scanned_files, findings: s.findings.clone() }),
        })
    }
}

/// The pages of the insights a Mobile project's forms show ([`crate::insight_deploy::app_pages`]), as files of its bundle;
/// none for another kind of project, whose site serves them.
fn app_insights(req: &WebBuildRequest, forms: &[LoadedForm], warnings: &mut Vec<WebDiagnostic>) -> Result<Vec<cobolt_web_bundle::BundleFile>, WebBuildError> {
    use crate::insight_deploy::Content;
    if req.kind != cobolt_compiler::project_kind::ProjectKind::Mobile {
        return Ok(Vec::new());
    }
    let listed = cobolt_compiler::project_manifest_view(&req.manifest).map(|v| v.insights).map_err(WebBuildError::Failed)?;
    let sources: Vec<String> = req.sources.iter().filter_map(|rel| std::fs::read_to_string(req.project_dir.join(rel)).ok()).collect();
    let texts: Vec<&str> = forms.iter().map(|f| f.cfrm.as_str()).chain(sources.iter().map(String::as_str)).collect();
    let pages = crate::insight_deploy::app_pages(&req.project_dir, &listed, &texts, req.profile != super::BuildProfile::Release).map_err(WebBuildError::Failed)?;
    warnings.extend(pages.notes.iter().map(|n| diag(String::new(), WebDiagnosticKind::Other, "insight".into(), n.clone())));
    pages
        .files
        .into_iter()
        .map(|(path, content)| {
            let bytes = match content {
                Content::Made(b) => b,
                Content::File(p) => std::fs::read(&p).map_err(|e| WebBuildError::Failed(format!("{} cannot be read: {e}", p.display())))?,
            };
            Ok(cobolt_web_bundle::BundleFile { path, bytes })
        })
        .collect()
}

/// The families the project's forms and programs name, decided against the project's `Assets/` and this machine's
/// fonts ([`crate::fonts::plan`]): a family nothing supplies, or a font that forbids embedding, refuses the build
/// naming the family and where it is used; a `SetFont` whose argument is not a literal is a warning (the program
/// may ship the file under `Assets/`). The project's COBOL is read, never written.
fn project_fonts(
    req: &WebBuildRequest,
    forms: &[LoadedForm],
    assets: &[AssetInput],
    warnings: &mut Vec<WebDiagnostic>,
) -> Result<crate::fonts::FontOutcome, WebBuildError> {
    use crate::fonts::{plan, references, SystemFonts};
    let mut texts: Vec<(String, String)> = forms.iter().map(|f| (f.rel.clone(), f.cfrm.clone())).collect();
    for rel in &req.sources {
        if let Ok(t) = std::fs::read_to_string(req.project_dir.join(rel)) {
            texts.push((rel.replace('\\', "/"), t));
        }
    }
    let refs = references(forms.iter().map(|f| (f.rel.as_str(), &f.form)), &texts);
    let needs = refs.needs;
    for (rel, line) in refs.non_literal {
        warnings.push(diag(
            format!("{rel}:{line}"),
            WebDiagnosticKind::Other,
            "SetFont".into(),
            "SetFont names its font in a data item, so the Build cannot know which font file the program needs: put the font file under Assets/ and it ships".into(),
        ));
    }
    let files: Vec<(String, Vec<u8>)> = assets.iter().map(|a| (a.path.clone(), a.bytes.clone())).collect();
    let outcome = if needs.is_empty() && !files.iter().any(|(p, _)| is_font_path(p)) {
        crate::fonts::FontOutcome::default()
    } else {
        plan(&needs, &files, &SystemFonts::load(), true)
    };
    warnings.extend(outcome.warnings.iter().map(|w| diag(String::new(), WebDiagnosticKind::Other, "font".into(), w.clone())));
    if !outcome.errors.is_empty() {
        return Err(WebBuildError::Refused(
            outcome.errors.iter().map(|e| diag(String::new(), WebDiagnosticKind::Other, "font".into(), e.clone())).collect(),
        ));
    }
    Ok(outcome)
}

fn is_font_path(p: &str) -> bool {
    let p = p.to_ascii_lowercase();
    [".ttf", ".otf", ".ttc", ".woff", ".woff2"].iter().any(|e| p.ends_with(e))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 117 T67 (the Container check): a deployed page showed the draft's new name while Production served v1.
    /// The page is named after the version the highest environment serves; a renamed draft never reaches it.
    #[test]
    fn an_insights_page_is_named_after_a_published_version_never_the_draft() {
        let base = std::env::temp_dir().join(format!("prc-published-title-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("insights").join("sales");
        let example = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights/insights/sales-performance-2026/insight.cins")).unwrap();
        let named = |name: &str| {
            let mut v: serde_json::Value = serde_json::from_str(&example).unwrap();
            v["name"] = serde_json::Value::String(name.to_string());
            serde_json::to_string_pretty(&v).unwrap()
        };
        let rel = "insights/sales/insight.cins";
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("insight.cins"), named("Layoffs plan, not published")).unwrap();
        assert_eq!(published_title(&base, "sales", rel), "sales", "nothing published: the id, not the draft's name");

        for (n, name) in [(1, "Sales 2026"), (2, "Sales 2026, revised")] {
            let v = dir.join("versions").join(cobolt_insight::version::folder_name(n));
            std::fs::create_dir_all(&v).unwrap();
            std::fs::write(v.join("insight.cins"), named(name)).unwrap();
        }
        let actor = cobolt_insight::state::Actor { who: "ana", when: "2026-12-18T12:00:00Z" };
        let mut state = cobolt_insight::state::StateFile::create("sales", &actor);
        let write = |state: &cobolt_insight::state::StateFile| std::fs::write(dir.join("state.toml"), state.to_toml()).unwrap();
        state.live.insert("development".into(), 2);
        write(&state);
        assert_eq!(published_title(&base, "sales", rel), "Sales 2026, revised", "Development's version");
        state.live.insert("test".into(), 1);
        write(&state);
        assert_eq!(published_title(&base, "sales", rel), "Sales 2026", "Test's, above Development's");
        state.live.insert("production".into(), 2);
        write(&state);
        assert_eq!(published_title(&base, "sales", rel), "Sales 2026, revised", "Production's, above all");
        let _ = std::fs::remove_dir_all(&base);
    }

    fn loaded(kinds: &[&str]) -> Vec<Control> {
        kinds.iter().enumerate().map(|(i, k)| Control::new(format!("C-{i}"), cobolt_forms::model::ControlType::from_str(k), 0, 0)).collect()
    }

    fn player() -> PlayerInput {
        let part = |n: &str| PlayerPartInput { name: n.into(), files: Vec::new(), entry_js: format!("{n}.js"), entry_wasm: format!("{n}_bg.wasm") };
        PlayerInput { parts: ["canvas", "graphics", "graphics3d", "insight", "mermaid", "pdf"].iter().map(|n| part(n)).collect(), ..Default::default() }
    }

    fn names(p: &PlayerInput) -> Vec<&str> {
        p.parts.iter().map(|x| x.name.as_str()).collect()
    }

    #[test]
    fn a_project_ships_only_the_graphics_parts_its_forms_need() {
        let mut p = player();
        trim_graphics_parts(&mut p, [loaded(&["Button"])].iter().map(|c| c.as_slice()));
        assert_eq!(names(&p), ["mermaid", "pdf"], "no graphics object: none of the three, the others untouched, and never the insight part");
        let mut p = player();
        trim_graphics_parts(&mut p, [loaded(&["Canvas2D"])].iter().map(|c| c.as_slice()));
        assert_eq!(names(&p), ["canvas", "mermaid", "pdf"]);
        let mut p = player();
        trim_graphics_parts(&mut p, [loaded(&["Canvas2D"]), loaded(&["Scene3D", "Canvas3D"])].iter().map(|c| c.as_slice()));
        assert_eq!(names(&p), ["canvas", "graphics3d", "mermaid", "pdf"], "each form gets its own part; a form without 3D still fetches the light one");
        println!("parts shipped: none for a form without graphics; canvas for a Canvas2D; canvas + graphics3d for a project with both");
    }

    /// WASM-009 D14 (AC6): the backend's identity secrets, known by value, are found in a form and in a
    /// copybook, each named by file, line and setting and never shown; the same project with the values
    /// only behind `env:` in `backend.toml` passes. The site key is read for the page.
    #[test]
    fn a_known_identity_secret_in_a_form_or_a_copybook_stops_the_build_by_file_and_setting() {
        use crate::create;
        let dir = std::env::temp_dir().join(format!("pr-identity-sources-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let request = create::CreateRequest::new("Shop").template("web");
        create::create_project_with(&dir, &request).unwrap();
        let plan = create::plan(&request, &crate::templates::builtin()).unwrap();
        let mut req = WebBuildRequest::from_manifest(&dir.join(&plan.manifest_name)).unwrap();
        let (client, recaptcha, cookie) = ("client-secret-AC6-0123456789", "6Lc-recaptcha-secret-AC6-0123", "Y29va2llLWtleS1BQzYtMDEyMzQ1Njc4OQ==");
        for (k, v) in [("PRC_AC6_CLIENT", client), ("PRC_AC6_RECAPTCHA", recaptcha), ("PRC_AC6_COOKIE", cookie)] {
            std::env::set_var(k, v);
        }
        let backend = dir.join("backend");
        let mut toml = std::fs::read_to_string(backend.join("backend.toml")).unwrap();
        toml.push_str("\n[identity]\nprovider = \"cognito\"\ncookie_key = \"env:PRC_AC6_COOKIE\"\n[identity.settings]\nregion = \"eu-west-1\"\nuser_pool_id = \"eu-west-1_P\"\nclient_id = \"app\"\nclient_secret = \"env:PRC_AC6_CLIENT\"\n[identity.recaptcha]\nsite_key = \"6Lc-site-key-public\"\nsecret = \"env:PRC_AC6_RECAPTCHA\"\n");
        std::fs::write(backend.join("backend.toml"), toml).unwrap();
        let identity = cobolt_compiler::backend_build::identity_for_build(&backend);
        assert_eq!(identity.site_key.as_deref(), Some("6Lc-site-key-public"), "the page's site key comes from the backend");
        let known = cobolt_web_bundle::secrets::KnownSecrets(identity.secrets);
        assert_eq!(known.0.len(), 3, "{known:?}");
        known_secrets_in_sources(&req, &known).expect("the values only behind env: build");

        let form = req.forms.first().expect("a form").clone();
        let mut text = std::fs::read_to_string(dir.join(&form)).unwrap();
        text.push_str(&format!("<!-- {client} -->\n<!-- {recaptcha} -->\n"));
        std::fs::write(dir.join(&form), text).unwrap();
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/KEYS.cpy"), format!("       01 K PIC X(40) VALUE \"{cookie}\".\n")).unwrap();
        req.sources.push("src/KEYS.cpy".into());
        let WebBuildError::Failed(e) = known_secrets_in_sources(&req, &known).unwrap_err() else { panic!("a failure") };
        println!("{e}");
        for (file, setting) in [(form.as_str(), "identity.settings.client_secret"), (form.as_str(), "identity.recaptcha.secret"), ("src/KEYS.cpy", "identity.cookie_key")] {
            assert!(e.lines().any(|l| l.starts_with(&format!("{file}: line ")) && l.contains(setting)), "{file} / {setting}: {e}");
        }
        for v in [client, recaptcha, cookie] {
            assert!(!e.contains(v), "a value is shown: {e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Build says each step as it enters it, in the order of [`BuildStage::ALL`], and a progress that answers no
    /// ends it at that step with the failure that says so and writes no page (the progress window of a Run, whose
    /// Cancel is that answer).
    #[test]
    fn a_build_says_its_steps_in_order_and_stops_where_the_progress_says_no() {
        use crate::create;
        use std::sync::Mutex;
        let dir = std::env::temp_dir().join(format!("pr-build-progress-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let request = create::CreateRequest::new("Shop").template("web");
        create::create_project_with(&dir, &request).unwrap();
        let plan = create::plan(&request, &crate::templates::builtin()).unwrap();
        let req = WebBuildRequest::from_manifest(&dir.join(&plan.manifest_name)).unwrap();

        // Let it go: the steps come in the order of the Build. Where no player is built (a checkout that never built
        // one) the Build ends at its Assets step, so the order is what is checked, and that the first steps came.
        let seen = Mutex::new(Vec::new());
        let outcome = GeneratorBackend.build_with_progress(&req, &|s| {
            seen.lock().unwrap().push(s);
            true
        });
        let seen = seen.into_inner().unwrap();
        assert_eq!(seen, BuildStage::ALL[..seen.len()].to_vec(), "the steps are said in the order of a Build, none twice");
        assert!(seen.len() >= 3, "a project is read, compiled and given its companions before anything can be missing: {seen:?}");
        if outcome.is_ok() {
            assert_eq!(seen, BuildStage::ALL.to_vec(), "a Build that succeeded went through every step");
        }

        // Stop it at each of the first steps: the Build ends there, says why, and names the step it stopped at.
        for stop_at in [BuildStage::Reading, BuildStage::Generating, BuildStage::Companions] {
            let _ = std::fs::remove_dir_all(&req.out_dir);
            let said = Mutex::new(Vec::new());
            let err = GeneratorBackend
                .build_with_progress(&req, &|s| {
                    said.lock().unwrap().push(s);
                    s != stop_at
                })
                .expect_err("a Build told to stop does not finish");
            assert!(matches!(&err, WebBuildError::Failed(why) if why == BUILD_CANCELLED), "{stop_at:?}: {err:?}");
            assert_eq!(said.into_inner().unwrap().last(), Some(&stop_at), "it stops at the step that said no, and goes no further");
            assert!(!req.out_dir.exists(), "{stop_at:?}: a Build stopped before it wrote writes no page");
        }
        println!("steps of a Build, in order: {:?}", seen);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A kept player: a folder with the record a `build_player` writes (only what the pin reads).
    fn kept(dir: &Path, version: &str, abi: u32, description: u32) {
        std::fs::create_dir_all(dir).unwrap();
        let rec = serde_json::json!({"versions": {"abi": abi, "description": description, "player": version}});
        std::fs::write(dir.join("player-build.json"), rec.to_string()).unwrap();
    }

    /// WASM-016 R11, Q6: no pin is the current player; a pin names a kept one this compiler can build for;
    /// a pin to a player not kept lists the kept ones; a pin to one the compiler can no longer emit for
    /// names it and the oldest it can.
    #[test]
    fn a_pinned_player_is_chosen_from_the_kept_ones_or_refused_with_the_reason() {
        let root = std::env::temp_dir().join(format!("pr-player-pin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let cur = root.join("web-player");
        let (abi, fmt) = (cobolt_wasm_abi::ABI_VERSION, cobolt_web_bundle::DESCRIPTION_VERSION);
        kept(&cur, "2.2.0", abi, fmt);
        kept(&cur.join("archive/2.1.0"), "2.1.0", abi, fmt);
        kept(&cur.join("archive/2.0.0"), "2.0.0", abi, fmt);
        kept(&cur.join("archive/1.9.9"), "1.9.9", abi + 1, fmt);

        assert_eq!(select_player(&cur, None).unwrap(), cur, "no pin: the current player");
        assert_eq!(select_player(&cur, Some("  ")).unwrap(), cur, "an empty pin is no pin");
        assert_eq!(select_player(&cur, Some("2.2.0")).unwrap(), cur, "pinned to the current one");
        assert_eq!(select_player(&cur, Some("2.0.0")).unwrap(), cur.join("archive/2.0.0"));

        let absent = select_player(&cur, Some("2.0.5")).unwrap_err();
        assert_eq!(absent, PlayerPinError::NotKept { pinned: "2.0.5".into(), kept: vec!["1.9.9".into(), "2.0.0".into(), "2.1.0".into(), "2.2.0".into()] });
        assert!(absent.to_string().contains("2.0.5") && absent.to_string().contains("1.9.9, 2.0.0, 2.1.0, 2.2.0"), "{absent}");

        let old = select_player(&cur, Some("1.9.9")).unwrap_err();
        assert_eq!(old, PlayerPinError::CannotEmit { pinned: "1.9.9".into(), abi: abi + 1, description: fmt, oldest: Some("2.0.0".into()) });
        let text = WebBuildError::PlayerPin(old).to_string();
        assert!(text.contains("pins player 1.9.9") && text.contains("oldest player it can build for is 2.0.0"), "{text}");
        println!("{absent}\n{text}");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// WASM-014 T6: the page learns the Backend's contract version and its
    /// idempotent programs from `backend/exports.toml` (and the Build's
    /// generated one); a project with no Backend gives neither.
    #[test]
    fn the_page_learns_the_backends_contract_and_its_idempotent_programs() {
        let root = std::env::temp_dir().join(format!("pr-backend-contract-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(backend_contract(&root), (None, Vec::<String>::new()));
        std::fs::create_dir_all(root.join("backend/generated")).unwrap();
        std::fs::write(
            root.join("backend/exports.toml"),
            "[contract]\nversion = \"1.4.0\"\n\n[[export]]\nprogram = \"fund-totals\"\npublic = true\nidempotent = true\n\n[[export]]\nprogram = \"SAVE-ORDER\"\n",
        )
        .unwrap();
        std::fs::write(root.join("backend/generated/exports.toml"), "[contract]\nversion = \"1.0.0\"\n\n[[export]]\nprogram = \"GRID-READ\"\nidempotent = true\n").unwrap();
        let got = backend_contract(&root);
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(got, (Some("1.4.0".to_owned()), vec!["FUND-TOTALS".to_owned(), "GRID-READ".to_owned()]));
    }

    /// WASM-005 T9: Build owns `backend/generated/` — it writes the programs
    /// and their exports, removes a program it no longer generates, and never
    /// touches (or overwrites) a file it did not write.
    #[test]
    fn the_build_regenerates_backend_generated_and_leaves_the_developers_files() {
        use cobolt_codegen::remote_controls::{fixtures, generate_backend, GeneratedBackend};
        let root = std::env::temp_dir().join(format!("pr-backend-gen-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join("backend").join("generated");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("NOTES.txt"), "mine").unwrap();
        let load = |_: &str| Ok(fixtures::customers_cidx("data/customers.idx"));
        let g = generate_backend(&fixtures::grid_forms(), &load).unwrap();

        write_backend_programs(&root, &g).unwrap();
        let mut names: Vec<String> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        assert_eq!(names.len(), g.programs.len() + 2, "{names:?}");
        assert!(names.contains(&"exports.toml".to_string()) && names.contains(&"NOTES.txt".to_string()));

        // One grid less: its programs go, everything else stays.
        let fewer = GeneratedBackend { programs: g.programs[..2].to_vec(), ..Default::default() };
        write_backend_programs(&root, &fewer).unwrap();
        assert!(!dir.join(&g.programs[4].file_name).exists(), "a program no longer generated is removed");
        assert!(dir.join(&g.programs[0].file_name).exists());
        assert_eq!(std::fs::read_to_string(dir.join("NOTES.txt")).unwrap(), "mine");

        // A file of the developer's under a generated name is never overwritten.
        std::fs::write(dir.join(&g.programs[1].file_name), "hand written").unwrap();
        let err = write_backend_programs(&root, &fewer).unwrap_err();
        assert!(err.to_string().contains("is not a generated file"), "{err}");
        assert_eq!(std::fs::read_to_string(dir.join(&g.programs[1].file_name)).unwrap(), "hand written");

        // Nothing generated: the generated files go, the developer's stay.
        std::fs::remove_file(dir.join(&g.programs[1].file_name)).unwrap();
        write_backend_programs(&root, &GeneratedBackend::default()).unwrap();
        let left: Vec<String> =
            std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(left, vec!["NOTES.txt".to_string()]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_backend_origin_keeps_the_websocket_scheme() {
        // 2.1.96: the path stays — the page connects to this very address, and nginx hands only `/ws` to the Backend.
        assert_eq!(backend_origin("wss://api.example.com/ws"), Some("wss://api.example.com/ws".into()));
        assert_eq!(backend_origin("WSS://api.example.com:8443"), Some("wss://api.example.com:8443".into()));
        assert_eq!(backend_origin("ws://127.0.0.1:8443/ws"), Some("ws://127.0.0.1:8443/ws".into()));
        assert_eq!(backend_origin(" wss://prc-server.invalid/ws#x "), Some("wss://prc-server.invalid/ws".into()));
        assert_eq!(backend_origin("  "), None);
        // Not a WebSocket address: passed on whole, and the bundle refuses it by name.
        assert_eq!(backend_origin("https://api.example.com"), Some("https://api.example.com".into()));
        assert_eq!(connect_src("default-src 'none'; connect-src 'self' wss://a.b; object-src 'none'"), "connect-src 'self' wss://a.b");
    }

    /// The application starts at the form marked as the main form, wherever the project lists it (BUG-012).
    #[test]
    fn the_marked_form_is_the_one_the_application_starts_at() {
        let started_at = |tag: &str, marked: &[&str]| {
            let dir = std::env::temp_dir().join(format!("prc-main-form-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("webforms")).unwrap();
            for name in ["sign-in", "orders", "home"] {
                let mut form = cobolt_forms::Form::new(name.to_uppercase(), name, 800, 600);
                form.main_form = marked.contains(&name);
                cobolt_forms::save_form(&form, &dir.join(format!("webforms/{name}.wcfrm"))).unwrap();
            }
            std::fs::write(
                dir.join("W.project.toml"),
                "[project]\nname = \"W.project\"\nversion = \"1.0.0\"\nmain = \"\"\nkind = \"web\"\n\n[files]\nforms = [\"webforms/sign-in.wcfrm\", \"webforms/orders.wcfrm\", \"webforms/home.wcfrm\"]\n",
            )
            .unwrap();
            let req = WebBuildRequest::from_manifest(&dir.join("W.project.toml")).unwrap();
            let forms = GeneratorBackend.load_forms(&req, &mut Vec::new());
            let r = forms.map(|forms| form_specs(&forms).iter().map(|s| (s.name.clone(), s.main)).collect::<Vec<_>>()).map_err(|e| e.to_string());
            let _ = std::fs::remove_dir_all(&dir);
            r
        };
        let list = |names: [&str; 3]| Ok(names.iter().enumerate().map(|(i, n)| (n.to_string(), i == 0)).collect::<Vec<_>>());
        assert_eq!(started_at("third", &["home"]), list(["HOME", "SIGN-IN", "ORDERS"]));
        assert_eq!(started_at("first", &["sign-in"]), list(["SIGN-IN", "ORDERS", "HOME"]));
        assert_eq!(started_at("none", &[]), list(["SIGN-IN", "ORDERS", "HOME"]));
        let two = started_at("two", &["orders", "home"]).unwrap_err();
        assert!(two.contains("ORDERS, HOME") && two.contains("exactly one may be"), "{two}");
    }

    /// The date `days` after today, `YYYY-MM-DD` (UTC).
    fn date_after(days: i64) -> String {
        let z = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64 / 86_400 + days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        format!("{:04}-{:02}-{:02}", yoe + era * 400 + i64::from(m <= 2), m, d)
    }

    /// WASM-013 T21: Check and Build pass `[mobile.pinning]` through the same gate: wrong, it stops them naming the key; right
    /// but near its end, it warns; absent, nothing.
    #[test]
    fn the_pinning_table_stops_check_and_build_when_wrong_and_warns_near_its_end() {
        let (a, b) = (format!("sha256/{}=", "A".repeat(43)), format!("sha256/{}=", "E".repeat(43)));
        let manifest = |pinning: &str| {
            format!("[project]\nname = \"M.project\"\nversion = \"1.0.0\"\nmain = \"\"\nkind = \"mobile\"\n\n[files]\nforms = [\"mobileforms/main-form.cfrm\"]\n\n[mobile]\nplatform = \"android\"\ndevice = \"phone\"\n{pinning}")
        };
        let gate = |tag: &str, pinning: &str| {
            let dir = std::env::temp_dir().join(format!("prc-pin-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("M.project.toml"), manifest(pinning)).unwrap();
            let req = WebBuildRequest::from_manifest(&dir.join("M.project.toml")).unwrap();
            let mut warnings = Vec::new();
            let r = gate_inputs(&req, &mut warnings);
            let _ = std::fs::remove_dir_all(&dir);
            (r, warnings)
        };
        // Absent: pinning is off.
        let (r, w) = gate("none", "");
        assert!(r.is_ok() && w.iter().all(|d| !d.message.starts_with("pin-expiring")), "{r:?} {w:?}");
        // Right, far from its end.
        let far = date_after(90);
        let (r, w) = gate("ok", &format!("\n[mobile.pinning]\npins = [\"{a}\", \"{b}\"]\nexpires = \"{far}\"\n"));
        assert!(r.is_ok() && w.iter().all(|d| !d.message.starts_with("pin-expiring")), "{r:?} {w:?}");
        // Right, ten days from its end: a warning, in the form the IDE translates.
        let soon = date_after(10);
        let (r, w) = gate("soon", &format!("\n[mobile.pinning]\npins = [\"{a}\", \"{b}\"]\nexpires = \"{soon}\"\n"));
        assert!(r.is_ok(), "{r:?}");
        let said = w.iter().find(|d| d.message.starts_with("pin-expiring")).unwrap_or_else(|| panic!("{w:?}"));
        let days: i64 = said.message.rsplit(' ').next().unwrap().parse().unwrap();
        assert!(said.location == "manifest" && said.message.contains(&soon) && (9..=11).contains(&days), "{said:?}");
        // Wrong: one pin, a date that has passed.
        for (label, table, why) in [
            ("one pin", format!("\n[mobile.pinning]\npins = [\"{a}\"]\nexpires = \"{far}\"\n"), "at least two different pins"),
            ("past", format!("\n[mobile.pinning]\npins = [\"{a}\", \"{b}\"]\nexpires = \"2020-01-01\"\n"), "the date has passed"),
            ("empty table", "\n[mobile.pinning]\n".to_string(), "expires: required"),
        ] {
            match gate(label, &table).0 {
                Err(WebBuildError::Refused(list)) => assert!(list.iter().any(|d| d.location == "manifest" && d.message.contains(why)), "{label}: {list:?}"),
                other => panic!("{label}: expected a refusal, got {other:?}"),
            }
        }
    }

    #[test]
    fn hidden_files_are_not_player_parts() {
        let root = std::env::temp_dir().join(format!("pr-hidden-parts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let part = root.join("parts").join("graphics3d");
        std::fs::create_dir_all(&part).unwrap();
        std::fs::write(part.join("graphics3d.js"), "js").unwrap();
        std::fs::write(part.join("graphics3d_bg.wasm"), "wasm").unwrap();
        std::fs::write(part.join(".DS_Store"), "junk").unwrap();
        std::fs::write(root.join("parts").join(".DS_Store"), "junk").unwrap();
        std::fs::create_dir_all(root.join("parts").join(".hidden-dir")).unwrap();
        let p = load_player(&root);
        let names: Vec<&str> = p.parts.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["graphics3d"], "{names:?}");
        let files: Vec<&str> = p.parts[0].files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(files, ["graphics3d.js", "graphics3d_bg.wasm"], "{files:?}");
        let _ = std::fs::remove_dir_all(&root);
    }
}
