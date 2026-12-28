// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Project explorer panel.
//!
//! Two display modes:
//!
//! **Project mode** (when a `CoboltProject` is loaded):
//!   Shows three collapsible sections — Sources, Forms, Assets — each with a
//!   `[+]` button to add files and a right-click context menu to remove them.
//!
//! **Tree mode** (no project loaded):
//!   Shows the raw directory tree for the current root, just like before.
//!
//! The panel returns a `Vec<ProjectPanelEvent>` every frame; the caller
//! processes those events against the application state.

use crate::capped_menu::{CappedContextMenu, CappedMenu};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use egui::{Color32, Context, Panel, RichText, ScrollArea, Ui};

use cobolt_forms::model::Form;
use cobolt_indexed::{IndexedDefinition, IndexedField};

use crate::i18n::Tr;
use crate::panels::toolbox;
use crate::project_model::{relative_to, Category, CoboltProject, ElementStatus, FileKind};

/// Icon size in the tree — 80 % larger than the default body text (~12 px).
const ICON_SIZE: f32 = 21.6;

/// Fixed width of the expand/collapse arrow column on a control row. Reserved
/// on *every* control (blank when there is nothing to expand) so the status dot
/// and label always align in a single column regardless of the arrow.
const ARROW_GUTTER: f32 = 14.0;

const INTERNAL_AGENT_DIR: &str = "agentic_ai";

fn is_hidden_tree_entry(depth: usize, name: &str) -> bool {
    depth == 0 && name.eq_ignore_ascii_case(INTERNAL_AGENT_DIR)
}

// ── Events ────────────────────────────────────────────────────────────────────

/// Actions emitted by the project panel for `CoboltApp` to handle.
#[derive(Clone)]
pub enum ProjectPanelEvent {
    /// Open the project-wide Grace chatbot in the IDE main pane.
    OpenGraceChat,
    /// Open a code/doc/asset file in the Main Pane editor (single click).
    Open(PathBuf),
    /// Open a form in the RAD designer (double-click a form node).
    OpenDesigner(PathBuf),
    /// Show a form's properties in the Main Pane (click a form node).
    InspectForm(PathBuf),
    /// Show a control's properties in the Main Pane (click a control in a form).
    InspectControl { form: PathBuf, ctrl_id: String },
    /// Open an indexed-file editor viewport (double-click a `.cidx` node).
    OpenIndexedEditor(PathBuf),
    /// Show indexed-file properties in the Main Pane (single click).
    InspectIndexedFile(PathBuf),
    /// Show a field's properties (click a field under an indexed file).
    InspectIndexedField { cidx: PathBuf, field_id: String },
    /// Open a widget event's handler — its nested COBOL program — in the
    /// editor (click an Events entry). `paragraph` is the nested PROGRAM-ID
    /// (the name is historical; see `EventBinding::paragraph`).
    OpenEventCode { form: PathBuf, paragraph: String },
    /// Internal: a tree element was selected (consumed by the panel, not the app).
    Select(String),
    /// User clicked `[+]` on a category — **create** a new item of this kind.
    Create(FileKind),
    /// User clicked `[+]` on a *folder row* — create a new item of this kind
    /// directly inside the project-relative folder `dir_rel`, instead of the
    /// category root the category-level `[+]` uses.
    CreateIn { kind: FileKind, dir_rel: PathBuf },
    /// Open the External Crates dialog (spec 044 R3) — the category's `[+]`
    /// and its crate rows both route here; crates are managed in the dialog,
    /// never through file operations.
    OpenExternalCrates,
    /// Spec 087 R33 — the SQL Connections item's `[+]`: a new connection.
    NewSqlConnection,
    /// Spec 087 R33 — a SQL Connections row: open that connection's editor.
    OpenSqlConnection(String),
    /// Spec 117 T29 — Add Data Source… on the Visual Insights category.
    AddDataSource,
    /// Spec 117 T33 — *New Insight…* on the Insights group.
    NewInsight,
    /// *Import Insight…*: choose a package another project exported (spec 117 M15).
    ImportInsight,
    /// Spec 118 R11 — *New Flow…* on the Flows group.
    NewFlow,
    /// Spec 118 R11 — *Open in Visual Insight Studio* on a flow: its Data mode on it.
    OpenFlow(String),
    /// Spec 118 T18 — *Add Reference Table…* on the Reference Tables group.
    AddReference,
    /// Spec 118 T22 — *Add Outside Service…* on the Outside Services group.
    AddConnector,
    /// Spec 118 T24 (R29) — *Convert to Flow…* on a model: its project path.
    ConvertModel(String),
    /// Spec 117 T28 — a command of an insight's context menu.
    Insight { id: String, name: String, action: crate::panels::insight_versions::InsightAction },
    /// User chose "Import existing…" — add an existing file of this kind.
    Add(FileKind),
    /// "Import existing…" on the Backend (WASM-001 R13): add an existing file
    /// of this kind into the project-relative folder `dir_rel` instead of the
    /// category root `Add` uses.
    AddIn { kind: FileKind, dir_rel: PathBuf },
    /// User chose "Remove from project" — contains the relative path string.
    Remove(String),
    /// Open the create-folder dialog for this project-relative Knowledge Base folder.
    CreateKnowledgeFolder(PathBuf),
    /// Confirm recursive deletion of this project-relative Knowledge Base folder.
    ConfirmDeleteKnowledgeFolder(PathBuf),
    /// User requested deleting a form file from the project tree.
    ConfirmRemoveForm(PathBuf),
    /// Spec 046 R1/R2 — copy a form (controls, properties, event handler
    /// bodies, animations, data bindings) to the OS clipboard.
    CopyForm(PathBuf),
    /// WASM-001 Q2, D-T15b — rename a form file (project-relative) to its
    /// project kind's extension: the file and its `files.forms` entry, nothing
    /// else.
    RenameFormForKind(String),
    /// Spec 046 R3 — paste a form from the OS clipboard into `dir_rel`
    /// (project-relative).
    PasteForm { dir_rel: PathBuf },
    /// User requested deleting generated COBOL from the project tree.
    ConfirmRemoveGenerated(PathBuf),
    /// User requested deleting an asset from the project tree.
    ConfirmRemoveAsset(PathBuf),
    /// User requested removing an indexed file — prompts confirmation.
    ConfirmRemoveIndexed(String),
    /// User clicked the top/root project node in the tree (📁 ProjectName).
    /// Shows the project Settings form (parameters) in the main work area.
    ShowProjectSettings,
    /// Create a new folder inside `parent_rel` (project-relative). `category_root`
    /// is the category's root subdir, used to protect it (spec 033).
    CreateFolder {
        parent_rel: PathBuf,
        category_root: String,
    },
    /// Rename the project-relative folder `folder_rel` (guarded by `category_root`).
    RenameFolder {
        folder_rel: PathBuf,
        category_root: String,
    },
    /// Confirm recursive deletion of the project-relative folder `folder_rel`.
    DeleteFolder {
        folder_rel: PathBuf,
        category_root: String,
    },
    /// Drag-and-drop: move the tracked file `src_rel` into the folder
    /// `dest_dir_rel` (both project-relative).
    MoveInternal { src_rel: String, dest_dir_rel: String },
    /// OS file-manager drop: import `paths` into the project-relative folder
    /// `dest_dir_rel`.
    ImportOs {
        paths: Vec<PathBuf>,
        dest_dir_rel: String,
    },
}

// ── ProjectPanel ──────────────────────────────────────────────────────────────

pub struct ProjectPanel {
    /// Root directory of the open project / directory (if any).
    pub root: Option<PathBuf>,
    /// 037 R4 — absolute path of the form holding MainForm in an OPEN
    /// designer (unsaved claims included), fed by the app each frame so the
    /// crown moves the moment the designation changes, not on save. `None` ⇒
    /// trust the on-disk flags.
    pub main_form_override: Option<PathBuf>,
    /// Expanded directories (tree mode only).
    expanded: HashSet<PathBuf>,
    /// mtime-keyed cache of loaded forms (for the controls sub-tree).
    forms: HashMap<PathBuf, (SystemTime, Form)>,
    /// mtime-keyed cache of loaded `.cidx` definitions (field sub-tree).
    indexed: HashMap<PathBuf, (SystemTime, IndexedDefinition)>,
    /// Per-element "semaphore" status, keyed by relative path.
    status: HashMap<String, ElementStatus>,
    /// The currently selected tree element (a unique key — see `sel_*` helpers).
    selected: Option<String>,
    /// Project-relative folder currently under the pointer (updated each frame),
    /// used as the destination for an OS file-manager drop (spec 033, R10).
    hovered_dir: Option<String>,
    /// Screen rects of the Walkthrough's tree anchors (spec 059 R2/R16),
    /// recomputed every frame exactly like `hovered_dir` and `nav_rows`.
    ///
    /// Published rather than looked up by the caller because the tree's own
    /// header id is `make_persistent_id(("project_cat", label))` with the
    /// **localized** label in it — `app.rs` cannot reconstruct it, and a key
    /// built from the label would break the moment the UI language changed.
    anchors: crate::panels::walkthrough::Anchors,
    /// Ordered list of navigable rows for the current frame, in visible order,
    /// driving arrow-key navigation (spec 033, R15–R18).
    nav_rows: Vec<NavRow>,
    /// A row key that keyboard navigation asked to scroll into view; consumed on
    /// the next frame's render, keeping a one-row margin from the edge (R15).
    scroll_to_key: Option<String>,
    /// Spec 080 R19a — the gap reports in `docs/compiler-requests/`, cached on
    /// the folder's modification time: `(folder, mtime, reports newest first)`.
    compiler_requests: Option<(PathBuf, Option<SystemTime>, Vec<PathBuf>)>,
    /// The open project's kind, taken each frame from the project: a form
    /// row offers its rename when the file is named for another kind
    /// (WASM-001 Q2, D-T15b).
    project_kind: cobolt_compiler::ProjectKind,
    /// Spec 117 T27 — the Visual Insights rows, read at most once a second
    /// (the drafts, records and versions change outside the tree too).
    insights: Option<InsightsCache>,
    /// Spec 117 §3.1 — *Show removed*: Removed insights are listed.
    show_removed_insights: bool,
    /// Spec 118 T18 — the Flows and Reference Tables rows, read again when one of their files changes.
    prep: Option<PrepCache>,
}

/// The Flows and Reference Tables rows, and what they were read from. Checking a flow reads its sources and the
/// reference tables (an IP table is tens of MB), so the rows are read again only when a file they come from changes:
/// the manifest, a data source, a flow or a table. The files are looked at at most once a second.
struct PrepCache {
    looked_at: std::time::Instant,
    stamp: Vec<(PathBuf, Option<(u64, SystemTime)>)>,
    flows: Vec<cobolt_project_tools::insight_flow::FlowRow>,
    references: Vec<cobolt_project_tools::insight_reference::ReferenceRow>,
    connectors: Vec<cobolt_project_tools::insight_reference::ConnectorRow>,
    /// Why neither could be read (the manifest).
    error: Option<String>,
}

/// The size and modification time of each file the rows are read from.
fn prep_stamp(root: &Path, proj: &CoboltProject) -> Vec<(PathBuf, Option<(u64, SystemTime)>)> {
    let manifest = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.to_string_lossy().ends_with(".project.toml"));
    let listed = proj.files.datasources.iter().chain(&proj.files.flows).chain(&proj.files.references).map(|r| root.join(r));
    manifest
        .chain(listed)
        .map(|p| {
            let meta = std::fs::metadata(&p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
            (p, meta)
        })
        .collect()
}

/// What the Visual Insights rows were read from, and when.
struct InsightsCache {
    read_at: std::time::Instant,
    /// The three lists the rows were read for.
    key: (PathBuf, Vec<String>, Vec<String>, Vec<String>),
    rows: cobolt_project_tools::insight::Overview,
}

/// One keyboard-navigable tree row (spec 033).
struct NavRow {
    /// Selection key (`sel_file(rel)` for leaves, a synthetic key for folders).
    key: String,
    depth: usize,
    /// `Some(collapsing_id)` for a folder row (used to expand/collapse it).
    folder_id: Option<egui::Id>,
    /// Whether a folder row is currently expanded.
    expanded: bool,
    /// The event to emit when the row is activated with Enter (leaf rows).
    activate: Option<ProjectPanelEvent>,
}

impl Default for ProjectPanel {
    fn default() -> Self {
        Self {
            root: None,
            main_form_override: None,
            expanded: HashSet::new(),
            forms: HashMap::new(),
            indexed: HashMap::new(),
            status: HashMap::new(),
            selected: None,
            hovered_dir: None,
            nav_rows: Vec::new(),
            scroll_to_key: None,
            anchors: Default::default(),
            compiler_requests: None,
            project_kind: cobolt_compiler::ProjectKind::Desktop,
            insights: None,
            show_removed_insights: false,
            prep: None,
        }
    }
}

/// Selection keys (unique per tree element).
fn sel_file(rel: &str) -> String {
    format!("file:{rel}")
}
fn sel_ctrl(rel: &str, id: &str) -> String {
    format!("ctrl:{rel}#{id}")
}
fn sel_event(rel: &str, id: &str, ev: &str) -> String {
    format!("event:{rel}#{id}@{ev}")
}
fn sel_idx_field(rel: &str, id: &str) -> String {
    format!("idxfld:{rel}#{id}")
}

/// A selectable tree row that fills the remaining width: a full-width rounded
/// **pill** (selection / hover) painted behind a **left-aligned** label. (Using
/// `add_sized` centred the text and made it shift while resizing.)
fn full_width_select(
    ui: &mut Ui,
    selected: bool,
    text: impl Into<egui::WidgetText>,
) -> egui::Response {
    let theme = crate::theme::active();
    let text: egui::WidgetText = text.into();
    let full_w = ui.available_width();
    let galley = text.into_galley(
        ui,
        Some(egui::TextWrapMode::Truncate),
        (full_w - 14.0).max(0.0),
        egui::TextStyle::Body,
    );
    let h = (galley.size().y + 8.0).max(24.0);
    // `click_and_drag` so file rows can act as drag sources for folder moves
    // (spec 033, R9); a plain click still reports `clicked()`.
    let (rect, resp) =
        ui.allocate_exact_size(egui::vec2(full_w, h), egui::Sense::click_and_drag());

    // Full-width rounded pill for selection / hover.
    let fill = if selected {
        theme.selection
    } else if resp.hovered() {
        egui::Color32::from_rgba_unmultiplied(255, 255, 255, if theme.dark { 14 } else { 22 })
    } else {
        egui::Color32::TRANSPARENT
    };
    if fill != egui::Color32::TRANSPARENT {
        ui.painter()
            .rect_filled(rect, egui::CornerRadius::same(7), fill);
    }

    // Left-aligned, vertically-centred label. RichText colours (e.g. generated
    // blue) are preserved; plain text uses the fallback colour. Selected rows
    // keep theme-appropriate contrast: white on dark themes (dark selection
    // pill), the theme's dark bright-text on light ones (light selection pill).
    let fallback = if selected {
        if theme.dark {
            egui::Color32::WHITE
        } else {
            theme.text_bright
        }
    } else {
        ui.visuals().text_color()
    };
    let text_pos = egui::pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, fallback);
    resp
}

/// A scroll key for a Walkthrough anchor (spec 059 R16).
///
/// Built from `Category::root_subdir()` — stable and **not** localized, unlike
/// the tree's own header ids. The `wt:` prefix keeps these out of the selection
/// namespace, where `project:root` already lives, so a reveal request can never
/// be mistaken for a selection.
fn walkthrough_scroll_key(anchor: crate::panels::walkthrough::Anchor) -> String {
    use crate::panels::walkthrough::Anchor;
    match anchor {
        Anchor::ProjectRoot => "wt:root".to_owned(),
        // Any forms node (Forms, WebForms, MobileForms) is the Forms step's one.
        Anchor::Category(c) => format!("wt:cat:{}", if c.is_forms() { Category::Forms.root_subdir() } else { c.root_subdir() }),
        Anchor::OutputPanel => "wt:output".to_owned(),
    }
}

impl ProjectPanel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the root directory shown in tree mode.
    ///
    /// This is also the one place the IDE learns which project is open, so it
    /// anchors project-relative asset paths here: a form storing
    /// `assets/logo.png` is read against THIS directory rather than against
    /// whatever the IDE's working directory happens to be.
    pub fn set_root(&mut self, root: impl Into<PathBuf>) {
        let root = root.into();
        cobolt_forms::assets::set_base(&root);
        self.expanded.clear();
        self.expand_first_level_dirs(&root);
        self.root = Some(root);
    }

    fn expand_first_level_dirs(&mut self, root: &Path) {
        if let Ok(entries) = std::fs::read_dir(root) {
            for path in entries.filter_map(|e| e.ok().map(|e| e.path())) {
                let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                    continue;
                };
                if path.is_dir() && !name.starts_with('.') && !is_hidden_tree_entry(0, name) {
                    self.expanded.insert(path);
                }
            }
        }
    }

    /// Drop the cached copy of a form so the controls sub-tree reloads it (after
    /// an inline-inspector edit / designer save).
    /// Spec 117 T28 — read the Visual Insights rows again on the next frame
    /// (an action changed a record, a draft or a version).
    pub fn refresh_insights(&mut self) {
        self.insights = None;
    }

    pub fn refresh_form(&mut self, path: &Path) {
        self.forms.remove(path);
    }

    /// Drop cached `.cidx` so the field sub-tree reloads after a save.
    pub fn refresh_indexed(&mut self, path: &Path) {
        self.indexed.remove(path);
    }

    /// Set the semaphore status for a tracked element (relative path).
    pub fn set_status(&mut self, rel: &str, s: ElementStatus) {
        self.status.insert(rel.replace('\\', "/"), s);
    }

    /// The status for `rel` — defaults to `Changed` (yellow / not yet tested).
    fn status_for(&self, rel: &str) -> ElementStatus {
        self.status
            .get(&rel.replace('\\', "/"))
            .copied()
            .unwrap_or_default()
    }

    /// The project-relative folder currently under the pointer, if any — the
    /// destination for an OS file-manager drop (spec 033, R10).
    pub fn hovered_dir(&self) -> Option<&str> {
        self.hovered_dir.as_deref()
    }

    /// Where the Walkthrough's tree anchors were painted this frame (spec 059).
    pub fn walkthrough_anchors(&self) -> &crate::panels::walkthrough::Anchors {
        &self.anchors
    }

    /// Ask the tree to bring a Walkthrough anchor into view next frame (R16).
    ///
    /// Sets the same `scroll_to_key` keyboard navigation uses. The two cannot
    /// collide: keys are taken by the overlay while the tour is running, so no
    /// navigation can be in flight. The `wt:` prefix keeps these out of the
    /// selection namespace, where `project:root` already lives.
    pub fn reveal_walkthrough(&mut self, anchor: crate::panels::walkthrough::Anchor) {
        self.scroll_to_key = Some(walkthrough_scroll_key(anchor));
    }

    /// The relative path of the currently selected *file* element, if any
    /// (used by the toolbar to gate Debug on a Generated Code selection).
    pub fn selected_file(&self) -> Option<&str> {
        self.selected
            .as_deref()
            .and_then(|s| s.strip_prefix("file:"))
    }

    /// Render the project panel and return all events that occurred this frame.
    ///
    /// * `project` — `Some(&project)` to render in project mode, `None` for
    ///   the raw file-tree fallback.
    pub fn show(
        &mut self,
        panel_ui: &mut egui::Ui,
        project: Option<&CoboltProject>,
        tr: &Tr,
    ) -> Vec<ProjectPanelEvent> {
        let ctx = panel_ui.ctx().clone();
        let ctx = &ctx;

        let mut events = Vec::new();
        // Recomputed every frame from the folder headers under the pointer.
        self.hovered_dir = None;
        self.nav_rows.clear();
        self.anchors.clear();

        let frame = crate::theme::glass_panel_frame(
            crate::aurora::pane_fill(crate::aurora::Pane::Project, ctx.global_style().visuals.panel_fill),
            &crate::theme::active(),
        );
        let panel_resp = Panel::left("project_panel")
            .resizable(true)
            .default_size(410.0)
            // Keeps the project-wide Grace command at its requested 150 px
            // minimum after the panel's inner margins are accounted for.
            .min_size(170.0)
            .frame(frame)
            .show(panel_ui, |ui| match project {
                Some(proj) => {
                    let button_width = ui.available_width().max(150.0);
                    if ui
                        .add_sized([button_width, 34.0], egui::Button::new("👑 Grace"))
                        .on_hover_text(crate::ui_text::ide("Open the project-wide Grace chatbot"))
                        .clicked()
                    {
                        events.push(ProjectPanelEvent::OpenGraceChat);
                    }
                    ui.separator();
                    self.show_project_mode(ui, proj, &mut events, tr);
                }
                None => self.show_tree_mode(ui, &mut events, tr),
            });
        crate::aurora::glow_panel(&panel_resp.response);

        // Arrow-key navigation, scoped to when the pointer is over the tree so we
        // never hijack arrows from the editor or other panels (spec 033, R15–R18).
        if panel_resp.response.contains_pointer() {
            self.handle_tree_keys(ctx, &mut events);
        }

        // While a file is being dragged, paint a small document icon riding the
        // cursor (over the grabbing hand) so the drag reads as "moving a file".
        paint_drag_ghost(ctx);

        // Consume Select events internally (update the highlighted element).
        events.retain(|e| {
            if let ProjectPanelEvent::Select(key) = e {
                self.selected = Some(key.clone());
                false
            } else {
                true
            }
        });
        events
    }

    /// Handle Up/Down/Left/Right/Enter over the tree's visible rows (spec 033,
    /// R15–R18). Right expands (or descends into) a folder; Left always ascends to
    /// the parent (it never collapses). Expansion is toggled through egui's
    /// `CollapsingState` memory so the change is reflected on the next frame.
    fn handle_tree_keys(&mut self, ctx: &egui::Context, events: &mut Vec<ProjectPanelEvent>) {
        if self.nav_rows.is_empty() {
            return;
        }
        // Never steal keys while a text field (rename dialog, search, …) is focused.
        if ctx.memory(|m| m.focused()).is_some() {
            return;
        }
        let (up, down, left, right, enter) = ctx.input_mut(|i| {
            use egui::Key::{ArrowDown, ArrowLeft, ArrowRight, ArrowUp, Enter};
            let m = egui::Modifiers::NONE;
            (
                i.consume_key(m, ArrowUp),
                i.consume_key(m, ArrowDown),
                i.consume_key(m, ArrowLeft),
                i.consume_key(m, ArrowRight),
                i.consume_key(m, Enter),
            )
        });
        if !(up || down || left || right || enter) {
            return;
        }

        let set_open = |ctx: &egui::Context, id: egui::Id, open: bool| {
            if let Some(mut s) = egui::collapsing_header::CollapsingState::load(ctx, id) {
                s.set_open(open);
                s.store(ctx);
            }
        };

        let cur_idx = self
            .selected
            .as_ref()
            .and_then(|k| self.nav_rows.iter().position(|r| &r.key == k));

        let Some(idx) = cur_idx else {
            // No current selection in view → any nav key lands on the first row.
            self.select_row(0, events);
            ctx.request_repaint();
            return;
        };

        let folder_id = self.nav_rows[idx].folder_id;
        let expanded = self.nav_rows[idx].expanded;
        let depth = self.nav_rows[idx].depth;
        let activate = self.nav_rows[idx].activate.clone();

        // The row to move selection to (if any), and whether to toggle a folder.
        let mut new_idx: Option<usize> = None;
        if down && idx + 1 < self.nav_rows.len() {
            new_idx = Some(idx + 1);
        } else if up && idx > 0 {
            new_idx = Some(idx - 1);
        } else if right {
            if let Some(fid) = folder_id {
                if !expanded {
                    set_open(ctx, fid, true);
                    // Keep the folder selected and in view as it opens.
                    self.scroll_to_key = self.selected.clone();
                } else if idx + 1 < self.nav_rows.len() {
                    new_idx = Some(idx + 1);
                }
            }
        } else if left {
            // Left always ascends to the parent folder (never collapses).
            if let Some(p) = self.nav_rows[..idx].iter().rposition(|r| r.depth < depth) {
                new_idx = Some(p);
            }
        } else if enter {
            if let Some(fid) = folder_id {
                set_open(ctx, fid, !expanded);
            } else if let Some(ev) = activate {
                events.push(ProjectPanelEvent::Select(self.nav_rows[idx].key.clone()));
                events.push(ev);
            }
        }

        if let Some(ni) = new_idx {
            self.select_row(ni, events);
        }
        ctx.request_repaint();
    }

    /// If `key` is the row keyboard navigation asked to reveal, scroll it into
    /// view keeping a one-row margin from the edge (egui clamps at the ends, so
    /// the first/last row simply rests against the border). Consumes the request.
    fn maybe_scroll_to(&mut self, ui: &Ui, key: &str, rect: egui::Rect) {
        if self.scroll_to_key.as_deref() == Some(key) {
            // Pad by ~one row top and bottom so the highlighted item is never the
            // very first/last visible line unless it is genuinely at an end.
            let margin = egui::vec2(0.0, 26.0);
            ui.scroll_to_rect(rect.expand2(margin), None);
            self.scroll_to_key = None;
        }
    }

    /// Select the nav row at `idx`: highlight it, request that it scroll into
    /// view, and — so navigation loads the element like a click — emit its
    /// activation (property/editor load) when it is a file row (spec 033, R15).
    fn select_row(&mut self, idx: usize, events: &mut Vec<ProjectPanelEvent>) {
        let key = self.nav_rows[idx].key.clone();
        self.selected = Some(key.clone());
        self.scroll_to_key = Some(key.clone());
        if let Some(ev) = self.nav_rows[idx].activate.clone() {
            events.push(ProjectPanelEvent::Select(key));
            events.push(ev);
        }
    }

    // ── Project mode ──────────────────────────────────────────────────────────

    fn show_project_mode(
        &mut self,
        ui: &mut Ui,
        proj: &CoboltProject,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        // Current selection (read-only snapshot for highlighting); clicks emit a
        // `Select` event that `show()` applies after rendering.
        let cur = self.selected.clone();

        // Tree guide lines connecting nodes: egui draws a vertical line on the
        // left of each indented (collapsed) block from the noninteractive
        // bg_stroke. Enable it here (it is off globally) and colour it with the
        // theme's line tone — light-grey on dark themes, dark-grey on light.
        ui.visuals_mut().indent_has_left_vline = true;
        ui.visuals_mut().widgets.noninteractive.bg_stroke =
            egui::Stroke::new(1.0, crate::theme::active().line());

        // Expand/collapse arrows 50 % larger than egui's default (14 → 21) so
        // they are comfortable to spot and hit.
        ui.spacing_mut().icon_width = 21.0;
        ui.spacing_mut().icon_width_inner = 12.0;

        let scroll_out = ScrollArea::vertical()
            .id_salt("project_panel_scroll")
            .show(ui, |ui| {
                // L1 — the project itself is the root node; categories live under it.
                let root_id = ui.make_persistent_id("project_root");
                let mut root_clicked = false;
                let (_wt_toggle, root_header, _wt_body) =
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    root_id,
                    true,
                )
                .show_header(ui, |ui| {
                    tree_icon(ui, draw_folder_icon);
                    let name_label = egui::Label::new(RichText::new(&proj.project.name).strong())
                        .sense(egui::Sense::click());
                    let name_resp = ui
                        .add(name_label)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if name_resp.clicked() {
                        root_clicked = true;
                    }
                    ui.label(
                        RichText::new(format!("v{}", proj.project.version))
                            .color(crate::theme::active().text_dim)
                            .small(),
                    );
                })
                .body(|ui| {
                    // L2 — fixed IDE-owned project categories. Internal agent
                    // configuration remains managed through Agents Manager.
                    // The nodes of the project's own kind (WASM-001 R11, R12): a
                    // Desktop project shows exactly the eight it always has; a
                    // Web or Mobile one shows its forms node and the Backend in
                    // place of Forms.
                    self.project_kind = proj.kind();
                    for cat in proj.top_categories() {
                        self.show_category(ui, cat, proj, &cur, events, tr);
                    }
                    // Spec 080 R19a — not a category: read from the folder,
                    // read-only, absent when there is no report.
                    self.show_compiler_requests(ui, events, tr);
                });
                // Spec 059 — the rect this header actually painted. Taken from
                // `response`, the whole horizontal row, not `inner`: `inner` is
                // this row's `max_rect` *after* the icon, so a spotlight built
                // from it would start mid-row.
                self.anchors.root = Some(root_header.response.rect);
                let key = walkthrough_scroll_key(crate::panels::walkthrough::Anchor::ProjectRoot);
                self.maybe_scroll_to(ui, &key, root_header.response.rect);
                if root_clicked {
                    events.push(ProjectPanelEvent::ShowProjectSettings);
                    // Highlight the root as selected (the Select will be consumed after show()).
                    events.push(ProjectPanelEvent::Select("project:root".to_owned()));
                }
            });
        self.anchors.viewport = Some(scroll_out.inner_rect);
    }

    // ── Tree mode ─────────────────────────────────────────────────────────────

    fn show_tree_mode(&mut self, ui: &mut Ui, events: &mut Vec<ProjectPanelEvent>, tr: &Tr) {
        ui.heading(tr.panel_project);
        ui.separator();

        ScrollArea::vertical()
            .id_salt("project_tree_scroll")
            .show(ui, |ui| match self.root.clone() {
                Some(root) => {
                    if let Some(path) = self.show_dir(ui, &root, 0) {
                        events.push(ProjectPanelEvent::Open(path));
                    }
                }
                None => {
                    ui.label(
                        RichText::new(tr.no_project_open).color(crate::theme::active().text_dim),
                    );
                }
            });
    }

    fn show_dir(&mut self, ui: &mut Ui, dir: &Path, depth: usize) -> Option<PathBuf> {
        let mut opened: Option<PathBuf> = None;

        let entries = match std::fs::read_dir(dir) {
            Ok(e) => e,
            Err(_) => return None,
        };

        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();

        for path in &paths {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");

            if name.starts_with('.') || is_hidden_tree_entry(depth, name) {
                continue;
            }

            let indent = depth as f32 * 14.0;

            if path.is_dir() {
                let expanded = self.expanded.contains(path);
                let arrow = if expanded { "▾" } else { "▸" };
                ui.horizontal(|ui| {
                    ui.add_space(indent);
                    tree_icon(ui, draw_folder_icon);
                    if ui
                        .selectable_label(false, format!("{arrow} {name}"))
                        .clicked()
                    {
                        if expanded {
                            self.expanded.remove(path);
                        } else {
                            self.expanded.insert(path.clone());
                        }
                    }
                });
                if expanded {
                    if let Some(p) = self.show_dir(ui, path, depth + 1) {
                        opened = Some(p);
                    }
                }
            } else {
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
                if !matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "cbl" | "cob" | "cpy" | "toml" | "txt"
                ) && !cobolt_compiler::project_kind::is_form_extension(ext)
                {
                    continue;
                }
                ui.horizontal(|ui| {
                    ui.add_space(indent + 14.0);
                    tree_icon(ui, draw_document_icon);
                    if ui.selectable_label(false, name).double_clicked() {
                        opened = Some(path.clone());
                    }
                });
            }
        }

        opened
    }
}

/// A small "semaphore" dot to the left of an element's icon.
fn status_dot(ui: &mut Ui, status: ElementStatus) {
    let (r, g, b) = status.rgb();
    let color = Color32::from_rgb(r, g, b);
    // A crisp, solid filled knob (painted, not a font glyph) for clear
    // green/yellow/red semaphore visibility.
    let d = 13.0;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
    let center = rect.center();
    let radius = d * 0.42;
    let painter = ui.painter();
    painter.circle_filled(center, radius, color);
    // Subtle dark ring so the knob reads on any background.
    painter.circle_stroke(
        center,
        radius,
        egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(0, 0, 0, 110)),
    );
    resp.on_hover_text(status.tooltip());
}

/// Allocate a fixed square for a  tree icon and invoke the draw closure with
/// (painter, rect, color). Keeps icons crisp vector strokes (no emoji/glyphs)
/// so they render identically on every OS.
pub(crate) fn tree_icon(ui: &mut Ui, draw: impl FnOnce(&egui::Painter, egui::Rect, Color32)) {
    let size = egui::vec2(ICON_SIZE, ICON_SIZE);
    let (rect, _resp) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let color = ui.visuals().text_color();
        draw(painter, rect.shrink(1.8), color);
    }
}

/// Classic folder icon (used for project root and generic categories).
fn draw_folder_icon(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5, c);
    let tab_h = r.height() * 0.28;
    let tab_w = r.width() * 0.42;
    // Tab (filled)
    let tab = egui::Rect::from_min_size(r.min, egui::vec2(tab_w, tab_h));
    p.rect_filled(tab, 1.5, c);
    // Body (stroke only for "open" feel)
    let body = egui::Rect::from_min_size(
        r.min + egui::vec2(0.0, tab_h * 0.45),
        egui::vec2(r.width(), r.height() - tab_h * 0.45),
    );
    p.rect_stroke(body, 1.8, s, egui::StrokeKind::Middle);
}

/// Indexed file / data cabinet (replacement for 🗂️). Two record lines + index accent tab.
/// Used both for the "Indexed Files" category header and for each .cidx entry (e.g. CUSTOMER-FILE).
pub(crate) fn draw_indexed_icon(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.55, c);
    let body = r.shrink(1.5);
    p.rect_stroke(body, 1.4, s, egui::StrokeKind::Middle);
    // Record / row lines inside the "file"
    for i in 0..3 {
        let y = body.min.y + body.height() * (0.30 + i as f32 * 0.18);
        p.line_segment(
            [
                egui::pos2(body.min.x + 3.0, y),
                egui::pos2(body.max.x - 3.0, y),
            ],
            egui::Stroke::new(1.0, c),
        );
    }
    // Small "index key" or tab accent (right side, near top)
    let ax = body.max.x - 4.5;
    let ay = body.min.y + body.height() * 0.20;
    p.rect_filled(
        egui::Rect::from_center_size(egui::pos2(ax, ay), egui::vec2(4.2, 2.8)),
        0.8,
        c,
    );
}

/// Package cube for External Crates (spec 044, Q6): a closed shipping box —
/// hexagonal silhouette with the top-face fold lines and front seam.
pub(crate) fn draw_crate_icon(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5, c);
    let thin = egui::Stroke::new(1.0, c);
    let h = r.height();
    let top = egui::pos2(r.center().x, r.min.y);
    let left = egui::pos2(r.min.x, r.min.y + h * 0.27);
    let right = egui::pos2(r.max.x, r.min.y + h * 0.27);
    let seam = egui::pos2(r.center().x, r.min.y + h * 0.54);
    let bottom_left = egui::pos2(r.min.x, r.max.y - h * 0.20);
    let bottom_right = egui::pos2(r.max.x, r.max.y - h * 0.20);
    let bottom = egui::pos2(r.center().x, r.max.y);
    for seg in [
        [top, left],
        [top, right],
        [left, bottom_left],
        [right, bottom_right],
        [bottom_left, bottom],
        [bottom_right, bottom],
    ] {
        p.line_segment(seg, s);
    }
    p.line_segment([left, seam], thin);
    p.line_segment([right, seam], thin);
    p.line_segment([seam, bottom], thin);
}

/// Simple document / file icon for forms, sources, assets, docs etc.
fn draw_document_icon(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.5, c);
    let body = r.shrink(2.0);
    p.rect_stroke(body, 1.5, s, egui::StrokeKind::Middle);
    // Folded corner suggestion (small diagonal)
    let fold = egui::pos2(body.max.x - 5.0, body.min.y + 2.0);
    p.line_segment(
        [egui::pos2(body.max.x - 2.0, body.min.y + 5.0), fold],
        egui::Stroke::new(1.0, c),
    );
    // Three text lines
    for i in 0..3 {
        let y = body.min.y + body.height() * (0.35 + i as f32 * 0.16);
        p.line_segment(
            [
                egui::pos2(body.min.x + 3.0, y),
                egui::pos2(body.max.x - 4.0, y),
            ],
            egui::Stroke::new(0.9, c),
        );
    }
}

/// King's crown for the project's MAIN form (spec 037 R4). Painted gold with
/// a dark outline regardless of the theme text colour, so the one special
/// form reads instantly in both light and dark trees.
fn draw_crown_icon(p: &egui::Painter, r: egui::Rect, _c: Color32) {
    let gold = Color32::from_rgb(235, 185, 55);
    let rim = Color32::from_rgba_unmultiplied(60, 40, 0, 200);
    let w = r.width();
    let h = r.height();
    let at = |fx: f32, fy: f32| egui::pos2(r.min.x + w * fx, r.min.y + h * fy);
    // Crown silhouette: band + three spikes (center tallest), as a filled
    // polygon traced clockwise from the bottom-left of the band.
    let pts = vec![
        at(0.08, 0.88),
        at(0.08, 0.32),
        at(0.30, 0.55),
        at(0.50, 0.16),
        at(0.70, 0.55),
        at(0.92, 0.32),
        at(0.92, 0.88),
    ];
    p.add(egui::Shape::convex_polygon(
        pts.clone(),
        gold,
        egui::Stroke::NONE,
    ));
    // The silhouette is concave; overlay the outline as segments so every
    // valley keeps its crisp edge on top of the fill.
    for pair in pts.windows(2) {
        p.line_segment([pair[0], pair[1]], egui::Stroke::new(1.1, rim));
    }
    p.line_segment([pts[6], pts[0]], egui::Stroke::new(1.1, rim));
    // Jewels on the spike tips.
    for (fx, fy) in [(0.08, 0.30), (0.50, 0.14), (0.92, 0.30)] {
        p.circle_filled(at(fx, fy), w * 0.075, gold);
        p.circle_stroke(at(fx, fy), w * 0.075, egui::Stroke::new(0.8, rim));
    }
}

/// The folder a Backend program is created or imported into (WASM-001 Q8).
pub(crate) const BACKEND_PROGRAMS_DIR: &str = "backend/src";

/// The icon-catalogue name (`cobolt_forms::icons`) of a Web or Mobile project's
/// node: the globe for the web forms, the smartphone for the mobile ones, the
/// server for the Backend.
pub(crate) fn category_icon(cat: Category) -> &'static str {
    match cat {
        Category::WebForms => "globe",
        Category::MobileForms => "smartphone",
        Category::Backend => "server",
        Category::Insights => "chart-bar",
        _ => "doc-blank",
    }
}

/// Paint the catalogue icon `name` (the same vector set the menus use), so the
/// tree's icons for the new nodes are drawn by one engine with the rest.
pub(crate) fn draw_catalogue_icon(p: &egui::Painter, r: egui::Rect, c: Color32, name: &str) {
    cobolt_forms::icons::draw_menu_icon(p, r.expand(1.8), name, c);
}

/// Tiny padlock for generated / locked items (replaces 🔒).
fn draw_lock_icon(p: &egui::Painter, r: egui::Rect, c: Color32) {
    let s = egui::Stroke::new(1.4, c);
    let cx = r.center().x;
    let cy = r.center().y;
    // Shackle as three line segments (avoids PathShape differences)
    let sw = 1.3;
    // left vertical
    p.line_segment(
        [
            egui::pos2(cx - 3.2, cy + 0.5),
            egui::pos2(cx - 3.2, cy - 2.8),
        ],
        egui::Stroke::new(sw, c),
    );
    // top arc (approx with short horiz)
    p.line_segment(
        [
            egui::pos2(cx - 3.2, cy - 2.8),
            egui::pos2(cx + 3.2, cy - 2.8),
        ],
        egui::Stroke::new(sw, c),
    );
    // right vertical
    p.line_segment(
        [
            egui::pos2(cx + 3.2, cy - 2.8),
            egui::pos2(cx + 3.2, cy + 0.5),
        ],
        egui::Stroke::new(sw, c),
    );
    // Body
    let body = egui::Rect::from_center_size(
        egui::pos2(cx, cy + 3.2),
        egui::vec2(r.width() * 0.70, r.height() * 0.40),
    );
    p.rect_stroke(body, 1.2, s, egui::StrokeKind::Middle);
}

// ── Category tree node (L2) ─────────────────────────────────────────────────────

impl ProjectPanel {
    /// mtime-cached load of a `.cidx` for the field sub-tree.
    fn indexed_for(&mut self, abs: &Path) -> Option<IndexedDefinition> {
        let mtime = std::fs::metadata(abs).and_then(|m| m.modified()).ok()?;
        if let Some((t, d)) = self.indexed.get(abs) {
            if *t == mtime {
                return Some(d.clone());
            }
        }
        let def = cobolt_indexed::load_indexed(abs).ok()?;
        self.indexed.insert(abs.to_path_buf(), (mtime, def.clone()));
        Some(def)
    }

    /// mtime-cached load of a form for the controls sub-tree (returns a clone).
    fn form_for(&mut self, abs: &Path) -> Option<Form> {
        let mtime = std::fs::metadata(abs).and_then(|m| m.modified()).ok()?;
        if let Some((t, f)) = self.forms.get(abs) {
            if *t == mtime {
                return Some(f.clone());
            }
        }
        let form = cobolt_forms::load_form(abs).ok()?;
        self.forms.insert(abs.to_path_buf(), (mtime, form.clone()));
        Some(form)
    }

    /// Draw one fixed category node (L2) and its items (L3).
    /// The gap reports, newest first — re-read only when the folder changes.
    fn compiler_request_rows(&mut self) -> Vec<PathBuf> {
        let Some(root) = &self.root else {
            return Vec::new();
        };
        let dir = root.join(crate::agent_kit::content::GAP_REPORT_DIR);
        let mtime = std::fs::metadata(&dir).and_then(|m| m.modified()).ok();
        match &self.compiler_requests {
            Some((d, m, rows)) if *d == dir && *m == mtime => rows.clone(),
            _ => {
                let rows = compiler_requests_in(&dir);
                self.compiler_requests = Some((dir, mtime, rows.clone()));
                rows
            }
        }
    }

    /// Spec 080 R19a — the Compiler requests node: one row per report, each
    /// opening in the editor. Drawn only when there is a report.
    fn show_compiler_requests(&mut self, ui: &mut Ui, events: &mut Vec<ProjectPanelEvent>, tr: &Tr) {
        let rows = self.compiler_request_rows();
        if rows.is_empty() {
            return;
        }
        let id = ui.make_persistent_id("project_compiler_requests");
        egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                tree_icon(ui, draw_folder_icon);
                ui.label(RichText::new(tr.cat_compiler_requests).strong());
            })
            .body(|ui| {
                for path in &rows {
                    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        tree_icon(ui, draw_document_icon);
                        if ui.selectable_label(false, name).clicked() {
                            events.push(ProjectPanelEvent::Open(path.clone()));
                        }
                    });
                }
            });
    }

    /// Spec 117 §3.1 (T27), spec 118 R11 (T18) — Data Sources, Reference Tables, Flows, Models and Insights, each
    /// a group of rows. A row opens its file; an insight's row shows its state, its
    /// live version and whether the draft differs from it. Removed insights
    /// are listed only with *Show removed*.
    fn show_insight_rows(&mut self, ui: &mut Ui, proj: &CoboltProject, events: &mut Vec<ProjectPanelEvent>, tr: &Tr) {
        use crate::ui_text::{ide, idef};
        use cobolt_insight::model::SourceKind;
        use cobolt_insight::state::State;
        let Some(root) = self.root.clone() else { return };
        let key = (root.clone(), proj.files.insights.clone(), proj.files.datasources.clone(), proj.files.models.clone());
        let stale = self.insights.as_ref().is_none_or(|c| c.key != key || c.read_at.elapsed() >= std::time::Duration::from_secs(1));
        if stale {
            let rows = cobolt_project_tools::insight::overview(&root, &key.1, &key.2, &key.3);
            self.insights = Some(InsightsCache { read_at: std::time::Instant::now(), key, rows });
        }
        let Some(cache) = &self.insights else { return };
        let rows = cache.rows.clone();
        let dim = crate::theme::active().text_dim;
        let empty = |ui: &mut Ui| {
            ui.label(RichText::new(format!("  {}", tr.tree_empty)).color(dim).small());
        };
        let open = |events: &mut Vec<ProjectPanelEvent>, rel: &str| events.push(ProjectPanelEvent::Open(root.join(rel)));
        let row = |ui: &mut Ui, icon: &'static str, name: &str, detail: &str, problem: Option<&str>| -> egui::Response {
            ui.horizontal(|ui| {
                ui.add_space(6.0);
                tree_icon(ui, |p, r, c| draw_catalogue_icon(p, r, c, icon));
                let resp = ui.selectable_label(false, name);
                if !detail.is_empty() {
                    ui.label(RichText::new(detail).color(dim).small());
                }
                match problem {
                    Some(why) => {
                        ui.label(RichText::new("⚠").color(crate::theme::active().warn)).on_hover_text(why);
                        resp.on_hover_text(why)
                    }
                    None => resp,
                }
            })
            .inner
        };
        // A group's header; `adds` are the commands of its `+` and its right-click: `+` runs the only one, or lists
        // them. Answers the one that was asked for.
        let group = |ui: &mut Ui, id: &str, label: &str, adds: &[&str], body: &mut dyn FnMut(&mut Ui)| -> Option<usize> {
            let mut asked = None;
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), ui.make_persistent_id(("insights_group", id)), true)
                .show_header(ui, |ui| {
                    let r = ui.label(RichText::new(label).strong());
                    let mut list = |ui: &mut Ui| {
                        for (i, cmd) in adds.iter().enumerate() {
                            let b = ui.button(*cmd);
                            #[cfg(test)]
                            ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_add_probe", cmd.to_string())), b.rect));
                            if b.clicked() {
                                asked = Some(i);
                                ui.close();
                            }
                        }
                    };
                    if !adds.is_empty() {
                        r.capped_context_menu(&mut list);
                    }
                    if adds.len() > 1 {
                        let plus = ui
                            .scope(|ui| {
                                ui.spacing_mut().button_padding.y = 0.0;
                                ui.capped_menu_button("+", &mut list).response.on_hover_text(adds.join("\n"))
                            })
                            .inner;
                        #[cfg(test)]
                        ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_plus_probe", id.to_string())), plus.rect));
                        let _ = plus;
                    } else if let [cmd] = adds {
                        if ui.small_button("+").on_hover_text(*cmd).clicked() {
                            asked = Some(0);
                        }
                    }
                })
                .body(|ui| body(ui));
            asked
        };

        // Spec 117 T29 — Add Data Source….
        let add_source = group(ui, "sources", tr.ins_data_sources, &[tr.ins_cmd_add_source], &mut |ui| {
            if rows.sources.is_empty() {
                return empty(ui);
            }
            for s in &rows.sources {
                let kind = match s.kind {
                    Some(SourceKind::Sql) => tr.ins_kind_sql,
                    Some(SourceKind::Indexed) => tr.ins_kind_indexed,
                    Some(SourceKind::Csv) => tr.ins_kind_csv,
                    Some(SourceKind::Program) => tr.ins_kind_program,
                    Some(SourceKind::Json) => tr.ins_kind_json,
                    Some(SourceKind::Excel) => tr.ins_kind_excel,
                    Some(SourceKind::Parquet) => tr.ins_kind_parquet,
                    Some(SourceKind::Rest) => tr.ins_kind_rest,
                    None => tr.ins_unreadable,
                };
                let resp = row(ui, "database", &s.name, kind, s.problem.as_deref());
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", s.rel.as_str())), format!("{} {kind}", s.name)));
                if resp.clicked() {
                    open(events, &s.rel);
                }
            }
        });
        if add_source.is_some() {
            events.push(ProjectPanelEvent::AddDataSource);
        }

        // Spec 118 T18 — the reference tables and the flows, read again when one of their files changes.
        let stamp_due = self.prep.as_ref().is_none_or(|c| c.looked_at.elapsed() >= std::time::Duration::from_secs(1));
        if stamp_due {
            let stamp = prep_stamp(&root, proj);
            let changed = self.prep.as_ref().is_none_or(|c| c.stamp != stamp);
            if changed {
                let files = &proj.files;
                let read = cobolt_project_tools::ProjectRoot::open(&root).map(|r| {
                    let flows = cobolt_project_tools::insight_flow::rows_listed(&r, &files.datasources, &files.flows, &files.references).0;
                    (
                        flows,
                        cobolt_project_tools::insight_reference::rows_listed(&r, &files.references),
                        cobolt_project_tools::insight_reference::connector_rows_listed(&r, &files.references),
                    )
                });
                let (flows, references, connectors, error) = match read {
                    Ok((f, r, c)) => (f, r, c, None),
                    Err(e) => (Vec::new(), Vec::new(), Vec::new(), Some(e)),
                };
                self.prep = Some(PrepCache { looked_at: std::time::Instant::now(), stamp, flows, references, connectors, error });
            } else if let Some(c) = self.prep.as_mut() {
                c.looked_at = std::time::Instant::now();
            }
        }
        let (flows, references, connectors, prep_error) = self.prep.as_ref().map(|c| (c.flows.clone(), c.references.clone(), c.connectors.clone(), c.error.clone())).unwrap_or_default();
        let add_reference = group(ui, "references", ide("Reference Tables"), &[ide("Add Reference Table…")], &mut |ui| {
            if let Some(e) = &prep_error {
                ui.label(RichText::new(format!("  ⚠ {e}")).color(crate::theme::active().warn).small());
                return;
            }
            if references.is_empty() {
                return empty(ui);
            }
            for t in &references {
                let detail = if t.problem.is_some() {
                    tr.ins_unreadable.to_string()
                } else {
                    idef("{} rows · key {}", &[&t.rows, &t.key.join(", ")])
                };
                let resp = row(ui, "table", &t.name, &detail, t.problem.as_deref());
                let about: Vec<String> = [&t.label, &t.source, &t.release, &t.licence].into_iter().flatten().cloned().collect();
                let resp = if about.is_empty() { resp } else { resp.on_hover_text(about.join("\n")) };
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", t.rel.as_str())), format!("{} {detail}", t.name)));
                if resp.clicked() {
                    open(events, &t.rel);
                }
            }
        });
        if add_reference.is_some() {
            events.push(ProjectPanelEvent::AddReference);
        }

        // Spec 118 T22 — the outside services: who each sends to, and the environment variable of its key.
        let add_connector = group(ui, "connectors", ide("Outside Services"), &[ide("Add Outside Service…")], &mut |ui| {
            if prep_error.is_some() {
                return;
            }
            if connectors.is_empty() {
                return empty(ui);
            }
            for c in &connectors {
                let detail = match (&c.problem, &c.key_env) {
                    (Some(_), _) => tr.ins_unreadable.to_string(),
                    (None, None) => idef("sends to {}", &[&c.sends_to]),
                    (None, Some(k)) => idef("sends to {} · key in {}", &[&c.sends_to, k]),
                };
                let resp = row(ui, "globe", &c.name, &detail, c.problem.as_deref());
                let resp = match &c.label {
                    Some(l) => resp.on_hover_text(l),
                    None => resp,
                };
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", c.rel.as_str())), format!("{} {detail}", c.name)));
                if resp.clicked() {
                    open(events, &c.rel);
                }
            }
        });
        if add_connector.is_some() {
            events.push(ProjectPanelEvent::AddConnector);
        }

        // Spec 118 R11 — New Flow… and Open in Studio open the Data mode on the flow.
        let new_flow = group(ui, "flows", ide("Queries"), &[ide("New Query…")], &mut |ui| {
            if prep_error.is_some() {
                return;
            }
            if flows.is_empty() {
                return empty(ui);
            }
            for f in &flows {
                let detail = match (&f.unreadable, f.problems.len()) {
                    (Some(_), _) => tr.ins_unreadable.to_string(),
                    (None, 0) => idef("{} steps", &[&f.steps]),
                    (None, n) => idef("{} steps · {} problems", &[&f.steps, &n]),
                };
                let problem = f.unreadable.clone().or_else(|| (!f.problems.is_empty()).then(|| f.problems.iter().take(5).cloned().collect::<Vec<_>>().join("\n")));
                let shown = if f.label.trim().is_empty() { f.name.as_str() } else { f.label.as_str() };
                let resp = row(ui, "data-flow", shown, &detail, problem.as_deref());
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", f.rel.as_str())), format!("{shown} {detail}")));
                resp.capped_context_menu(|ui| {
                    if ui.add_enabled(f.unreadable.is_none(), egui::Button::new(tr.ins_cmd_open_studio)).clicked() {
                        events.push(ProjectPanelEvent::OpenFlow(f.name.clone()));
                        ui.close();
                    }
                });
                if resp.clicked() {
                    open(events, &f.rel);
                }
                if resp.double_clicked() && f.unreadable.is_none() {
                    events.push(ProjectPanelEvent::OpenFlow(f.name.clone()));
                }
            }
        });
        if new_flow.is_some() {
            events.push(ProjectPanelEvent::NewFlow);
        }

        // The models of a project made before queries (spec 118 T27): none is made any more.
        if !rows.models.is_empty() {
            group(ui, "models", tr.ins_models, &[], &mut |ui| {
                for m in &rows.models {
                    let counts = tr.ins_model_counts.replacen("{}", &m.sources.to_string(), 1).replacen("{}", &m.fields.to_string(), 1);
                    let detail = if m.problem.is_some() { tr.ins_unreadable.to_string() } else { counts };
                    let resp = row(ui, "layers", &m.name, &detail, m.problem.as_deref());
                    #[cfg(test)]
                    ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", m.rel.as_str())), format!("{} {detail}", m.name)));
                    resp.capped_context_menu(|ui| {
                        if ui.add_enabled(m.problem.is_none(), egui::Button::new(crate::ui_text::ide("Convert to Query…"))).clicked() {
                            events.push(ProjectPanelEvent::ConvertModel(m.rel.clone()));
                            ui.close();
                        }
                    });
                    if resp.clicked() {
                        open(events, &m.rel);
                    }
                }
            });
        }
        let show_removed = &mut self.show_removed_insights;
        let new_insight = group(ui, "insights", tr.ins_insights, &[tr.ins_cmd_new_insight, ide("Import Insight…")], &mut |ui| {
            let shown: Vec<_> = rows.insights.iter().filter(|i| *show_removed || i.state != State::Removed).collect();
            if shown.is_empty() {
                empty(ui);
            }
            for i in shown {
                let (mark, word) = match i.state {
                    State::Created => ("○", tr.ins_state_created),
                    State::Edited => ("◐", tr.ins_state_edited),
                    State::Published => ("●", tr.ins_state_published),
                    State::Archived => ("▣", tr.ins_state_archived),
                    State::Removed => ("✕", tr.ins_state_removed),
                };
                let mut detail = format!("{mark} {word}");
                match (i.live, i.last_live) {
                    (Some(v), _) => detail.push_str(&format!(" · {}", tr.ins_live.replacen("{}", &v.to_string(), 1))),
                    (None, Some(v)) => detail.push_str(&format!(" · {}", tr.ins_last_live.replacen("{}", &v.to_string(), 1))),
                    (None, None) => {}
                }
                if i.draft_changed {
                    detail.push_str(&format!(" · {}", tr.ins_draft_changed));
                }
                let resp = row(ui, "chart-bar", &i.name, &detail, i.problem.as_deref());
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new(("insight_row_text", i.rel.as_str())), format!("{} {detail}", i.name)));
                // Spec 117 §3.1 (T28) — the commands the state machine allows, the
                // others disabled with the rule that refuses them.
                resp.capped_context_menu(|ui| {
                    let me = cobolt_project_tools::insight::local_user();
                    let now = cobolt_insight::state::now_utc();
                    for item in crate::panels::insight_versions::menu(i, &me, &now, proj.insights.removed_retention_days) {
                        let b = ui.add_enabled(item.enabled(), egui::Button::new(item.action.label(tr)));
                        let b = match &item.why {
                            Some(why) => b.on_disabled_hover_text(why.text(tr)),
                            None => b,
                        };
                        if b.clicked() {
                            events.push(ProjectPanelEvent::Insight { id: i.id.clone(), name: i.name.clone(), action: item.action });
                            ui.close();
                        }
                    }
                });
                if resp.clicked() {
                    open(events, &i.rel);
                }
                // §4.1: a double-click opens the Studio, as its menu's first command does.
                if resp.double_clicked() && i.state != State::Removed && i.problem.is_none() {
                    events.push(ProjectPanelEvent::Insight { id: i.id.clone(), name: i.name.clone(), action: crate::panels::insight_versions::InsightAction::OpenInStudio });
                }
            }
            let any_removed = rows.insights.iter().any(|i| i.state == State::Removed);
            if any_removed || *show_removed {
                ui.horizontal(|ui| {
                    ui.add_space(6.0);
                    ui.checkbox(show_removed, RichText::new(tr.ins_show_removed).small());
                });
            }
        });
        match new_insight {
            Some(0) => events.push(ProjectPanelEvent::NewInsight),
            Some(_) => events.push(ProjectPanelEvent::ImportInsight),
            None => {}
        }
    }

    fn show_category(
        &mut self,
        ui: &mut Ui,
        cat: Category,
        proj: &CoboltProject,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let label: &str = match cat {
            Category::Forms => tr.panel_forms,
            Category::WebForms => tr.cat_web_forms,
            Category::MobileForms => tr.cat_mobile_forms,
            Category::Backend => tr.cat_backend,
            Category::IndexedFiles => tr.cat_indexed_files,
            Category::SqlConnections => tr.cat_sql_connections,
            Category::CommonCode => tr.cat_common_code,
            Category::Insights => tr.cat_insights,
            Category::Generated => tr.cat_generated_code,
            Category::ExternalCrates => tr.cat_external_crates,
            Category::Assets => tr.panel_assets,
            Category::Documentation => tr.cat_documentation,
        };
        let kind = creatable_kind(cat);
        let is_generated = cat == Category::Generated;
        let is_assets = cat == Category::Assets;
        let is_knowledge_base = cat == Category::Documentation;
        let root = self.root.clone();

        let id = ui.make_persistent_id(("project_cat", label));
        let (_toggle, header_inner, _body) =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
            .show_header(ui, |ui| {
                match cat {
                    Category::IndexedFiles | Category::SqlConnections => tree_icon(ui, draw_indexed_icon),
                    Category::ExternalCrates => tree_icon(ui, draw_crate_icon),
                    // The nodes of a Web or Mobile project wear the icon of what
                    // they hold, from the icon catalogue (WASM-001 R13).
                    Category::WebForms | Category::MobileForms | Category::Backend | Category::Insights => {
                        tree_icon(ui, |p, r, c| draw_catalogue_icon(p, r, c, category_icon(cat)))
                    }
                    _ => tree_icon(ui, draw_folder_icon),
                }
                let header_hover =
                    ui.interact(ui.max_rect(), id.with("cat_hover"), egui::Sense::hover());
                // The label is what a right-click lands on: `header_hover` only
                // senses the pointer's presence, and a context menu needs a widget
                // that senses clicks — so a menu hung on it never opened.
                let label_resp = ui.label(RichText::new(label).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Generated Code is IDE-owned (forms populate it) — no file [+].
                    if let Some(kind) = kind {
                        let plus = ui
                            .small_button("+")
                            .on_hover_text(format!("{}: {label}", tr.tree_create_hover));
                        if plus.clicked() {
                            events.push(ProjectPanelEvent::Create(kind));
                        }
                        // Right-click → import an existing file into this category.
                        plus.capped_context_menu(|ui| {
                            if ui.button(tr.tree_import_existing).clicked() {
                                events.push(ProjectPanelEvent::Add(kind));
                                ui.close();
                            }
                        });
                    } else if cat == Category::SqlConnections {
                        // Spec 087 R33 — a new SQL connection, in its editor.
                        let plus = ui
                            .small_button("+")
                            .on_hover_text(format!("{}: {label}", tr.tree_create_hover));
                        #[cfg(test)]
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("sql_plus_probe"), plus.rect));
                        if plus.clicked() {
                            events.push(ProjectPanelEvent::NewSqlConnection);
                        }
                    } else if cat == Category::ExternalCrates {
                        // Spec 044 R3 — the `[+]` opens the External Crates
                        // dialog, never a file creator.
                        if ui
                            .small_button("+")
                            .on_hover_text(format!("{}: {label}", tr.tree_create_hover))
                            .clicked()
                        {
                            events.push(ProjectPanelEvent::OpenExternalCrates);
                        }
                    } else if cat == Category::Backend {
                        // WASM-001 R13 — a new COBOL program of the Backend,
                        // in `backend/src`; a right click imports an existing one.
                        let dir_rel = PathBuf::from(BACKEND_PROGRAMS_DIR);
                        let plus = ui
                            .small_button("+")
                            .on_hover_text(format!("{}: {label}", tr.tree_create_hover));
                        #[cfg(test)]
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("backend_plus_probe"), plus.rect));
                        if plus.clicked() {
                            events.push(ProjectPanelEvent::CreateIn { kind: FileKind::Source, dir_rel: dir_rel.clone() });
                        }
                        plus.capped_context_menu(|ui| {
                            if ui.button(tr.tree_import_existing).clicked() {
                                events.push(ProjectPanelEvent::AddIn { kind: FileKind::Source, dir_rel });
                                ui.close();
                            }
                        });
                    }
                    // New-folder affordance for every category (spec 033, R1) —
                    // except External Crates and SQL Connections, whose rows
                    // are not files.
                    // Spec 046 R3 — Paste Form, one click: the icon beside the
                    // name, for the people who do not look for a context menu.
                    if cat.is_forms() {
                        let paste = ui.small_button("📋").on_hover_text(tr.tree_paste_form);
                        #[cfg(test)]
                        ui.data_mut(|d| d.insert_temp(egui::Id::new("paste_icon_probe"), paste.rect));
                        if paste.clicked() {
                            events.push(ProjectPanelEvent::PasteForm {
                                dir_rel: PathBuf::from(cat.root_subdir()),
                            });
                        }
                    }
                    if !matches!(cat, Category::ExternalCrates | Category::SqlConnections | Category::Insights)
                        && ui
                            .small_button("📁+")
                            .on_hover_text(tr.tree_new_folder)
                            .clicked()
                    {
                        if is_knowledge_base {
                            // Documentation keeps its Knowledge-Base-aware create
                            // path (indexes + doc-sync).
                            events.push(ProjectPanelEvent::CreateKnowledgeFolder(PathBuf::from(
                                cobolt_agents::project_knowledge::KNOWLEDGE_BASE_ROOT,
                            )));
                        } else {
                            events.push(ProjectPanelEvent::CreateFolder {
                                parent_rel: PathBuf::from(cat.root_subdir()),
                                category_root: cat.root_subdir().to_string(),
                            });
                        }
                    }
                });
                (header_hover, label_resp)
            })
            .body(|ui| {
                if cat == Category::SqlConnections {
                    show_sql_connection_rows(ui, proj, events, tr);
                    return;
                }
                if cat == Category::Insights {
                    self.show_insight_rows(ui, proj, events, tr);
                    return;
                }
                if cat == Category::ExternalCrates {
                    // Spec 044 R2 — one row per registered crate: name +
                    // pinned exact version. Rows open the dialog, where
                    // update/remove live (R3).
                    if proj.crates.is_empty() {
                        ui.label(
                            RichText::new(format!("  {}", tr.tree_empty))
                                .color(crate::theme::active().text_dim)
                                .small(),
                        );
                        return;
                    }
                    for c in &proj.crates {
                        ui.horizontal(|ui| {
                            ui.add_space(6.0);
                            tree_icon(ui, draw_crate_icon);
                            let row = ui.selectable_label(
                                false,
                                RichText::new(format!("{} {}", c.name, c.version)).monospace(),
                            );
                            #[cfg(test)]
                            ui.data_mut(|d| {
                                d.insert_temp(
                                    egui::Id::new(("crate_row_probe", c.name.as_str())),
                                    row.rect,
                                )
                            });
                            if row.on_hover_text(&c.url).clicked() {
                                events.push(ProjectPanelEvent::OpenExternalCrates);
                            }
                        });
                    }
                    return;
                }
                if is_knowledge_base {
                    if let Some(root) = &root {
                        self.show_knowledge_base(ui, root, cur, events, tr);
                    }
                    return;
                }
                if is_assets {
                    if let Some(root) = &root {
                        self.show_assets_folder(ui, root, cur, events, tr);
                    }
                    return;
                }
                let files: Vec<String> = proj.files_in(cat).to_vec();
                let structure = FolderStructure::build(root.as_deref(), cat, &files);
                if structure.is_empty() {
                    let hint = if is_generated {
                        tr.tree_generated_empty
                    } else {
                        tr.tree_empty
                    };
                    ui.label(
                        RichText::new(format!("  {hint}"))
                            .color(crate::theme::active().text_dim)
                            .small(),
                    );
                    return;
                }
                let sub = cat.root_subdir().to_string();
                self.render_folder_children(ui, cat, &sub, &structure, 0, &root, cur, events, tr);
            });
        // Category header as a fallback OS-drop / move target = the category root
        // (dropping a file here moves it out of any subfolder). A more specific
        // subfolder under the pointer overrides this (set later in the frame).
        // External Crates is excluded: `crates/` holds vendored pins, and a
        // dropped file must never be moved into it (spec 044 R3).
        if !matches!(cat, Category::ExternalCrates | Category::SqlConnections | Category::Insights)
            && self.hovered_dir.is_none()
            && header_inner.inner.0.contains_pointer()
        {
            self.hovered_dir = Some(cat.root_subdir().to_string());
        }

        // Spec 059 — same rule as the root node: `response`, the full-width row.
        self.anchors.categories.push((cat, header_inner.response.rect));
        let wt_key = walkthrough_scroll_key(crate::panels::walkthrough::Anchor::Category(cat));
        self.maybe_scroll_to(ui, &wt_key, header_inner.response.rect);
        // Spec 046 R3 — Paste Form lives on the Forms category itself, not
        // a per-file `[+]` (there's no source file to import from — the
        // form comes from the OS clipboard).
        #[cfg(test)]
        ui.data_mut(|d| d.insert_temp(egui::Id::new(("cat_label_probe", cat.root_subdir())), header_inner.inner.1.rect));
        if cat.is_forms() {
            header_inner.inner.1.capped_context_menu(|ui| {
                let paste = ui.button(tr.tree_paste_form);
                #[cfg(test)]
                ui.data_mut(|d| d.insert_temp(egui::Id::new("paste_menu_probe"), paste.rect));
                if paste.clicked() {
                    events.push(ProjectPanelEvent::PasteForm {
                        dir_rel: PathBuf::from(cat.root_subdir()),
                    });
                    ui.close();
                }
            });
        }
        ui.add_space(2.0);
    }

    /// Recursively render the subfolders and tracked files whose parent directory
    /// is `dir_rel`, for a flat (`cobolt.toml`-tracked) category. Folder nodes are
    /// collapsing headers with a New/Rename/Delete context menu and act as
    /// drag-drop move targets (spec 033, R1, R9).
    #[allow(clippy::too_many_arguments)]
    fn render_folder_children(
        &mut self,
        ui: &mut Ui,
        cat: Category,
        dir_rel: &str,
        structure: &FolderStructure,
        depth: usize,
        root: &Option<PathBuf>,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let category_root = cat.root_subdir().to_string();
        // Subfolders first, then files (both already sorted by the builder).
        for folder_rel in structure.subfolders_of(dir_rel) {
            let name = folder_rel.rsplit('/').next().unwrap_or(folder_rel);
            let fid = ui.make_persistent_id(("cat_folder", cat.root_subdir(), folder_rel));
            let expanded = egui::collapsing_header::CollapsingState::load(ui.ctx(), fid)
                .map(|s| s.is_open())
                .unwrap_or(false);
            let folder_key = format!("catfolder:{folder_rel}");
            self.nav_rows.push(NavRow {
                key: folder_key.clone(),
                depth,
                folder_id: Some(fid),
                expanded,
                activate: None,
            });
            let (_toggle, header_inner, _body) =
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), fid, false)
                    .show_header(ui, |ui| {
                        ui.add_space(8.0 + depth as f32 * 14.0);
                        // Per-folder create: the category [+] always lands in the
                        // category root, so a folder needs its own, or a form can
                        // only reach a subfolder by being created and then dragged.
                        if let Some(kind) = creatable_kind(cat).or((cat == Category::Backend).then_some(FileKind::Source)) {
                            if ui
                                .small_button("+")
                                .on_hover_text(format!("{}: {name}", tr.tree_create_hover))
                                .clicked()
                            {
                                events.push(ProjectPanelEvent::CreateIn {
                                    kind,
                                    dir_rel: PathBuf::from(folder_rel),
                                });
                            }
                        }
                        // Spec 046 R3 — paste a copied form into THIS folder.
                        if cat.is_forms() {
                            let paste = ui.small_button("📋").on_hover_text(format!("{}: {name}", tr.tree_paste_form));
                            #[cfg(test)]
                            ui.data_mut(|d| d.insert_temp(egui::Id::new(("paste_icon_probe", folder_rel)), paste.rect));
                            if paste.clicked() {
                                events.push(ProjectPanelEvent::PasteForm { dir_rel: PathBuf::from(folder_rel) });
                            }
                        }
                        // Delete the folder and everything in it — same confirmed
                        // path as the context menu's entry, one click closer.
                        if ui
                            .small_button("🗑")
                            .on_hover_text(format!("{}: {name}", tr.tree_delete_folder))
                            .clicked()
                        {
                            events.push(ProjectPanelEvent::DeleteFolder {
                                folder_rel: PathBuf::from(folder_rel),
                                category_root: category_root.clone(),
                            });
                        }
                        tree_icon(ui, draw_folder_icon);
                        ui.label(RichText::new(name).strong())
                    })
                    .body(|ui| {
                        self.render_folder_children(
                            ui,
                            cat,
                            folder_rel,
                            structure,
                            depth + 1,
                            root,
                            cur,
                            events,
                            tr,
                        );
                    });
            let header_resp = header_inner.inner;
            self.maybe_scroll_to(ui, &folder_key, header_resp.rect);
            if header_resp.contains_pointer() {
                self.hovered_dir = Some(folder_rel.to_string());
            }
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(egui::Id::new(("folder_label_probe", folder_rel)), header_resp.rect));
            folder_context_menu(&header_resp, folder_rel, &category_root, cat.is_forms(), tr, events);
            accept_file_drop(ui, &header_resp, folder_rel, events);
        }
        for rel in structure.files_of(dir_rel) {
            self.render_folder_leaf(ui, cat, rel, depth, root, cur, events, tr);
        }
    }

    /// Render one tracked file inside a folder, dispatching to the category's
    /// existing item renderer. The row is also a drag source (spec 033, R9).
    #[allow(clippy::too_many_arguments)]
    fn render_folder_leaf(
        &mut self,
        ui: &mut Ui,
        cat: Category,
        rel: &str,
        depth: usize,
        root: &Option<PathBuf>,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        // Record this leaf for keyboard navigation (spec 033, R15, R18).
        let abs = root.as_ref().map(|d| d.join(rel));
        let activate = abs.as_ref().map(|p| match cat {
            c if c.is_forms() => ProjectPanelEvent::InspectForm(p.clone()),
            Category::IndexedFiles => ProjectPanelEvent::InspectIndexedFile(p.clone()),
            _ => ProjectPanelEvent::Open(p.clone()),
        });
        let key = sel_file(rel);
        // Forms and indexed files are themselves expandable (their controls/
        // events/fields subtrees), so record their CollapsingState id — computed
        // with the same source the item renderer uses — so Right expands them
        // (spec 033, R16). Other categories are true leaves.
        let (folder_id, expanded) = match cat {
            c if c.is_forms() => {
                let id = ui.make_persistent_id(("form_item", rel));
                let open = egui::collapsing_header::CollapsingState::load(ui.ctx(), id)
                    .map(|s| s.is_open())
                    .unwrap_or(false);
                (Some(id), open)
            }
            Category::IndexedFiles => {
                let id = ui.make_persistent_id(("indexed_item", rel));
                let open = egui::collapsing_header::CollapsingState::load(ui.ctx(), id)
                    .map(|s| s.is_open())
                    .unwrap_or(false);
                (Some(id), open)
            }
            _ => (None, false),
        };
        self.nav_rows.push(NavRow {
            key: key.clone(),
            depth: depth + 1,
            folder_id,
            expanded,
            activate,
        });
        let st = self.status_for(rel);
        // Measure the vertical span the row occupies so keyboard navigation can
        // scroll it into view (the leaf renderers don't return a response).
        let top_before = ui.cursor().top();
        match cat {
            c if c.is_forms() => self.show_form_item(ui, rel, root, cur, events, tr),
            Category::IndexedFiles => self.show_indexed_item(ui, rel, root, cur, events, tr),
            Category::Generated => file_row(
                ui,
                rel,
                "🔒",
                Some(crate::theme::active().ed_generated),
                false,
                true,
                st,
                cur,
                root,
                events,
            ),
            _ => file_row(ui, rel, "doc", None, true, false, st, cur, root, events),
        }
        if self.scroll_to_key.as_deref() == Some(key.as_str()) {
            let bottom_after = ui.cursor().top();
            let rect = egui::Rect::from_min_max(
                egui::pos2(ui.max_rect().left(), top_before),
                egui::pos2(ui.max_rect().right(), bottom_after),
            );
            self.maybe_scroll_to(ui, &key, rect);
        }
    }

    fn show_knowledge_base(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let directory = root.join(cobolt_agents::project_knowledge::KNOWLEDGE_BASE_ROOT);
        let _ = std::fs::create_dir_all(&directory);
        let entries = sorted_directory_entries(&directory);
        if entries.is_empty() {
            ui.label(
                RichText::new(format!("  {}", crate::ui_text::ide("No Knowledge Base documents or subfolders.")))
                    .color(crate::theme::active().text_dim)
                    .small(),
            );
            return;
        }
        for path in entries {
            self.show_knowledge_path(ui, root, &path, 0, cur, events, tr);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_knowledge_path(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        path: &Path,
        depth: usize,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("?");
        let relative =
            PathBuf::from(relative_to(path, root).unwrap_or_else(|| path.display().to_string()));
        if path.is_dir() {
            let id = ui.make_persistent_id(("knowledge_dir", path));
            let (_toggle, header_inner, _body) =
                egui::collapsing_header::CollapsingState::load_with_default_open(
                    ui.ctx(),
                    id,
                    false,
                )
                .show_header(ui, |ui| {
                    ui.add_space(8.0 + depth as f32 * 14.0);
                    tree_icon(ui, draw_folder_icon);
                    ui.label(RichText::new(name).strong())
                })
                .body(|ui| {
                    for child in sorted_directory_entries(path) {
                        self.show_knowledge_path(ui, root, &child, depth + 1, cur, events, tr);
                    }
                });
            let response = header_inner.inner;
            let relative_menu = relative.clone();
            response.capped_context_menu(|ui| {
                if ui.button(tr.tree_new_folder).clicked() {
                    events.push(ProjectPanelEvent::CreateKnowledgeFolder(relative_menu.clone()));
                    ui.close();
                }
                if ui.button(tr.tree_rename_folder).clicked() {
                    events.push(ProjectPanelEvent::RenameFolder {
                        folder_rel: relative_menu.clone(),
                        category_root: Category::Documentation.root_subdir().to_string(),
                    });
                    ui.close();
                }
                if ui.button(tr.tree_delete_folder).clicked() {
                    events.push(ProjectPanelEvent::ConfirmDeleteKnowledgeFolder(
                        relative_menu.clone(),
                    ));
                    ui.close();
                }
            });
            let folder_rel = relative.to_string_lossy().replace('\\', "/");
            if response.contains_pointer() {
                self.hovered_dir = Some(folder_rel.clone());
            }
            accept_file_drop(ui, &response, &folder_rel, events);
            return;
        }

        let relative_string = relative.to_string_lossy().replace('\\', "/");
        file_row(
            ui,
            &relative_string,
            "doc",
            None,
            true,
            false,
            self.status_for(&relative_string),
            cur,
            &Some(root.to_path_buf()),
            events,
        );
    }

    fn assets_dir(root: &Path) -> PathBuf {
        let preferred = root.join("Assets");
        if preferred.exists() {
            preferred
        } else {
            let legacy = root.join("assets");
            if legacy.exists() {
                legacy
            } else {
                preferred
            }
        }
    }

    fn show_assets_folder(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let dir = Self::assets_dir(root);
        let _ = std::fs::create_dir_all(&dir);
        if !dir.exists() {
            ui.label(
                RichText::new(format!("  {}", crate::ui_text::ide("Could not create Assets folder.")))
                    .color(Color32::from_rgb(220, 120, 120))
                    .small(),
            );
            return;
        }

        let mut entries: Vec<PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .collect();
        entries.sort_by(|a, b| {
            let ad = a.is_dir();
            let bd = b.is_dir();
            bd.cmp(&ad).then_with(|| {
                a.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase()
                    .cmp(
                        &b.file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase(),
                    )
            })
        });

        if entries.is_empty() {
            ui.label(
                RichText::new(format!("  {}", crate::ui_text::ide("Drop/import files into Assets.")))
                    .color(crate::theme::active().text_dim)
                    .small(),
            );
            return;
        }

        for path in entries {
            self.show_asset_path(ui, root, &path, 0, cur, events, tr);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn show_asset_path(
        &mut self,
        ui: &mut Ui,
        root: &Path,
        path: &Path,
        depth: usize,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("?");
        if path.is_dir() {
            let folder_rel = relative_to(path, root).unwrap_or_else(|| path.display().to_string());
            let folder_rel = folder_rel.replace('\\', "/");
            let id = ui.make_persistent_id(("asset_dir", path));
            let (_toggle, header_inner, _body) =
                egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    ui.add_space(8.0 + depth as f32 * 14.0);
                    tree_icon(ui, draw_folder_icon);
                    ui.label(RichText::new(name).strong())
                })
                .body(|ui| {
                    let mut children: Vec<PathBuf> = std::fs::read_dir(path)
                        .into_iter()
                        .flatten()
                        .flatten()
                        .map(|e| e.path())
                        .collect();
                    children.sort_by(|a, b| {
                        let ad = a.is_dir();
                        let bd = b.is_dir();
                        bd.cmp(&ad).then_with(|| {
                            a.file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("")
                                .to_ascii_lowercase()
                                .cmp(
                                    &b.file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("")
                                        .to_ascii_lowercase(),
                                )
                        })
                    });
                    for child in children {
                        self.show_asset_path(ui, root, &child, depth + 1, cur, events, tr);
                    }
                });
            let header_resp = header_inner.inner;
            if header_resp.contains_pointer() {
                self.hovered_dir = Some(folder_rel.clone());
            }
            let category_root = Category::Assets.root_subdir().to_string();
            folder_context_menu(&header_resp, &folder_rel, &category_root, false, tr, events);
            accept_file_drop(ui, &header_resp, &folder_rel, events);
            return;
        }

        let rel = relative_to(path, root).unwrap_or_else(|| path.display().to_string());
        let key = sel_file(&rel);
        let is_sel = cur.as_deref() == Some(key.as_str());
        let resp = ui
            .horizontal(|ui| {
                ui.add_space(8.0 + depth as f32 * 14.0);
                status_dot(ui, self.status_for(&rel));
                tree_icon(ui, draw_document_icon);
                if ui
                    .small_button("🗑")
                    .on_hover_text(crate::ui_text::idef("Delete asset {}", &[&rel]))
                    .clicked()
                {
                    events.push(ProjectPanelEvent::ConfirmRemoveAsset(path.to_path_buf()));
                }
                full_width_select(ui, is_sel, RichText::new(name)).on_hover_text(&rel)
            })
            .inner;
        // Drag source: move the asset into another folder (spec 033, R9).
        resp.dnd_set_drag_payload(rel.clone());
        if resp.clicked() || resp.double_clicked() {
            events.push(ProjectPanelEvent::Select(key));
            events.push(ProjectPanelEvent::Open(path.to_path_buf()));
        }
    }

    /// A form item (L3) that expands to its controls grouped by toolbox category;
    /// each control with handlers expands to an "Events" group.
    fn show_form_item(
        &mut self,
        ui: &mut Ui,
        rel: &str,
        root: &Option<PathBuf>,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let name = Path::new(rel)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(rel);
        let abs = root.as_ref().map(|d| d.join(rel));
        let form = abs.as_ref().and_then(|p| self.form_for(p));
        let form_status = self.status_for(rel);
        let form_key = sel_file(rel);
        let form_selected = cur.as_deref() == Some(form_key.as_str());

        let id = ui.make_persistent_id(("form_item", rel));
        // Only the root project node starts open. User-expanded form nodes keep
        // their egui memory state after startup.
        let (_toggle, header_inner, _body) =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    ui.add_space(8.0);
                    status_dot(ui, form_status);
                    if let Some(p) = &abs {
                        let delete_resp = ui
                            .small_button("🗑")
                            .on_hover_text(crate::ui_text::idef("Delete form {}", &[&rel]));
                        if delete_resp.clicked() {
                            events.push(ProjectPanelEvent::ConfirmRemoveForm(p.clone()));
                        }
                    }
                    // 037 R4 — the main form wears the crown. An open
                    // designer's (possibly unsaved) claim wins over the
                    // on-disk flag so the crown moves immediately.
                    let is_main = match (&self.main_form_override, &abs) {
                        (Some(over), Some(p)) => over == p,
                        (Some(_), None) => false,
                        (None, _) => form.as_ref().map(|f| f.main_form).unwrap_or(false),
                    };
                    if is_main {
                        tree_icon(ui, draw_crown_icon);
                    } else {
                        tree_icon(ui, draw_document_icon);
                    }
                    full_width_select(ui, form_selected, RichText::new(name)).on_hover_text(rel)
                })
                .body(|ui| {
                    let Some(form) = &form else {
                        ui.label(
                            RichText::new(format!("  {}", crate::ui_text::ide("(could not read form)")))
                                .color(crate::theme::active().text_dim)
                                .small(),
                        );
                        return;
                    };
                    let Some(form_path) = &abs else {
                        return;
                    };
                    // Group controls by toolbox category, Non-Visual first (L4, collapsed).
                    for &cat_key in toolbox::TREE_CATEGORY_ORDER {
                        let in_cat: Vec<&cobolt_forms::model::Control> = form
                            .controls
                            .iter()
                            .filter(|c| toolbox::category_of(c.control_type.clone()) == cat_key)
                            .collect();
                        if in_cat.is_empty() {
                            continue;
                        }
                        let gid = ui.make_persistent_id(("form_grp", rel, cat_key));
                        // L4 — collapsed by default (everything below level 3 collapses).
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ui.ctx(),
                            gid,
                            false,
                        )
                        .show_header(ui, |ui| {
                            ui.add_space(16.0);
                            ui.label(
                                RichText::new(format!(
                                    "{} ({})",
                                    toolbox::category_display(cat_key),
                                    in_cat.len()
                                ))
                                .color(crate::theme::active().text_dim),
                            );
                        })
                        .body(|ui| {
                            for c in &in_cat {
                                control_node(ui, rel, form_path, c, form_status, cur, events, tr);
                            }
                        });
                    }
                });
        // Single click → inspect form properties; double click → open the designer.
        let resp = header_inner.inner;
        resp.dnd_set_drag_payload(rel.to_string());
        if let Some(p) = &abs {
            if resp.double_clicked() {
                events.push(ProjectPanelEvent::OpenDesigner(p.clone()));
            } else if resp.clicked() {
                events.push(ProjectPanelEvent::Select(form_key));
                events.push(ProjectPanelEvent::InspectForm(p.clone()));
            }
            // Spec 046 R1 — Copy Form: the whole form (controls, properties,
            // every bound event's full COBOL body, animations, data
            // bindings) to the OS clipboard.
            let p = p.clone();
            // WASM-001 Q2, D-T15b — a form named for another kind (a `.cfrm`
            // made by 2.0.x in a Web project) loads as it is; renaming it is
            // the developer's choice, offered here and never made on open.
            let rename = crate::project_model::form_rename_for_kind(rel, self.project_kind);
            resp.capped_context_menu(|ui| {
                if ui.button(tr.tree_copy_form).clicked() {
                    events.push(ProjectPanelEvent::CopyForm(p.clone()));
                    ui.close();
                }
                if let Some(new_rel) = &rename {
                    let new_name = Path::new(new_rel).file_name().and_then(|n| n.to_str()).unwrap_or(new_rel);
                    if ui.button(tr.pk_rename_form_kind.replacen("{}", new_name, 1)).clicked() {
                        events.push(ProjectPanelEvent::RenameFormForKind(rel.to_string()));
                        ui.close();
                    }
                }
            });
        }
        ui.add_space(1.0);
    }

    /// An indexed-file item (L3) expanding to its record fields.
    fn show_indexed_item(
        &mut self,
        ui: &mut Ui,
        rel: &str,
        root: &Option<PathBuf>,
        cur: &Option<String>,
        events: &mut Vec<ProjectPanelEvent>,
        tr: &Tr,
    ) {
        let name = Path::new(rel)
            .file_stem()
            .and_then(|n| n.to_str())
            .unwrap_or(rel);
        let abs = root.as_ref().map(|d| d.join(rel));
        let def = abs.as_ref().and_then(|p| self.indexed_for(p));
        let status = self.status_for(rel);
        let file_key = sel_file(rel);
        let file_selected = cur.as_deref() == Some(file_key.as_str());

        let mut remove_clicked = false;
        let id = ui.make_persistent_id(("indexed_item", rel));
        let (_toggle, header_inner, _body) =
            egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, false)
                .show_header(ui, |ui| {
                    ui.add_space(8.0);
                    status_dot(ui, status);
                    tree_icon(ui, draw_indexed_icon);
                    if ui
                        .small_button("🗑")
                        .on_hover_text(crate::ui_text::ide("Remove indexed file from project"))
                        .clicked()
                    {
                        remove_clicked = true;
                    }
                    full_width_select(ui, file_selected, RichText::new(name)).on_hover_text(rel)
                })
                .body(|ui| {
                    let Some(def) = &def else {
                        ui.label(
                            RichText::new(format!("  {}", crate::ui_text::ide("(could not read .cidx)")))
                                .color(crate::theme::active().text_dim)
                                .small(),
                        );
                        return;
                    };
                    let Some(cidx_path) = &abs else {
                        return;
                    };
                    for field in &def.fields {
                        indexed_field_node(ui, rel, field, 0, status, cur, events, cidx_path);
                    }
                });
        let resp = header_inner.inner;
        resp.dnd_set_drag_payload(rel.to_string());
        resp.capped_context_menu(|ui| {
            if ui.button(crate::ui_text::ide("Remove from project")).clicked() {
                remove_clicked = true;
                ui.close();
            }
        });
        if remove_clicked {
            events.push(ProjectPanelEvent::ConfirmRemoveIndexed(rel.to_string()));
        } else if let Some(p) = &abs {
            if resp.double_clicked() {
                events.push(ProjectPanelEvent::OpenIndexedEditor(p.clone()));
            } else if resp.clicked() {
                events.push(ProjectPanelEvent::Select(file_key));
                events.push(ProjectPanelEvent::InspectIndexedFile(p.clone()));
            }
        }
        ui.add_space(1.0);
    }
}

/// A flat category's folder hierarchy, derived from the union of its on-disk
/// directories (so empty folders survive) and its `cobolt.toml`-tracked files
/// (spec 033, Q2). Keys and values are project-relative, forward-slash paths.
struct FolderStructure {
    /// parent dir rel → its direct child dir rels (sorted).
    subfolders: BTreeMap<String, Vec<String>>,
    /// parent dir rel → the tracked files directly in it (sorted).
    files: BTreeMap<String, Vec<String>>,
    /// Whether there is anything at all to show (files or subfolders).
    has_any: bool,
}

impl FolderStructure {
    fn build(root: Option<&Path>, cat: Category, tracked: &[String]) -> Self {
        let sub = cat.root_subdir().to_string();
        let mut dirs: BTreeSet<String> = BTreeSet::new();
        if let Some(root) = root {
            collect_dirs_rel(&root.join(&sub), root, &mut dirs);
        }
        let mut files: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for raw in tracked {
            let rel = raw.replace('\\', "/");
            // Bare (root-level) tracked files show under the category root.
            let parent = match rel.rfind('/') {
                Some(i) => rel[..i].to_string(),
                None => sub.clone(),
            };
            // Record the ancestor chain so folders exist even without a disk walk.
            let mut ancestor = parent.clone();
            while ancestor != sub && !ancestor.is_empty() {
                dirs.insert(ancestor.clone());
                match ancestor.rfind('/') {
                    Some(i) => ancestor.truncate(i),
                    None => break,
                }
            }
            files.entry(parent).or_default().push(rel);
        }
        let mut subfolders: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for dir in &dirs {
            if *dir == sub {
                continue;
            }
            let parent = match dir.rfind('/') {
                Some(i) => dir[..i].to_string(),
                None => String::new(),
            };
            subfolders.entry(parent).or_default().push(dir.clone());
        }
        for v in subfolders.values_mut() {
            v.sort();
            v.dedup();
        }
        for v in files.values_mut() {
            v.sort();
            v.dedup();
        }
        let has_any = !tracked.is_empty() || subfolders.values().any(|v| !v.is_empty());
        Self {
            subfolders,
            files,
            has_any,
        }
    }

    fn is_empty(&self) -> bool {
        !self.has_any
    }

    fn subfolders_of(&self, dir: &str) -> &[String] {
        self.subfolders.get(dir).map(Vec::as_slice).unwrap_or(&[])
    }

    fn files_of(&self, dir: &str) -> &[String] {
        self.files.get(dir).map(Vec::as_slice).unwrap_or(&[])
    }
}

/// Recursively collect directory paths under `abs`, as project-relative
/// forward-slash strings. Hidden (dot) directories are skipped.
fn collect_dirs_rel(abs: &Path, root: &Path, out: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(abs) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let hidden = path
            .file_name()
            .and_then(|n| n.to_str())
            .map(|n| n.starts_with('.'))
            .unwrap_or(false);
        if hidden {
            continue;
        }
        if let Some(rel) = relative_to(&path, root) {
            out.insert(rel.replace('\\', "/"));
            collect_dirs_rel(&path, root, out);
        }
    }
}

/// Attach the New/Rename/Delete-folder context menu to a folder header
/// (spec 033, R1, R4, R5).
/// The file kind a category's `[+]` creates, or `None` when the category is
/// IDE-owned (Generated Code is written by the form compiler, never by hand).
///
/// The category header and every folder row inside that category both read this,
/// so a folder offers exactly the create affordance its category offers — only
/// the destination differs.
/// Spec 087 R33 — one row per SQL connection, the default marked; a row
/// opens that connection's editor.
fn show_sql_connection_rows(ui: &mut Ui, proj: &CoboltProject, events: &mut Vec<ProjectPanelEvent>, tr: &Tr) {
    if proj.sql_connections.is_empty() {
        ui.label(
            RichText::new(format!("  {}", tr.tree_empty))
                .color(crate::theme::active().text_dim)
                .small(),
        );
        return;
    }
    for c in &proj.sql_connections {
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            tree_icon(ui, draw_indexed_icon);
            let text = if c.default {
                format!("{} {}", c.name, tr.sqlc_default_mark)
            } else {
                c.name.clone()
            };
            #[cfg(test)]
            let shown = text.clone();
            let row = ui.selectable_label(false, RichText::new(text).monospace());
            #[cfg(test)]
            ui.data_mut(|d| {
                d.insert_temp(egui::Id::new(("sql_row_probe", c.name.as_str())), row.rect);
                d.insert_temp(egui::Id::new(("sql_row_text", c.name.as_str())), shown);
            });
            if row.clicked() {
                events.push(ProjectPanelEvent::OpenSqlConnection(c.name.clone()));
            }
        });
    }
}

fn creatable_kind(cat: Category) -> Option<FileKind> {
    match cat {
        Category::Forms | Category::WebForms | Category::MobileForms => Some(FileKind::Form),
        // Its `[+]` and its folders create a program in `backend/src` (see `show_category`).
        Category::Backend => None,
        Category::IndexedFiles => Some(FileKind::Indexed),
        Category::CommonCode => Some(FileKind::Source),
        Category::Generated => None,
        // The category's `[+]` opens the External Crates dialog, not a file
        // creator (spec 044 R3) — see `show_category`'s add routing.
        Category::ExternalCrates => None,
        // Its `[+]` opens the SQL connection editor (spec 087 R33).
        Category::SqlConnections => None,
        // Its rows are read from three lists; its commands come with its menu (spec 117 T28).
        Category::Insights => None,
        Category::Assets => Some(FileKind::Asset),
        Category::Documentation => Some(FileKind::Documentation),
    }
}

fn folder_context_menu(
    resp: &egui::Response,
    folder_rel: &str,
    category_root: &str,
    forms: bool,
    tr: &Tr,
    events: &mut Vec<ProjectPanelEvent>,
) {
    resp.capped_context_menu(|ui| {
        // Spec 046 R3 — a folder of forms takes a pasted form like the category.
        if forms {
            let paste = ui.button(tr.tree_paste_form);
            #[cfg(test)]
            ui.data_mut(|d| d.insert_temp(egui::Id::new(("paste_menu_probe", folder_rel)), paste.rect));
            if paste.clicked() {
                events.push(ProjectPanelEvent::PasteForm { dir_rel: PathBuf::from(folder_rel) });
                ui.close();
            }
            ui.separator();
        }
        if ui.button(tr.tree_new_folder).clicked() {
            events.push(ProjectPanelEvent::CreateFolder {
                parent_rel: PathBuf::from(folder_rel),
                category_root: category_root.to_string(),
            });
            ui.close();
        }
        if ui.button(tr.tree_rename_folder).clicked() {
            events.push(ProjectPanelEvent::RenameFolder {
                folder_rel: PathBuf::from(folder_rel),
                category_root: category_root.to_string(),
            });
            ui.close();
        }
        if ui.button(tr.tree_delete_folder).clicked() {
            events.push(ProjectPanelEvent::DeleteFolder {
                folder_rel: PathBuf::from(folder_rel),
                category_root: category_root.to_string(),
            });
            ui.close();
        }
    });
}

/// While a tree file drag is in progress (a `String` payload is live), paint a
/// document icon on the cursor over the grabbing hand, so the gesture visibly
/// represents a file being moved (spec 033, R9/R11). A soft rounded backing plate
/// keeps the glyph legible on any background.
fn paint_drag_ghost(ctx: &Context) {
    if egui::DragAndDrop::payload::<String>(ctx).is_none() {
        return;
    }
    let Some(pos) = ctx.pointer_interact_pos() else {
        return;
    };
    // Sit the icon just above-right of the hand's hotspot so both read clearly.
    let center = pos + egui::vec2(11.0, -11.0);
    let size = egui::vec2(ICON_SIZE, ICON_SIZE);
    let icon_rect = egui::Rect::from_center_size(center, size);
    let painter = ctx.layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("prc_tree_drag_ghost"),
    ));
    let theme = crate::theme::active();
    // Backing plate for contrast, then the crisp vector document glyph.
    painter.rect_filled(
        icon_rect.expand(3.0),
        egui::CornerRadius::same(4),
        egui::Color32::from_rgba_unmultiplied(0, 0, 0, if theme.dark { 150 } else { 90 }),
    );
    let color = if theme.dark {
        egui::Color32::WHITE
    } else {
        theme.text_bright
    };
    draw_document_icon(&painter, icon_rect.shrink(1.8), color);
}

/// Make `resp` a drop target for an in-tree file drag (spec 033, R9). When a
/// `String` payload (the source rel path) is hovering and the pointer releases
/// here, emit a `MoveInternal` into `dest_dir_rel`.
fn accept_file_drop(
    ui: &mut Ui,
    resp: &egui::Response,
    dest_dir_rel: &str,
    events: &mut Vec<ProjectPanelEvent>,
) {
    if !resp.contains_pointer() {
        return;
    }
    let Some(payload) = egui::DragAndDrop::payload::<String>(ui.ctx()) else {
        return;
    };
    // Highlight the valid target while dragging over it (R11).
    ui.painter().rect_stroke(
        resp.rect,
        egui::CornerRadius::same(4),
        egui::Stroke::new(1.5, crate::theme::active().selection),
        egui::StrokeKind::Inside,
    );
    if ui.input(|i| i.pointer.any_released()) {
        let src = (*payload).clone();
        let _ = egui::DragAndDrop::take_payload::<String>(ui.ctx());
        events.push(ProjectPanelEvent::MoveInternal {
            src_rel: src,
            dest_dir_rel: dest_dir_rel.to_string(),
        });
    }
}

fn sorted_directory_entries(directory: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = std::fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    entries.sort_by(|left, right| {
        right.is_dir().cmp(&left.is_dir()).then_with(|| {
            left.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("")
                .to_ascii_lowercase()
                .cmp(
                    &right
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("")
                        .to_ascii_lowercase(),
                )
        })
    });
    entries
}

fn indexed_field_node(
    ui: &mut Ui,
    rel: &str,
    field: &IndexedField,
    depth: usize,
    status: ElementStatus,
    cur: &Option<String>,
    events: &mut Vec<ProjectPanelEvent>,
    cidx_abs: &Path,
) {
    let indent = 20.0 + depth as f32 * 14.0;
    let key = sel_idx_field(rel, &field.name);
    let selected = cur.as_deref() == Some(key.as_str());
    let row_resp = ui
        .horizontal(|ui| {
            ui.add_space(indent);
            status_dot(ui, status);
            full_width_select(
                ui,
                selected,
                RichText::new(format!("{:02} {}", field.level, field.name)).monospace(),
            )
        })
        .inner;
    if row_resp.clicked() {
        events.push(ProjectPanelEvent::Select(key));
        events.push(ProjectPanelEvent::InspectIndexedField {
            cidx: cidx_abs.to_path_buf(),
            field_id: field.name.clone(),
        });
    }
    for child in &field.children {
        indexed_field_node(ui, rel, child, depth + 1, status, cur, events, cidx_abs);
    }
}

/// One control (L5). A leaf row, unless it has event handlers — then it expands
/// to an "Events" group listing them (click → open the event's COBOL paragraph).
#[allow(clippy::too_many_arguments)]
fn control_node(
    ui: &mut Ui,
    rel: &str,
    form_path: &Path,
    c: &cobolt_forms::model::Control,
    status: ElementStatus,
    cur: &Option<String>,
    events: &mut Vec<ProjectPanelEvent>,
    tr: &Tr,
) {
    let ckey = sel_ctrl(rel, &c.id);
    let csel = cur.as_deref() == Some(ckey.as_str());
    let hint = format!("{:?}", c.control_type);
    let has_events = !c.events.is_empty();

    // Open-state for the (optional) Events subtree. Persisted per control (the
    // same way CollapsingState stores its openness), so the expansion survives
    // frames and app restarts; collapsed by default.
    let id = ui.make_persistent_id(("ctrl_open", rel, &c.id));
    let mut open = has_events && ui.data_mut(|d| d.get_persisted::<bool>(id).unwrap_or(false));

    // Every control row reserves the SAME leading layout — a fixed indent plus a
    // fixed-width arrow gutter — so the status dot and label line up in one
    // column whether or not the control has an expandable Events node.
    let crow = ui
        .horizontal(|ui| {
            ui.add_space(20.0);
            let (arrow_rect, arrow_resp) =
                ui.allocate_exact_size(egui::vec2(ARROW_GUTTER, 24.0), egui::Sense::click());
            // Test probe: expose the arrow's screen rect under a reconstructable
            // global id so headless tests can click it wherever layout puts it.
            #[cfg(test)]
            ui.data_mut(|d| {
                d.insert_temp(
                    egui::Id::new(("arrow_probe", rel, c.id.as_str())),
                    arrow_rect,
                )
            });
            if has_events {
                // Paint the triangle as a filled path (like egui's own collapsing
                // icon) — a text glyph here depends on the loaded fonts and can
                // render invisibly faint or missing. Use the standard interact
                // foreground colour so it is clearly visible on every theme.
                let color = ui.style().interact(&arrow_resp).fg_stroke.color;
                let c = arrow_rect.center();
                let r = 6.75;
                let points = if open {
                    vec![
                        // ▾
                        egui::pos2(c.x - r, c.y - r * 0.55),
                        egui::pos2(c.x + r, c.y - r * 0.55),
                        egui::pos2(c.x, c.y + r * 0.80),
                    ]
                } else {
                    vec![
                        // ▸
                        egui::pos2(c.x - r * 0.55, c.y - r),
                        egui::pos2(c.x + r * 0.80, c.y),
                        egui::pos2(c.x - r * 0.55, c.y + r),
                    ]
                };
                ui.painter().add(egui::Shape::convex_polygon(
                    points,
                    color,
                    egui::Stroke::NONE,
                ));
                if arrow_resp
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    open = !open;
                }
            }
            status_dot(ui, status);
            full_width_select(ui, csel, c.id.as_str()).on_hover_text(hint)
        })
        .inner;

    // Double-clicking the row is a second way to expand/collapse the Events
    // subtree (the single click still selects + inspects the control).
    if has_events && crow.double_clicked() {
        open = !open;
    }
    if has_events {
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    #[cfg(test)]
    ui.data_mut(|d| d.insert_temp(egui::Id::new(("open_probe", rel, c.id.as_str())), open));
    if crow.clicked() {
        events.push(ProjectPanelEvent::Select(ckey));
        events.push(ProjectPanelEvent::InspectControl {
            form: form_path.to_path_buf(),
            ctrl_id: c.id.clone(),
        });
    }

    if open {
        // The Events group sits one indent step under the control row, and the
        // event entries one further step under it — the same visual nesting the
        // controls have under their category header.
        let events_indent = 20.0 + ARROW_GUTTER + 16.0;
        ui.horizontal(|ui| {
            ui.add_space(events_indent);
            ui.label(
                RichText::new(format!("⚡ {}", tr.tree_events))
                    .color(crate::theme::active().text_dim),
            );
        });
        for ev in &c.events {
            let ekey = sel_event(rel, &c.id, &ev.event);
            let esel = cur.as_deref() == Some(ekey.as_str());
            let erow = ui
                .horizontal(|ui| {
                    ui.add_space(events_indent + 28.0);
                    full_width_select(ui, esel, ev.event.as_str()).on_hover_text(&ev.paragraph)
                })
                .inner;
            if erow.clicked() {
                events.push(ProjectPanelEvent::Select(ekey));
                events.push(ProjectPanelEvent::OpenEventCode {
                    form: form_path.to_path_buf(),
                    paragraph: ev.paragraph.clone(),
                });
            }
        }
    }
}

/// One file row (L3) inside a non-form category. Single click opens it in the
/// Main Pane; `color` tints the label; `removable` adds a remove context menu.
#[allow(clippy::too_many_arguments)]
/// Spec 080 R19a — the `.md` gap reports in `dir`, newest first: by the
/// `YYYY-MM-DD` the file name starts with, then by modification time.
pub(crate) fn compiler_requests_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut rows: Vec<(String, Option<SystemTime>, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("md")))
        .map(|p| {
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let date: String = name.chars().take(10).collect();
            let dated = date.len() == 10
                && date.chars().enumerate().all(|(i, c)| if i == 4 || i == 7 { c == '-' } else { c.is_ascii_digit() });
            let mtime = std::fs::metadata(&p).and_then(|m| m.modified()).ok();
            (if dated { date } else { String::new() }, mtime, p)
        })
        .collect();
    rows.sort_by(|a, b| b.0.cmp(&a.0).then(b.1.cmp(&a.1)).then(a.2.cmp(&b.2)));
    rows.into_iter().map(|(_, _, p)| p).collect()
}

fn file_row(
    ui: &mut Ui,
    rel: &str,
    icon: &str,
    color: Option<Color32>,
    removable: bool,
    delete_generated: bool,
    status: ElementStatus,
    cur: &Option<String>,
    root: &Option<PathBuf>,
    events: &mut Vec<ProjectPanelEvent>,
) {
    let name = Path::new(rel)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(rel);
    let key = sel_file(rel);
    let is_sel = cur.as_deref() == Some(key.as_str());
    let mut text = RichText::new(name);
    if let Some(c) = color {
        text = text.color(c);
    }
    let resp = ui
        .horizontal(|ui| {
            ui.add_space(8.0);
            status_dot(ui, status);
            if icon == "🔒" {
                tree_icon(ui, draw_lock_icon);
            } else {
                tree_icon(ui, draw_document_icon);
            }
            if delete_generated {
                if let Some(dir) = root {
                    if ui
                        .small_button("🗑")
                        .on_hover_text(crate::ui_text::idef("Delete generated COBOL {}", &[&rel]))
                        .clicked()
                    {
                        events.push(ProjectPanelEvent::ConfirmRemoveGenerated(dir.join(rel)));
                    }
                }
            }
            full_width_select(ui, is_sel, text).on_hover_text(rel)
        })
        .inner;

    // Drag source: carry the tracked rel path for a folder move (spec 033, R9).
    resp.dnd_set_drag_payload(rel.to_string());

    // Single click selects + opens the file in the Main Pane.
    if resp.clicked() {
        events.push(ProjectPanelEvent::Select(key));
        if let Some(dir) = root {
            events.push(ProjectPanelEvent::Open(dir.join(rel)));
        }
    }
    if removable {
        resp.capped_context_menu(|ui| {
            if ui.button(crate::ui_text::ide("Remove from project")).clicked() {
                events.push(ProjectPanelEvent::Remove(rel.to_string()));
                ui.close();
            }
        });
    }
}

#[cfg(test)]
mod folder_structure_tests {
    use super::*;

    #[test]
    fn groups_tracked_files_by_folder_and_lists_subfolders() {
        let tracked = vec![
            "forms/login.cfrm".to_string(),
            "forms/customers/order.cfrm".to_string(),
            "forms/customers/invoice.cfrm".to_string(),
            "top.cfrm".to_string(), // bare file → shown under the category root
        ];
        // root = None → structure comes purely from tracked paths.
        let s = FolderStructure::build(None, Category::Forms, &tracked);
        assert!(!s.is_empty());
        // The category root ("forms") has the login form, the bare file, and one
        // subfolder "forms/customers".
        assert_eq!(s.subfolders_of("forms"), &["forms/customers".to_string()]);
        let top_files = s.files_of("forms");
        assert!(top_files.contains(&"forms/login.cfrm".to_string()));
        assert!(top_files.contains(&"top.cfrm".to_string()));
        // The subfolder holds its two forms.
        assert_eq!(
            s.files_of("forms/customers"),
            &[
                "forms/customers/invoice.cfrm".to_string(),
                "forms/customers/order.cfrm".to_string(),
            ]
        );
    }

    #[test]
    fn empty_category_reports_empty() {
        let s = FolderStructure::build(None, Category::Forms, &[]);
        assert!(s.is_empty());
    }
}

#[cfg(test)]
mod folder_row_action_tests {
    use super::*;

    /// Render the Forms subtree headlessly and click every x position along the
    /// first row (the `forms/customers` folder header), collecting the events the
    /// panel emits. The row holds only the collapse toggle, `[+]`, `[🗑]`, the
    /// folder icon and the name, so sweeping it exercises both buttons without
    /// pinning their exact pixel offsets.
    fn sweep_first_row() -> Vec<ProjectPanelEvent> {
        let tracked = vec!["forms/customers/order.cfrm".to_string()];
        let structure = FolderStructure::build(None, Category::Forms, &tracked);
        let ctx = egui::Context::default();
        let mut panel = ProjectPanel::new();
        let mut out = Vec::new();
        let mut t = 0.0;

        let mut frame = |panel: &mut ProjectPanel,
                         out: &mut Vec<ProjectPanelEvent>,
                         t: f64,
                         events: Vec<egui::Event>| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::pos2(0.0, 0.0),
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(t),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |root_ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(root_ui, |ui| {
                        let tr = crate::i18n::Language::English.tr();
                        panel.render_folder_children(
                            ui,
                            Category::Forms,
                            "forms",
                            &structure,
                            0,
                            &None,
                            &None,
                            out,
                            &tr,
                        );
                    });
            })
            .textures_delta
            .clear();
        };

        frame(&mut panel, &mut out, t, vec![]);
        let mut x = 2.0;
        while x < 160.0 {
            let pos = egui::pos2(x, 9.0);
            t += 0.05;
            frame(
                &mut panel,
                &mut out,
                t,
                vec![
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::default(),
                    },
                ],
            );
            t += 0.05;
            frame(
                &mut panel,
                &mut out,
                t,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                }],
            );
            x += 3.0;
        }
        out
    }

    /// A form can only be created in a subfolder if the subfolder itself offers
    /// the create — the category `[+]` always lands in `forms/`.
    #[test]
    fn folder_row_creates_a_form_in_that_folder() {
        let out = sweep_first_row();
        let created = out.iter().any(|e| {
            matches!(
                e,
                ProjectPanelEvent::CreateIn { kind, dir_rel }
                    if *kind == FileKind::Form && dir_rel == Path::new("forms/customers")
            )
        });
        assert!(
            created,
            "the folder row's [+] must request a new form inside forms/customers \
             ({} events emitted)",
            out.len()
        );
    }

    /// The delete icon goes through the same confirmed path as the context menu:
    /// it asks the app for a `DeleteFolder`, which raises the confirmation window
    /// rather than deleting anything itself.
    #[test]
    fn folder_row_requests_folder_deletion() {
        let out = sweep_first_row();
        let deleted = out.iter().any(|e| {
            matches!(
                e,
                ProjectPanelEvent::DeleteFolder { folder_rel, category_root }
                    if folder_rel == Path::new("forms/customers") && category_root == "forms"
            )
        });
        assert!(
            deleted,
            "the folder row's [🗑] must request deletion of forms/customers \
             ({} events emitted)",
            out.len()
        );
    }

    /// Generated Code is written by the form compiler, so its folders must not
    /// offer a create — the category header does not either.
    #[test]
    fn generated_code_folders_offer_no_create() {
        assert_eq!(creatable_kind(Category::Forms), Some(FileKind::Form));
        assert_eq!(creatable_kind(Category::Generated), None);
    }
}

#[cfg(test)]
mod keyboard_nav_tests {
    use super::*;

    /// Build a panel with a synthetic nav-row list and drive `handle_tree_keys`
    /// by injecting key events, asserting the resulting selection / expansion.
    fn panel_with_rows() -> ProjectPanel {
        let mut p = ProjectPanel::new();
        // forms/ (folder, collapsed) ; forms/a.cfrm ; forms/customers/ (folder)
        p.nav_rows = vec![
            NavRow {
                key: "catfolder:forms/customers".into(),
                depth: 0,
                folder_id: Some(egui::Id::new("f_customers")),
                expanded: false,
                activate: None,
            },
            NavRow {
                key: sel_file("forms/a.cfrm"),
                depth: 1,
                folder_id: None,
                expanded: false,
                activate: Some(ProjectPanelEvent::Open(PathBuf::from("/x/forms/a.cfrm"))),
            },
        ];
        p
    }

    fn run_keys(panel: &mut ProjectPanel, keys: &[egui::Key]) -> Vec<ProjectPanelEvent> {
        let ctx = egui::Context::default();
        let mut events = Vec::new();
        let events_in: Vec<egui::Event> = keys
            .iter()
            .map(|k| egui::Event::Key {
                key: *k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        let input = egui::RawInput {
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let c = root_ui.ctx().clone();
            panel.handle_tree_keys(&c, &mut events);
        })
        .textures_delta
        .clear();
        events
    }

    #[test]
    fn down_moves_selection_to_next_visible_row() {
        let mut p = panel_with_rows();
        p.selected = Some("catfolder:forms/customers".into());
        run_keys(&mut p, &[egui::Key::ArrowDown]);
        assert_eq!(p.selected.as_deref(), Some(sel_file("forms/a.cfrm").as_str()));
    }

    #[test]
    fn navigating_onto_a_file_row_activates_it_and_requests_scroll() {
        let mut p = panel_with_rows();
        p.selected = Some("catfolder:forms/customers".into());
        let events = run_keys(&mut p, &[egui::Key::ArrowDown]);
        // Landing on a file row loads it (like a single click) …
        assert!(events
            .iter()
            .any(|e| matches!(e, ProjectPanelEvent::Open(_))));
        // … and asks to be scrolled into view.
        assert_eq!(p.scroll_to_key.as_deref(), Some(sel_file("forms/a.cfrm").as_str()));
    }

    #[test]
    fn up_moves_selection_to_previous_row() {
        let mut p = panel_with_rows();
        p.selected = Some(sel_file("forms/a.cfrm"));
        run_keys(&mut p, &[egui::Key::ArrowUp]);
        assert_eq!(
            p.selected.as_deref(),
            Some("catfolder:forms/customers")
        );
    }

    #[test]
    fn left_on_leaf_ascends_to_parent_folder() {
        let mut p = panel_with_rows();
        p.selected = Some(sel_file("forms/a.cfrm"));
        run_keys(&mut p, &[egui::Key::ArrowLeft]);
        assert_eq!(p.selected.as_deref(), Some("catfolder:forms/customers"));
    }

    #[test]
    fn left_on_expanded_folder_ascends_without_collapsing() {
        // A depth-1 expanded folder selected; Left moves to its depth-0 parent
        // instead of collapsing it.
        let mut p = ProjectPanel::new();
        p.nav_rows = vec![
            NavRow {
                key: "catfolder:forms/customers".into(),
                depth: 0,
                folder_id: Some(egui::Id::new("f_customers")),
                expanded: true,
                activate: None,
            },
            NavRow {
                key: "catfolder:forms/customers/orders".into(),
                depth: 1,
                folder_id: Some(egui::Id::new("f_orders")),
                expanded: true,
                activate: None,
            },
        ];
        p.selected = Some("catfolder:forms/customers/orders".into());
        run_keys(&mut p, &[egui::Key::ArrowLeft]);
        assert_eq!(p.selected.as_deref(), Some("catfolder:forms/customers"));
    }

    #[test]
    fn enter_on_leaf_activates_it() {
        let mut p = panel_with_rows();
        p.selected = Some(sel_file("forms/a.cfrm"));
        let events = run_keys(&mut p, &[egui::Key::Enter]);
        assert!(events
            .iter()
            .any(|e| matches!(e, ProjectPanelEvent::Open(_))));
    }
}

#[cfg(test)]
mod project_tree_visibility_tests {
    use super::*;

    #[test]
    fn hides_only_the_root_agentic_ai_directory() {
        assert!(is_hidden_tree_entry(0, "agentic_ai"));
        assert!(is_hidden_tree_entry(0, "Agentic_AI"));
        assert!(!is_hidden_tree_entry(0, "Documentation"));
        assert!(!is_hidden_tree_entry(1, "agentic_ai"));
    }
}

#[cfg(test)]
mod control_node_tests {
    use super::*;
    use cobolt_forms::model::{Control, ControlType, EventBinding};

    /// Render one `control_node` frame headlessly. Returns the height the node
    /// occupied — the collapsed row is one ~24 px line; an expanded Events
    /// subtree makes it strictly taller.
    fn frame(
        ctx: &egui::Context,
        at: f64,
        events_in: Vec<egui::Event>,
        c: &Control,
        out: &mut Vec<ProjectPanelEvent>,
    ) -> f32 {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(800.0, 600.0),
            )),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        let mut height = 0.0;
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let ctx = &ctx;
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(root_ui, |ui| {
                    let tr = crate::i18n::Language::English.tr();
                    let used = ui
                        .vertical(|ui| {
                            control_node(
                                ui,
                                "forms/f.cfrm",
                                Path::new("/tmp/f.cfrm"),
                                c,
                                ElementStatus::Changed,
                                &None,
                                out,
                                &tr,
                            );
                        })
                        .response
                        .rect
                        .height();
                    height = used;
                });
        })
        .textures_delta
        .clear();
        height
    }

    #[test]
    fn arrow_click_expands_events_subtree() {
        let mut c = Control::new("Button-1", ControlType::Button, 10, 10);
        c.events
            .push(EventBinding::new("onClick", "BUTTON-1--ONCLICK"));

        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let arrow = egui::pos2(27.0, 12.0); // indent 20 + gutter 14 → centre ≈ x 27

        let collapsed = frame(&ctx, 0.00, vec![], &c, &mut out);
        frame(
            &ctx,
            0.05,
            vec![
                egui::Event::PointerMoved(arrow),
                egui::Event::PointerButton {
                    pos: arrow,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
            &c,
            &mut out,
        );
        let on_release = frame(
            &ctx,
            0.10,
            vec![egui::Event::PointerButton {
                pos: arrow,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
            &c,
            &mut out,
        );
        let settled = frame(&ctx, 0.15, vec![], &c, &mut out);

        assert!(
            collapsed > 0.0 && collapsed < 40.0,
            "collapsed row should be a single line, got {collapsed}"
        );
        assert!(
            on_release > collapsed + 20.0,
            "clicking the arrow must expand the Events subtree \
             (collapsed {collapsed}, after click {on_release})"
        );
        assert!(
            settled > collapsed + 20.0,
            "expansion must persist on the next frame (got {settled})"
        );
    }

    #[test]
    fn control_without_events_is_single_row() {
        let c = Control::new("Label-1", ControlType::Label, 10, 10);
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let h = frame(&ctx, 0.0, vec![], &c, &mut out);
        assert!(
            h > 0.0 && h < 40.0,
            "event-less control must stay one row, got {h}"
        );
    }
}

#[cfg(test)]
mod control_node_in_real_wrappers {
    use super::*;
    use cobolt_forms::model::{Control, ControlType, EventBinding};

    /// Render one frame of the REAL structure around control rows:
    /// SidePanel → ScrollArea → category CollapsingState body → control rows.
    fn frame(
        ctx: &egui::Context,
        at: f64,
        events_in: Vec<egui::Event>,
        controls: &[Control],
        out: &mut Vec<ProjectPanelEvent>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(900.0, 700.0),
            )),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let ctx = &ctx;
            let tr = crate::i18n::Language::English.tr();
            Panel::left("project_panel")
                .default_size(410.0)
                .show(root_ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        let gid = ui.make_persistent_id(("form_grp", "forms/f.cfrm", "common"));
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ctx, gid, true,
                        )
                        .show_header(ui, |ui| {
                            ui.label("Common (2)");
                        })
                        .body(|ui| {
                            for c in controls {
                                control_node(
                                    ui,
                                    "forms/f.cfrm",
                                    Path::new("/tmp/f.cfrm"),
                                    c,
                                    ElementStatus::Changed,
                                    &None,
                                    out,
                                    &tr,
                                );
                            }
                        });
                    });
                });
        })
        .textures_delta
        .clear();
    }

    #[test]
    fn arrow_click_expands_inside_panel_scroll_and_category() {
        let label = Control::new("Label-1", ControlType::Label, 10, 10);
        let mut button = Control::new("Button-1", ControlType::Button, 10, 60);
        button
            .events
            .push(EventBinding::new("onClick", "BUTTON-1--ONCLICK"));
        let controls = vec![label, button];

        let ctx = egui::Context::default();
        let mut out = Vec::new();
        let arrow_id = egui::Id::new(("arrow_probe", "forms/f.cfrm", "Button-1"));
        let open_id = egui::Id::new(("open_probe", "forms/f.cfrm", "Button-1"));

        // Frame 1+2: settle the collapsing animation, read the arrow's rect.
        frame(&ctx, 0.00, vec![], &controls, &mut out);
        frame(&ctx, 0.40, vec![], &controls, &mut out);
        let arrow: egui::Rect = ctx
            .data(|d| d.get_temp(arrow_id))
            .expect("arrow rect probe not set — control row did not render");
        let open0: bool = ctx.data(|d| d.get_temp(open_id)).unwrap_or(false);
        assert!(!open0, "should start collapsed");

        // Click the arrow centre: move + press, then release.
        let p = arrow.center();
        frame(
            &ctx,
            0.45,
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
            &controls,
            &mut out,
        );
        frame(
            &ctx,
            0.50,
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
            &controls,
            &mut out,
        );
        frame(&ctx, 0.55, vec![], &controls, &mut out);

        let open: bool = ctx.data(|d| d.get_temp(open_id)).unwrap_or(false);
        assert!(
            open,
            "clicking the arrow at {p:?} must expand Button-1's Events subtree \
             inside SidePanel/ScrollArea/CollapsingState"
        );
    }
}

#[cfg(test)]
mod external_crates_category_rows {
    use super::*;

    fn demo_project() -> CoboltProject {
        let mut proj = CoboltProject::new("Demo", "src/main.cbl");
        proj.crates.push(cobolt_compiler::ExternalCrate {
            name: "csv".into(),
            requirement: String::new(),
            version: "1.4.0".into(),
            features: vec![],
            url: "https://crates.io/crates/csv".into(),
            alias: None,
        });
        proj
    }

    /// One frame of the category inside the panel's real wrappers, with its
    /// collapsing state forced open so the rows render.
    fn frame(
        ctx: &egui::Context,
        at: f64,
        events_in: Vec<egui::Event>,
        panel: &mut ProjectPanel,
        proj: &CoboltProject,
        out: &mut Vec<ProjectPanelEvent>,
    ) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(900.0, 700.0),
            )),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let ctx = &ctx;
            let tr = crate::i18n::Language::English.tr();
            Panel::left("project_panel")
                .default_size(410.0)
                .show(root_ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| {
                        // `make_persistent_id` is pure, so this is the same id
                        // `show_category` derives — pre-store it open.
                        let id = ui
                            .make_persistent_id(("project_cat", tr.cat_external_crates));
                        egui::collapsing_header::CollapsingState::load_with_default_open(
                            ctx, id, true,
                        )
                        .store(ctx);
                        let cur = None;
                        panel.show_category(
                            ui,
                            Category::ExternalCrates,
                            proj,
                            &cur,
                            out,
                            &tr,
                        );
                    });
                });
        })
        .textures_delta
        .clear();
    }

    /// Spec 044 R2/R3 (AC2's tree half) — a registered pin renders as a
    /// `name version` row under External Crates, and clicking it asks for the
    /// dialog rather than any file operation.
    #[test]
    fn a_pin_renders_as_a_row_and_a_click_opens_the_dialog() {
        let ctx = egui::Context::default();
        let proj = demo_project();
        let mut panel = ProjectPanel::new();
        let mut out: Vec<ProjectPanelEvent> = Vec::new();

        frame(&ctx, 0.00, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 0.40, vec![], &mut panel, &proj, &mut out);
        let row: egui::Rect = ctx
            .data(|d| d.get_temp(egui::Id::new(("crate_row_probe", "csv"))))
            .expect("crate row probe not set — the csv 1.4.0 row did not render");

        let p = row.center();
        frame(
            &ctx,
            0.45,
            vec![
                egui::Event::PointerMoved(p),
                egui::Event::PointerButton {
                    pos: p,
                    button: egui::PointerButton::Primary,
                    pressed: true,
                    modifiers: egui::Modifiers::default(),
                },
            ],
            &mut panel,
            &proj,
            &mut out,
        );
        frame(
            &ctx,
            0.50,
            vec![egui::Event::PointerButton {
                pos: p,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
            &mut panel,
            &proj,
            &mut out,
        );

        assert!(
            out.iter()
                .any(|e| matches!(e, ProjectPanelEvent::OpenExternalCrates)),
            "clicking the crate row at {p:?} must ask for the External \
             Crates dialog ({} events seen)",
            out.len()
        );
        assert!(
            !out.iter().any(|e| matches!(
                e,
                ProjectPanelEvent::Open(_) | ProjectPanelEvent::Create(_)
            )),
            "a crate row must never route to file events"
        );
    }
}

#[cfg(test)]
mod walkthrough_anchor_tests {
    use super::*;
    use crate::panels::walkthrough::{Anchor, Step};

    fn demo() -> CoboltProject {
        CoboltProject::new("Demo", "src/main.cbl")
    }

    /// Render the real panel for one frame and return what it published.
    fn frame(ctx: &egui::Context, panel: &mut ProjectPanel, proj: Option<&CoboltProject>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::pos2(0.0, 0.0),
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let tr = crate::i18n::Language::English.tr();
            let _ = panel.show(root_ui, proj, &tr);
        })
        .textures_delta
        .clear();
    }

    /// Every tree step of the tour must find a rect the frame actually painted.
    ///
    /// Asserted against the panel's own published anchors rather than against
    /// expected coordinates: the point is that the rect the spotlight will light
    /// is the rect the tree drew, and a hard-coded number could agree with
    /// neither.
    #[test]
    fn every_tree_step_finds_the_row_the_tree_painted() {
        let ctx = egui::Context::default();
        let mut panel = ProjectPanel::default();
        let proj = demo();
        // Two passes: egui needs one to lay out before the rects settle.
        frame(&ctx, &mut panel, Some(&proj));
        frame(&ctx, &mut panel, Some(&proj));

        let a = panel.walkthrough_anchors();
        assert!(a.root.is_some(), "the root node published no rect");
        assert!(a.viewport.is_some(), "the tree published no viewport");

        for step in Step::ORDER {
            match step.anchor() {
                Anchor::OutputPanel => {} // not this panel's to publish
                Anchor::ProjectRoot => assert!(a.root.is_some()),
                Anchor::Category(c) => {
                    let hit = a.categories.iter().find(|(k, _)| *k == c);
                    let (_, r) = hit.unwrap_or_else(|| {
                        panic!("{step:?} points at {c:?}, which the tree never published")
                    });
                    assert!(
                        r.width() > 0.0 && r.height() > 0.0,
                        "{c:?} published an empty rect"
                    );
                    assert!(
                        r.width() > 40.0,
                        "{c:?} published {r:?} — too narrow to be the full header row, \
                         which is what `inner` rather than `response` would give"
                    );
                }
            }
        }
    }

    /// The rects must not outlive the frame that drew them.
    #[test]
    fn anchors_are_cleared_when_the_tree_stops_drawing_them() {
        let ctx = egui::Context::default();
        let mut panel = ProjectPanel::default();
        let proj = demo();
        frame(&ctx, &mut panel, Some(&proj));
        frame(&ctx, &mut panel, Some(&proj));
        assert!(!panel.walkthrough_anchors().categories.is_empty());

        // No project — tree mode draws no categories at all.
        frame(&ctx, &mut panel, None);
        let a = panel.walkthrough_anchors();
        assert!(
            a.root.is_none() && a.categories.is_empty(),
            "a rect survived the frame that painted it: {a:?}"
        );
    }

    /// The scroll keys are stable and never built from a localized label.
    #[test]
    fn reveal_keys_do_not_depend_on_the_ui_language() {
        let a = walkthrough_scroll_key(Anchor::Category(Category::Documentation));
        assert_eq!(a, "wt:cat:Knowledge Base");
        assert_eq!(walkthrough_scroll_key(Anchor::ProjectRoot), "wt:root");
        // And they cannot collide with the selection namespace.
        assert!(!a.starts_with("project:"));
    }
}

#[cfg(test)]
mod compiler_requests_tests {
    use super::*;

    /// AC6b: two reports → both, newest first; a non-`.md` file ignored; no
    /// report (or no folder) → no rows, so no node.
    #[test]
    fn compiler_requests_newest_first_and_absent_when_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("docs/compiler-requests");
        assert!(compiler_requests_in(&dir).is_empty(), "no folder → no node");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(compiler_requests_in(&dir).is_empty(), "empty folder → no node");
        std::fs::write(dir.join("2026-09-30-drag-and-drop.md"), "# a\n").unwrap();
        std::fs::write(dir.join("2026-10-01-selection-start.md"), "# b\n").unwrap();
        std::fs::write(dir.join("notes.txt"), "not a report").unwrap();
        let rows: Vec<String> = compiler_requests_in(&dir)
            .iter()
            .map(|p| p.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        assert_eq!(rows, vec!["2026-10-01-selection-start.md", "2026-09-30-drag-and-drop.md"]);

        // The panel reads the folder through its mtime cache.
        let mut panel = ProjectPanel { root: Some(tmp.path().to_path_buf()), ..Default::default() };
        assert_eq!(panel.compiler_request_rows().len(), 2);
        println!("compiler requests: {} reports listed newest first {rows:?}; 1 non-.md ignored; empty → no node", rows.len());
    }
}

#[cfg(test)]
mod sql_connections_category_rows {
    use super::*;

    fn frame(ctx: &egui::Context, at: f64, events_in: Vec<egui::Event>, panel: &mut ProjectPanel, proj: &CoboltProject, out: &mut Vec<ProjectPanelEvent>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 700.0))),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let tr = crate::i18n::Language::English.tr();
            Panel::left("project_panel").default_size(410.0).show(root_ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    let id = ui.make_persistent_id(("project_cat", tr.cat_sql_connections));
                    egui::collapsing_header::CollapsingState::load_with_default_open(&ctx, id, true).store(&ctx);
                    let cur = None;
                    panel.show_category(ui, Category::SqlConnections, proj, &cur, out, &tr);
                });
            });
        })
        .textures_delta
        .clear();
    }

    fn click(ctx: &egui::Context, at: f64, p: egui::Pos2, panel: &mut ProjectPanel, proj: &CoboltProject, out: &mut Vec<ProjectPanelEvent>) {
        let button = |pressed| egui::Event::PointerButton {
            pos: p,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        frame(ctx, at, vec![egui::Event::PointerMoved(p), button(true)], panel, proj, out);
        frame(ctx, at + 0.05, vec![button(false)], panel, proj, out);
    }

    /// Spec 087 R33 — the item comes right after Indexed Files, lists the
    /// project's SQL connections with the default marked, a row opens that
    /// connection's editor, and the `[+]` asks for a new one.
    #[test]
    fn sql_connections_category_rows() {
        let pos = Category::TOP.iter().position(|c| *c == Category::SqlConnections).unwrap();
        assert_eq!(Category::TOP[pos - 1], Category::IndexedFiles);

        let mut proj = CoboltProject::new("Demo", "src/main.cbl");
        let mut sales = cobolt_forms::connections::SqlConnection::new("SALES");
        sales.default = true;
        proj.sql_connections.push(sales);
        proj.sql_connections.push(cobolt_forms::connections::SqlConnection::new("ARCHIVE"));
        let ctx = egui::Context::default();
        let mut panel = ProjectPanel::new();
        let mut out = Vec::new();
        frame(&ctx, 0.0, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 0.4, vec![], &mut panel, &proj, &mut out);
        let tr = crate::i18n::Language::English.tr();
        let text = |n: &str| -> String { ctx.data(|d| d.get_temp(egui::Id::new(("sql_row_text", n)))).unwrap_or_default() };
        assert_eq!(text("SALES"), format!("SALES {}", tr.sqlc_default_mark), "the default is marked");
        assert_eq!(text("ARCHIVE"), "ARCHIVE");

        let row: egui::Rect = ctx.data(|d| d.get_temp(egui::Id::new(("sql_row_probe", "ARCHIVE")))).expect("the ARCHIVE row rendered");
        click(&ctx, 0.5, row.center(), &mut panel, &proj, &mut out);
        assert!(out.iter().any(|e| matches!(e, ProjectPanelEvent::OpenSqlConnection(n) if n == "ARCHIVE")), "a row opens its editor");

        let plus: egui::Rect = ctx.data(|d| d.get_temp(egui::Id::new("sql_plus_probe"))).expect("the [+] rendered");
        click(&ctx, 0.8, plus.center(), &mut panel, &proj, &mut out);
        assert!(out.iter().any(|e| matches!(e, ProjectPanelEvent::NewSqlConnection)), "the [+] asks for a new one");
    }
}

#[cfg(test)]
mod insights_category_rows {
    use super::*;
    use cobolt_insight::state::{Actor, StateFile};

    const EXAMPLE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerInsights");

    fn frame(ctx: &egui::Context, at: f64, events_in: Vec<egui::Event>, panel: &mut ProjectPanel, proj: &CoboltProject, out: &mut Vec<ProjectPanelEvent>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 900.0))),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let tr = crate::i18n::Language::English.tr();
            Panel::left("project_panel").default_size(500.0).show(root_ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    let id = ui.make_persistent_id(("project_cat", tr.cat_insights));
                    egui::collapsing_header::CollapsingState::load_with_default_open(&ctx, id, true).store(&ctx);
                    panel.show_category(ui, Category::Insights, proj, &None, out, &tr);
                });
            });
        })
        .textures_delta
        .clear();
    }

    fn text(ctx: &egui::Context, rel: &str) -> Option<String> {
        ctx.data(|d| d.get_temp(egui::Id::new(("insight_row_text", rel))))
    }

    /// Spec 118 R11 (T18) — the category lists the reference tables with their rows and key, and the flows with their
    /// steps and problems (a file that cannot be read says so); the rows are read again when a flow's file changes.
    #[test]
    fn the_category_lists_reference_tables_and_flows() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        std::fs::write(root.join("Demo.project.toml"), "[project]\nname = \"Demo\"\nversion = \"1.0.0\"\nstructure = 1\nmain = \"\"\n\n[files]\nsources = []\n").unwrap();
        let pr = cobolt_project_tools::ProjectRoot::open(root).unwrap();
        let mut host = cobolt_project_tools::HeadlessHost::new(root, "test");
        let table = cobolt_project_tools::insight_reference::NewTable {
            name: "suppliers".into(),
            csv: b"code,rating\nA1,5\nB2,3\nC3,4\n".to_vec(),
            key: vec!["code".into()],
            source: Some("Purchasing".into()),
            ..Default::default()
        };
        cobolt_project_tools::insight_reference::add(&mut host, &pr, &table).unwrap();
        cobolt_project_tools::insight_flow::create(&mut host, &pr, "clean_sales", "Clean sales").unwrap();
        let gleif = cobolt_project_tools::insight_connector::preset("gleif").unwrap();
        cobolt_project_tools::insight_reference::add_connector(&mut host, &pr, gleif.text).unwrap();
        std::fs::write(root.join("insights/flows/broken.cflow"), "{ not a flow").unwrap();
        let mut proj = CoboltProject::new("Demo", "src/main.cbl");
        for rel in ["insights/reference/suppliers.cref", "insights/reference/suppliers.csv", "insights/reference/gleif.cconn", "insights/flows/clean_sales.cflow", "insights/flows/broken.cflow"] {
            proj.add_file(rel);
        }
        assert_eq!((proj.files.flows.len(), proj.files.references.len()), (2, 3));

        let ctx = egui::Context::default();
        let mut panel = ProjectPanel { root: Some(root.to_path_buf()), ..Default::default() };
        let mut out = Vec::new();
        frame(&ctx, 0.0, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 0.4, vec![], &mut panel, &proj, &mut out);
        assert_eq!(text(&ctx, "insights/reference/suppliers.cref").as_deref(), Some("suppliers 3 rows · key code"));
        assert_eq!(text(&ctx, "insights/reference/gleif.cconn").as_deref(), Some("gleif sends to GLEIF"), "spec 118 T22");
        assert_eq!(text(&ctx, "insights/reference/suppliers.csv"), None, "a table's CSV is not a row of its own");
        assert_eq!(text(&ctx, "insights/flows/clean_sales.cflow").as_deref(), Some("Clean sales 0 steps · 1 problems"), "a blank flow has no Output yet");
        let tr = crate::i18n::Language::English.tr();
        assert_eq!(text(&ctx, "insights/flows/broken.cflow"), Some(format!("broken {}", tr.ins_unreadable)));

        // A step added outside the tree (the Studio writes the file): the row says so once the file changed.
        let path = root.join("insights/flows/clean_sales.cflow");
        let mut flow: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        flow["nodes"] = serde_json::json!([{"id": "out", "kind": "output", "inputs": [], "fields": []}]);
        std::fs::write(&path, flow.to_string()).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1100));
        frame(&ctx, 1.6, vec![], &mut panel, &proj, &mut out);
        let row = text(&ctx, "insights/flows/clean_sales.cflow").unwrap();
        assert!(row.starts_with("Clean sales 1 steps · ") && row.ends_with(" problems"), "{row}");
        assert!(out.is_empty(), "drawing asks for nothing");
    }

    /// Spec 117 §3.1 (T27) — the category lists the data sources with their
    /// kind, the models with their counts and the insights with their state
    /// and live version; Removed rows only with *Show removed*.
    #[test]
    fn the_category_lists_sources_models_and_insights_with_their_state() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let copy = |rel: &str| {
            let to = root.join(rel);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(Path::new(EXAMPLE).join(rel), &to).unwrap();
        };
        let mut proj = CoboltProject::new("Demo", "src/main.cbl");
        for rel in ["insights/datasources/LEDGER.cdsrc", "insights/datasources/CUSTMAST.cdsrc", "insights/models/sales.csem", "insights/sales-performance-2026/insight.cins"] {
            copy(rel);
            proj.add_file(rel);
        }
        assert_eq!(proj.files.datasources.len(), 2, "a data source goes to its own list, not Assets");
        assert!(proj.files.assets.is_empty());
        // A second insight, published once, then archived and removed.
        let old = "insights/q3-board-pack/insight.cins";
        std::fs::create_dir_all(root.join("insights/q3-board-pack")).unwrap();
        let draft = std::fs::read_to_string(root.join("insights/sales-performance-2026/insight.cins")).unwrap();
        std::fs::write(root.join(old), draft.replacen("sales-performance-2026", "q3-board-pack", 1).replacen("Sales performance 2026", "Q3 board pack", 1)).unwrap();
        proj.add_file(old);
        let a = Actor { who: "ana", when: "2026-12-10T10:00:00Z" };
        let s = StateFile::create("q3-board-pack", &a).publish(&a, None).unwrap().archive(&a, None).unwrap().remove(&a, None).unwrap();
        std::fs::write(root.join("insights/q3-board-pack/state.toml"), s.to_toml()).unwrap();
        let s = StateFile::create("sales-performance-2026", &a).publish(&a, None).unwrap();
        std::fs::write(root.join("insights/sales-performance-2026/state.toml"), s.to_toml()).unwrap();

        let ctx = egui::Context::default();
        let mut panel = ProjectPanel { root: Some(root.to_path_buf()), ..Default::default() };
        let mut out = Vec::new();
        frame(&ctx, 0.0, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 0.4, vec![], &mut panel, &proj, &mut out);
        assert_eq!(text(&ctx, "insights/datasources/LEDGER.cdsrc").as_deref(), Some("LEDGER SQL"));
        assert_eq!(text(&ctx, "insights/datasources/CUSTMAST.cdsrc").as_deref(), Some("CUSTMAST Indexed"));
        assert_eq!(text(&ctx, "insights/models/sales.csem").as_deref(), Some("sales 3 sources · 10 fields"));
        assert_eq!(text(&ctx, "insights/sales-performance-2026/insight.cins").as_deref(), Some("Sales performance 2026 ● Published · live v1"));
        assert_eq!(text(&ctx, old), None, "a Removed insight is hidden");

        panel.show_removed_insights = true;
        frame(&ctx, 0.8, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 1.2, vec![], &mut panel, &proj, &mut out);
        assert_eq!(text(&ctx, old).as_deref(), Some("Q3 board pack ✕ Removed · last live v1"));
    }

    /// Spec 117 M15 — the Insights group's [+] lists its two commands, and each asks for its own.
    #[test]
    fn the_plus_of_the_insights_group_offers_new_and_import() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = CoboltProject::new("Demo", "src/main.cbl");
        let tr = crate::i18n::Language::English.tr();
        for (command, import) in [(tr.ins_cmd_new_insight, false), ("Import Insight…", true)] {
            let ctx = egui::Context::default();
            let mut panel = ProjectPanel { root: Some(tmp.path().to_path_buf()), ..Default::default() };
            let mut out = Vec::new();
            let mut at = 0.0;
            let mut step = |events: Vec<egui::Event>, out: &mut Vec<ProjectPanelEvent>| {
                at += 0.4;
                frame(&ctx, at, events, &mut panel, &proj, out);
            };
            let mut click = |probe: egui::Id, out: &mut Vec<ProjectPanelEvent>| {
                step(vec![], out);
                step(vec![], out);
                let pos = ctx.data(|d| d.get_temp::<egui::Rect>(probe)).unwrap_or_else(|| panic!("not shown: {command}")).center();
                let button = |pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
                step(vec![egui::Event::PointerMoved(pos)], out);
                step(vec![button(true)], out);
                step(vec![button(false)], out);
            };
            click(egui::Id::new(("insight_plus_probe", "insights".to_string())), &mut out);
            assert!(out.is_empty(), "the [+] opens the list");
            click(egui::Id::new(("insight_add_probe", command.to_string())), &mut out);
            assert_eq!(out.len(), 1, "{command}");
            assert_eq!(matches!(out[0], ProjectPanelEvent::ImportInsight), import);
            assert_eq!(matches!(out[0], ProjectPanelEvent::NewInsight), !import);
        }
    }

    /// A project with no insights shows the category, its three groups empty.
    #[test]
    fn a_project_with_no_insights_shows_the_category_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let proj = CoboltProject::new("Demo", "src/main.cbl");
        for kind in [cobolt_compiler::ProjectKind::Desktop, cobolt_compiler::ProjectKind::Web, cobolt_compiler::ProjectKind::Mobile] {
            let top = Category::top_for(kind);
            let at = top.iter().position(|c| *c == Category::Insights).expect("in every kind");
            assert_eq!((top[at - 1], top[at + 1]), (Category::CommonCode, Category::Generated), "{kind:?}");
        }
        let ctx = egui::Context::default();
        let mut panel = ProjectPanel { root: Some(tmp.path().to_path_buf()), ..Default::default() };
        let mut out = Vec::new();
        frame(&ctx, 0.0, vec![], &mut panel, &proj, &mut out);
        frame(&ctx, 0.4, vec![], &mut panel, &proj, &mut out);
        let rows = panel.insights.as_ref().map(|c| &c.rows).unwrap();
        assert!(rows.sources.is_empty() && rows.models.is_empty() && rows.insights.is_empty());
        assert!(out.is_empty());
    }
}

/// Spec 046 R3 — Paste Form on the Forms item and on every folder of forms.
///
/// The menu on the category was hung on a widget that only senses the pointer's
/// presence, so a right-click on **Forms** never opened it, and a folder of forms
/// had no Paste at all (operator, 2026-10-12: "no paste option — neither in the
/// context menu nor as an icon beside the folder's name"). Both now have the
/// menu entry *and* an icon beside the name.
#[cfg(test)]
mod form_paste_tests {
    use super::*;

    fn frame(ctx: &egui::Context, at: f64, events_in: Vec<egui::Event>, panel: &mut ProjectPanel, proj: &CoboltProject, out: &mut Vec<ProjectPanelEvent>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 700.0))),
            time: Some(at),
            events: events_in,
            ..Default::default()
        };
        ctx.run_ui(input, |root_ui| {
            let ctx = root_ui.ctx().clone();
            let tr = crate::i18n::Language::English.tr();
            Panel::left("project_panel").default_size(410.0).show(root_ui, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    let id = ui.make_persistent_id(("project_cat", tr.panel_forms));
                    egui::collapsing_header::CollapsingState::load_with_default_open(&ctx, id, true).store(&ctx);
                    let cur = None;
                    panel.show_category(ui, Category::Forms, proj, &cur, out, &tr);
                });
            });
        })
        .textures_delta
        .clear();
    }

    fn button(p: egui::Pos2, which: egui::PointerButton, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos: p, button: which, pressed, modifiers: egui::Modifiers::default() }
    }

    struct Tree {
        ctx: egui::Context,
        panel: ProjectPanel,
        proj: CoboltProject,
        out: Vec<ProjectPanelEvent>,
        t: f64,
    }

    impl Tree {
        fn new() -> Self {
            let mut proj = CoboltProject::new("Demo", "src/main.cbl");
            proj.add_file_to("forms/login.cfrm", Category::Forms);
            proj.add_file_to("forms/customers/order.cfrm", Category::Forms);
            let mut tree = Tree { ctx: egui::Context::default(), panel: ProjectPanel::new(), proj, out: Vec::new(), t: 0.0 };
            tree.frame(vec![]);
            tree.frame(vec![]);
            tree
        }
        fn frame(&mut self, events: Vec<egui::Event>) {
            self.t += 0.1;
            frame(&self.ctx, self.t, events, &mut self.panel, &self.proj, &mut self.out);
        }
        fn rect(&self, key: impl std::hash::Hash + std::fmt::Debug + Clone + Send + Sync + 'static) -> egui::Rect {
            self.ctx.data(|d| d.get_temp(egui::Id::new(key.clone()))).unwrap_or_else(|| panic!("{key:?} was not drawn"))
        }
        fn click(&mut self, p: egui::Pos2, which: egui::PointerButton) {
            self.frame(vec![egui::Event::PointerMoved(p), button(p, which, true)]);
            self.frame(vec![button(p, which, false)]);
        }
        /// Right-click `label`, then press the Paste Form entry the menu shows.
        fn paste_from_menu(&mut self, label: egui::Rect, entry: impl std::hash::Hash + std::fmt::Debug + Clone + Send + Sync + 'static) {
            self.click(label.center(), egui::PointerButton::Secondary);
            self.frame(vec![]);
            let paste = self.rect(entry);
            self.click(paste.center(), egui::PointerButton::Primary);
        }
        fn pasted(&self) -> Vec<String> {
            self.out
                .iter()
                .filter_map(|e| match e {
                    ProjectPanelEvent::PasteForm { dir_rel } => Some(dir_rel.to_string_lossy().into_owned()),
                    _ => None,
                })
                .collect()
        }
    }

    #[test]
    fn right_click_on_forms_offers_paste_form() {
        let mut tree = Tree::new();
        let label = tree.rect(("cat_label_probe", "forms"));
        tree.paste_from_menu(label, "paste_menu_probe");
        assert_eq!(tree.pasted(), ["forms"], "the Forms item pastes into the forms folder");
    }

    #[test]
    fn right_click_on_a_folder_of_forms_offers_paste_form_into_it() {
        let mut tree = Tree::new();
        let label = tree.rect(("folder_label_probe", "forms/customers"));
        tree.paste_from_menu(label, ("paste_menu_probe", "forms/customers"));
        assert_eq!(tree.pasted(), ["forms/customers"], "the folder pastes into itself");
    }

    #[test]
    fn the_forms_item_and_each_folder_have_a_paste_icon_beside_the_name() {
        let mut tree = Tree::new();
        let category = tree.rect("paste_icon_probe");
        tree.click(category.center(), egui::PointerButton::Primary);
        let folder = tree.rect(("paste_icon_probe", "forms/customers"));
        tree.click(folder.center(), egui::PointerButton::Primary);
        assert_eq!(tree.pasted(), ["forms", "forms/customers"]);
        println!("\n  Paste Form -- menu on the Forms item and on a folder of forms, and an icon beside each name: pastes into forms, forms/customers\n");
    }
}
