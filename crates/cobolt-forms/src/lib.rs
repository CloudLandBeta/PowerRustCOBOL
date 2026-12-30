// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Form and control data model for the Cobolt IDE.
//!
//! A `Form` is the Cobolt equivalent of a PowerCOBOL `.pco` file — a
//! structured description of a visual screen together with its controls and
//! event bindings.  Forms are serialised to/from XML with a `.cfrm` extension.
//!
//! # Example `.cfrm` file
//!
//! ```xml
//! <Form name="MAIN-FORM" title="My App" width="800" height="600">
//!   <Control id="BTN-OK" type="Button" x="10" y="10" w="80" h="30">
//!     <Property name="Caption">OK</Property>
//!     <Event name="onClick" paragraph="BTN-OK-CLICK"/>
//!   </Control>
//! </Form>
//! ```

/// WASM-004 T34 — where a control's accessible name comes from, the same answer on the desktop and in a browser.
pub mod accessible;
pub mod assets;
pub mod aws_catalog;
#[cfg(feature = "render")]
pub mod canvas_input;
pub mod frame_clock;
pub mod gamepad;
pub mod caption;
pub mod chart;
pub mod code_site;
pub mod containers;
pub mod datagrid;
pub mod dropzone;
pub mod layout_script;
pub mod sequence;
/// WASM-016 — the form description the browser player draws from: versioned JSON, no code (R3, R4).
pub mod description;
pub mod diagnostics;
/// What a form shows when a handler fails and nothing catches it: the words of both engines (DESKTOP-WASM-001 R27).
pub mod exceptions;
pub mod icons;
pub mod items_file;
pub mod menu;
pub mod connections;
/// Spec 056 — responsive layout: one pure solver shared by every surface.
pub mod layout;
// A ComboBox's or ListBox's `SelectedIndex` and `Value` kept in step, in every host.
pub mod list_selection;
pub mod model;
// The numeric-edited PICTURE engine. It lives here, not in `cobolt-runtime`,
// because a TextBox carrying a `Picture` has to show the *same* edited text the
// interpreter would produce for that item — and `cobolt-runtime` depends on
// this crate, so the shared code can only sit on this side of the edge.
// `cobolt-runtime` re-exports it as `crate::numedit`, so its call sites are
// unchanged and there is exactly one implementation.
pub mod numedit;
/// The `Non-Visuals` tab's grid (spec 091 R49–R52): the cell of every non-visual
/// control, derived from its type and name. Not behind `render` — the designer
/// lays the cards out from it, and a test reads it without a painter.
pub mod nv_grid;
pub mod picture;
pub mod fieldtext;
pub mod shadow;
pub use cobolt_insight::textmetrics;
// Spec 106 — DATAGRID-ROW-CONTENT: a row of a DataGrid as onRowButtonClick receives it.
pub mod row_content;
/// The Snackbar's pure parts (spec 055) — size classes, category defaults,
/// `Buttons` parsing, content layout and stack geometry. Deliberately NOT behind
/// `render`, for the reason `splitter` is not: the host and the runtime read
/// this arithmetic, and a second copy behind a feature gate would be free to
/// disagree with it. The notification's LIFETIME lives in `cobolt-form-host` —
/// there is no clock in here.
pub mod snackbar;
// Spec 079 — the modern look for new forms, readable text across theme
// switches, and forms to start from.
pub mod style;
pub mod templates;
pub mod theme;
pub mod theme_pack;
/// The Hyperlink control's link policy (WASM-006): one check for every writer and every host.
pub mod hyperlink;
/// The Authentication control's vocabulary (WASM-009): events, seeds, texts, methods.
pub mod authentication;
pub mod graphics_controls;
/// The Authentication control's default texts in six languages (WASM-009 D12).
pub mod auth_texts;
/// WASM-004's class of every control for the web — the one table the toolbox and the player read.
pub mod web_class;
pub mod xml;
/// The Viewer's pure parts (spec 058) — format resolution, plain-text
/// page-break indexing and on-demand page decoding. Deliberately NOT behind
/// `render`, for the reason `snackbar` and `splitter` are not: this reads
/// and seeks real files via plain `std::fs`, none of it `egui`. The live
/// thread/cache lives in `cobolt-form-host::viewer_session` instead.
pub mod viewer;
/// The Viewer's `insight:` sources (spec 117 §11.2, T38).
pub mod viewer_insight;
/// The CSS the Viewer's HTML subset honours: a cascade for styling, never
/// layout, and nothing fetched.
pub mod css;
/// Which properties a control's stylesheets override (WASM-007 R12).
pub mod css_edit;
pub mod css_effective;
pub mod css_overrides;
pub mod css_reverse;
/// The check of a web form's stylesheet (WASM-007 R5, R13, R16): diagnostics with lines, the safety
/// check the player runs, and the origins the Content-Security-Policy must allow. No egui.
pub mod stylesheet_lint;
/// The web themes (WASM-007 Q5): one stylesheet each, and a new form's stylesheet made from one. No egui.
pub mod web_themes;
/// A flowchart's connectors made orthogonal, meeting each shape at a side's middle.
#[cfg(feature = "mermaid")]
pub mod mermaid_route;
/// The Viewer written out as a PDF — `SaveAsPdf`.
#[cfg(feature = "pdf")]
pub mod viewer_pdf;
/// An insight's paper report page written out as a PDF (spec 117 T78).
#[cfg(feature = "pdf")]
pub mod insight_paper;

pub use model::{
    parse_map_markers, serialize_map_markers, ApprovedBindingTargetKind, BindingChartKind,
    BindingDataType, BindingField, BindingMode, BindingSourceDescriptor, BindingSourceKind,
    BindingSourceMetadata, BindingTargetDescriptor, BindingTargetPath, BindingUpdateMetadata,
    BindingOrderBy, BindingValidationSnapshot, Control, ControlType, DataBindingDef, DataGridAdvanced,
    DataGridColumn, DataGridFilter, EventBinding, FieldMapping, Form, GlassStyle, GuardianFinding,
    GuardianSeverity, Layer, LayerError, MapMarkerField, MapMarkerRecord, MappingCompatibility,
    PropValue, Rect,
    DATAGRID_ADVANCED_PROP, DATA_BINDING_SCHEMA_VERSION,
};
pub use code_site::{code_sites, resolve_display_path, site_text, CodeSite, StructureSection};
pub use xml::{form_to_string, load_form, load_form_from_str, save_form, FormError};

#[cfg(feature = "render")]
pub mod anim;

#[cfg(feature = "render")]
pub mod paint;
#[cfg(feature = "render")]
mod viewer_sketch;

// A TabControl's tab strip: where each tab sits, and how a strip with more tabs than room scrolls. Laid out ONCE, here,
// for the painter, the engine, the focus ring and the designer.
#[cfg(feature = "render")]
pub mod tabstrip;

/// Spec 096 — `RotateX` / `RotateY` / `PerspectiveDistance`: the projection of a
/// display control, applied to what it has just painted.
#[cfg(feature = "render")]
pub mod perspective;

// What a form theme IS (spec 050): an implementation the painters ask, not an
// identity they test against. Registering a theme touches no painter, and a
// theme that owns the whole look says so instead of every painter guessing.
#[cfg(feature = "render")]
pub mod surface_theme;

// The drawn ids of a repeating group's cards and members: built by the renderer, taken apart by
// the runtime (spec 024 T1), so it is not behind `render`.
pub mod instance_id;

#[cfg(feature = "render")]
pub mod render;

// Pixels without a GPU: egui's tessellated output filled in software, for a
// coding agent's render_form / run_form (spec 084 T14).
#[cfg(feature = "render")]
pub mod raster;

// A picture of a form as Run Form draws it (spec 084 T15).
#[cfg(feature = "render")]
pub mod snapshot;

#[cfg(feature = "render")]
pub mod fonts;

/// What the Viewer painted, written as a PDF (`SaveAsPdf`).
#[cfg(feature = "render")]
pub mod pdf_paint;

// The ONE sidebar renderer (spec 049). Designer canvas, preview, Run Form and
// the shell MenuPane all draw through it, so the rail cannot look different
// depending on which surface you are looking at.
#[cfg(feature = "render")]
pub mod sidebar;

// The ONE breadcrumb renderer (spec 049) — the sidebar's sibling, and shared
// for the same reason: the strip lives in the running shell, but the designer
// and the preview have to show it too, and the IDE takes no runtime dependency
// on the form host.
#[cfg(feature = "render")]
pub mod breadcrumb;

// What a ToolBar is made of: groups of buttons, each with its own frame, and an
// action per button. Model only — no egui — so the designer's editor, the
// renderer and the running host all read one definition.
pub mod toolbar;

// The ONE toolbar renderer — the sidebar's and breadcrumb's sibling, shared for
// the same reason: a bar that looks different on the canvas than it does running
// is a bar you cannot design against.
#[cfg(feature = "render")]
pub mod toolbar_paint;

/// The TREE itself — parsing `Items` into nodes, and walking them. Deliberately
/// NOT behind `render`: the interpreter answers a handler's `NodeParent` while
/// knowing nothing about egui, and it must read the same tree the canvas draws
/// rather than a second parser that would drift from it.
pub mod treenodes;

/// The TreeView's layout and paint, shared by the canvas and the running form
/// for the same reason the toolbar's is: a tree that looks different where you
/// design it is a tree you cannot design against.
#[cfg(feature = "render")]
pub mod treeview;

/// The Splitter's geometry — where its two panes, its division line and its
/// grip sit — plus the paint the canvas and the running form share. The
/// geometry is not gated: the model pins the pane Panels from it, and the model
/// builds without `render`.
pub mod splitter;
/// The operating system's text-size setting (spec 056 R68).
pub mod text_scale;

// Carrying out a toolbar button's PLATFORM action: printing, sharing, the
// clipboard, a window capture, another process. Beside `toolbar_paint` for the
// same reason — every surface that DRAWS a toolbar must also be able to PRESS
// one, so the running host and the designer's Preview share this.
#[cfg(feature = "render")]
pub mod toolbar_actions;

// Window entrance/exit effects (spec 038). Needs egui types only, so it is
// gated with the other render modules.
#[cfg(feature = "render")]
pub mod window_fx;

// Hand-rolled OpenStreetMap tile rendering for the Maps control (spec 039).
// Route/region geometry: polyline decoding, point parsing, triangulation.
// Pure math with no egui in it, so it builds and is tested without `render`.
pub mod map_geometry;

#[cfg(feature = "render")]
pub mod map_tiles;

// A Viewer `Source` that is a URL: fetched to a local file, then opened by the
// ordinary path pipeline. Gated with `render` because it rides the same HTTP
// client (and therefore the same TLS backend) the map tiles do.
#[cfg(feature = "render")]
pub mod viewer_remote;
