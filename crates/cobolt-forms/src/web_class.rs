// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The classification of every control for the web** (WASM-004 §2, R2) — one table.
//!
//! | Class | Meaning |
//! |---|---|
//! | **A** | becomes ordinary HTML/CSS, behaviour from the model |
//! | **B** | drawn by the desktop painter today; here an SVG, an `<img>` or a `<canvas>` inside its own element |
//! | **C** | works through the backend (WASM-005): disk, database, network, a secret |
//! | **D** | needs the local machine; not available |
//! | **E** | a client object that runs in the player with no backend |
//!
//! A control has one primary class; where some operations differ the note says which. A test
//! fails when [`ControlType::ALL`] and this table disagree (WASM-004 AC1), so a control added to
//! the model is classified or the build is red.
//!
//! The graphics controls of the series — **Canvas2D**, **Canvas3D** and the five E objects — are model
//! types since WASM-018 T14; [`player_kind_of`] maps them to a [`PlayerKind`], and still recognises a
//! `ControlType::Custom` that holds one of those names (a form saved by an older reader).
//!
//! It lives in this crate (WASM-001 T14, plan D-T14a) because the IDE's toolbox, the browser
//! player and the later Check must read *one* table, and `cobolt-forms` is the only crate all of
//! them depend on. Not behind a feature: the player uses this crate with `default-features = false`.

use crate::model::ControlType;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Class {
    A,
    B,
    C,
    D,
    E,
}

/// One row of the table.
#[derive(Debug, Clone, Copy)]
pub struct Row {
    pub control: &'static str,
    pub class: Class,
    /// What it becomes in the browser.
    pub becomes: &'static str,
    /// Operations that take another class than the primary one.
    pub note: &'static str,
}

const fn r(control: &'static str, class: Class, becomes: &'static str, note: &'static str) -> Row {
    Row { control, class, becomes, note }
}

use Class::*;

/// The table: every `ControlType::ALL` entry, once.
pub const TABLE: &[Row] = &[
    r("Button", A, "<button>", ""),
    r("TextBox", A, "<input> / <textarea>", ""),
    r("Label", A, "<span>", ""),
    r("Hyperlink", A, "<a href>", "WASM-006: navigation by the browser; a bound onClick/onBeforeNavigate navigates from script"),
    r("CheckBox", A, "<input type=checkbox> in a <label>", ""),
    r("RadioButton", A, "<input type=radio> in a <label>", ""),
    r("ListBox", A, "<ul role=listbox>", ""),
    r("ComboBox", A, "<select>", ""),
    r("GroupBox", A, "<fieldset>", ""),
    r("Panel", A, "<div>", ""),
    r("TabControl", A, "tablist + panels (ARIA tabs)", ""),
    r("DataGrid", C, "<table> with virtualised rows", "A for in-memory Rows; C for IndexedFile and SQL bindings"),
    r("PictureBox", A, "<img> / <div> with background", ""),
    r("Animator", B, "<img> (the browser plays GIF/WebP/APNG)", "the control's richer API is carried by commands"),
    r("ProgressBar", A, "<progress>", ""),
    r("MenuBar", A, "role=menubar", ""),
    r("SideMenu", A, "<nav> rail with a ContentPane", ""),
    r("ToolBar", A, "role=toolbar", "D for the actions that start a program"),
    r("StatusBar", A, "<footer role=status>", ""),
    r("Line", A, "<div> border / inline SVG line", ""),
    r("DateTimePicker", A, "<input type=text> + calendar <dialog> (a date alone) / <input type=time|datetime-local>", ""),
    r("NumericUpDown", A, "<input type=number>", ""),
    r("TreeView", A, "<ul role=tree>", ""),
    r("Splitter", A, "two panes and a drag handle", ""),
    r("Timer", A, "no element; a timer in the player", ""),
    r("Shape", A, "inline SVG", ""),
    r("AgentObject", C, "no element", "the model key stays on the backend"),
    r("RestClient", C, "no element", ""),
    r("SqlDatabase", C, "no element", ""),
    r("IndexedFile", C, "no element", ""),
    r("KnowledgeBase", C, "no element", ""),
    r("Slider", A, "<input type=range>", ""),
    r("BarChart", B, "inline SVG", ""),
    r("LineChart", B, "inline SVG", ""),
    r("PieChart", B, "inline SVG", ""),
    r("AreaChart", B, "inline SVG", ""),
    r("ScatterChart", B, "inline SVG", ""),
    r("DonutChart", B, "inline SVG", ""),
    r("RadarChart", B, "inline SVG", ""),
    r("Knob", B, "inline SVG", ""),
    r("Gauge", B, "inline SVG", ""),
    r("Switch", A, "<button role=switch>", ""),
    r("FileDropZone", C, "drop target and <input type=file>", "the player moves the bytes; the program never sees them (WASM-017 R13)"),
    r("Maps", B, "tile <img> grid", "C for geocode and directions"),
    r("WebSearch", C, "no element", ""),
    r("Snackbar", A, "a stack of role=status notifications", ""),
    r("Authentication", C, "a <form> of labelled fields, or one button to the provider's page", "WASM-009: the identity requests go to the backend's /auth/* routes; Web and Mobile projects only"),
    r("Viewer", B, "DOM nodes built from a parsed, allow-listed tree", "a document the user opens goes through an upload slot; Save As downloads; D for print and share"),
    r("AwsMcp", C, "no element", ""),
    r("AwsLambda", C, "no element", ""),
    r("AwsKnowledgeBase", C, "no element", ""),
    r("AwsAgentCore", C, "no element", ""),
    r("AwsAgentMemory", C, "no element", ""),
    r("AwsS3Tables", C, "no element", ""),
    r("AwsGlue", C, "no element", ""),
    r("AwsDynamoDB", C, "no element", ""),
    r("AwsS3", C, "no element", ""),
    r("AwsS3Vectors", C, "no element", ""),
    r("AwsRekognition", C, "no element", ""),
    r("AwsPolly", C, "no element", ""),
    r("AwsComprehend", C, "no element", ""),
    r("AwsTextract", C, "no element", ""),
    r("AwsEC2", C, "no element", ""),
    r("AwsCognito", C, "no element", "a desktop/backend control: the Authentication control replaces it in a browser"),
    r("Canvas2D", B, "<canvas> drawn by the player from the display list", "WASM-018"),
    r("Canvas3D", B, "<canvas> drawn by WebGPU/WebGL2 from the display list", "WASM-018"),
    r("ImageBuffer", E, "no element; pixels in the player", "WASM-018"),
    r("Plot", E, "no element; a display list for a canvas", "WASM-018"),
    r("Scene3D", E, "no element; a scene for a Canvas3D", "WASM-018"),
    r("Physics2D", E, "no element; a world stepped in the player", "WASM-018"),
    r("Physics3D", E, "no element; a world stepped in the player", "WASM-018"),
];

/// How faithfully the browser reproduces an appearance property (WASM-004 R6, WASM-007 R1).
/// The Properties panel hides a `NotOnWeb` row on a web or mobile form and marks an
/// `Approximate` one in its tooltip; the player's CSS declarations are keyed by these rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fidelity {
    Exact,
    Approximate,
    NotOnWeb,
}

/// One fidelity row: a model property and how the web draws it.
#[derive(Debug, Clone, Copy)]
pub struct PropertyFidelity {
    pub property: &'static str,
    pub fidelity: Fidelity,
    pub note: &'static str,
}

const fn f(property: &'static str, fidelity: Fidelity, note: &'static str) -> PropertyFidelity {
    PropertyFidelity { property, fidelity, note }
}

/// Every appearance property and how faithfully the web draws it. The player's `css.rs` holds
/// the CSS for each of these rows and no other (a test in the player fails otherwise).
pub const FIDELITY: &[PropertyFidelity] = {
    use Fidelity::{Approximate, Exact, NotOnWeb};
    &[
        f("BackgroundColor", Exact, ""),
        f("BackgroundGradientEnabled", Exact, ""),
        f("BackgroundGradientStartColor", Exact, ""),
        f("BackgroundGradientEndColor", Exact, ""),
        f("BackgroundGradientDirection", Exact, ""),
        f("ForegroundColor", Exact, ""),
        f("FontName", Exact, "a name the browser does not have falls back to the system font"),
        f("FontSize", Exact, "pixels"),
        f("Bold", Exact, ""),
        f("Italic", Exact, ""),
        f("Underline", Exact, ""),
        f("Strikethrough", Exact, ""),
        f("Tooltip", Exact, ""),
        f("Cursor", Exact, "Default|Hand|Text|Wait|Crosshair|No|SizeAll|SizeNS|SizeWE|None"),
        f("Padding", Exact, ""),
        f("PaddingLeft", Exact, ""),
        f("PaddingTop", Exact, ""),
        f("PaddingRight", Exact, ""),
        f("PaddingBottom", Exact, ""),
        f("Transparency", Exact, "fades the frame, never the content"),
        f("CornerRadius", Exact, "drawn corners of spec 057 (children clipped to the arc) are overflow: hidden on the container"),
        f("BorderStyle", Approximate, "Raised/Sunken/Inset/Outset become a two-tone border"),
        f("BorderColor", Exact, ""),
        f("BorderWidth", Exact, ""),
        f("ShadowEnabled", Approximate, "the neumorphic dual shadow is two box-shadows"),
        f("ShadowColor", Exact, ""),
        f("ShadowLightColor", Exact, ""),
        f("ShadowOpacity", Exact, "percent"),
        f("ShadowDirection", Exact, "eight directions"),
        f("ShadowDistance", Exact, "0-60"),
        f("ShadowBlur", Exact, ""),
        f("ShadowBlurStrength", Approximate, "-20..20"),
        f("TextAlignment", Exact, ""),
        f("VerticalAlignment", Exact, ""),
        f("WordWrap", Exact, ""),
        f("RotateX", Approximate, "the desktop's camera as a CSS 3D transform: the outline lands within 0.05 px, but the browser projects every pixel where the painter projects every vertex; the corner pins are not drawn"),
        f("RotateY", Approximate, "as RotateX"),
        f("PerspectiveDistance", Approximate, "as RotateX: the camera's distance, a scale() and a perspective()"),
        f("PerspectiveStrength", Approximate, "as RotateX: divides the perspective() distance"),
        f("BorderGradientEnabled", Exact, "charts only, as on the desktop: a gradient ring over a transparent border, rounded corners kept"),
        f("BorderGradientStartColor", Exact, "charts only"),
        f("BorderGradientEndColor", Exact, "charts only"),
        f("BorderGradientDirection", Exact, "charts only; eight directions"),
        f("CornerRadiusTopLeft", Exact, "Snackbar only; -1 takes CornerRadius"),
        f("CornerRadiusTopRight", Exact, "Snackbar only; -1 takes CornerRadius"),
        f("CornerRadiusBottomLeft", Exact, "Snackbar only; -1 takes CornerRadius"),
        f("CornerRadiusBottomRight", Exact, "Snackbar only; -1 takes CornerRadius"),
        f("BorderBlur", Approximate, "charts only: the desktop's ring stack summed per whole pixel and laid as box-shadow rings"),
        f("BorderTransparency", Exact, "charts only: fades the frame, never the face"),
        f("ZOrder", Exact, ""),
        f("Visible", Exact, ""),
        f("Enabled", Exact, ""),
        f("OsBlur", NotOnWeb, "the operating-system blur behind a window has no page equivalent; backdrop-filter is not applied by default"),
    ]
};

/// Whether a seeded property is an **appearance property** of WASM-007 R1 — the families the spec lists
/// (§1, "What exists today"): the universal look (background and its gradient, the ink, the font, the
/// tooltip and cursor, padding, transparency, the shadow, the perspective) and the per-type frame
/// (corner radius, including the Snackbar's four corners; border style, colour and width; the charts'
/// border gradient, blur and transparency). A type's own colours (`HeaderBackgroundColor`, `LinkColor`,
/// …) are what its view draws, not this table's.
pub fn is_appearance_property(name: &str) -> bool {
    const NAMES: &[&str] = &[
        "BackgroundColor", "ForegroundColor", "FontName", "FontSize", "Bold", "Italic", "Underline", "Strikethrough", "Tooltip",
        "Cursor", "Transparency", "BorderStyle", "BorderColor", "BorderWidth", "BorderBlur", "BorderTransparency", "RotateX",
        "RotateY", "PerspectiveDistance", "PerspectiveStrength",
    ];
    const FAMILIES: &[&str] = &["BackgroundGradient", "Padding", "Shadow", "CornerRadius", "BorderGradient"];
    NAMES.contains(&name) || FAMILIES.iter().any(|f| name.starts_with(f))
}

/// The fidelity row of a property (case-insensitive); `None` for a property not in [`FIDELITY`].
pub fn fidelity_of(property: &str) -> Option<&'static PropertyFidelity> {
    FIDELITY.iter().find(|r| r.property.eq_ignore_ascii_case(property))
}

/// One operation of a control that takes another class than the control's primary one
/// (WASM-004 R2), named as the code that a program writes names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Operation {
    /// A method, spelled as `cobolt_ast::methods::is_known_method` spells it.
    Method(&'static str),
    /// A ToolBar button's action, by `crate::toolbar::ToolbarAction::verb`.
    ToolbarVerb(&'static str),
    /// A use of a property (DataGrid's in-memory `Rows`).
    Property(&'static str),
}

impl Operation {
    pub fn name(self) -> &'static str {
        match self {
            Operation::Method(n) | Operation::ToolbarVerb(n) | Operation::Property(n) => n,
        }
    }
}

/// A per-operation exception, with the English alternative Check prints beside a class D use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exception {
    pub operation: Operation,
    pub class: Class,
    pub alternative: &'static str,
}

const fn x(operation: Operation, class: Class, alternative: &'static str) -> Exception {
    Exception { operation, class, alternative }
}

const THROUGH_THE_BACKEND: &str = "runs through the backend (WASM-005) with the same COBOL call";

const MAPS_EXCEPTIONS: &[Exception] = &[
    x(Operation::Method("Geocode"), C, THROUGH_THE_BACKEND),
    x(Operation::Method("ReverseGeocode"), C, THROUGH_THE_BACKEND),
    x(Operation::Method("Directions"), C, THROUGH_THE_BACKEND),
    x(Operation::Method("DistanceMatrix"), C, THROUGH_THE_BACKEND),
    x(Operation::Method("PlacesSearch"), C, THROUGH_THE_BACKEND),
    x(Operation::Method("TraceRoad"), C, THROUGH_THE_BACKEND),
];

// `LoadBytes` is not an exception: it takes bytes the program already holds, no disk.
// Nor are `SaveAs` and `SaveAsPdf` (operator, 2026-10-24, WASM-005 T12): on the web they
// download the document to the user, the PDF made in the browser — the page's own work,
// the path argument ignored. A document the user opens comes through the Viewer's upload
// slot ([`upload_slot_limits`]), one the backend offers through `WS-DOWNLOAD`.
const VIEWER_EXCEPTIONS: &[Exception] = &[
    x(Operation::Method("Print"), D, "use the browser's own Print command, or SaveAsPdf and let the user print the file"),
    x(Operation::Method("Share"), D, "offer a Hyperlink to the document instead"),
];

/// The Viewer properties that hold a source.
pub const VIEWER_SOURCES: &[&str] = &["Source", "View1Source", "View2Source"];

/// Spec 117 R19: the class of what a Viewer shows. An `insight:` source reads its data through the
/// Backend (`INSIGHT-SERVICE`), so it is class C; a document stays class B. A web or mobile form's
/// Viewer shows insights with M12; until then Check refuses the source
/// ([`insight_on_web_alternative`]) and the browser's insight methods answer *unsupported*.
pub fn viewer_source_class(source: &str) -> Class {
    if crate::viewer_insight::is_insight_source(source) {
        C
    } else {
        B
    }
}

/// What Check prints beside a web or mobile form's Viewer showing the insight `name`, until M12:
/// the insight's own page, at the address the browser deployment serves it from (spec §11.3).
pub fn insight_on_web_alternative(name: &str) -> String {
    format!(
        "a Viewer in a web or mobile form shows insights in a later version: open the insight's own page in the browser instead, /insights/{name}/ where the insights are deployed (a Hyperlink to it)"
    )
}

// The spec names as D the actions that start a program, open a terminal or print through the
// OS; `share` follows the Viewer's Share. `screenshot`, `copy`, `cut` and `paste` are not named
// and stay A (the browser's clipboard, a capture of the page) — WASM-004 tasks.md, a working
// assumption to confirm.
const TOOLBAR_EXCEPTIONS: &[Exception] = &[
    x(Operation::ToolbarVerb("run-app"), D, "a browser cannot start a program: open a Hyperlink or call a backend procedure"),
    x(Operation::ToolbarVerb("open-terminal"), D, "a browser has no terminal: remove the action"),
    x(Operation::ToolbarVerb("print"), D, "use the browser's own Print command"),
    x(Operation::ToolbarVerb("share"), D, "offer a Hyperlink the user can share"),
];

// Q2 working assumption: DataGrid is C for its IndexedFile and SQL bindings, A for in-memory `Rows`.
const DATAGRID_EXCEPTIONS: &[Exception] = &[x(Operation::Property("Rows"), A, "")];

/// The operations of `t` that take another class than [`class_of`] gives (WASM-004 R2).
pub fn exceptions_of(t: &ControlType) -> &'static [Exception] {
    match t {
        ControlType::Maps => MAPS_EXCEPTIONS,
        ControlType::Viewer => VIEWER_EXCEPTIONS,
        ControlType::ToolBar => TOOLBAR_EXCEPTIONS,
        ControlType::DataGrid => DATAGRID_EXCEPTIONS,
        _ => &[],
    }
}

/// The class D exception of `t` named `operation` (case-insensitive), if there is one.
pub fn unavailable_operation(t: &ControlType, operation: &str) -> Option<&'static Exception> {
    exceptions_of(t).iter().find(|e| e.class == D && e.operation.name().eq_ignore_ascii_case(operation))
}

/// What Check prints beside a class D control (WASM-004 R5). `None` for any other class.
pub fn alternative_of(t: &ControlType) -> Option<&'static str> {
    match class_of(t) {
        D => Some("plug-in controls are not available on the web or on mobile: remove the control or use a built-in one"),
        _ => None,
    }
}

/// The class of a control type by its model name. `Custom` plugin controls are class D
/// (WASM-004: until a later spec); the player-level kinds are listed in [`PLAYER_KINDS`].
pub fn class_of(t: &ControlType) -> Class {
    if let Some(k) = player_kind_of(t) {
        return k.class();
    }
    let name = t.as_str();
    TABLE.iter().find(|row| row.control == name).map(|row| row.class).unwrap_or(D)
}

/// Is this control for Web and Mobile projects only (WASM-009 R1)? The Authentication control
/// signs users in through the backend's identity programs, which a desktop project does not have.
/// The toolbox and Check read this one answer.
pub fn web_and_mobile_only(t: &ControlType) -> bool {
    matches!(t, ControlType::Authentication)
}

/// Can a Web or Mobile project use this control? Everything but class D (WASM-001 R14,
/// WASM-004 R5).
pub fn available_on_web(t: &ControlType) -> bool {
    class_of(t) != D
}

/// Is this control withdrawn from the toolbox of a Web or Mobile project (WASM-015 AC11)? The
/// SqlDatabase control is: the Backend owns the database, and its programs reach it with
/// `COBOL::SqlDatabase::Open`, `Query`, `Fetch`, … — no control on a page, no `EXEC SQL`.
///
/// Only what is OFFERED changes. The control stays class C, so a form that already holds one
/// loads, saves, builds and runs exactly as before ([`available_on_web`], [`uses_backend`]);
/// a Desktop project keeps the control in its toolbox.
pub fn withdrawn_from_web_toolbox(t: &ControlType) -> bool {
    matches!(t, ControlType::SqlDatabase)
}

// ── The backend's side of a class C control (WASM-005 R14, R16) ──────────────

/// The property naming the configuration in `backend/backend.toml` that holds a class C control's
/// connection, key or credentials. A web or mobile form holds the name only.
pub const BACKEND_CONFIG: &str = "BackendConfig";
/// The property restricting who may call the control's generated backend programs.
pub const BACKEND_ROLES: &str = "BackendRoles";
/// `BackendRoles` when unset: any authenticated caller. A generated endpoint is never public.
pub const DEFAULT_BACKEND_ROLES: &str = "authenticated";

/// Does a control of type `t` do work on the backend on the web — class C, a class B control
/// with class C operations (Maps geocode and directions), or one with an upload slot (the
/// Viewer's open)? These carry [`BACKEND_CONFIG`] and [`BACKEND_ROLES`] on a web or mobile form.
///
/// Not the Authentication control: its configuration is the backend's `[identity]` section, one per
/// application, and its programs are public (WASM-009 D4, D13).
pub fn uses_backend(t: &ControlType) -> bool {
    (*t != ControlType::Authentication && class_of(t) == C) || exceptions_of(t).iter().any(|e| e.class == C) || has_upload_slot(t)
}

/// Does the Build give a control of type `t` on a web form an upload slot on the backend
/// (WASM-005 T12, R15)? A FileDropZone's dropped files and a Viewer's document the user opens.
pub fn has_upload_slot(t: &ControlType) -> bool {
    matches!(t, ControlType::FileDropZone | ControlType::Viewer)
}

/// The `AllowedExtensions` filter and `MaximumFileSizeKB` of a control's upload slot, read as
/// the control reads them (`dropzone::parse_extensions`, `0` = no limit); `None` for a control
/// with no slot. A FileDropZone's are its own properties (empty / `0` when unset: any file, any
/// size). A Viewer carries the two properties on a web form only, written when the developer
/// sets them (a desktop `.cfrm` is unchanged); unset, it takes the types it renders
/// ([`crate::viewer::RENDERED_EXTENSIONS`]) up to 10 MB (operator, 2026-10-24).
pub fn upload_slot_limits(ctrl: &crate::model::Control) -> Option<(String, i64)> {
    let text = |name: &str| ctrl.get_prop(name).map(|v| v.as_str().trim().to_owned());
    let kb = || ctrl.get_prop(MAXIMUM_FILE_SIZE_KB).map(|v| v.as_i64());
    match ctrl.control_type {
        ControlType::FileDropZone => Some((text(ALLOWED_EXTENSIONS).unwrap_or_default(), kb().unwrap_or(0))),
        ControlType::Viewer => Some((
            text(ALLOWED_EXTENSIONS).filter(|t| !t.is_empty()).unwrap_or_else(|| crate::viewer::RENDERED_EXTENSIONS.to_owned()),
            kb().unwrap_or(crate::viewer::DEFAULT_MAXIMUM_FILE_SIZE_KB),
        )),
        _ => None,
    }
}

/// The property listing the extensions a control's upload slot takes.
pub const ALLOWED_EXTENSIONS: &str = "AllowedExtensions";
/// The property bounding one file of a control's upload slot, in KB.
pub const MAXIMUM_FILE_SIZE_KB: &str = "MaximumFileSizeKB";

/// The control's `BackendConfig`, trimmed; empty when unset (a form saved before WASM-005 T8).
pub fn backend_config(ctrl: &crate::model::Control) -> String {
    ctrl.get_prop(BACKEND_CONFIG).map(|v| v.as_str().trim().to_owned()).unwrap_or_default()
}

/// The roles that may call the control's generated programs. An empty list means any
/// authenticated caller — what an unset or `authenticated` `BackendRoles` says.
pub fn backend_roles(ctrl: &crate::model::Control) -> Vec<String> {
    let text = ctrl.get_prop(BACKEND_ROLES).map(|v| v.as_str().to_owned()).unwrap_or_default();
    text.split(',')
        .map(str::trim)
        .filter(|r| !r.is_empty() && !r.eq_ignore_ascii_case(DEFAULT_BACKEND_ROLES))
        .map(str::to_owned)
        .collect()
}

/// Controls that exist only in the browser series and that the model carries as `Custom`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerKind {
    Canvas2D,
    Canvas3D,
    ImageBuffer,
    Plot,
    Scene3D,
    Physics2D,
    Physics3D,
}

pub const PLAYER_KINDS: &[(PlayerKind, &str)] = &[
    (PlayerKind::Canvas2D, "Canvas2D"),
    (PlayerKind::Canvas3D, "Canvas3D"),
    (PlayerKind::ImageBuffer, "ImageBuffer"),
    (PlayerKind::Plot, "Plot"),
    (PlayerKind::Scene3D, "Scene3D"),
    (PlayerKind::Physics2D, "Physics2D"),
    (PlayerKind::Physics3D, "Physics3D"),
];

impl PlayerKind {
    /// The spelling the player uses today (its CSS class, its tests).
    pub fn name(self) -> &'static str {
        PLAYER_KINDS.iter().find(|(k, _)| *k == self).map(|(_, n)| *n).unwrap()
    }
    /// The control's name in the series (what the KB, Check and the agents say). The Hyperlink, which
    /// the player once carried here as `WebLink`, is a model type since WASM-006 T6; the
    /// Authentication control since WASM-009 T2.
    pub fn series_name(self) -> &'static str {
        self.name()
    }
    pub fn class(self) -> Class {
        match self {
            PlayerKind::Canvas2D | PlayerKind::Canvas3D => B,
            _ => E,
        }
    }
    /// The part of the player that carries this kind (WASM-018 T26): the smallest of `canvas`, `graphics` and `graphics3d`
    /// that has it. A form needs the heaviest part any of its controls needs, since one form's objects share one registry.
    pub fn part(self) -> &'static str {
        match self {
            PlayerKind::Canvas2D | PlayerKind::ImageBuffer => "canvas",
            PlayerKind::Plot | PlayerKind::Physics2D | PlayerKind::Physics3D => "graphics",
            PlayerKind::Scene3D | PlayerKind::Canvas3D => "graphics3d",
        }
    }
    /// Does it have a place on the page?
    pub fn visual(self) -> bool {
        matches!(self, PlayerKind::Canvas2D | PlayerKind::Canvas3D)
    }
}

/// The player-level kind of a `Custom` control the model holds under one of those names.
pub fn player_kind_of(t: &ControlType) -> Option<PlayerKind> {
    match t {
        // WASM-018 T14 - the seven are model types now.
        ControlType::Canvas2D => Some(PlayerKind::Canvas2D),
        ControlType::Canvas3D => Some(PlayerKind::Canvas3D),
        ControlType::ImageBuffer => Some(PlayerKind::ImageBuffer),
        ControlType::Plot => Some(PlayerKind::Plot),
        ControlType::Scene3D => Some(PlayerKind::Scene3D),
        ControlType::Physics2D => Some(PlayerKind::Physics2D),
        ControlType::Physics3D => Some(PlayerKind::Physics3D),
        ControlType::Custom { control_id, .. } => PLAYER_KINDS
            .iter()
            .find(|(k, n)| n.eq_ignore_ascii_case(control_id) || k.series_name().eq_ignore_ascii_case(control_id))
            .map(|(k, _)| *k),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    /// WASM-007 AC1: every appearance property a seed creates, on any control type, has a fidelity row.
    #[test]
    fn every_appearance_property_has_a_row() {
        use crate::model::Control;
        let mut seen: std::collections::BTreeMap<String, usize> = Default::default();
        for t in ControlType::ALL {
            let c = Control::new("X-1", t.clone(), 0, 0);
            for k in c.properties.keys().filter(|k| is_appearance_property(k)) {
                *seen.entry(k.clone()).or_default() += 1;
            }
        }
        let missing: Vec<&String> = seen.keys().filter(|k| fidelity_of(k).is_none()).collect();
        assert!(missing.is_empty(), "appearance properties with no fidelity row: {missing:?}");
        // The families the spec names are really seeded, so the walk is not vacuous.
        for k in ["BackgroundColor", "ShadowEnabled", "CornerRadius", "CornerRadiusTopLeft", "BorderGradientStartColor", "BorderBlur"] {
            assert!(seen.contains_key(k), "{k} is no longer seeded on any type");
        }
        let count = |f: Fidelity| seen.keys().filter(|k| fidelity_of(k).map(|r| r.fidelity) == Some(f)).count();
        println!(
            "AC1: {} appearance properties seeded over {} control types — Exact {}, Approximate {}, NotOnWeb {}",
            seen.len(),
            ControlType::ALL.len(),
            count(Fidelity::Exact),
            count(Fidelity::Approximate),
            count(Fidelity::NotOnWeb)
        );
    }

    /// WASM-004 T14: the rows that are not exact, re-marked from what the player's CSS draws (T13b). Only the
    /// operating-system blur has no page equivalent; the rest are approximate, each with its reason.
    #[test]
    fn the_rows_not_exact_on_the_web_are_the_reviewed_ones() {
        let of = |k: Fidelity| FIDELITY.iter().filter(|r| r.fidelity == k).map(|r| r.property).collect::<Vec<_>>();
        let (approximate, not_on_web) = (of(Fidelity::Approximate), of(Fidelity::NotOnWeb));
        for r in FIDELITY.iter().filter(|r| r.fidelity != Fidelity::Exact) {
            println!("{:<12} {:<20} {}", format!("{:?}", r.fidelity), r.property, r.note);
        }
        assert_eq!(not_on_web, ["OsBlur"]);
        assert_eq!(
            approximate,
            ["BorderStyle", "ShadowEnabled", "ShadowBlurStrength", "RotateX", "RotateY", "PerspectiveDistance", "PerspectiveStrength", "BorderBlur"]
        );
        assert!(FIDELITY.iter().filter(|r| r.fidelity == Fidelity::Approximate).all(|r| !r.note.is_empty()), "an approximate row says why");
        println!("{} rows: {} exact, {} approximate, {} not on the web", FIDELITY.len(), FIDELITY.len() - approximate.len() - not_on_web.len(), approximate.len(), not_on_web.len());
    }

    #[test]
    fn the_table_and_the_model_agree_on_every_control() {
        // WASM-004 AC1: ControlType::ALL and the table disagree -> the test fails.
        let model: BTreeSet<&str> = ControlType::ALL.iter().map(|t| t.as_str()).collect();
        let table: Vec<&str> = TABLE.iter().map(|r| r.control).collect();
        let table_set: BTreeSet<&str> = table.iter().copied().collect();
        assert_eq!(table.len(), table_set.len(), "a control is listed twice");
        assert_eq!(model.difference(&table_set).collect::<Vec<_>>(), Vec::<&&str>::new(), "controls missing from the table");
        assert_eq!(table_set.difference(&model).collect::<Vec<_>>(), Vec::<&&str>::new(), "table rows the model does not have");
        assert_eq!(TABLE.len(), 71, "the catalogue is 71 types (Authentication since WASM-009 T2, the seven graphics controls since WASM-018 T14); count it, do not trust this line");
    }

    #[test]
    fn the_classes_have_the_sizes_the_spec_describes() {
        let n = |c: Class| TABLE.iter().filter(|r| r.class == c).count();
        println!("class A: {}  B: {}  C: {}  D: {}  E: {}", n(A), n(B), n(C), n(D), n(E));
        assert_eq!(n(A) + n(B) + n(C) + n(D) + n(E), 71);
        assert_eq!(n(B), 14, "7 charts, Knob, Gauge, Animator, Maps, Viewer, Canvas2D, Canvas3D");
        assert_eq!(n(E), 5, "ImageBuffer, Plot, Scene3D, Physics2D, Physics3D");
        assert_eq!(n(C), 8 + 16 + 1, "8 service controls (+ DataGrid, FileDropZone), the 16 AWS controls and Authentication");
    }

    #[test]
    fn the_series_controls_are_found_by_name() {
        let t = ControlType::from_str("WebLink");
        assert_eq!(t, ControlType::Hyperlink, "the interim name is read as the model type");
        assert_eq!(player_kind_of(&t), None, "a model type, not a series kind");
        assert_eq!(class_of(&t), Class::A);
        assert_eq!(ControlType::from_str("Authentication"), ControlType::Authentication, "a model type since WASM-009 T2");
        assert_eq!(player_kind_of(&ControlType::Authentication), None);
        assert_eq!(class_of(&ControlType::Authentication), Class::C);
        assert!(!uses_backend(&ControlType::Authentication), "its configuration is [identity], not a BackendConfig");
        assert_eq!(class_of(&ControlType::from_str("Canvas3D")), Class::B);
        assert_eq!(class_of(&ControlType::from_str("Physics2D")), Class::E);
        assert_eq!(class_of(&ControlType::from_str("acme:thing")), Class::D, "a plug-in control is not available");
    }

    #[test]
    fn every_series_name_is_recognised_once_and_hyperlink_keeps_its_old_spelling() {
        let names: Vec<&str> = PLAYER_KINDS.iter().map(|(k, _)| k.series_name()).collect();
        let set: BTreeSet<&str> = names.iter().copied().collect();
        println!("series kinds: {names:?}");
        assert_eq!(names.len(), set.len(), "a series name is listed twice");
        for (k, _) in PLAYER_KINDS {
            assert_eq!(player_kind_of(&ControlType::from_str(k.series_name())), Some(*k), "{}", k.series_name());
            assert!(TABLE.iter().any(|r| r.control == k.series_name()), "{} is a model type: it has a TABLE row", k.series_name());
        }
        assert_eq!(player_kind_of(&ControlType::from_str("Hyperlink")), None, "a model type since WASM-006 T6");
    }

    #[test]
    fn every_exception_names_an_operation_the_control_has() {
        let mut n = 0;
        for t in ControlType::ALL {
            for e in exceptions_of(t) {
                n += 1;
                println!("{} {:?} -> {:?}", t.as_str(), e.operation, e.class);
                assert_ne!(e.class, class_of(t), "{} {:?} repeats the primary class", t.as_str(), e.operation);
                if e.class == D {
                    assert!(!e.alternative.is_empty(), "a class D operation carries its alternative");
                }
                match e.operation {
                    Operation::Method(m) => assert!(cobolt_ast::methods::is_known_method(m), "{m} is not in the method vocabulary"),
                    Operation::ToolbarVerb(v) => {
                        assert_eq!(*t, ControlType::ToolBar);
                        assert!(crate::toolbar::ToolbarAction::VERBS.contains(&v), "{v} is not a ToolbarAction verb");
                    }
                    Operation::Property(p) => {
                        let c = crate::model::Control::new("X", t.clone(), 0, 0);
                        assert!(c.get_prop(p).is_some(), "{} has no property {p}", t.as_str());
                    }
                }
            }
        }
        assert_eq!(n, 13, "Maps 6, Viewer 2 (Save As downloads since WASM-005 T12), ToolBar 4, DataGrid 1");
        assert!(exceptions_of(&ControlType::Viewer).iter().all(|e| e.class != C), "nothing of the Viewer is class C");
        assert_eq!(unavailable_operation(&ControlType::Viewer, "PRINT").map(|e| e.class), Some(D));
        assert!(unavailable_operation(&ControlType::Viewer, "LoadBytes").is_none(), "no disk: not an exception");
        assert!(unavailable_operation(&ControlType::Maps, "Geocode").is_none(), "C is available");
        assert!(alternative_of(&ControlType::from_str("acme:thing")).is_some());
        assert!(alternative_of(&ControlType::Button).is_none());
    }

    /// WASM-005 T8 — `BackendConfig`/`BackendRoles` round-trip on a web form, an older web form
    /// reads the defaults, and a desktop form saves exactly as before (nothing is added to it).
    #[test]
    fn backend_properties_round_trip_on_a_web_form_and_never_touch_a_desktop_one_005() {
        use crate::model::{Control, Form, PropValue};
        use crate::xml::{form_to_string, load_form_from_str};

        assert!(uses_backend(&ControlType::SqlDatabase));
        assert!(uses_backend(&ControlType::DataGrid));
        assert!(uses_backend(&ControlType::Maps), "class B with class C operations");
        assert!(uses_backend(&ControlType::AwsS3));
        assert!(!uses_backend(&ControlType::Button));

        // A web form saved before T8: no such properties, so the defaults.
        let mut old = Form::new("ORDERS", "Orders", 800, 600);
        old.controls.push(Control::new("DB-1", ControlType::SqlDatabase, 0, 0));
        let text = form_to_string(&old).unwrap();
        assert!(!text.contains(BACKEND_CONFIG) && !text.contains(BACKEND_ROLES));
        let back = load_form_from_str(&text).unwrap();
        let db = back.find_control("DB-1").unwrap();
        assert_eq!(backend_config(db), "");
        assert!(backend_roles(db).is_empty(), "unset is any authenticated caller");

        // A desktop form: load and save again, byte for byte the same.
        assert_eq!(form_to_string(&back).unwrap(), text, "a desktop form is saved exactly as before");

        // A web form with the properties set: they survive save and load.
        let mut web = old.clone();
        let c = web.controls.iter_mut().find(|c| c.id == "DB-1").unwrap();
        c.set_prop(BACKEND_CONFIG, PropValue::String("orders-db".into()));
        c.set_prop(BACKEND_ROLES, PropValue::String("clerk, manager".into()));
        let text = form_to_string(&web).unwrap();
        let back = load_form_from_str(&text).unwrap();
        let db = back.find_control("DB-1").unwrap();
        assert_eq!(backend_config(db), "orders-db");
        assert_eq!(backend_roles(db), vec!["clerk".to_owned(), "manager".to_owned()]);
        assert_eq!(form_to_string(&back).unwrap(), text, "stable on a second save");
        let mut c = Control::new("X", ControlType::RestClient, 0, 0);
        c.set_prop(BACKEND_ROLES, PropValue::String(DEFAULT_BACKEND_ROLES.into()));
        assert!(backend_roles(&c).is_empty(), "\"authenticated\" is the default, not a role");
    }

    /// Spec 117 T41 (R19): what a Viewer shows sets its class. An `insight:` source reads through the
    /// Backend (C); a document, a URL or nothing stays B. The alternative names the insight's page.
    #[test]
    fn web_class_an_insight_source_is_class_c_and_a_document_stays_b() {
        for source in ["insight:sales", "  INSIGHT:sales@Live ", "insight:sales@3#overview"] {
            assert_eq!(viewer_source_class(source), C, "{source:?}");
        }
        for source in ["", "data/report.pdf", "https://example.com/a.html", "insights/sales.pdf"] {
            assert_eq!(viewer_source_class(source), B, "{source:?}");
        }
        assert_eq!(class_of(&ControlType::Viewer), B, "the Viewer itself stays class B");
        assert_eq!(VIEWER_SOURCES, ["Source", "View1Source", "View2Source"]);
        let alt = insight_on_web_alternative("sales");
        assert!(alt.contains("later version") && alt.contains("/insights/sales/"), "{alt}");
    }

    /// WASM-005 T12 (operator, 2026-10-24) — the Viewer's upload slot: unset, the types it
    /// renders up to 10 MB; set on a web form, its own; a desktop Viewer saves as before.
    #[test]
    fn a_viewer_has_an_upload_slot_with_its_own_limits_or_the_rendered_types_005() {
        use crate::model::{Control, Form, PropValue};
        use crate::xml::{form_to_string, load_form_from_str};

        assert!(uses_backend(&ControlType::Viewer), "its open goes through an upload slot");
        assert!(has_upload_slot(&ControlType::FileDropZone) && !has_upload_slot(&ControlType::Maps));
        let v = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        assert!(v.get_prop(ALLOWED_EXTENSIONS).is_none() && v.get_prop(MAXIMUM_FILE_SIZE_KB).is_none(), "not seeded");
        assert_eq!(upload_slot_limits(&v), Some((crate::viewer::RENDERED_EXTENSIONS.to_owned(), 10_240)));
        let zone = Control::new("DROP-1", ControlType::FileDropZone, 0, 0);
        assert_eq!(upload_slot_limits(&zone), Some((String::new(), 0)), "a zone: any file, any size");
        assert_eq!(upload_slot_limits(&Control::new("B", ControlType::Button, 0, 0)), None);

        let mut desktop = Form::new("DOCS", "Docs", 800, 600);
        desktop.controls.push(v);
        let text = form_to_string(&desktop).unwrap();
        assert!(!text.contains(ALLOWED_EXTENSIONS) && !text.contains(MAXIMUM_FILE_SIZE_KB), "a desktop Viewer is unchanged");

        let mut web = desktop.clone();
        let c = web.controls.iter_mut().find(|c| c.id == "VWR-1").unwrap();
        c.set_prop(ALLOWED_EXTENSIONS, PropValue::String("pdf, .MD".into()));
        c.set_prop(MAXIMUM_FILE_SIZE_KB, PropValue::Int(512));
        let back = load_form_from_str(&form_to_string(&web).unwrap()).unwrap();
        assert_eq!(upload_slot_limits(back.find_control("VWR-1").unwrap()), Some(("pdf, .MD".to_owned(), 512)));
    }

    #[test]
    fn a_plug_in_control_is_not_available_on_the_web_and_a_button_is() {
        let plug_in = ControlType::from_str("acme:thing");
        assert!(matches!(plug_in, ControlType::Custom { .. }), "a namespaced name is a plug-in control");
        assert!(!available_on_web(&plug_in));
        assert!(available_on_web(&ControlType::Button));
        assert!(available_on_web(&ControlType::from_str("Authentication")), "a series control is not a plug-in");
        let unavailable: Vec<&str> = ControlType::ALL.iter().filter(|t| !available_on_web(t)).map(|t| t.as_str()).collect();
        println!("built-in controls not available on the web: {} {:?}", unavailable.len(), unavailable);
        assert!(unavailable.is_empty(), "no built-in control is class D today (plan D-T14b)");
    }
}

/// The graphics parts, lightest first.
pub const GRAPHICS_PARTS: [&str; 3] = ["canvas", "graphics", "graphics3d"];

/// The part of the player a form with `controls` needs for its graphics objects, or `None` when it has none: the heaviest
/// part any control (at any depth) asks for.
pub fn graphics_part_of(controls: &[crate::model::Control]) -> Option<&'static str> {
    fn walk(cs: &[crate::model::Control], best: &mut Option<usize>) {
        for c in cs {
            if let Some(k) = player_kind_of(&c.control_type) {
                let rank = GRAPHICS_PARTS.iter().position(|p| *p == k.part()).unwrap_or(0);
                if best.map_or(true, |b| rank > b) {
                    *best = Some(rank);
                }
            }
            walk(&c.children, best);
        }
    }
    let mut best = None;
    walk(controls, &mut best);
    best.map(|r| GRAPHICS_PARTS[r])
}

#[cfg(test)]
mod graphics_part_tests {
    use super::*;
    use crate::model::{Control, ControlType};

    fn controls(kinds: &[&str]) -> Vec<Control> {
        kinds.iter().enumerate().map(|(i, k)| Control::new(format!("C-{i}"), ControlType::from_str(k), 0, 0)).collect()
    }

    #[test]
    fn a_form_needs_the_heaviest_part_any_of_its_controls_asks_for() {
        let part = |ks: &[&str]| graphics_part_of(&controls(ks));
        assert_eq!(part(&["Canvas2D"]), Some("canvas"));
        assert_eq!(part(&["Canvas2D", "ImageBuffer"]), Some("canvas"));
        assert_eq!(part(&["Physics2D"]), Some("graphics"));
        assert_eq!(part(&["Plot", "Scene3D"]), Some("graphics3d"));
        assert_eq!(part(&["Physics3D"]), Some("graphics"), "bodies need no GPU");
        assert_eq!(part(&["Physics3D", "Scene3D"]), Some("graphics3d"), "bodies bound to nodes live with the scene");
        assert_eq!(part(&["Canvas3D"]), Some("graphics3d"));
        assert_eq!(part(&["Button", "Label"]), None, "a form with no graphics object fetches nothing");
        let mut nested = controls(&["Panel"]);
        nested[0].children = controls(&["Canvas3D"]);
        assert_eq!(graphics_part_of(&nested), Some("graphics3d"), "a control inside a panel counts");
    }
}
