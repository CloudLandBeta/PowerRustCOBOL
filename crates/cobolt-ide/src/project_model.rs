// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Cobolt project model — `cobolt.toml` load/save/package.
//!
//! A project is a single `cobolt.toml` file that records every file belonging
//! to it.  Packaging collects those files into a self-contained `.zip` that
//! can be unpacked and run with the bundled `cobolt` CLI binary.
//!
//! # `cobolt.toml` example
//!
//! ```toml
//! [project]
//! name    = "MyApp"
//! version = "1.0.0"
//! main    = "src/main.cbl"
//!
//! [files]
//! sources = ["src/main.cbl", "src/helpers.cbl"]
//! forms   = ["forms/main-form.cfrm", "forms/login.cfrm"]
//! assets  = ["images/logo.png"]
//!
//! [runtime]
//! fixed_format = false
//! ```

use std::collections::HashMap;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use cobolt_compiler::project_kind::{BackendSettings, DesktopSettings, MobileSettings, ProjectKind, WebSettings};
use serde::{Deserialize, Serialize};

// ── Data model ────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CoboltProject {
    pub project: ProjectMeta,
    #[serde(default)]
    pub files: ProjectFiles,
    #[serde(default)]
    pub runtime: RuntimeConfig,
    /// Per-project IDE appearance (colour theme + background image).
    #[serde(default)]
    pub ide: IdeSettings,
    /// Per-project form appearance — the default **form** theme (spec 007).
    #[serde(default)]
    pub forms: FormsConfig,
    /// Project-scoped AI models and behavior. Credentials are deliberately not
    /// part of this structure; they remain in the machine-local secret store.
    #[serde(default)]
    pub ai: ProjectAiSettings,
    /// Project-scoped reusable composite controls (spec 020).
    #[serde(default, rename = "user-controls")]
    pub user_controls: Vec<UserControlDef>,
    /// Registered External Crates (spec 044) — `[[crates]]` pins whose source
    /// is vendored under the project's `crates/`. The type is the compiler's:
    /// `rcrun build` reads the same records with no IDE involved.
    #[serde(default)]
    pub crates: Vec<cobolt_compiler::ExternalCrate>,
    /// Project-scoped third-party integration settings (spec 039) — the
    /// non-secret half only; the google_maps and Custom Search API keys
    /// stay in the machine-local secret store like every other credential
    /// (R31), never here.
    #[serde(default)]
    pub integrations: ProjectIntegrationSettings,
    /// `[rag]` — the application Knowledge Base's build settings (spec 068).
    /// Kept here so saving the project from the IDE never drops it.
    #[serde(default, skip_serializing_if = "RagSettings::is_default")]
    pub rag: RagSettings,
    /// `[agents]` — run-time settings for the model's tools (spec 075).
    #[serde(default, skip_serializing_if = "AgentsSettings::is_default")]
    pub agents: AgentsSettings,
    /// `[[sql-connections]]` — the project's named SQL connections (spec 087
    /// R33): what `EXEC SQL CONNECT TO name` and an `SqlDatabase` control's
    /// `SqlConnection` reach. The non-secret half only; written only when
    /// there is one, so a project without them keeps its file unchanged.
    #[serde(default, rename = "sql-connections", skip_serializing_if = "Vec::is_empty")]
    pub sql_connections: Vec<cobolt_forms::connections::SqlConnection>,
    /// `[links]` — the schemes the project's Hyperlinks may follow beyond the defaults (WASM-006 R7).
    /// Written only when there is one, so a project without it keeps its file unchanged.
    #[serde(default, skip_serializing_if = "LinksSettings::is_default")]
    pub links: LinksSettings,
    /// `[desktop]` — the options the Desktop templates offer (WASM-001 R4).
    /// Written only when a choice differs from the default, so a default
    /// Desktop manifest is unchanged. The four tables below are declared last
    /// and in this order: `cobolt-project-tools` appends them in the same order
    /// when it creates a project, and the two must agree byte for byte.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub desktop: Option<DesktopSettings>,
    /// `[web]` — a Web project's settings (WASM-001, WASM-002).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebSettings>,
    /// `[mobile]` — a Mobile project's platform, device and settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mobile: Option<MobileSettings>,
    /// `[backend]` — the Backend part of a Web or Mobile project (WASM-003 R1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backend: Option<BackendSettings>,
    /// `[security]` — the `security.txt` parameters (WASM-013 Q4). Kept so an IDE save does not drop the table.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub security: Option<cobolt_compiler::project_kind::SecuritySettings>,
    /// `[insights]` — Visual Insights settings (spec 117 §3.2), absent while every value is its
    /// default, as `[rag]` and `[agents]` are.
    #[serde(default, skip_serializing_if = "cobolt_compiler::project_kind::InsightsSettings::is_default")]
    pub insights: cobolt_compiler::project_kind::InsightsSettings,
}

/// `[links]` in the project manifest (WASM-006 R7): extra schemes a Hyperlink may follow. Read by
/// `cobolt_compiler::project_link_schemes`; kept here so saving the project never drops it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinksSettings {
    #[serde(default)]
    pub schemes: Vec<String>,
}

impl LinksSettings {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

/// `[agents]` in the project manifest (spec 065 R34 / 075).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentsSettings {
    /// How much memory one model file search may load, in MB; 0 means the
    /// default (`cobolt_compiler::DEFAULT_FILE_MEMORY_LIMIT_MB`).
    #[serde(default)]
    pub file_memory_limit_mb: u64,
}

impl AgentsSettings {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

/// Non-secret configuration for the spec 039 Maps/WebSearch controls'
/// external services. `search_engine_id` (Custom Search's "cx" value) is
/// not a credential — Google's own docs treat it as a public identifier,
/// scoped by the API key that accompanies each request — so it round-trips
/// in `cobolt.toml` like any other project setting.
/// `[rag]` in the project manifest (spec 068): `embedder = "builtin"` links the
/// built-in semantic model into the application; `"lexical"` / `"endpoint"`
/// (or nothing) leave it out.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RagSettings {
    #[serde(default)]
    pub embedder: String,
}

impl RagSettings {
    fn is_default(&self) -> bool {
        self == &Self::default()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectIntegrationSettings {
    #[serde(default)]
    pub google_search_engine_id: String,
    /// Named REST connections this project defines once and its forms point
    /// at by id (`[[integrations.rest_connections]]`).
    ///
    /// The **non-secret half only**, like everything else here: each
    /// connection's credential lives in the machine-local store under
    /// `connection::<id>` and is never written to `cobolt.toml`, so the
    /// catalogue can be committed and shared while every developer supplies
    /// their own key (R31).
    ///
    /// The type is the **compiler's**, for the reason `crates` is: `rcrun
    /// build` reads the same records from the same file with no IDE involved.
    #[serde(default)]
    pub rest_connections: Vec<cobolt_forms::connections::RestConnection>,
    /// Named web-search connections (`[[integrations.search_connections]]`) —
    /// a provider, its endpoint or engine id, and its result settings. Same
    /// discipline as the REST list: the key is never here.
    #[serde(default)]
    pub search_connections: Vec<cobolt_forms::connections::SearchConnection>,
    /// Named AWS connections (`[[integrations.aws_connections]]`, spec 078
    /// R12) — an AWS profile, a region, the Lambda functions offered and an
    /// optional route override. There is no secret to keep out: the
    /// credentials are the AWS CLI's own, on the machine that runs the
    /// application.
    #[serde(default)]
    pub aws_connections: Vec<cobolt_forms::connections::AwsConnection>,
}

/// AI configuration that belongs to one project and is persisted in
/// `cobolt.toml`. API keys are intentionally excluded and resolve from the
/// machine-local store by the stable model-profile id.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectAiSettings {
    /// Zero means the project predates project-scoped AI settings and should
    /// receive a conservative one-time import from the legacy global config.
    #[serde(default)]
    pub schema_version: u32,
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub endpoint: String,
    #[serde(default)]
    pub endpoint_user_edited: bool,
    #[serde(default)]
    pub model: String,
    #[serde(default = "crate::llm::default_system_prompt")]
    pub system_prompt: String,
    #[serde(default = "crate::llm::default_cobol_proficiency_prompt")]
    pub cobol_proficiency_prompt: String,
    #[serde(default = "crate::llm::default_temperature")]
    pub temperature: f32,
    #[serde(default = "crate::llm::default_max_tokens")]
    pub max_tokens: u32,
    #[serde(default = "crate::llm::default_timeout_secs")]
    pub timeout_secs: u32,
    #[serde(default)]
    pub verbose_log: bool,
    #[serde(default = "crate::llm::default_max_review_revisions")]
    pub max_review_revisions: u32,
    #[serde(default = "crate::llm::default_unreviewed_temperature")]
    pub unreviewed_temperature: Option<f32>,
    #[serde(default)]
    pub grace_reasoning: bool,
    #[serde(default)]
    pub prompt_review: bool,
    #[serde(default = "crate::llm::default_agentic_ai_enabled")]
    pub agentic_ai_enabled: bool,
    #[serde(default)]
    pub reviewer_provider: String,
    #[serde(default)]
    pub reviewer_endpoint: String,
    #[serde(default)]
    pub reviewer_model: String,
    #[serde(default = "crate::llm::default_pedantic_prompt")]
    pub pedantic_prompt: String,
    #[serde(default = "crate::llm::default_pedantic_ui_prompt")]
    pub pedantic_ui_prompt: String,
    #[serde(default = "crate::llm::default_pedantic_event_prompt")]
    pub pedantic_event_prompt: String,
    /// **Legacy (spec 048): read, never written.**
    ///
    /// Model profiles were the spec 031 unit of configuration and lived here,
    /// in the project file. Spec 048 replaced them with machine-wide provider
    /// configuration, so this field exists only to feed
    /// [`AgentsDb::migrate_profiles_to_providers`](crate::agents_db::AgentsDb::migrate_profiles_to_providers)
    /// when an older project is opened. `skip_serializing` stops a saved
    /// project growing a block nothing reads any more — and stops a migrated
    /// project resurrecting the profiles it just retired on the next save.
    #[serde(default, skip_serializing)]
    pub model_profiles: Vec<crate::llm::ModelProfile>,
}

impl Default for ProjectAiSettings {
    fn default() -> Self {
        Self {
            schema_version: 0,
            provider: String::new(),
            endpoint: String::new(),
            endpoint_user_edited: false,
            model: String::new(),
            system_prompt: crate::llm::default_system_prompt(),
            cobol_proficiency_prompt: crate::llm::default_cobol_proficiency_prompt(),
            temperature: crate::llm::default_temperature(),
            max_tokens: crate::llm::default_max_tokens(),
            timeout_secs: crate::llm::default_timeout_secs(),
            verbose_log: false,
            max_review_revisions: crate::llm::default_max_review_revisions(),
            unreviewed_temperature: crate::llm::default_unreviewed_temperature(),
            grace_reasoning: false,
            prompt_review: false,
            agentic_ai_enabled: true,
            reviewer_provider: String::new(),
            reviewer_endpoint: String::new(),
            reviewer_model: String::new(),
            pedantic_prompt: crate::llm::default_pedantic_prompt(),
            pedantic_ui_prompt: crate::llm::default_pedantic_ui_prompt(),
            pedantic_event_prompt: crate::llm::default_pedantic_event_prompt(),
            model_profiles: Vec::new(),
        }
    }
}

impl ProjectAiSettings {
    pub fn new() -> Self {
        Self {
            schema_version: 1,
            ..Self::default()
        }
    }

    pub fn from_llm(llm: &crate::llm::LlmConfig) -> Self {
        Self {
            schema_version: 1,
            provider: llm.provider.clone(),
            endpoint: llm.endpoint.clone(),
            endpoint_user_edited: llm.endpoint_user_edited,
            model: llm.model.clone(),
            system_prompt: llm.system_prompt.clone(),
            cobol_proficiency_prompt: llm.cobol_proficiency_prompt.clone(),
            temperature: llm.temperature,
            max_tokens: llm.max_tokens,
            timeout_secs: llm.timeout_secs,
            verbose_log: llm.verbose_log,
            max_review_revisions: llm.max_review_revisions,
            unreviewed_temperature: llm.unreviewed_temperature,
            grace_reasoning: llm.grace_reasoning,
            prompt_review: llm.prompt_review,
            agentic_ai_enabled: llm.agentic_ai_enabled,
            reviewer_provider: llm.reviewer_provider.clone(),
            reviewer_endpoint: llm.reviewer_endpoint.clone(),
            reviewer_model: llm.reviewer_model.clone(),
            pedantic_prompt: llm.pedantic_prompt.clone(),
            pedantic_ui_prompt: llm.pedantic_ui_prompt.clone(),
            pedantic_event_prompt: llm.pedantic_event_prompt.clone(),
            model_profiles: llm.model_profiles.clone(),
        }
    }

    pub fn apply_to_llm(&self, llm: &mut crate::llm::LlmConfig) {
        llm.provider = self.provider.clone();
        llm.endpoint = self.endpoint.clone();
        llm.endpoint_user_edited = self.endpoint_user_edited
            || (!self.endpoint.trim().is_empty()
                && !crate::llm::endpoint_is_provider_default(&self.provider, &self.endpoint));
        llm.model = self.model.clone();
        llm.system_prompt = self.system_prompt.clone();
        llm.cobol_proficiency_prompt = self.cobol_proficiency_prompt.clone();
        llm.temperature = self.temperature;
        llm.max_tokens = self.max_tokens;
        llm.timeout_secs = self.timeout_secs;
        llm.verbose_log = self.verbose_log;
        llm.max_review_revisions = self.max_review_revisions;
        llm.unreviewed_temperature = self.unreviewed_temperature;
        llm.grace_reasoning = self.grace_reasoning;
        llm.prompt_review = self.prompt_review;
        llm.agentic_ai_enabled = self.agentic_ai_enabled;
        llm.reviewer_provider = self.reviewer_provider.clone();
        llm.reviewer_endpoint = self.reviewer_endpoint.clone();
        llm.reviewer_model = self.reviewer_model.clone();
        llm.pedantic_prompt = self.pedantic_prompt.clone();
        llm.pedantic_ui_prompt = self.pedantic_ui_prompt.clone();
        llm.pedantic_event_prompt = self.pedantic_event_prompt.clone();
        llm.model_profiles = self.model_profiles.clone();
        // Profile-only projects (a model set per-agent but no top-level default,
        // e.g. Form Designer → ollama) must still drive the direct AI surfaces,
        // which call the top-level model. Adopt a usable profile as the default
        // before resolving the API key so the key matches (spec 031).
        llm.ensure_default_model_from_profiles();
        llm.api_key = llm
            .model_profiles
            .iter()
            .find(|profile| profile.provider == llm.provider && profile.model == llm.model)
            .map(|profile| profile.resolve(llm).api_key)
            .filter(|key| !key.is_empty())
            // The provider's own slot (spec 048) before the legacy per-model
            // one: a key entered in the Models Manager lives there, and the
            // direct AI surfaces went out keyless without it (operator,
            // 2026-10-02).
            .or_else(|| Some(llm.provider_api_key(&llm.provider)).filter(|k| !k.trim().is_empty()))
            .or_else(|| {
                llm.api_keys
                    .get(&crate::llm::api_key_slot(&llm.provider, &llm.model))
                    .cloned()
            })
            .unwrap_or_default();
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserControlDef {
    pub name: String,
    pub width: i32,
    pub height: i32,
    #[serde(default)]
    pub controls: Vec<UserControlEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserControlEntry {
    pub id: String,
    #[serde(rename = "type")]
    pub control_type: String,
    #[serde(default)]
    pub parent: Option<String>,
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
    pub z_order: i32,
    #[serde(default)]
    pub properties: HashMap<String, String>,
}

/// Per-project form appearance settings (spec 007). Distinct from [`IdeSettings`]
/// (which themes the IDE chrome); this is the default **form** theme applied to
/// the developer's designed forms, persisted in `cobolt.toml` under `[forms]`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FormsConfig {
    /// Default form-theme id (a `cobolt_forms::theme` catalog id). Empty / absent
    /// ⇒ Liquid Glass, so existing projects render exactly as before (R3, R9).
    #[serde(default)]
    pub theme: String,

    // ── 038 Window effects — PROJECT-level, applied to every form ──────────
    /// Entrance effect id (`cobolt_forms::window_fx::WindowEffect` id).
    /// Empty/absent ⇒ None, so pre-038 projects are unchanged (038 R5).
    #[serde(default, rename = "entrance-effect")]
    pub entrance_effect: String,
    #[serde(default = "FormsConfig::default_entrance_ms", rename = "entrance-ms")]
    pub entrance_ms: u32,
    #[serde(default, rename = "entrance-easing")]
    pub entrance_easing: String,
    /// Exit effect id; empty/absent ⇒ None.
    #[serde(default, rename = "exit-effect")]
    pub exit_effect: String,
    #[serde(default = "FormsConfig::default_exit_ms", rename = "exit-ms")]
    pub exit_ms: u32,
    #[serde(default, rename = "exit-easing")]
    pub exit_easing: String,
    /// Replay the entrance when a window is restored after minimize (038 R2).
    #[serde(default, rename = "entrance-on-restore")]
    pub entrance_on_restore: bool,

    // ── Keyboard focus — PROJECT-level, applied to every form ─────────────
    /// Mark the control the keyboard moved to at all. On by default.
    #[serde(default = "FormsConfig::default_focus_ring", rename = "focus-ring")]
    pub focus_ring: bool,
    /// The border marking the control the keyboard (Tab, Shift+Tab, Enter as
    /// Tab) moved the focus to, as `#RRGGBB`. Empty ⇒ the renderer's default.
    #[serde(default, rename = "focus-ring-color")]
    pub focus_ring_color: String,
    /// Pulse that border slowly while the control keeps the focus.
    #[serde(default, rename = "focus-ring-pulse")]
    pub focus_ring_pulse: bool,

    // ── Spec 056 — responsive design for NEW forms ─────────────────────────
    /// New forms are created responsive (R73). Absent ⇒ false, so a project
    /// made before 1.80 keeps creating forms exactly as it did; a project
    /// created by 1.80 has it true (R74). It never changes an existing form.
    #[serde(default)]
    pub responsive: bool,
    /// The breakpoint table new forms start with, as
    /// `Name:MinWidth:FontFactor;…` (R58, R74). Empty ⇒ the built-in table.
    #[serde(default)]
    pub breakpoints: String,

    // ── The main-form designation, and its seal ────────────────────────────
    // Only the main form starts an application: `rcrun` and a built binary
    // open the form the project designates, never one a caller names. These
    // two fields are the manifest's half of that record — the other half is
    // the `main-form="true"` attribute inside the `.cfrm` itself — and
    // [`save_project`] rewrites both on every save. A runtime that finds them
    // disagreeing reports a corrupted application and stops.
    /// Id (uppercased `.cfrm` stem) of the form that carries the mark.
    #[serde(default, rename = "main-form")]
    pub main_form: String,
    /// Keyed digest over the designation and the project's form list, so a
    /// designation moved by hand does not still verify. Empty in a project
    /// that predates the seal; it gains one on its next save.
    #[serde(default, rename = "main-form-seal")]
    pub main_form_seal: String,
}

impl FormsConfig {
    fn default_focus_ring() -> bool {
        true
    }

    fn default_entrance_ms() -> u32 {
        600
    }
    fn default_exit_ms() -> u32 {
        400
    }

    /// The defaults a NEWLY CREATED project starts with (038 R5): Matrix
    /// entrance, no exit effect, no restore replay. Deliberately different
    /// from [`Default`], which is the serde fallback for projects whose
    /// `cobolt.toml` predates 038 and therefore must stay effect-free.
    pub fn new_project_defaults() -> Self {
        Self {
            entrance_effect: "matrix-rain".into(),
            // Matrix-rain has its own 1500–4000 ms band (fly-through).
            entrance_ms: 2000,
            // 056 R74 — a project created by 1.80 makes responsive forms, with
            // the default breakpoint table written out where it can be edited.
            responsive: true,
            breakpoints: cobolt_forms::layout::breakpoints::to_text(
                &cobolt_forms::layout::defaults::default_breakpoints(),
            ),
            ..Self::default()
        }
    }
}

/// Serde fallback for a missing `[forms]` section or missing fields: NO
/// effects, so pre-038 projects behave exactly as before (038 R5).
impl Default for FormsConfig {
    fn default() -> Self {
        Self {
            theme: String::new(),
            entrance_effect: String::new(),
            entrance_ms: Self::default_entrance_ms(),
            entrance_easing: String::new(),
            exit_effect: String::new(),
            exit_ms: Self::default_exit_ms(),
            exit_easing: String::new(),
            entrance_on_restore: false,
            focus_ring: true,
            focus_ring_color: String::new(),
            focus_ring_pulse: false,
            responsive: false,
            breakpoints: String::new(),
            // No designation until a save records one from the form files.
            main_form: String::new(),
            main_form_seal: String::new(),
        }
    }
}

impl CoboltProject {
    /// The project's default form theme as an `Option`, treating empty as unset
    /// so it resolves to Liquid Glass (R3).
    pub fn form_theme_default(&self) -> Option<&str> {
        let t = self.forms.theme.trim();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    }

    /// The project's window ENTRANCE effect as a typed spec (038 R1).
    /// Durations clamp into the EFFECT's own bounds (matrix-rain runs
    /// 1500–4000 ms, everything else 100–3000 ms).
    pub fn entrance_fx(&self) -> cobolt_forms::window_fx::FxSpec {
        use cobolt_forms::window_fx::{Easing, FxSpec, WindowEffect};
        let effect = WindowEffect::from_str(&self.forms.entrance_effect);
        let (min_ms, max_ms) = effect.duration_bounds();
        FxSpec {
            effect,
            duration_ms: self.forms.entrance_ms.clamp(min_ms, max_ms),
            easing: Easing::from_str(&self.forms.entrance_easing),
        }
    }

    /// The project's window EXIT effect as a typed spec (038 R1).
    pub fn exit_fx(&self) -> cobolt_forms::window_fx::FxSpec {
        use cobolt_forms::window_fx::{Easing, FxSpec, WindowEffect};
        let effect = WindowEffect::from_str(&self.forms.exit_effect);
        let (min_ms, max_ms) = effect.duration_bounds();
        FxSpec {
            effect,
            duration_ms: self.forms.exit_ms.clamp(min_ms, max_ms),
            // Exits default to ease-in (accelerating away) when unset.
            easing: if self.forms.exit_easing.trim().is_empty() {
                cobolt_forms::window_fx::Easing::EaseIn
            } else {
                Easing::from_str(&self.forms.exit_easing)
            },
        }
    }
}

/// Per-project IDE appearance settings (colour theme + background image),
/// persisted in `cobolt.toml` so the look travels with the project.
///
/// Debug switches used to live here too; they are machine-local developer aids,
/// not project data, so they moved to
/// [`DebugSettings`](crate::debug_settings::DebugSettings) (Help → Debug
/// Settings). Their old keys in an existing `cobolt.toml` are ignored.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IdeSettings {
    /// Colour-theme id (see `crate::theme`). Empty / unknown → default theme.
    #[serde(default)]
    pub theme: String,
    /// Optional background image (relative to the project root, or absolute).
    #[serde(default)]
    pub background_image: String,
    /// Optional project icon image for Run Form / built app windows.
    #[serde(default)]
    pub project_icon: String,
    /// Background-image opacity, 0 (invisible) … 100 (fully opaque).
    #[serde(default = "default_bg_opacity")]
    pub background_opacity: u8,
    /// Run-Form inspector: when it detects suspicious behaviour, also write a
    /// process/memory dump to `inspector_dump_path` (console output is always on).
    #[serde(default = "default_true")]
    pub inspector_dump_enabled: bool,
    /// Where the inspector writes its dump file.
    #[serde(default = "default_inspector_dump_path")]
    pub inspector_dump_path: String,
    /// Suppress the "set up AI" invitation shown when the project is opened with
    /// no usable model or no configured agent. Set by the modal's
    /// "don't show again" checkbox.
    #[serde(default)]
    pub hide_ai_setup_prompt: bool,
    /// Debugger watch expressions, in the order the developer added them.
    ///
    /// Per project, because a watch is about THIS program's data: `WS-CUSTOMER`
    /// means nothing in the next project, and carrying it across would fill the
    /// pane with expressions that can only fail. Empty for an old project, so
    /// nothing needs upgrading.
    #[serde(default)]
    pub debug_watches: Vec<String>,
    /// The project's own appearance defaults per theme (spec 016 Q2).
    ///
    /// Keyed `"<theme id>/<glass style>"` — the two selectors in the Default
    /// Theme Settings modal — because a theme looks different under Neumorphic
    /// than under Liquid Glass and both are choices the project makes.
    ///
    /// The built-in style appliers are what PowerRustCOBOL *ships*; an entry
    /// here is what THIS project has decided they are, and it wins (operator,
    /// 2026-09-03). Empty for a project that has never opened the modal, so
    /// nothing needs upgrading and the shipped look is unchanged.
    #[serde(default)]
    pub theme_defaults: std::collections::BTreeMap<String, cobolt_forms::model::ThemeDefaults>,
    /// Which indexed-file engine this project's programs **create** files with:
    /// `"prcidxd1"`, `"redb"`, or empty for the runtime's own default.
    ///
    /// It governs creation only. A file that already exists names its engine in
    /// its own container magic and always opens with that one, so changing this
    /// can never put existing data out of reach — which is why it is safe to
    /// expose as a project setting at all.
    ///
    /// Empty for every project that predates the setting, so nothing upgrades.
    #[serde(default)]
    pub indexed_engine: String,
}

/// The `theme_defaults` key for a theme id and glass style.
///
/// One spelling, used by the writer and every reader — two hand-built keys that
/// differed by a space would silently give the modal and the theme switch
/// different tables.
pub fn theme_defaults_key(theme: Option<&str>, style: cobolt_forms::model::GlassStyle) -> String {
    let theme = theme.map(str::trim).filter(|t| !t.is_empty()).unwrap_or("default");
    format!("{theme}/{}", style.as_str())
}


fn default_bg_opacity() -> u8 {
    70
}

fn default_true() -> bool {
    true
}

/// Default dump location. Resolved per platform (`/tmp` on Linux/macOS,
/// `%TEMP%` on Windows) rather than hardcoded POSIX — a project created on
/// Windows would otherwise carry a path nothing can write to. An existing
/// project keeps whatever path it already has.
fn default_inspector_dump_path() -> String {
    cobolt_runtime::diag_path::diagnostics_file("prc_inspector_dump.txt")
        .display()
        .to_string()
}

impl Default for IdeSettings {
    fn default() -> Self {
        Self {
            theme: String::new(),
            background_image: String::new(),
            project_icon: String::new(),
            background_opacity: default_bg_opacity(),
            inspector_dump_enabled: default_true(),
            inspector_dump_path: default_inspector_dump_path(),
            hide_ai_setup_prompt: false,
            debug_watches: Vec::new(),
            theme_defaults: std::collections::BTreeMap::new(),
            indexed_engine: String::new(),
        }
    }
}


#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectMeta {
    pub name: String,
    /// Which shape of project file this is — see
    /// [`crate::project_upgrade`], which owns the number and the upgrades
    /// that raise it.
    ///
    /// **0 means "older than the first numbered structure"**, which is every
    /// project written before this field existed. The IDE never rewrites an
    /// older project's shape behind the developer's back: it offers the
    /// upgrade and leaves the file alone until they accept.
    #[serde(default)]
    pub structure: u32,
    /// Semantic version `major.minor.fix` (the three parts are edited
    /// separately in the Settings form and recomposed here).
    pub version: String,
    /// Relative path (from project root) to the main COBOL source file.
    pub main: String,
    /// Custom copyright line embedded in generated headers / distributions.
    #[serde(default)]
    pub copyright: String,
    /// Short license identifier (e.g. "MIT", "Apache-2.0", "Proprietary").
    #[serde(default)]
    pub license_model: String,
    /// Full license text (editable).
    #[serde(default)]
    pub license_text: String,
    /// Destination folder of the project — where the deliverable is installed.
    /// Empty means [`DEFAULT_DESTINATION_FOLDER`].
    #[serde(default)]
    pub destination_folder: String,
    /// The PowerRustCOBOL version that last ran a FULL build of this project.
    ///
    /// Empty for a project that has never had one — including every project
    /// created before this field existed. Only a full build writes it, because
    /// only a full build guarantees nothing compiled by an older version
    /// survives in the output. When the running IDE is newer than this, the
    /// developer is offered a full build before running (see
    /// [`ProjectMeta::build_is_stale_for`]).
    #[serde(default)]
    pub built_with_version: String,
    /// What the project builds (WASM-001): a Desktop application (every project
    /// made before kinds existed, and the default), a Web application or a
    /// Mobile one. Fixed when the project is created (WASM-001 Q7). A Desktop
    /// project writes nothing, so its manifest is what it always was.
    #[serde(default, skip_serializing_if = "ProjectKind::is_desktop")]
    pub kind: ProjectKind,
    /// One line on what the project is, from New Project (WASM-001 R3).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The default locale of the application, such as `pt-BR` (WASM-001 R3).
    /// Empty when none was chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub locale: String,
    /// The default currency code of FORMAT, such as `BRL` (spec 109 T2.2). Empty when none was chosen.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub currency: String,
}

/// Where a build installs the deliverable when the project does not say.
///
/// `dist/` is the conventional name, and the project scaffold already creates
/// it. The old default was the project's own name, which produced a folder
/// looking like a second copy of the project and left `dist/` empty forever.
pub const DEFAULT_DESTINATION_FOLDER: &str = "dist";

impl ProjectMeta {
    /// Parse a `x.y.z` version into comparable parts, tolerating extra parts
    /// and non-numeric junk (which sorts as 0).
    fn version_triple(v: &str) -> (u32, u32, u32) {
        let mut it = v
            .trim()
            .split(['.', '-', '+'])
            .map(|p| p.parse::<u32>().unwrap_or(0));
        (
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    }

    /// Does this project need a full build before it is run under `current`?
    ///
    /// True whenever the running PowerRustCOBOL is a DIFFERENT version from the
    /// one that last fully built the project — any of major, minor or fix —
    /// including the case of a project that has never had a full build, which
    /// covers everything created before the stamp existed.
    ///
    /// It used to flag only a NEWER running version, on the reasoning that
    /// rebuilding cannot un-write what a newer version produced. That reasoning
    /// was wrong in the direction that matters: after a downgrade the output
    /// was built by a compiler the running IDE is not, and "this output came
    /// from a version I am not" is exactly the thing the prompt exists to say.
    /// Difference, not order (operator, 2026-08-11).
    pub fn build_is_stale_for(&self, current: &str) -> bool {
        Self::version_triple(current) != Self::version_triple(&self.built_with_version)
    }

    /// Has this project ever recorded a full build?
    ///
    /// Only a full build stamps the version, so an empty stamp means no build
    /// of this project has ever finished — which is the state every project is
    /// in the moment it is created.
    pub fn has_recorded_build(&self) -> bool {
        !self.built_with_version.trim().is_empty()
    }

    /// Was this project last fully built by a **different** PowerRustCOBOL —
    /// as opposed to never having been built at all?
    ///
    /// [`Self::build_is_stale_for`] answers "does this need a full build", and
    /// a never-built project does. That is the right answer for the Build
    /// button and the wrong one for the Run prompt, which says the output came
    /// from an older version: a project created seconds ago by the running IDE
    /// has no output at all, so telling its author it "was built by an older
    /// PowerRustCOBOL" is simply false — and it said so on every single Run,
    /// which is the first thing a new user saw (user report, 2026-08-21).
    ///
    /// The prompt exists because an incremental build can link objects an older
    /// version produced. Nothing was ever produced here, so there is nothing to
    /// warn about.
    pub fn built_by_a_different_version(&self, current: &str) -> bool {
        self.has_recorded_build() && self.build_is_stale_for(current)
    }

    /// What to show for "last built with" — never blank.
    pub fn built_with_display(&self) -> &str {
        let v = self.built_with_version.trim();
        if v.is_empty() {
            "never fully built"
        } else {
            v
        }
    }

    /// The folder a build installs into — never empty.
    ///
    /// Before 1.60.27 the default was the project's own NAME, written into
    /// every `.project.toml` at creation. That is not a choice anyone made, so
    /// it is treated as unset and those projects deliver into `dist/` like new
    /// ones. A destination the developer actually picked — anything other than
    /// the project name — is always honoured. Mirrors the compiler's copy;
    /// both must answer "where does this build go" the same way.
    pub fn destination_folder_or_default(&self) -> &str {
        let chosen = self.destination_folder.trim();
        if chosen.is_empty() {
            return DEFAULT_DESTINATION_FOLDER;
        }
        let legacy_default = self.name.strip_suffix(".project").unwrap_or(&self.name);
        if chosen.eq_ignore_ascii_case(legacy_default) {
            return DEFAULT_DESTINATION_FOLDER;
        }
        chosen
    }

    /// Parse `version` into `(major, minor, fix)`, tolerating missing parts.
    pub fn version_parts(&self) -> (u32, u32, u32) {
        let mut it = self
            .version
            .split('.')
            .map(|s| s.trim().parse::<u32>().unwrap_or(0));
        (
            it.next().unwrap_or(1),
            it.next().unwrap_or(0),
            it.next().unwrap_or(0),
        )
    }
    /// Recompose `version` from its three parts.
    pub fn set_version_parts(&mut self, major: u32, minor: u32, fix: u32) {
        self.version = format!("{major}.{minor}.{fix}");
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ProjectFiles {
    /// Hand-written pure COBOL-85 ("Common Code") — editable, CALLed by forms.
    #[serde(default)]
    pub sources: Vec<String>, // relative paths
    #[serde(default)]
    pub forms: Vec<String>,
    #[serde(default)]
    pub assets: Vec<String>,
    /// Documentation files (Markdown, text, PDF, …).
    #[serde(default)]
    pub documentation: Vec<String>,
    /// RAD-generated COBOL (output of the form designer) — **read-only**.
    #[serde(default)]
    pub generated: Vec<String>,
    /// Indexed-file definitions (`.cidx`) — edited in the Indexed File Editor.
    #[serde(default)]
    pub indexed: Vec<String>,
    /// The Backend part of a Web or Mobile project (WASM-001 R7): its COBOL
    /// programs and copybooks, under `backend/`. Written only when there is
    /// one, so a Desktop manifest is unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backend: Vec<String>,
    /// Visual Insights (spec 117 §3.2): the insight drafts (`insights/<id>/insight.cins`), the
    /// data sources (`insights/datasources/*.cdsrc`) and the semantic models
    /// (`insights/models/*.csem`). Written only when there are some, so a project without
    /// insights is unchanged.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub insights: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub datasources: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<String>,
    /// The prep flows (`insights/flows/*.cflow`, spec 118 R1): curated datasets built as graphs.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flows: Vec<String>,
    /// The reference tables (`insights/reference/`, spec 118 T11): each a `.cref` and the CSV it names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub references: Vec<String>,
}

/// The Visual Insights lists of `[files]` (spec 117 §3.2, spec 118 R1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InsightList {
    Insights,
    Datasources,
    Models,
    Flows,
    References,
}

impl InsightList {
    /// Is `rel` inside an insight's version folder (`insights/<id>/versions/…`)? Those files are
    /// frozen and the IDE's: no `[files]` list names them (plan §9, T8).
    pub fn is_frozen(rel: &str) -> bool {
        let rel = rel.replace('\\', "/");
        let segs: Vec<&str> = rel.split('/').collect();
        segs.len() > 3 && segs[0] == "insights" && segs[2] == "versions"
    }

    /// The list a file belongs in by its extension: `.cins`, `.cdsrc`, `.csem` or `.cflow`. A file inside a
    /// version folder is frozen, the IDE's, and in none (plan §9, T8).
    pub fn of_path(rel: &str) -> Option<InsightList> {
        if InsightList::is_frozen(rel) {
            return None;
        }
        let rel = rel.replace('\\', "/");
        match Path::new(&rel).extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() {
            Some("cins") => Some(InsightList::Insights),
            Some("cdsrc") => Some(InsightList::Datasources),
            Some("csem") => Some(InsightList::Models),
            Some("cflow") => Some(InsightList::Flows),
            Some("cref" | "cconn") => Some(InsightList::References),
            // A reference table's data travels with its descriptor.
            Some("csv") if rel.strip_prefix("insights/reference/").is_some_and(|n| !n.is_empty() && !n.contains('/')) => Some(InsightList::References),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RuntimeConfig {
    /// Force fixed-format COBOL parsing (auto-detected when false).
    pub fixed_format: bool,
}

impl Default for RuntimeConfig {
    fn default() -> Self {
        Self {
            fixed_format: false,
        }
    }
}

impl CoboltProject {
    /// Create a blank project with sensible defaults.
    pub fn new(name: impl Into<String>, main: impl Into<String>) -> Self {
        let name_str = name.into();
        // `dist/` — the conventional name for "what you hand over", and the
        // folder the project scaffold already creates. It used to default to
        // the project's own name, which put the deliverable in a folder that
        // looked like a second copy of the project and left the scaffolded
        // `dist/` permanently empty.
        let destination_folder = DEFAULT_DESTINATION_FOLDER.to_string();
        Self {
            project: ProjectMeta {
                name: name_str,
                // Born current: a new project needs no upgrade, ever.
                structure: crate::project_upgrade::CURRENT_STRUCTURE,
                version: "1.0.0".into(),
                main: main.into(),
                copyright: String::new(),
                license_model: String::new(),
                license_text: String::new(),
                destination_folder,
                // Never fully built yet — the first full build stamps it.
                built_with_version: String::new(),
                kind: ProjectKind::Desktop,
                description: String::new(),
                locale: String::new(),
                currency: String::new(),
            },
            files: ProjectFiles::default(),
            runtime: RuntimeConfig::default(),
            ide: IdeSettings::default(),
            forms: FormsConfig::new_project_defaults(),
            ai: ProjectAiSettings::new(),
            user_controls: Vec::new(),
            crates: Vec::new(),
            integrations: ProjectIntegrationSettings::default(),
            rag: RagSettings::default(),
            agents: AgentsSettings::default(),
            sql_connections: Vec::new(),
            links: LinksSettings::default(),
            desktop: None,
            web: None,
            mobile: None,
            backend: None,
            security: None,
            insights: Default::default(),
        }
    }

    // ── Project kind (WASM-001) ───────────────────────────────────────────────

    /// What the project builds.
    pub fn kind(&self) -> ProjectKind {
        self.project.kind
    }

    /// The category the project's forms are listed under: Forms, WebForms or
    /// MobileForms, by kind.
    pub fn forms_category(&self) -> Category {
        Category::forms_for(self.project.kind)
    }

    /// The fixed top nodes of the project tree, in display order, for this
    /// project's kind (WASM-001 R11, R12). A Desktop project that has gained a
    /// Backend with its first insight (spec 117 T14) shows it after Forms.
    pub fn top_categories(&self) -> Vec<Category> {
        let mut top = Category::top_for(self.project.kind);
        if self.project.kind.is_desktop() && self.needs_backend() {
            let at = top.iter().position(|c| *c == Category::Forms).map_or(0, |i| i + 1);
            top.insert(at, Category::Backend);
        }
        top
    }

    /// Does this project have a Backend part: a Web or Mobile project, or a
    /// Desktop project with a Visual Insight, whose service runs there (spec
    /// 117 D3, T14). `ProjectKind::has_backend` keeps its meaning, the kind's own.
    pub fn needs_backend(&self) -> bool {
        self.project.kind.needs_backend(!self.files.insights.is_empty())
    }

    /// The category a kind of file belongs to in **this** project: a form is
    /// Forms, WebForms or MobileForms by the project's kind.
    pub fn category_of_kind(&self, kind: FileKind) -> Category {
        match kind {
            FileKind::Form => self.forms_category(),
            other => Category::of_kind(other),
        }
    }

    /// The category a project-relative path belongs to in **this** project:
    /// by extension, except that a COBOL file under `backend/` in a project
    /// with a Backend ([`CoboltProject::needs_backend`]) is the Backend's, not
    /// Common Code.
    pub fn category_of_path(&self, rel: &str) -> Category {
        let by_extension = self.category_of_kind(FileKind::from_path(rel));
        let top = rel.replace('\\', "/");
        let in_backend = top
            .split('/')
            .next()
            .is_some_and(|seg| seg.eq_ignore_ascii_case(Category::Backend.root_subdir()))
            && top.contains('/');
        if self.needs_backend() && in_backend && by_extension == Category::CommonCode {
            Category::Backend
        } else {
            by_extension
        }
    }

    /// May a file of `kind` be put in `dest` of **this** project (a drop on a
    /// folder, WASM-001 R13)? Its own category, or — in a project with a
    /// Backend — COBOL into the Backend.
    pub fn category_accepts(&self, dest: Category, kind: FileKind) -> bool {
        self.category_of_kind(kind) == dest
            || (dest == Category::Backend && self.needs_backend() && kind == FileKind::Source)
    }

    /// The `[web]` settings, or the defaults when the manifest has none.
    pub fn web_settings(&self) -> WebSettings {
        self.web.clone().unwrap_or_default()
    }

    /// The `[web]` settings to edit; the table is created with its defaults.
    pub fn web_settings_mut(&mut self) -> &mut WebSettings {
        self.web.get_or_insert_with(WebSettings::default)
    }

    /// The `[mobile]` settings, if the project is a Mobile one with them.
    pub fn mobile_settings(&self) -> Option<&MobileSettings> {
        self.mobile.as_ref()
    }

    /// The `[backend]` settings to edit; the table is created empty.
    pub fn backend_settings_mut(&mut self) -> &mut BackendSettings {
        self.backend.get_or_insert_with(BackendSettings::default)
    }

    // ── File membership helpers ───────────────────────────────────────────────

    /// Adopt the COBOL files that sit under `backend/` on disk but that the
    /// manifest does not list (a program or copybook written outside the IDE).
    /// Only a project with a Backend has one to adopt into: a Web or Mobile
    /// project, or a Desktop project with an insight (spec 117 T14). The
    /// adopted paths are returned, in sorted order.
    ///
    /// `backend/generated/` is never adopted: the identity programs and the
    /// insights' INSIGHT-SERVICE and data programs are rewritten there by every
    /// run and build, which read the whole folder; listed, Check compiled each
    /// on its own and reported the programs they call as unknown, so Publish
    /// failed (T45). Entries an earlier IDE listed there are dropped — the only
    /// thing ever removed.
    pub fn adopt_backend_files(&mut self, root: &Path) -> Vec<String> {
        let generated = format!("{}/generated/", Category::Backend.root_subdir());
        self.files.backend.retain(|rel| !rel.replace('\\', "/").starts_with(&generated));
        if !self.needs_backend() {
            return Vec::new();
        }
        let generated_dir = root.join(Category::Backend.root_subdir()).join("generated");
        let mut found = Vec::new();
        let mut stack = vec![root.join(Category::Backend.root_subdir())];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&dir) else { continue };
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_dir() {
                    if p != generated_dir {
                        stack.push(p);
                    }
                } else if let Ok(rel) = p.strip_prefix(root) {
                    let rel = rel.to_string_lossy().replace('\\', "/");
                    let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                    if matches!(ext.as_str(), "cbl" | "cob" | "cpy") && !self.files.backend.contains(&rel) {
                        found.push(rel);
                    }
                }
            }
        }
        found.sort();
        for rel in &found {
            self.add_file(rel);
        }
        found
    }

    /// Add a file to the appropriate list (deduplicates), routed by `Category`
    /// (so a `.cbl` can be added as Common Code even though its extension is the
    /// same as a generated file).
    pub fn add_file_to(&mut self, rel: &str, category: Category) {
        // External Crates holds registered crates, not tracked files — its
        // add action is the dialog, never a file (spec 044 R3).
        if matches!(category, Category::ExternalCrates | Category::SqlConnections) {
            return;
        }
        // Visual Insights files have their own three lists.
        if category == Category::Insights {
            if let Some(list) = InsightList::of_path(rel) {
                self.add_to_insight_list(rel, list);
            }
            return;
        }
        let rel = rel.replace('\\', "/");
        let list = self.list_mut(category);
        if !list.contains(&rel) {
            list.push(rel);
        }
    }

    /// Add a file, routing it to a category by its extension (and, in a Web or
    /// Mobile project, by the `backend/` folder).
    pub fn add_file(&mut self, rel: &str) {
        // A draft, a data source or a model goes to its own list, never to Assets; a version's
        // frozen files go to none.
        if InsightList::is_frozen(rel) {
            return;
        }
        if let Some(list) = InsightList::of_path(rel) {
            self.add_to_insight_list(rel, list);
            return;
        }
        let category = self.category_of_path(rel);
        self.add_file_to(rel, category);
    }

    /// Track a Visual Insights file in one of its `[files]` lists (spec 117 §3.2). Its tree
    /// category comes with the Visual Insights node.
    pub fn add_to_insight_list(&mut self, rel: &str, list: InsightList) {
        let rel = rel.replace('\\', "/");
        let files = match list {
            InsightList::Insights => &mut self.files.insights,
            InsightList::Datasources => &mut self.files.datasources,
            InsightList::Models => &mut self.files.models,
            InsightList::Flows => &mut self.files.flows,
            InsightList::References => &mut self.files.references,
        };
        if !files.contains(&rel) {
            files.push(rel);
        }
    }

    /// Register a RAD-generated COBOL file (read-only). Also removes it from the
    /// editable Common Code list if it had been tracked there.
    pub fn add_generated(&mut self, rel: &str) {
        let rel = rel.replace('\\', "/");
        self.files.sources.retain(|f| f != &rel);
        if !self.files.generated.contains(&rel) {
            self.files.generated.push(rel);
        }
    }

    fn list_mut(&mut self, category: Category) -> &mut Vec<String> {
        match category {
            // The three forms categories are one list: a project has one kind,
            // so one of them is shown, and every reader of the manifest —
            // the compiler, the main-form seal, the tools — reads `forms`.
            Category::Forms | Category::WebForms | Category::MobileForms => &mut self.files.forms,
            Category::CommonCode => &mut self.files.sources,
            Category::Assets => &mut self.files.assets,
            Category::Documentation => &mut self.files.documentation,
            Category::Generated => &mut self.files.generated,
            Category::IndexedFiles => &mut self.files.indexed,
            Category::Backend => &mut self.files.backend,
            // Unreachable: `add_file_to` returns before routing here, and no
            // `FileKind` maps to the category (spec 044 R3 — crates ≠ files).
            Category::ExternalCrates | Category::SqlConnections | Category::Insights => {
                unreachable!("{category:?} is not a file category")
            }
        }
    }

    /// Remove a file from whichever list it belongs to.
    pub fn remove_file(&mut self, rel: &str) {
        let rel = rel.replace('\\', "/");
        self.files.sources.retain(|f| f != &rel);
        self.files.forms.retain(|f| f != &rel);
        self.files.assets.retain(|f| f != &rel);
        self.files.documentation.retain(|f| f != &rel);
        self.files.generated.retain(|f| f != &rel);
        self.files.indexed.retain(|f| f != &rel);
        self.files.backend.retain(|f| f != &rel);
        self.files.insights.retain(|f| f != &rel);
        self.files.datasources.retain(|f| f != &rel);
        self.files.models.retain(|f| f != &rel);
        self.files.flows.retain(|f| f != &rel);
        self.files.references.retain(|f| f != &rel);
    }

    /// Every tracked file list, mutably (spec 033 folder ops iterate all of them).
    fn all_lists_mut(&mut self) -> [&mut Vec<String>; 12] {
        let ProjectFiles {
            sources,
            forms,
            assets,
            documentation,
            generated,
            indexed,
            backend,
            insights,
            datasources,
            models,
            flows,
            references,
        } = &mut self.files;
        [sources, forms, assets, documentation, generated, indexed, backend, insights, datasources, models, flows, references]
    }

    /// Rewrite every tracked path under the folder `old_dir` to sit under
    /// `new_dir` instead (folder rename/move). Both are project-relative,
    /// forward-slash directory paths without a trailing slash. All rewritten
    /// paths stay relative (spec 033, R4, R21).
    pub fn rename_prefix(&mut self, old_dir: &str, new_dir: &str) {
        let old_dir = old_dir.replace('\\', "/");
        let new_dir = new_dir.replace('\\', "/");
        if old_dir.is_empty() || old_dir == new_dir {
            return;
        }
        let prefix = format!("{old_dir}/");
        for list in self.all_lists_mut() {
            for entry in list.iter_mut() {
                if let Some(rest) = entry.strip_prefix(&prefix) {
                    *entry = format!("{new_dir}/{rest}");
                } else if *entry == old_dir {
                    // A tracked entry that *is* the directory (rare).
                    *entry = new_dir.clone();
                }
            }
        }
    }

    /// Rewrite a single tracked file path from `old_rel` to `new_rel` (drag-drop
    /// move). Preserves the list (category) it was in. Both stay relative
    /// (spec 033, R9, R21).
    pub fn move_entry(&mut self, old_rel: &str, new_rel: &str) {
        let old_rel = old_rel.replace('\\', "/");
        let new_rel = new_rel.replace('\\', "/");
        if old_rel == new_rel {
            return;
        }
        for list in self.all_lists_mut() {
            for entry in list.iter_mut() {
                if *entry == old_rel {
                    *entry = new_rel.clone();
                }
            }
        }
    }

    /// Remove and return every tracked file whose path sits under the folder
    /// `dir` (recursive folder delete). Returned paths are relative — the caller
    /// uses them to close editor tabs / views (spec 033, R6).
    pub fn drain_under(&mut self, dir: &str) -> Vec<String> {
        let dir = dir.replace('\\', "/");
        if dir.is_empty() {
            return Vec::new();
        }
        let prefix = format!("{dir}/");
        let mut removed = Vec::new();
        for list in self.all_lists_mut() {
            list.retain(|entry| {
                let under = entry.starts_with(&prefix) || *entry == dir;
                if under {
                    removed.push(entry.clone());
                }
                !under
            });
        }
        removed
    }

    /// True if `rel` is tracked by the project.
    pub fn contains(&self, rel: &str) -> bool {
        let rel = rel.replace('\\', "/");
        self.all_files().any(|f| f == rel)
    }

    /// True if `rel` is RAD-generated (read-only). Robust against legacy projects
    /// that tracked generated `.cbl` in `sources`: a `.cbl` whose stem matches a
    /// tracked `.cfrm` form is treated as generated.
    pub fn is_generated(&self, rel: &str) -> bool {
        let rel = rel.replace('\\', "/");
        if self.files.generated.iter().any(|f| f == &rel) {
            return true;
        }
        let stem = Path::new(&rel).file_stem().and_then(|s| s.to_str());
        let is_cobol = FileKind::from_path(&rel) == FileKind::Source;
        if is_cobol && stem.is_some() {
            let stem = stem.unwrap();
            if self
                .files
                .forms
                .iter()
                .any(|form| Path::new(form).file_stem().and_then(|s| s.to_str()) == Some(stem))
            {
                return true;
            }
            // `generated/<stem>-indexed.cbl` from a `.cidx` definition.
            if stem.ends_with("-indexed") {
                let base = stem.strip_suffix("-indexed").unwrap_or(stem);
                if self
                    .files
                    .indexed
                    .iter()
                    .any(|cidx| Path::new(cidx).file_stem().and_then(|s| s.to_str()) == Some(base))
                {
                    return true;
                }
            }
        }
        false
    }

    /// Files in a given UI category (Generated is overlaid on Common Code in the
    /// tree, so callers usually iterate CommonCode + Generated separately).
    pub fn files_in(&self, category: Category) -> &[String] {
        match category {
            Category::Forms | Category::WebForms | Category::MobileForms => &self.files.forms,
            Category::CommonCode => &self.files.sources,
            Category::Assets => &self.files.assets,
            Category::Documentation => &self.files.documentation,
            Category::Generated => &self.files.generated,
            Category::IndexedFiles => &self.files.indexed,
            Category::Backend => &self.files.backend,
            // Crates are pins, not tracked files (spec 044 R3); the tree
            // renders them from `self.crates` instead.
            Category::ExternalCrates => &[],
            // SQL connections are entries of the project file (spec 087 R33).
            Category::SqlConnections => &[],
            // Three lists, shown as rows (spec 117 §3.1).
            Category::Insights => &[],
        }
    }

    /// All tracked files as relative path strings.
    pub fn all_files(&self) -> impl Iterator<Item = &str> {
        self.files
            .sources
            .iter()
            .chain(self.files.forms.iter())
            .chain(self.files.indexed.iter())
            .chain(self.files.assets.iter())
            .chain(self.files.documentation.iter())
            .chain(self.files.generated.iter())
            .chain(self.files.backend.iter())
            .chain(self.files.insights.iter())
            .chain(self.files.datasources.iter())
            .chain(self.files.models.iter())
            .chain(self.files.flows.iter())
            .chain(self.files.references.iter())
            .map(|s| s.as_str())
    }

    /// Whether the project is compilable: it must contain at least one pure
    /// COBOL-85 program (hand-written or generated) **or** at least one form.
    pub fn is_compilable(&self) -> bool {
        !self.files.sources.is_empty()
            || !self.files.generated.is_empty()
            || !self.files.forms.is_empty()
    }
}

// ── Element status (the tree "semaphore") ──────────────────────────────────────

/// A traffic-light status shown to the left of each tree element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ElementStatus {
    /// Green — tested/compiled successfully and unchanged since.
    Tested,
    /// Yellow — changed since the last successful test (or never tested).
    #[default]
    Changed,
    /// Red — an issue was found / compilation or check failed.
    Failed,
}

impl ElementStatus {
    /// `(r, g, b)` for the status dot.
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            ElementStatus::Tested => (40, 200, 70),   // green
            ElementStatus::Changed => (245, 200, 30), // yellow
            ElementStatus::Failed => (235, 55, 55),   // red
        }
    }
    /// Hover text key idea (tooltip).
    pub fn tooltip(self) -> &'static str {
        match self {
            ElementStatus::Tested => "Tested OK",
            ElementStatus::Changed => "Changed — not tested",
            ElementStatus::Failed => "Issue / failed",
        }
    }
}

// ── Category (the IDE's fixed top-level tree nodes) ─────────────────────────────

/// The fixed top-level categories shown in the project tree. The IDE owns these
/// nodes; developers only add sub-entries within a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Category {
    /// A Desktop project's forms (`forms/`).
    Forms,
    /// A Web project's forms (`webforms/`) — the same list as [`Category::Forms`]
    /// under another name, folder and icon: a project has one kind (WASM-001 R12).
    WebForms,
    /// A Mobile project's forms (`mobileforms/`).
    MobileForms,
    /// The Backend part of a Web or Mobile project (`backend/`): its COBOL
    /// programs and copybooks (WASM-001 R12).
    Backend,
    /// Indexed-file definitions (`.cidx`).
    IndexedFiles,
    /// The project's named SQL connections (spec 087 R33) — one row per
    /// `[[sql-connections]]` entry, not a file list; a row opens the
    /// connection editor and the `[+]` adds one.
    SqlConnections,
    CommonCode,
    /// Visual Insights (spec 117 §3.1, plan D4): the project's data sources, semantic models and
    /// insights, as three groups of rows read from their `[files]` lists, not a file tree.
    Insights,
    /// RAD output — its own read-only top category (one file per form).
    Generated,
    /// Registered third-party Rust crates (spec 044) — one node per pin, not
    /// a file list; its rows come from `CoboltProject::crates` and its `[+]`
    /// opens the External Crates dialog instead of a file picker.
    ExternalCrates,
    Assets,
    Documentation,
}

impl Category {
    /// The fixed top categories, in display order. `Generated` is IDE-owned and
    /// read-only (developers cannot add to it — forms populate it). External
    /// Crates sits after it, before Assets (spec 044 R1/Q5).
    pub const TOP: [Category; 9] = [
        Category::Forms,
        Category::IndexedFiles,
        // Spec 087 R33 — right after Indexed Files.
        Category::SqlConnections,
        Category::CommonCode,
        // Spec 117 §3.1 — after Common Code, before Generated Code, in every kind.
        Category::Insights,
        Category::Generated,
        Category::ExternalCrates,
        Category::Assets,
        Category::Documentation,
    ];

    /// The fixed top nodes of a project of `kind`, in display order
    /// (WASM-001 R11, R12). A Desktop project shows [`Category::TOP`], exactly
    /// as before; a Web or Mobile project shows its forms node and the Backend
    /// in place of Forms, and the rest (Q1).
    pub fn top_for(kind: ProjectKind) -> Vec<Category> {
        if kind.is_desktop() {
            return Category::TOP.to_vec();
        }
        let mut top = vec![Category::forms_for(kind), Category::Backend];
        top.extend(Category::TOP.iter().copied().filter(|c| *c != Category::Forms));
        top
    }

    /// The forms node of a project of `kind`.
    pub fn forms_for(kind: ProjectKind) -> Category {
        match kind {
            ProjectKind::Desktop => Category::Forms,
            ProjectKind::Web => Category::WebForms,
            ProjectKind::Mobile => Category::MobileForms,
        }
    }

    /// Is this a project's forms node (Forms, WebForms or MobileForms)? The
    /// three behave alike: the same list, the same designer, the same events.
    pub fn is_forms(self) -> bool {
        matches!(self, Category::Forms | Category::WebForms | Category::MobileForms)
    }

    /// True if developers may add files to this category (Generated is populated
    /// by the form designer only).
    pub fn is_addable(self) -> bool {
        !matches!(self, Category::Generated)
    }

    /// The category's root subdirectory (project-relative), where its files and
    /// folders live on disk. Assets and Documentation have their own resolvers in
    /// the panel (legacy-case fallbacks); this returns their canonical names.
    pub fn root_subdir(self) -> &'static str {
        match self {
            Category::Forms => "forms",
            Category::WebForms => "webforms",
            Category::MobileForms => "mobileforms",
            Category::Backend => "backend",
            Category::IndexedFiles => "indexed",
            // No folder: the definitions live in the project file. The name
            // only keys the tree's state; `from_root_component` never maps a
            // folder to this category.
            Category::SqlConnections => "sql-connections",
            Category::CommonCode => "src",
            // Where its files live; the tree shows rows, not this folder.
            Category::Insights => "insights",
            Category::Generated => "generated",
            Category::ExternalCrates => cobolt_compiler::external_crates::VENDOR_SUBDIR,
            Category::Assets => "Assets",
            Category::Documentation => cobolt_agents::project_knowledge::KNOWLEDGE_BASE_ROOT,
        }
    }

    /// Route a path to a category by extension.
    pub fn of_path(path: &str) -> Category {
        Category::of_kind(FileKind::from_path(path))
    }

    /// The category a file kind belongs to (its "home" category).
    pub fn of_kind(kind: FileKind) -> Category {
        match kind {
            FileKind::Form => Category::Forms,
            FileKind::Indexed => Category::IndexedFiles,
            FileKind::Source => Category::CommonCode,
            FileKind::Documentation => Category::Documentation,
            FileKind::Asset => Category::Assets,
        }
    }

    /// The category whose root subdir is the top component of `dir_rel`, if any.
    pub fn from_root_component(dir_rel: &str) -> Option<Category> {
        let top = dir_rel.replace('\\', "/");
        let top = top.split('/').next().unwrap_or("");
        Category::TOP
            .into_iter()
            .chain([Category::WebForms, Category::MobileForms, Category::Backend])
            .filter(|c| !matches!(c, Category::SqlConnections | Category::Insights))
            .find(|c| c.root_subdir().eq_ignore_ascii_case(top))
    }

    // NOTE: Visual icons for the project tree are hand-written vector shapes
    // (see panels/project.rs: tree_icon + draw_*_icon). These emoji strings
    // are intentionally removed for cross-OS / font-independent rendering.
}

// ── FileKind ──────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Source,
    Form,
    Indexed,
    Asset,
    Documentation,
}

impl FileKind {
    pub fn from_path(path: &str) -> Self {
        let ext = Path::new(path)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        match ext.as_str() {
            "cbl" | "cob" | "cpy" => FileKind::Source,
            e if cobolt_compiler::project_kind::is_form_extension(e) => FileKind::Form,
            "cidx" => FileKind::Indexed,
            "md" | "markdown" | "txt" | "rst" | "adoc" | "pdf" | "html" | "htm" => {
                FileKind::Documentation
            }
            _ => FileKind::Asset,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            FileKind::Source => "Common Code",
            FileKind::Form => "Forms",
            FileKind::Indexed => "Indexed Files",
            FileKind::Asset => "Assets",
            FileKind::Documentation => "Knowledge Base",
        }
    }

    // Visual icons are drawn with vectors in the project tree (see panels/project.rs).
    // Emoji versions removed for portability across OSes and font configurations.
}

// ── Recursive resource discovery ────────────────────────────────────────────
//
// Every project resource type has exactly one canonical top-level folder
// (`Category::root_subdir`), and the developer is free to nest subfolders
// under it (`forms/Common/textboxes-form.cfrm` is exactly as valid as
// `forms/textboxes-form.cfrm`). A lookup that only checks the top level of
// that folder — or that trusts a possibly-stale in-memory file list instead
// of the real folder on disk — silently fails to find a resource sitting
// right there in the project tree. These helpers always re-walk the actual
// folder, at any depth, and match leniently enough to survive a small typo
// in the name being searched for (operator, 2026-08-01).

/// Recursively collect every file under `project_dir/category.root_subdir()`,
/// as project-relative paths using `/` separators, at any nesting depth.
/// Returns an empty list if the folder does not exist.
/// WASM-001 Q2, plan D-T15b: the name a form file takes in a project of
/// `kind` when its extension names another kind — `webforms/x.cfrm`, made by
/// 2.0.x in a Web project, becomes `webforms/x.wcfrm`. `None` when the name
/// already matches the kind, or `rel` is not a form file. Only the extension
/// changes; the folder and the stem stay.
pub fn form_rename_for_kind(rel: &str, kind: ProjectKind) -> Option<String> {
    let path = Path::new(rel);
    let named = ProjectKind::of_form_extension(path.extension()?.to_str()?)?;
    if named == kind {
        return None;
    }
    Some(path.with_extension(kind.form_extension()).to_string_lossy().replace('\\', "/"))
}

pub fn recursive_category_files(project_dir: &Path, category: Category) -> Vec<String> {
    // The forms of a project sit in `forms/`, `webforms/` or `mobileforms/` by
    // its kind; asked for "Forms", the walk covers whichever the project has
    // (a project has one), so a caller never needs to know the kind.
    let roots: &[Category] = if category.is_forms() {
        &[Category::Forms, Category::WebForms, Category::MobileForms]
    } else {
        std::slice::from_ref(&category)
    };
    let mut out = Vec::new();
    for c in roots {
        collect_files_recursive(project_dir, &project_dir.join(c.root_subdir()), &mut out);
    }
    out.sort();
    out
}

fn collect_files_recursive(project_dir: &Path, dir: &Path, out: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_files_recursive(project_dir, &path, out);
        } else if let Ok(rel) = path.strip_prefix(project_dir) {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// Best-effort match of `needle` (free text — a developer request or a
/// delegated task's objective — that names a resource somewhere inside it)
/// against `candidates` (project-relative paths, typically from
/// [`recursive_category_files`]). Never assumes the resource sits directly
/// under the top-level folder: every candidate, at any depth, is considered
/// equally. Tried in order, cheapest and most exact first:
///
/// 1. the candidate's full relative path appears verbatim in `needle` (case-insensitive);
/// 2. the candidate's bare file name appears verbatim in `needle` (case-insensitive);
/// 3. a whitespace-delimited token of `needle`, normalized (lowercased, with
///    `-`/`_`/`.`/`/` and other punctuation stripped), is within a small edit
///    distance of the candidate's own normalized path or file name — enough
///    to survive one missing/extra/substituted character (e.g. a developer
///    typing "texboxes-form.cfrm" for "textboxes-form.cfrm").
///
/// Returns the single closest candidate, or `None` if nothing clears the bar.
pub fn best_resource_match<'a>(needle: &str, candidates: &'a [String]) -> Option<&'a str> {
    let needle_lower = needle.to_ascii_lowercase();

    if let Some(hit) = candidates
        .iter()
        .find(|c| needle_lower.contains(&c.to_ascii_lowercase()))
    {
        return Some(hit.as_str());
    }

    if let Some(hit) = candidates.iter().find(|c| {
        Path::new(c.as_str())
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| needle_lower.contains(&name.to_ascii_lowercase()))
    }) {
        return Some(hit.as_str());
    }

    let tokens: Vec<String> = needle_lower
        .split_whitespace()
        .map(normalize_resource_name)
        .filter(|t| t.len() >= 5)
        .collect();
    let mut best: Option<(&str, usize)> = None;
    for candidate in candidates {
        let path_norm = normalize_resource_name(candidate);
        let name_norm = Path::new(candidate.as_str())
            .file_name()
            .and_then(|n| n.to_str())
            .map(normalize_resource_name)
            .unwrap_or_default();
        for token in &tokens {
            for norm in [path_norm.as_str(), name_norm.as_str()] {
                if norm.is_empty() {
                    continue;
                }
                let distance = levenshtein_distance(token, norm);
                let threshold = (norm.len().max(token.len()) / 6).max(1).min(2);
                if distance <= threshold
                    && best.as_ref().is_none_or(|(_, best_distance)| distance < *best_distance)
                {
                    best = Some((candidate.as_str(), distance));
                }
            }
        }
    }
    best.map(|(path, _)| path)
}

/// Lowercase, alphanumeric-only rendering of `s` (drops `-`, `_`, `.`, `/`,
/// spaces, …), so `"texboxes-form.cfrm"` and `"forms/TextBoxes Form.cfrm"`
/// compare on the same footing.
fn normalize_resource_name(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .collect()
}

/// Classic iterative Levenshtein edit distance (insertions, deletions,
/// substitutions, each one step), computed in O(a·b) time and O(b) space.
fn levenshtein_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut curr = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        curr[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1).min(curr[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[b.len()]
}

#[cfg(test)]
mod resource_discovery_tests {
    use super::*;

    #[test]
    fn recursive_walk_finds_forms_nested_under_a_subfolder() {
        let dir = std::env::temp_dir().join(format!(
            "cobolt-resource-discovery-test-{}",
            std::process::id()
        ));
        let forms_common = dir.join("forms").join("Common");
        std::fs::create_dir_all(&forms_common).unwrap();
        std::fs::write(forms_common.join("textboxes-form.cfrm"), "<Form/>").unwrap();
        std::fs::write(forms_common.join("buttons-form.cfrm"), "<Form/>").unwrap();

        let found = recursive_category_files(&dir, Category::Forms);
        assert_eq!(
            found,
            vec![
                "forms/Common/buttons-form.cfrm".to_string(),
                "forms/Common/textboxes-form.cfrm".to_string(),
            ]
        );

        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn best_match_finds_exact_nested_path() {
        let candidates = vec![
            "forms/Common/buttons-form.cfrm".to_string(),
            "forms/Common/textboxes-form.cfrm".to_string(),
        ];
        let objective =
            "Inspect the form at forms/Common/textboxes-form.cfrm and identify all controls.";
        assert_eq!(
            best_resource_match(objective, &candidates),
            Some("forms/Common/textboxes-form.cfrm")
        );
    }

    #[test]
    fn best_match_survives_a_missing_letter_typo() {
        let candidates = vec![
            "forms/Common/buttons-form.cfrm".to_string(),
            "forms/Common/textboxes-form.cfrm".to_string(),
        ];
        // Developer typed "texboxes-form.cfrm" — missing the second "t".
        let objective =
            "Inspect the form at forms/Common/texboxes-form.cfrm and identify all controls.";
        assert_eq!(
            best_resource_match(objective, &candidates),
            Some("forms/Common/textboxes-form.cfrm")
        );
    }

    #[test]
    fn best_match_returns_none_when_nothing_is_close() {
        let candidates = vec!["forms/Common/buttons-form.cfrm".to_string()];
        let objective = "Inspect the checkboxes form and identify all controls.";
        assert_eq!(best_resource_match(objective, &candidates), None);
    }
}

// ── Load / Save ───────────────────────────────────────────────────────────────

#[derive(Debug)]
pub enum ProjectError {
    Io(std::io::Error),
    Toml(String),
    Zip(String),
}

impl std::fmt::Display for ProjectError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ProjectError::Io(e) => write!(f, "I/O error: {e}"),
            ProjectError::Toml(s) => write!(f, "TOML error: {s}"),
            ProjectError::Zip(s) => write!(f, "Zip error: {s}"),
        }
    }
}

impl From<std::io::Error> for ProjectError {
    fn from(e: std::io::Error) -> Self {
        ProjectError::Io(e)
    }
}

/// Make a picked file part of the project: a file already under `root` is
/// returned as its relative path; any other is copied into `root/Assets/` and
/// returned as that copy's relative path. A name already taken by a file with
/// the same content is reused; by a different one, `-2`, `-3`… is added before
/// the extension, so nothing of the developer's is overwritten. The flag says
/// whether a file was added (the caller registers it in the manifest).
pub fn import_asset(root: &Path, src: &Path) -> std::io::Result<(String, bool)> {
    if let Ok(rel) = src.strip_prefix(root) {
        return Ok((rel.to_string_lossy().replace('\\', "/"), false));
    }
    let name = src.file_name().and_then(|n| n.to_str()).ok_or_else(|| std::io::Error::other("the file has no name"))?;
    let dir = root.join(Category::Assets.root_subdir());
    std::fs::create_dir_all(&dir)?;
    let bytes = std::fs::read(src)?;
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_owned(), format!(".{e}")),
        None => (name.to_owned(), String::new()),
    };
    for n in 1u32.. {
        let candidate = if n == 1 { name.to_owned() } else { format!("{stem}-{n}{ext}") };
        let dest = dir.join(&candidate);
        let rel = format!("{}/{candidate}", Category::Assets.root_subdir());
        match std::fs::read(&dest) {
            Ok(existing) if existing == bytes => return Ok((rel, false)),
            Ok(_) => continue,
            Err(_) => {
                std::fs::write(&dest, &bytes)?;
                return Ok((rel, true));
            }
        }
    }
    unreachable!()
}

/// Files imported by a picker, waiting for the IDE to list them in the manifest.
static IMPORTED_ASSETS: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());

pub fn queue_imported_asset(rel: String) {
    if let Ok(mut q) = IMPORTED_ASSETS.lock() {
        q.push(rel);
    }
}

pub fn take_imported_assets() -> Vec<String> {
    IMPORTED_ASSETS.lock().map(|mut q| std::mem::take(&mut *q)).unwrap_or_default()
}

pub fn load_project(path: &Path) -> Result<CoboltProject, ProjectError> {
    let text = std::fs::read_to_string(path)?;
    let mut project: CoboltProject = toml::from_str(&text).map_err(|e| ProjectError::Toml(e.to_string()))?;
    if let Some(root) = path.parent() {
        project.adopt_backend_files(root);
    }
    Ok(project)
}

pub fn save_project(project: &CoboltProject, path: &Path) -> Result<(), ProjectError> {
    // Re-seal the main-form designation on the way out. The IDE is the only
    // writer of this record, so every save restates it from what the `.cfrm`
    // files actually say — no shadow copy to drift, and no way for a seal to
    // go stale behind an ordinary edit.
    //
    // Two forms claiming the mark is a state the IDE repairs elsewhere
    // (spec 037 R3); until it does, the manifest carries NO designation
    // rather than an arbitrary one, because a wrong seal that verifies is
    // worse than no seal at all.
    //
    // A project of an OLDER structure is left as it is. Sealing it would be a
    // change to its shape that the developer never asked for; the IDE offers
    // that upgrade instead ([`crate::project_upgrade`]).
    //
    // The rule itself is `designation_record`, shared with every other writer
    // of a manifest (spec 080's headless tools) so that it exists once.
    let mut project = project.clone();
    if let Some((main, seal)) = cobolt_compiler::main_form_guard::designation_record(
        project.project.structure,
        path.parent(),
        &project.project.name,
        &project.files.forms,
    ) {
        project.forms.main_form = main;
        project.forms.main_form_seal = seal;
    }
    let text = toml::to_string_pretty(&project).map_err(|e| ProjectError::Toml(e.to_string()))?;
    std::fs::write(path, text)?;
    Ok(())
}

#[cfg(test)]
mod main_form_seal_tests {
    use super::*;
    use cobolt_compiler::main_form_guard::{authorize_form_start, StartVerdict};

    /// Saving a project records which form is main and seals it, so `rcrun`
    /// can tell the IDE's designation from a hand-edited one. The seal a save
    /// writes is a seal a runtime accepts — this test is that contract.
    #[test]
    fn saving_seals_the_designation() {
        let dir = std::env::temp_dir().join("prc-ide-seal");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("forms")).unwrap();

        for (id, main) in [("SIGNON", true), ("MENU", false)] {
            let mut form = cobolt_forms::Form::new(id, id, 800, 600);
            form.main_form = main;
            cobolt_forms::save_form(&form, &dir.join(format!("forms/{id}.cfrm"))).unwrap();
        }

        let mut proj = CoboltProject::new("Demo", "src/main.cbl");
        proj.files.forms = vec!["forms/SIGNON.cfrm".into(), "forms/MENU.cfrm".into()];
        let manifest = dir.join("cobolt.toml");
        save_project(&proj, &manifest).unwrap();

        let saved = load_project(&manifest).unwrap();
        assert_eq!(saved.forms.main_form, "SIGNON", "the marked form is recorded");
        assert!(!saved.forms.main_form_seal.is_empty(), "and sealed");

        assert_eq!(
            authorize_form_start(&dir.join("forms/SIGNON.cfrm"), None),
            StartVerdict::Allowed,
            "a saved project's own main form starts with no complaint"
        );
        assert!(
            matches!(
                authorize_form_start(&dir.join("forms/MENU.cfrm"), None),
                StartVerdict::Refused { .. }
            ),
            "and no other form does"
        );
    }

    /// The seal rule lives in the compiler (`designation_record`) and needs the
    /// structure number at which sealing begins; the IDE's upgrade table owns
    /// that number. They must be the same number.
    #[test]
    fn the_seal_threshold_is_the_upgrade_tables() {
        assert_eq!(
            cobolt_compiler::main_form_guard::STRUCTURE_MAIN_FORM_SEAL,
            crate::project_upgrade::STRUCTURE_MAIN_FORM_SEAL
        );
        println!(
            "seal threshold: compiler {} = IDE upgrade table {}",
            cobolt_compiler::main_form_guard::STRUCTURE_MAIN_FORM_SEAL,
            crate::project_upgrade::STRUCTURE_MAIN_FORM_SEAL
        );
    }
}

// ── Package (zip) ─────────────────────────────────────────────────────────────

/// Package the project into a zip file at `output_zip`.
///
/// `project_dir` is the directory containing `cobolt.toml`.
/// All tracked files are copied with their relative paths preserved.
/// A `run.sh` / `run.bat` launcher and a `README.txt` are generated.
/// If a `cobolt` / `cobolt.exe` binary is found next to the running IDE,
/// it is included automatically.
pub fn package_project(
    project: &CoboltProject,
    project_dir: &Path,
    output_zip: &Path,
) -> Result<usize, ProjectError> {
    use zip::write::SimpleFileOptions;
    use zip::CompressionMethod;

    let file = std::fs::File::create(output_zip)?;
    let mut zip = zip::ZipWriter::new(file);
    let opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let exec_opts = SimpleFileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o755);

    let mut count = 0usize;

    // ── cobolt.toml ───────────────────────────────────────────────────────────
    let manifest =
        toml::to_string_pretty(project).map_err(|e| ProjectError::Toml(e.to_string()))?;
    zip.start_file("cobolt.toml", opts)
        .map_err(|e| ProjectError::Zip(e.to_string()))?;
    zip.write_all(manifest.as_bytes())?;
    count += 1;

    // ── Required Apache-2.0 notices ───────────────────────────────────────────
    for (name, text) in [
        ("LICENSE", cobolt_compiler::LICENSE_TEXT),
        ("NOTICE", cobolt_compiler::NOTICE_TEXT),
        (
            "POWERRUSTCOBOL-NOTICE.txt",
            cobolt_compiler::RUNTIME_NOTICE_TEXT,
        ),
    ] {
        zip.start_file(name, opts)
            .map_err(|e| ProjectError::Zip(e.to_string()))?;
        zip.write_all(text.as_bytes())?;
        count += 1;
    }

    // ── Project files ─────────────────────────────────────────────────────────
    for rel in project.all_files() {
        let abs = project_dir.join(rel);
        if !abs.exists() {
            continue; // skip missing files, warn in output
        }
        let mut f = std::fs::File::open(&abs)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;

        zip.start_file(rel, opts)
            .map_err(|e| ProjectError::Zip(e.to_string()))?;
        zip.write_all(&buf)?;
        count += 1;
    }

    // ── cobolt binary (optional) ──────────────────────────────────────────────
    if let Some(cobolt_bin) = find_cobolt_binary() {
        let mut f = std::fs::File::open(&cobolt_bin)?;
        let mut buf = Vec::new();
        f.read_to_end(&mut buf)?;
        let name = cobolt_bin
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("cobolt");
        zip.start_file(name, exec_opts)
            .map_err(|e| ProjectError::Zip(e.to_string()))?;
        zip.write_all(&buf)?;
        count += 1;
    }

    // ── run.sh ────────────────────────────────────────────────────────────────
    let main = &project.project.main;
    let sh = format!(
        "#!/bin/sh\n\
         # Run the RustCOBOL project (PowerRustCOBOL)\n\
         DIR=\"$(cd \"$(dirname \"$0\")\" && pwd)\"\n\
         RCRUN=\"$DIR/rcrun\"\n\
         if [ ! -x \"$RCRUN\" ]; then RCRUN=rcrun; fi\n\
         exec \"$RCRUN\" run \"$DIR/{main}\" \"$@\"\n"
    );
    zip.start_file("run.sh", exec_opts)
        .map_err(|e| ProjectError::Zip(e.to_string()))?;
    zip.write_all(sh.as_bytes())?;

    // ── run.bat ───────────────────────────────────────────────────────────────
    let bat = format!(
        "@echo off\r\n\
         rem Run the RustCOBOL project (PowerRustCOBOL)\r\n\
         set DIR=%~dp0\r\n\
         if exist \"%DIR%rcrun.exe\" (\r\n\
             \"%DIR%rcrun.exe\" run \"%DIR%{main}\" %*\r\n\
         ) else (\r\n\
             rcrun run \"%DIR%{main}\" %*\r\n\
         )\r\n"
    );
    zip.start_file("run.bat", opts)
        .map_err(|e| ProjectError::Zip(e.to_string()))?;
    zip.write_all(bat.as_bytes())?;

    // ── README.txt ────────────────────────────────────────────────────────────
    let readme = format!(
        "# {} {}\n\
         \n\
         To run this project:\n\
         \n\
         On Linux / macOS:\n\
           chmod +x run.sh rcrun 2>/dev/null; ./run.sh\n\
         \n\
         On Windows:\n\
           run.bat\n\
         \n\
         If the 'rcrun' binary is not included, install it first:\n\
           cargo install cobolt-cli  # installs as 'rcrun'\n\
         \n\
         Main entry point: {main}\n",
        project.project.name, project.project.version,
    );
    zip.start_file("README.txt", opts)
        .map_err(|e| ProjectError::Zip(e.to_string()))?;
    zip.write_all(readme.as_bytes())?;

    zip.finish().map_err(|e| ProjectError::Zip(e.to_string()))?;
    Ok(count)
}

/// Try to locate the `cobolt` CLI binary.
/// First looks in the same directory as the running IDE executable;
/// falls back to PATH.
pub(crate) fn find_cobolt_binary() -> Option<PathBuf> {
    // Look next to this executable.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in &["rcrun", "rcrun.exe"] {
                let candidate = dir.join(name);
                if candidate.exists() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

// ── Relative path helper ──────────────────────────────────────────────────────

/// Convert an absolute path to a relative path string from `base`.
/// Returns `None` if the path is not under `base`.
pub fn relative_to(path: &Path, base: &Path) -> Option<String> {
    path.strip_prefix(base)
        .ok()
        .map(|rel| rel.to_string_lossy().replace('\\', "/"))
}

/// True when an indexed file's `assign_path` lies under `project_dir` and can be
/// bundled into a project zip (R24).
pub fn assign_path_is_packaged(assign: &str, project_dir: &Path) -> bool {
    let p = Path::new(assign);
    if p.is_absolute() {
        return false;
    }
    let abs = project_dir.join(p);
    abs.exists() && relative_to(&abs, project_dir).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proj() -> CoboltProject {
        CoboltProject::new("T", "src/main.cbl")
    }

    /// Spec 044 R1/Q5 — External Crates is a fixed top category after
    /// Generated Code and before Assets, rooted at the project's `crates/`,
    /// addable (its add action is the dialog, not a file picker).
    #[test]
    fn external_crates_category_shape() {
        let pos = Category::TOP
            .iter()
            .position(|c| *c == Category::ExternalCrates)
            .expect("External Crates must be a TOP category");
        assert_eq!(Category::TOP[pos - 1], Category::Generated);
        assert_eq!(Category::TOP[pos + 1], Category::Assets);
        assert!(Category::ExternalCrates.is_addable());
        assert_eq!(Category::ExternalCrates.root_subdir(), "crates");
        assert_eq!(
            Category::from_root_component("crates/csv-1.4.0"),
            Some(Category::ExternalCrates)
        );
    }

    /// Spec 044 R8/R10 — pins round-trip through the IDE's own serialization,
    /// The engine choice survives a save/load, and a manifest written before the
    /// setting existed loads as empty rather than failing or inventing a value.
    ///
    /// Empty matters: it means "whatever the runtime's default is", so an old
    /// project keeps following the product's default instead of being pinned to
    /// whichever engine happened to be current the day it was last saved.
    /// Spec 075 T3 — `[agents] file_memory_limit_mb` round-trips, a default
    /// project writes no `[agents]` table, and one without it loads as 0 (the
    /// default, 64 MB) — the same value the compiler reads.
    /// WASM-006 T11 — `[links] schemes` round-trips through the IDE's save, a default project writes no
    /// `[links]` table, and what the IDE writes is what the compiler's reader publishes.
    #[test]
    fn the_link_schemes_round_trip_and_stay_absent_by_default() {
        let fresh = toml::to_string_pretty(&proj()).unwrap();
        assert!(!fresh.contains("[links]"), "a default project keeps no [links] table");
        let mut p = proj();
        p.links.schemes = vec!["ftp".into()];
        let text = toml::to_string_pretty(&p).unwrap();
        assert!(text.contains("[links]"), "{text}");
        let back: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(back.links.schemes, ["ftp".to_owned()]);
        let dir = std::env::temp_dir().join(format!("prc-006-ide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("cobolt.toml");
        std::fs::write(&manifest, &text).unwrap();
        assert_eq!(cobolt_compiler::project_link_schemes(&manifest), ["ftp".to_owned()]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_file_memory_limit_round_trips_and_stays_absent_by_default() {
        let fresh = toml::to_string_pretty(&proj()).unwrap();
        assert!(!fresh.contains("[agents]"), "a default project keeps no [agents] table");
        let old: CoboltProject = toml::from_str(&fresh).unwrap();
        assert_eq!(old.agents.file_memory_limit_mb, 0);

        let mut p = proj();
        p.agents.file_memory_limit_mb = 300;
        let text = toml::to_string_pretty(&p).unwrap();
        assert!(text.contains("[agents]") && text.contains("file_memory_limit_mb = 300"), "{text}");
        let back: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(back.agents.file_memory_limit_mb, 300);

        let dir = std::env::temp_dir().join(format!("prc-075-ide-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let manifest = dir.join("cobolt.toml");
        std::fs::write(&manifest, &text).unwrap();
        assert_eq!(cobolt_compiler::project_file_memory_limit(&manifest), 300 * 1024 * 1024);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_indexed_engine_choice_round_trips_and_old_projects_load_empty() {
        let mut p = proj();
        p.ide.indexed_engine = "redb".into();
        let text = toml::to_string_pretty(&p).unwrap();
        let back: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(back.ide.indexed_engine, "redb");

        // A manifest that predates the setting: the key is simply absent.
        let older = toml::to_string_pretty(&proj()).unwrap();
        assert!(
            !older.contains("indexed_engine = \"redb\""),
            "a default project must not pin an engine"
        );
        let old: CoboltProject = toml::from_str(&older).unwrap();
        assert_eq!(
            old.ide.indexed_engine, "",
            "an old project must defer to the runtime default, not adopt one"
        );
    }

    /// and a pre-044 manifest (no `[[crates]]`) loads as empty.
    #[test]
    fn crate_pins_round_trip_through_project_save() {
        let mut p = proj();
        p.crates.push(cobolt_compiler::ExternalCrate {
            name: "csv".into(),
            requirement: String::new(),
            version: "1.4.0".into(),
            features: vec!["serde".into()],
            url: "https://crates.io/crates/csv".into(),
            alias: None,
        });
        let text = toml::to_string_pretty(&p).unwrap();
        let back: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(back.crates.len(), 1);
        assert_eq!(back.crates[0].version, "1.4.0");
        assert_eq!(back.crates[0].features, vec!["serde".to_string()]);

        let pre044 = toml::to_string_pretty(&proj()).unwrap();
        let old: CoboltProject = toml::from_str(&pre044).unwrap();
        assert!(old.crates.is_empty());
    }

    /// Spec 044 R3 — the category is not a file list: `add_file_to` routed at
    /// it is a no-op and `files_in` is empty.
    #[test]
    fn external_crates_is_not_a_file_list() {
        let mut p = proj();
        p.add_file_to("crates/rogue.rs", Category::ExternalCrates);
        assert!(p.files_in(Category::ExternalCrates).is_empty());
        assert!(p.all_files().all(|f| f != "crates/rogue.rs"));
    }

    /// 038 — window-effect settings: pre-038 toml ⇒ no effects; a NEW project
    /// starts with the Matrix entrance; explicit values round-trip.
    #[test]
    fn forms_config_effects_defaults_and_round_trip() {
        use cobolt_forms::window_fx::{Easing, WindowEffect};

        // Pre-038 file: [forms] with only a theme (or absent entirely).
        let old: CoboltProject = toml::from_str(
            r#"
[project]
name = "Legacy"
version = "1.0.0"
main = "src/main.cbl"
"#,
        )
        .unwrap();
        assert_eq!(old.entrance_fx().effect, WindowEffect::None);
        assert_eq!(old.exit_fx().effect, WindowEffect::None);
        assert!(!old.forms.entrance_on_restore);
        println!(
            "pre-038 toml: entrance={} exit={} restore={}",
            old.entrance_fx().effect.as_str(),
            old.exit_fx().effect.as_str(),
            old.forms.entrance_on_restore
        );

        // New project: Matrix entrance by default (038 R5), inside the
        // matrix-rain 1500–4000 ms band.
        let fresh = proj();
        assert_eq!(fresh.entrance_fx().effect, WindowEffect::MatrixRain);
        assert_eq!(fresh.entrance_fx().duration_ms, 2000);
        assert_eq!(fresh.exit_fx().effect, WindowEffect::None);
        // A stored out-of-band duration clamps into the EFFECT's own bounds.
        let mut banded = proj();
        banded.forms.entrance_ms = 600;
        assert_eq!(banded.entrance_fx().duration_ms, 1500, "matrix min");
        println!(
            "new project: entrance={} ({}ms), exit={}",
            fresh.entrance_fx().effect.as_str(),
            fresh.entrance_fx().duration_ms,
            fresh.exit_fx().effect.as_str()
        );

        // Explicit values parse; exit easing falls back to ease-in when unset.
        let cfg: CoboltProject = toml::from_str(
            r#"
[project]
name = "Fx"
version = "1.0.0"
main = "src/main.cbl"

[forms]
entrance-effect = "radar-wipe"
entrance-ms = 900
entrance-easing = "ease-in-out"
exit-effect = "fade"
entrance-on-restore = true
"#,
        )
        .unwrap();
        assert_eq!(cfg.entrance_fx().effect, WindowEffect::RadarWipe);
        assert_eq!(cfg.entrance_fx().duration_ms, 900);
        assert_eq!(cfg.entrance_fx().easing, Easing::EaseInOut);
        assert_eq!(cfg.exit_fx().effect, WindowEffect::Fade);
        assert_eq!(cfg.exit_fx().easing, Easing::EaseIn, "exit default easing");
        assert!(cfg.forms.entrance_on_restore);
        println!(
            "explicit: entrance={}:{}:{} exit={}:{}:{} restore={}",
            cfg.entrance_fx().effect.as_str(),
            cfg.entrance_fx().duration_ms,
            cfg.entrance_fx().easing.as_str(),
            cfg.exit_fx().effect.as_str(),
            cfg.exit_fx().duration_ms,
            cfg.exit_fx().easing.as_str(),
            cfg.forms.entrance_on_restore
        );
    }

    #[test]
    fn rename_prefix_rewrites_only_entries_under_dir() {
        let mut p = proj();
        p.add_file_to("forms/customers/order.cfrm", Category::Forms);
        p.add_file_to("forms/customers/invoice.cfrm", Category::Forms);
        p.add_file_to("forms/login.cfrm", Category::Forms);
        p.add_file_to("src/customers/util.cbl", Category::CommonCode);

        p.rename_prefix("forms/customers", "forms/clients");

        assert!(p.files.forms.contains(&"forms/clients/order.cfrm".to_string()));
        assert!(p.files.forms.contains(&"forms/clients/invoice.cfrm".to_string()));
        // Untouched: a sibling not under the renamed dir, and a same-named dir in
        // another category root.
        assert!(p.files.forms.contains(&"forms/login.cfrm".to_string()));
        assert!(p.files.sources.contains(&"src/customers/util.cbl".to_string()));
        // No absolute path leaked (R21).
        assert!(p.all_files().all(|f| !Path::new(f).is_absolute()));
    }

    #[test]
    fn move_entry_rewrites_single_file_keeping_category() {
        let mut p = proj();
        p.add_file_to("forms/a/order.cfrm", Category::Forms);
        p.move_entry("forms/a/order.cfrm", "forms/b/order.cfrm");
        assert_eq!(p.files.forms, vec!["forms/b/order.cfrm".to_string()]);
    }

    #[test]
    fn drain_under_removes_and_returns_subtree() {
        let mut p = proj();
        p.add_file_to("forms/customers/order.cfrm", Category::Forms);
        p.add_file_to("generated/customers/order.cbl", Category::Generated);
        p.add_file_to("forms/login.cfrm", Category::Forms);

        let removed = p.drain_under("forms/customers");
        assert_eq!(removed, vec!["forms/customers/order.cfrm".to_string()]);
        assert!(p.files.forms.contains(&"forms/login.cfrm".to_string()));
        // A same-named folder under a different category root is not touched.
        assert!(p
            .files
            .generated
            .contains(&"generated/customers/order.cbl".to_string()));
    }

    #[test]
    fn project_ai_round_trip_contains_models_but_never_credentials() {
        let mut p = proj();
        let mut llm = crate::llm::LlmConfig::load_defaults_for_test();
        llm.model_profiles.push(crate::llm::ModelProfile {
            id: "project-profile".into(),
            name: "Project model".into(),
            provider: "openai".into(),
            endpoint: "https://api.openai.com/v1".into(),
            endpoint_user_edited: false,
            model: "gpt-5".into(),
            temperature: 0.4,
            max_tokens: 8192,
            timeout_secs: 120,
        });
        llm.store_api_key(
            crate::llm::profile_api_key_slot("project-profile"),
            "never-write-this-secret",
        );
        p.ai = ProjectAiSettings::from_llm(&llm);

        let text = toml::to_string_pretty(&p).unwrap();
        // The invariant that has always mattered: no credential, ever.
        assert!(!text.contains("never-write-this-secret"));
        assert!(!text.contains("api_key"));
        // Spec 048: model profiles are no longer written. A saved project must
        // not resurrect the layer the migration just retired.
        assert!(
            !text.contains("project-profile"),
            "cobolt.toml still carries model profiles:\n{text}"
        );

        let loaded: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(loaded.ai.schema_version, 1);
        assert!(loaded.ai.model_profiles.is_empty());
    }

    /// …but an OLDER project file still hands its profiles over, because that
    /// is the migration's only input (spec 048 R24).
    #[test]
    fn a_pre_048_project_file_still_yields_its_profiles_for_migration() {
        let text = r#"
[project]
name = "Legacy"
main = "main.cbl"
version = "1.0.0"

[ai]
schema_version = 1

[[ai.model_profiles]]
id = "project-profile"
name = "Project model"
provider = "openai"
endpoint = "https://api.openai.com/v1"
model = "gpt-5"
temperature = 0.4
max_tokens = 8192
timeout_secs = 120
"#;
        let loaded: CoboltProject = toml::from_str(text).expect("an old project still parses");
        assert_eq!(loaded.ai.model_profiles.len(), 1);
        assert_eq!(loaded.ai.model_profiles[0].model, "gpt-5");
        println!("pre-048 project read: 1 profile available to migrate");
    }

    #[test]
    fn project_integrations_round_trip_the_search_engine_id_never_the_keys() {
        // Spec 039 R31/AC10: the google_maps and Custom Search API keys live
        // only in the machine-local secret store (never in `cobolt.toml`);
        // `google_search_engine_id` is NOT a secret and round-trips like any
        // other project setting.
        let mut p = proj();
        p.integrations.google_search_engine_id = "017576662512468239146:omuauf_lfve".into();
        let mut llm = crate::llm::LlmConfig::load_defaults_for_test();
        llm.store_api_key(
            crate::llm::GOOGLE_MAPS_API_KEY_SLOT.to_owned(),
            "never-write-this-maps-secret",
        );
        llm.store_api_key(
            crate::llm::GOOGLE_CUSTOM_SEARCH_API_KEY_SLOT.to_owned(),
            "never-write-this-search-secret",
        );

        let text = toml::to_string_pretty(&p).unwrap();
        assert!(text.contains("017576662512468239146:omuauf_lfve"));
        assert!(!text.contains("never-write-this-maps-secret"));
        assert!(!text.contains("never-write-this-search-secret"));
        assert!(!text.contains("api_key"));

        let loaded: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(
            loaded.integrations.google_search_engine_id,
            "017576662512468239146:omuauf_lfve"
        );

        // The keys are exactly where they should be: resolvable from the
        // secret store by the well-known slot, nowhere near the project file.
        assert_eq!(
            llm.api_keys.get(crate::llm::GOOGLE_MAPS_API_KEY_SLOT),
            Some(&"never-write-this-maps-secret".to_owned())
        );
        assert_eq!(
            llm.api_keys
                .get(crate::llm::GOOGLE_CUSTOM_SEARCH_API_KEY_SLOT),
            Some(&"never-write-this-search-secret".to_owned())
        );
    }

    /// Spec 078 T-A14 / AC8 — an AWS connection round-trips through
    /// `cobolt.toml`, and nothing in it is, or is named like, a credential.
    #[test]
    fn aws_connection_round_trips_through_cobolt_toml() {
        let mut p = proj();
        p.integrations.aws_connections.push(cobolt_forms::connections::AwsConnection {
            id: "aws-1".into(),
            name: "Sales".into(),
            profile: "sales-prod".into(),
            region: "eu-west-1".into(),
            function_prefix: "sales-".into(),
            function_list: String::new(),
            routes_override: String::new(),
        });
        let text = toml::to_string_pretty(&p).unwrap();
        assert!(text.contains("[[integrations.aws_connections]]"), "{text}");
        assert!(text.contains("sales-prod") && text.contains("eu-west-1"));
        let section = &text[text.find("[[integrations.aws_connections]]").unwrap()..];
        for word in ["key", "secret", "token", "password"] {
            assert!(!section.to_ascii_lowercase().contains(word), "{word} in {section}");
        }
        let loaded: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(loaded.integrations.aws_connections, p.integrations.aws_connections);
        println!("aws connection: [[integrations.aws_connections]] round-trips, no credential field");
    }

    #[test]
    fn applying_project_ai_switches_profiles_without_touching_machine_keys() {
        let mut runtime = crate::llm::LlmConfig::load_defaults_for_test();
        runtime.store_api_key(crate::llm::profile_api_key_slot("a"), "key-a");
        runtime.store_api_key(crate::llm::profile_api_key_slot("b"), "key-b");

        let mut a = ProjectAiSettings::new();
        a.model_profiles.push(crate::llm::ModelProfile {
            id: "a".into(),
            name: "A".into(),
            provider: "openai".into(),
            endpoint: "https://api.openai.com/v1".into(),
            endpoint_user_edited: false,
            model: "model-a".into(),
            temperature: 0.4,
            max_tokens: 1000,
            timeout_secs: 30,
        });
        let mut b = ProjectAiSettings::new();
        b.model_profiles.push(crate::llm::ModelProfile {
            id: "b".into(),
            name: "B".into(),
            provider: "ollama_cloud".into(),
            endpoint: "https://ollama.com/api/chat".into(),
            endpoint_user_edited: false,
            model: "model-b".into(),
            temperature: 0.7,
            max_tokens: 2000,
            timeout_secs: 60,
        });

        a.apply_to_llm(&mut runtime);
        assert_eq!(runtime.model_profiles[0].id, "a");
        assert_eq!(
            runtime.profile("a").unwrap().resolve(&runtime).api_key,
            "key-a"
        );
        b.apply_to_llm(&mut runtime);
        assert_eq!(runtime.model_profiles[0].id, "b");
        assert_eq!(
            runtime.profile("b").unwrap().resolve(&runtime).api_key,
            "key-b"
        );
        assert_eq!(runtime.api_keys.len(), 2);
    }

    #[test]
    fn legacy_project_without_ai_table_is_marked_for_migration() {
        let text = r#"
[project]
name = "Legacy"
version = "1.0.0"
main = "src/main.cbl"
"#;
        let loaded: CoboltProject = toml::from_str(text).unwrap();
        assert_eq!(loaded.ai.schema_version, 0);
    }

    #[test]
    fn add_file_routes_by_category() {
        let mut p = proj();
        p.add_file("src/calc.cbl");
        p.add_file("forms/login.cfrm");
        p.add_file("img/logo.png");
        p.add_file("docs/manual.md");
        assert_eq!(p.files.sources, vec!["src/calc.cbl"]);
        assert_eq!(p.files.forms, vec!["forms/login.cfrm"]);
        assert_eq!(p.files.assets, vec!["img/logo.png"]);
        assert_eq!(p.files.documentation, vec!["docs/manual.md"]);
        assert_eq!(Category::of_path("a.cbl"), Category::CommonCode);
        assert_eq!(Category::of_path("a.cfrm"), Category::Forms);
        assert_eq!(Category::of_path("a.cidx"), Category::IndexedFiles);
        assert_eq!(Category::of_path("a.md"), Category::Documentation);
        assert_eq!(Category::of_path("a.png"), Category::Assets);
    }

    #[test]
    fn indexed_category_tree_order() {
        let top: Vec<_> = Category::TOP.iter().copied().collect();
        assert_eq!(
            top,
            vec![
                Category::Forms,
                Category::IndexedFiles,
                // Spec 087 R33 — SQL Connections after Indexed Files.
                Category::SqlConnections,
                Category::CommonCode,
                // Spec 117 §3.1 — Visual Insights after Common Code.
                Category::Insights,
                Category::Generated,
                // Spec 044 R1/Q5 — External Crates after Generated Code.
                Category::ExternalCrates,
                Category::Assets,
                Category::Documentation,
            ]
        );
    }

    #[test]
    fn indexed_generated_cbl_detected() {
        let mut p = proj();
        p.add_file("indexed/customers.cidx");
        p.add_generated("generated/customers-indexed.cbl");
        assert!(p.is_generated("generated/customers-indexed.cbl"));
    }

    #[test]
    fn external_assign_path_not_packaged() {
        let dir = std::env::temp_dir().join("prcidx_pkg_test");
        let _ = std::fs::create_dir_all(&dir);
        assert!(!assign_path_is_packaged("/tmp/outside.idx", &dir));
        let rel = dir.join("data").join("in.idx");
        let _ = std::fs::create_dir_all(rel.parent().unwrap());
        let _ = std::fs::write(&rel, b"");
        assert!(assign_path_is_packaged("data/in.idx", &dir));
    }

    #[test]
    fn generated_is_flagged_and_removed_from_common_code() {
        let mut p = proj();
        p.add_file("forms/login.cbl"); // landed in sources first
        p.add_generated("forms/login.cbl");
        assert!(p.files.sources.is_empty(), "moved out of common code");
        assert_eq!(p.files.generated, vec!["forms/login.cbl"]);
        assert!(p.is_generated("forms/login.cbl"));
    }

    #[test]
    fn legacy_generated_detected_by_stem_match_with_form() {
        // A legacy project that tracked the generated .cbl in `sources`.
        let mut p = proj();
        p.add_file("forms/login.cfrm");
        p.add_file("forms/login.cbl"); // same stem as the form → generated
        p.add_file("src/calc.cbl"); // hand-written, no matching form
        assert!(p.is_generated("forms/login.cbl"));
        assert!(!p.is_generated("src/calc.cbl"));
    }

    #[test]
    fn is_compilable_requires_program_or_form() {
        let mut p = proj();
        assert!(!p.is_compilable(), "empty project is not compilable");
        p.add_file("forms/a.cfrm");
        assert!(p.is_compilable(), "a form alone is enough");

        let mut p2 = proj();
        p2.add_file("src/a.cbl");
        assert!(p2.is_compilable(), "a COBOL program alone is enough");

        let mut p3 = proj();
        p3.add_generated("gen/a.cbl");
        assert!(p3.is_compilable(), "generated COBOL alone is enough");
    }

    #[test]
    fn ide_settings_default_when_missing_from_toml() {
        // A project file written before 1.15.0 has no [ide] section.
        let toml = r#"
[project]
name = "Legacy"
version = "1.0.0"
main = "src/main.cbl"
"#;
        let p: CoboltProject = toml::from_str(toml).expect("parse legacy toml");
        assert_eq!(
            p.ide.theme, "",
            "missing theme → empty (resolves to default)"
        );
        assert_eq!(p.ide.background_image, "");
        assert_eq!(p.ide.background_opacity, 70, "serde default opacity");
    }

    #[test]
    fn ide_settings_round_trip() {
        let mut p = proj();
        p.ide.theme = "monokai".into();
        p.ide.background_image = "assets/bg.png".into();
        p.ide.background_opacity = 35;
        let s = toml::to_string(&p).expect("serialize");
        let back: CoboltProject = toml::from_str(&s).expect("deserialize");
        assert_eq!(back.ide.theme, "monokai");
        assert_eq!(back.ide.background_image, "assets/bg.png");
        assert_eq!(back.ide.background_opacity, 35);
    }

    #[test]
    fn forms_theme_default_when_missing_007() {
        // A project file with no [forms] section → empty → Liquid Glass.
        let toml = r#"
[project]
name = "Legacy"
version = "1.0.0"
main = "src/main.cbl"
"#;
        let p: CoboltProject = toml::from_str(toml).expect("parse");
        assert_eq!(p.forms.theme, "");
        assert_eq!(p.form_theme_default(), None, "empty → unset → Liquid Glass");
    }

    #[test]
    fn forms_theme_round_trip_007() {
        let mut p = proj();
        p.forms.theme = "stainless-steel".into();
        let s = toml::to_string(&p).expect("serialize");
        let back: CoboltProject = toml::from_str(&s).expect("deserialize");
        assert_eq!(back.forms.theme, "stainless-steel");
        assert_eq!(back.form_theme_default(), Some("stainless-steel"));
    }

    #[test]
    fn user_control_toml_roundtrip() {
        let mut p = proj();
        let mut properties = HashMap::new();
        properties.insert("Caption".to_string(), "Name:".to_string());
        properties.insert("ForegroundColor".to_string(), "#FFFFFF".to_string());
        let def = UserControlDef {
            name: "CustomerCard".to_string(),
            width: 300,
            height: 200,
            controls: vec![UserControlEntry {
                id: "Label1".to_string(),
                control_type: "Label".to_string(),
                parent: None,
                x: 10,
                y: 12,
                w: 80,
                h: 20,
                z_order: 1,
                properties,
            }],
        };
        p.user_controls.push(def.clone());

        let s = toml::to_string(&p).expect("serialize");
        assert!(
            s.contains("[[user-controls]]"),
            "serialized project should use the public user-controls TOML key"
        );
        let back: CoboltProject = toml::from_str(&s).expect("deserialize");
        assert_eq!(back.user_controls, vec![def]);
    }
}

#[cfg(test)]
mod destination_folder_tests {
    use super::*;

    /// A new project delivers into `dist/`, not into a folder named after
    /// itself — which looked like a second copy of the project and left the
    /// scaffolded `dist/` empty forever.
    #[test]
    fn a_new_project_delivers_into_dist() {
        let p = CoboltProject::new("PowerDemo3.project", "main.cbl");
        assert_eq!(p.project.destination_folder, "dist");
        assert_eq!(p.project.destination_folder_or_default(), "dist");
    }

    /// An explicit folder is honoured; blank and whitespace fall back.
    #[test]
    fn an_explicit_folder_wins_and_blank_falls_back() {
        let mut p = CoboltProject::new("Demo.project", "main.cbl");

        p.project.destination_folder = "release-output".to_string();
        assert_eq!(p.project.destination_folder_or_default(), "release-output");

        p.project.destination_folder = "   ".to_string();
        assert_eq!(p.project.destination_folder_or_default(), "dist");

        p.project.destination_folder = String::new();
        assert_eq!(p.project.destination_folder_or_default(), "dist");
    }

    /// A project carrying the OLD auto-default — its own name — delivers into
    /// `dist/` too. That value was written by the scaffold, not chosen, and
    /// leaving it in place would have made every existing project keep
    /// shipping into `<project>/<project>/` while `dist/` sat empty.
    #[test]
    fn the_legacy_project_name_default_is_treated_as_unset() {
        let mut p = CoboltProject::new("RustDemo.project", "main.cbl");

        p.project.destination_folder = "RustDemo".to_string();
        assert_eq!(p.project.destination_folder_or_default(), "dist");

        // Case-insensitively, since the folder on disk may differ in case.
        p.project.destination_folder = "rustdemo".to_string();
        assert_eq!(p.project.destination_folder_or_default(), "dist");

        // A project whose name has no `.project` suffix behaves the same.
        p.project.name = "Payroll".to_string();
        p.project.destination_folder = "Payroll".to_string();
        assert_eq!(p.project.destination_folder_or_default(), "dist");

        // But a genuinely chosen folder is still honoured, even one that only
        // resembles the project name.
        p.project.destination_folder = "Payroll-release".to_string();
        assert_eq!(
            p.project.destination_folder_or_default(),
            "Payroll-release"
        );
    }
}

#[cfg(test)]
mod build_stamp_tests {
    use super::*;

    fn proj(built_with: &str) -> CoboltProject {
        let mut p = CoboltProject::new("Demo.project", "main.cbl");
        p.project.built_with_version = built_with.to_owned();
        p
    }

    /// A project that has never had a full build is always stale — that covers
    /// every project created before the stamp existed.
    #[test]
    fn a_never_built_project_is_stale() {
        let p = CoboltProject::new("Demo.project", "main.cbl");
        assert_eq!(p.project.built_with_version, "");
        assert!(p.project.build_is_stale_for("1.60.29"));
        assert_eq!(p.project.built_with_display(), "never fully built");
    }

    /// …but it was NOT built by an older PowerRustCOBOL, because it was never
    /// built by anything.
    ///
    /// The two questions had one answer, so a project created seconds ago was
    /// told on every Run that it "was built by an older PowerRustCOBOL" — untrue,
    /// and the first thing a new user saw (user report, 2026-08-21). The Build
    /// button still needs its full build; only the Run prompt changes.
    #[test]
    fn a_brand_new_project_is_not_accused_of_an_older_build() {
        let p = CoboltProject::new("Demo.project", "main.cbl");
        assert!(
            !p.project.has_recorded_build(),
            "nothing has built it yet"
        );
        assert!(
            !p.project.built_by_a_different_version("1.61.140"),
            "a project with no output cannot have output from another version"
        );
        assert!(
            p.project.build_is_stale_for("1.61.140"),
            "the BUILD button must still discard the cache - that half was right"
        );

        // A project that really was built by another version still warns, at
        // every level of the version triple and in both directions.
        for stamped in ["1.61.139", "1.60.0", "2.0.0"] {
            let older = proj(stamped);
            assert!(
                older.project.built_by_a_different_version("1.61.140"),
                "{stamped} differs from the running version, so the prompt stands"
            );
        }
        // And the version that built it is never warned about.
        assert!(!proj("1.61.140")
            .project
            .built_by_a_different_version("1.61.140"));
    }

    /// Newer IDE than the stamp → stale, at every level of the version.
    #[test]
    fn a_newer_powerrustcobol_makes_the_build_stale() {
        assert!(proj("1.60.28").project.build_is_stale_for("1.60.29"));
        assert!(proj("1.60.29").project.build_is_stale_for("1.61.0"));
        assert!(proj("1.60.29").project.build_is_stale_for("2.0.0"));
    }

    /// Same version → nothing to warn about. This is what stops the prompt
    /// reappearing once the developer has done the build.
    #[test]
    fn the_same_version_is_not_stale() {
        assert!(!proj("1.60.29").project.build_is_stale_for("1.60.29"));
    }

    /// A DIFFERENT version is stale in either direction (operator,
    /// 2026-08-11). After a downgrade the output was produced by a compiler
    /// the running IDE is not — which is precisely what the prompt exists to
    /// say — so the old "only newer counts" rule let exactly that case through.
    #[test]
    fn a_downgraded_ide_is_stale_too() {
        assert!(proj("1.61.0").project.build_is_stale_for("1.60.29"));
        assert!(proj("2.0.0").project.build_is_stale_for("1.60.29"));
        // Every part of major.minor.fix counts, in both directions.
        assert!(proj("2.0.0").project.build_is_stale_for("1.0.0"), "major");
        assert!(proj("1.61.0").project.build_is_stale_for("1.60.0"), "minor");
        assert!(proj("1.61.25").project.build_is_stale_for("1.61.24"), "fix");
        assert!(proj("1.61.24").project.build_is_stale_for("1.61.25"), "fix, back");
    }

    /// Version parsing survives junk rather than panicking or mis-ordering.
    #[test]
    fn odd_versions_compare_sanely() {
        assert!(proj("1.60").project.build_is_stale_for("1.60.1"));
        assert!(!proj("1.60.29-beta").project.build_is_stale_for("1.60.29"));
        assert!(proj("").project.build_is_stale_for("0.0.1"));
        // Numeric, not lexicographic: 1.60.9 is older than 1.60.10.
        assert!(proj("1.60.9").project.build_is_stale_for("1.60.10"));
    }

    /// The stamp survives a save/load round trip, and an old project file
    /// without the field still loads.
    #[test]
    fn the_stamp_round_trips_and_old_files_still_load() {
        let p = proj("1.60.29");
        let s = toml::to_string(&p).expect("serialize");
        let back: CoboltProject = toml::from_str(&s).expect("deserialize");
        assert_eq!(back.project.built_with_version, "1.60.29");

        let legacy = r#"
[project]
name = "Old.project"
version = "1.0.0"
main = "main.cbl"
"#;
        let old: CoboltProject = toml::from_str(legacy).expect("a pre-stamp project must load");
        assert_eq!(old.project.built_with_version, "");
        assert!(old.project.build_is_stale_for("1.60.29"));
    }
}

#[cfg(test)]
mod responsive_new_forms_tests_056 {
    use super::*;

    /// 056 R73/R74 (AC35): a project created now makes responsive forms and
    /// writes the default breakpoint table where it can be edited; a project
    /// whose `[forms]` says nothing — every project made before 1.80 — keeps
    /// making forms as it did.
    #[test]
    fn new_projects_make_responsive_forms_and_old_ones_do_not() {
        let fresh = FormsConfig::new_project_defaults();
        assert!(fresh.responsive);
        assert_eq!(fresh.breakpoints, "Compact:0:1;Medium:600:1;Expanded:1024:1");
        let old: FormsConfig = toml::from_str("theme = \"liquid-glass\"").unwrap();
        assert!(!old.responsive, "absent means off");
        assert!(old.breakpoints.is_empty());
        let back: FormsConfig = toml::from_str(&toml::to_string(&fresh).unwrap()).unwrap();
        assert!(back.responsive && back.breakpoints == fresh.breakpoints, "round-trips");
    }
}

#[cfg(test)]
mod new_project_template_tests {
    use super::*;
    use cobolt_project_tools::create::{render_manifest, MAIN_PLACEHOLDER, NAME_PLACEHOLDER, NEW_PROJECT_TEMPLATE};

    /// What the IDE's New Project writes for `name` / `main`: `CoboltProject::new`,
    /// the main program tracked under Common Code, then `save_project`.
    fn ides_manifest(name: &str, main: &str) -> String {
        let mut proj = CoboltProject::new(name, main);
        proj.add_file_to(main, Category::CommonCode);
        let dir = std::env::temp_dir().join(format!("prc-084-newproj-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("x.project.toml");
        save_project(&proj, &path).expect("saves");
        let text = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        text
    }

    /// Spec 084 R15: a coding agent's `create_project` writes byte-for-byte the
    /// manifest the IDE's New Project writes. `cobolt-project-tools` carries it
    /// as a template; this pins the template to the IDE's own serialisation.
    /// `COBOLT_WRITE_GOLDEN=1` regenerates it after a deliberate default change.
    #[test]
    fn the_headless_new_project_manifest_is_the_ides() {
        let template = ides_manifest(NAME_PLACEHOLDER, MAIN_PLACEHOLDER);
        if std::env::var("COBOLT_WRITE_GOLDEN").is_ok() {
            let out = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../cobolt-project-tools/src/new_project.toml");
            std::fs::write(&out, &template).unwrap();
            println!("wrote {} ({} bytes)", out.display(), template.len());
            return;
        }
        assert_eq!(
            NEW_PROJECT_TEMPLATE, template,
            "the new-project template is stale: rerun with COBOLT_WRITE_GOLDEN=1"
        );
        // And the filled-in template is what the IDE writes for a real name,
        // including one TOML has to escape.
        for (name, main) in [("Inventory.project", "src/main.cbl"), ("Quote \"Ltd\".project", "src/main.cbl")] {
            assert_eq!(render_manifest(name, main), ides_manifest(name, main), "{name}");
        }
        println!("new-project manifest: template ({} bytes) identical to the IDE's, 2 names rendered identically", template.len());
    }
}

/// WASM-001 — the project kind in the manifest, the tree it gives, and the
/// agreement between what the tools create and what the IDE saves.
#[cfg(test)]
mod project_kind_tests {
    use super::*;
    use cobolt_compiler::project_kind::{ApplicationStyle, DeviceClass, MobilePlatform, Orientation};
    use cobolt_project_tools::create::{self, CreateRequest};
    use cobolt_project_tools::templates;
    use std::collections::BTreeMap;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("prc-wasm001-ide-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn tree(dir: &Path) -> BTreeMap<String, Vec<u8>> {
        fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    out.entry(format!("{}/", p.strip_prefix(base).unwrap().display())).or_default();
                    walk(base, &p, out);
                } else {
                    out.insert(p.strip_prefix(base).unwrap().display().to_string(), std::fs::read(&p).unwrap());
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(dir, dir, &mut out);
        out
    }

    /// WASM-001 R8 / AC2: a manifest without a kind loads as Desktop, and loading
    /// does not modify the file; a Desktop project writes none of the new fields.
    #[test]
    fn an_old_manifest_loads_as_desktop_and_loading_leaves_the_file_alone() {
        let dir = scratch("old");
        let manifest = dir.join("Old.project.toml");
        let text = "[project]\nname = \"Old.project\"\nstructure = 1\nversion = \"1.2.3\"\nmain = \"src/main.cbl\"\n\n[files]\nsources = [\"src/main.cbl\"]\nforms = [\"forms/a.cfrm\"]\n";
        std::fs::write(&manifest, text).unwrap();
        let before = std::fs::read(&manifest).unwrap();
        let p = load_project(&manifest).unwrap();
        assert_eq!(p.kind(), ProjectKind::Desktop);
        assert!(p.web.is_none() && p.mobile.is_none() && p.backend.is_none() && p.desktop.is_none());
        assert!(p.files.backend.is_empty());
        assert_eq!(std::fs::read(&manifest).unwrap(), before, "loading wrote nothing");
        let out = toml::to_string_pretty(&p).unwrap();
        // (Looked for as keys and tables: the AI prompts in the same file use the word "description".)
        let has_key = |key: &str| out.lines().any(|l| l.starts_with(&format!("{key} =")) || l.trim_end() == format!("[{key}]"));
        for absent in ["kind", "web", "mobile", "backend", "desktop", "description", "locale"] {
            assert!(!has_key(absent), "a Desktop manifest has no `{absent}`");
        }
        assert_eq!(p.top_categories(), Category::TOP.to_vec());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_web_and_a_mobile_project_round_trip_their_settings() {
        let mut web = CoboltProject::new("W.project", "");
        web.project.kind = ProjectKind::Web;
        web.project.description = "A shop".into();
        web.project.locale = "pt-BR".into();
        web.project.currency = "BRL".into();
        {
            let s = web.web_settings_mut();
            s.style = ApplicationStyle::Standalone;
            s.multi_memory = false;
            s.backend_url = "wss://api.example.com/ws".into();
            s.browsers.firefox = false;
        }
        web.backend_settings_mut().exports.push("HEALTH".into());
        web.files.backend.push("backend/src/health.cbl".into());
        let text = toml::to_string_pretty(&web).unwrap();
        for present in ["kind = \"web\"", "[web]", "[backend]", "locale = \"pt-BR\"", "backend = [\"backend/src/health.cbl\"]"] {
            assert!(text.contains(present), "{present} in\n{}", &text[text.find("[project]").unwrap()..text.find("[ai]").unwrap_or(text.len())]);
        }
        let back: CoboltProject = toml::from_str(&text).unwrap();
        assert_eq!(back.kind(), ProjectKind::Web);
        assert_eq!(back.web, web.web);
        assert_eq!(back.backend, web.backend);
        assert_eq!(back.files.backend, web.files.backend);
        assert_eq!((back.project.description.as_str(), back.project.locale.as_str()), ("A shop", "pt-BR"));
        assert_eq!(back.project.currency, "BRL", "[project] currency round-trips");

        let mut mob = CoboltProject::new("M.project", "");
        mob.project.kind = ProjectKind::Mobile;
        let mut m = MobileSettings::new(MobilePlatform::Ios, DeviceClass::Tablet);
        m.orientation = Orientation::Landscape;
        m.min_os = "17.0".into();
        mob.mobile = Some(m.clone());
        let back: CoboltProject = toml::from_str(&toml::to_string_pretty(&mob).unwrap()).unwrap();
        assert_eq!(back.mobile, Some(m));
        assert_eq!(back.kind(), ProjectKind::Mobile);
    }

    /// Spec 117 T8: a project without insights is saved byte for byte as before — no
    /// `insights`, `datasources` or `models` key and no `[insights]` table — and one with them
    /// keeps the lists and the table through a load and a save.
    #[test]
    fn insights_lists_and_table_are_written_only_when_a_project_has_them() {
        let dir = std::env::temp_dir().join(format!("prc-117-t8-ide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("Shop.project.toml");

        let plain = CoboltProject::new("Shop", "");
        save_project(&plain, &path).unwrap();
        let before = std::fs::read(&path).unwrap();
        save_project(&load_project(&path).unwrap(), &path).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), before, "a load and a save change no byte");
        let text = String::from_utf8(before).unwrap();
        for absent in ["insights =", "datasources =", "models =", "[insights]"] {
            assert!(!text.contains(absent), "a project without insights has no `{absent}`");
        }

        let mut with = CoboltProject::new("Shop", "");
        with.add_to_insight_list("insights\\sales\\insight.cins", InsightList::Insights);
        with.add_to_insight_list("insights/datasources/LEDGER-PG.cdsrc", InsightList::Datasources);
        with.add_to_insight_list("insights/datasources/LEDGER-PG.cdsrc", InsightList::Datasources);
        with.add_to_insight_list("insights/models/sales.csem", InsightList::Models);
        with.insights.removed_retention_days = 30;
        save_project(&with, &path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        for present in ["insights = [\"insights/sales/insight.cins\"]", "[insights]", "removed_retention_days = 30"] {
            assert!(text.contains(present), "{present} in\n{text}");
        }
        assert!(!text.contains("max_rows_per_query"), "a default value is not written");
        let back = load_project(&path).unwrap();
        assert_eq!(back.files.datasources, ["insights/datasources/LEDGER-PG.cdsrc"], "listed once");
        assert_eq!(back.files.models, with.files.models);
        assert_eq!(back.insights, with.insights);
        assert!(back.all_files().any(|f| f == "insights/models/sales.csem"), "an insight file is a project file");

        let mut moved = back.clone();
        moved.rename_prefix("insights/models", "insights/semantic");
        assert_eq!(moved.files.models, ["insights/semantic/sales.csem"], "a folder rename follows the list");
        moved.remove_file("insights/sales/insight.cins");
        assert!(moved.files.insights.is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// WASM-001 Q2 (T15.4): `.wcfrm` and `.mcfrm` are forms, listed under the
    /// kind's own entry.
    #[test]
    fn web_and_mobile_form_files_are_forms_listed_under_their_entry() {
        for rel in ["forms/a.cfrm", "webforms/a.wcfrm", "mobileforms/a.MCFRM"] {
            assert_eq!(FileKind::from_path(rel), FileKind::Form, "{rel}");
        }
        let mut web = CoboltProject::new("W", "");
        web.project.kind = ProjectKind::Web;
        web.add_file("webforms/orders.wcfrm");
        assert_eq!(web.files.forms, ["webforms/orders.wcfrm"]);
        assert_eq!(web.category_of_path("webforms/orders.wcfrm"), Category::WebForms);
        assert_eq!(web.files_in(Category::WebForms), ["webforms/orders.wcfrm"]);
        let mut mob = CoboltProject::new("M", "");
        mob.project.kind = ProjectKind::Mobile;
        mob.add_file("mobileforms/login.mcfrm");
        assert_eq!(mob.files.forms, ["mobileforms/login.mcfrm"]);
        assert_eq!(mob.category_of_path("mobileforms/login.mcfrm"), Category::MobileForms);
        let dir = scratch("ext-walk");
        std::fs::create_dir_all(dir.join("webforms/sub")).unwrap();
        std::fs::write(dir.join("webforms/sub/b.wcfrm"), "<Form/>").unwrap();
        assert_eq!(recursive_category_files(&dir, Category::WebForms), ["webforms/sub/b.wcfrm"]);
        println!("forms by kind: .cfrm Desktop, .wcfrm under WebForms, .mcfrm under MobileForms");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// WASM-001 Q2, R18, plan D-T15b (T15.7, the non-destructive half): a Web
    /// project made before the extensions existed keeps its `.cfrm`. Opening it
    /// renames nothing and writes nothing, and the form is listed under WebForms.
    #[test]
    fn a_web_project_holding_a_legacy_cfrm_opens_unmodified_and_lists_it() {
        let dir = scratch("legacy");
        let plan = create::plan(&CreateRequest::new("Old Web").template("web"), &templates::builtin()).unwrap();
        plan.write_into(&dir, &plan.manifest_name).unwrap();
        // What 2.0.x wrote: the same project with the form named `.cfrm`.
        std::fs::rename(dir.join("webforms/main-form.wcfrm"), dir.join("webforms/main-form.cfrm")).unwrap();
        let manifest = dir.join(&plan.manifest_name);
        let text = std::fs::read_to_string(&manifest).unwrap().replace("main-form.wcfrm", "main-form.cfrm");
        std::fs::write(&manifest, text).unwrap();
        let before = tree(&dir);

        let p = load_project(&manifest).unwrap();
        assert_eq!(p.kind(), ProjectKind::Web);
        assert_eq!(p.files.forms, ["webforms/main-form.cfrm"], "the name is kept");
        assert_eq!(p.category_of_path("webforms/main-form.cfrm"), Category::WebForms);
        assert_eq!(p.files_in(Category::WebForms), ["webforms/main-form.cfrm"]);
        // The walk lists every file under webforms/: the rail's sidecar (a new Web project is a shell) and the project's and
        // the form's stylesheets (WASM-007 T17) sit beside the form.
        assert_eq!(
            recursive_category_files(&dir, Category::WebForms),
            ["webforms/SideMenu-1.menu.yaml", "webforms/application.css", "webforms/main-form.cfrm", "webforms/main-form.css"]
        );
        assert_eq!(tree(&dir), before, "opening renamed or rewrote nothing");
        println!("legacy web form: {} files unchanged by opening; webforms/main-form.cfrm listed under WebForms", before.len());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// D-T15b (confirmed by the operator 2026-10-22): the tree offers *Rename to …*
    /// only for a form named for another kind, and only the extension changes.
    #[test]
    fn the_rename_offered_for_a_form_named_for_another_kind() {
        let cases = [
            ("webforms/main-form.cfrm", ProjectKind::Web, Some("webforms/main-form.wcfrm")),
            ("webforms/sub/a.mcfrm", ProjectKind::Web, Some("webforms/sub/a.wcfrm")),
            ("mobileforms/a.cfrm", ProjectKind::Mobile, Some("mobileforms/a.mcfrm")),
            ("forms/a.wcfrm", ProjectKind::Desktop, Some("forms/a.cfrm")),
            ("webforms/main-form.wcfrm", ProjectKind::Web, None),
            ("forms/a.cfrm", ProjectKind::Desktop, None),
            ("src/main.cbl", ProjectKind::Web, None),
        ];
        for (rel, kind, want) in cases {
            assert_eq!(form_rename_for_kind(rel, kind).as_deref(), want, "{rel} in a {kind:?} project");
        }
        println!("rename offered: {} cases, a matching name and a non-form offer none", cases.len());
    }

    /// Spec 117 T27: a draft, a data source and a model go to their own lists; a frozen copy in a
    /// version folder goes to none.
    #[test]
    fn insight_files_go_to_their_own_lists() {
        assert_eq!(InsightList::of_path("insights/a/insight.cins"), Some(InsightList::Insights));
        assert_eq!(InsightList::of_path("insights/datasources/X.CDSRC"), Some(InsightList::Datasources));
        assert_eq!(InsightList::of_path("insights\\models\\m.csem"), Some(InsightList::Models));
        assert_eq!(InsightList::of_path("insights/flows/sales_prepared.cflow"), Some(InsightList::Flows), "spec 118 R1");
        assert_eq!(InsightList::of_path("insights/a/versions/v0001/flows/f.cflow"), None, "a frozen flow is in no list");
        assert_eq!(InsightList::of_path("insights/reference/postal.cref"), Some(InsightList::References), "spec 118 T11");
        assert_eq!(InsightList::of_path("insights/reference/gleif.cconn"), Some(InsightList::References), "spec 118 T22");
        assert_eq!(InsightList::of_path("insights/reference/postal.csv"), Some(InsightList::References), "its data with it");
        assert_eq!(InsightList::of_path("data/postal.csv"), None, "any other CSV is not a reference table's");
        assert_eq!(InsightList::of_path("insights/a/versions/v0001/insight.cins"), None);
        assert_eq!(InsightList::of_path("insights/a/state.toml"), None);
        let mut p = CoboltProject::new("Demo", "src/main.cbl");
        for rel in ["insights/a/insight.cins", "insights/datasources/X.cdsrc", "insights/models/m.csem", "insights/a/versions/v0001/model.csem"] {
            p.add_file(rel);
        }
        p.add_file_to("insights/b/insight.cins", Category::Insights);
        assert_eq!(p.files.insights, ["insights/a/insight.cins", "insights/b/insight.cins"]);
        assert_eq!((p.files.datasources.len(), p.files.models.len()), (1, 1));
        assert!(p.files.assets.is_empty() && p.files.models == ["insights/models/m.csem"], "a frozen copy is in no list");
        assert!(p.files_in(Category::Insights).is_empty(), "its rows are not a file tree");
        assert_eq!(Category::from_root_component("insights/a"), None);
    }

    /// WASM-001 R11, R12 / AC4: the tree of each kind.
    #[test]
    fn the_tree_follows_the_kind() {
        assert_eq!(Category::top_for(ProjectKind::Desktop), Category::TOP.to_vec(), "Desktop: unchanged");
        let rest = [
            Category::IndexedFiles,
            Category::SqlConnections,
            Category::CommonCode,
            Category::Insights,
            Category::Generated,
            Category::ExternalCrates,
            Category::Assets,
            Category::Documentation,
        ];
        let expect = |forms: Category| -> Vec<Category> {
            let mut v = vec![forms, Category::Backend];
            v.extend(rest);
            v
        };
        assert_eq!(Category::top_for(ProjectKind::Web), expect(Category::WebForms));
        assert_eq!(Category::top_for(ProjectKind::Mobile), expect(Category::MobileForms));
        for kind in [ProjectKind::Web, ProjectKind::Mobile] {
            assert!(!Category::top_for(kind).contains(&Category::Forms), "{kind:?} shows no Forms");
        }
        // Their folders, and that a folder maps back to its node.
        assert_eq!(
            (Category::WebForms.root_subdir(), Category::MobileForms.root_subdir(), Category::Backend.root_subdir()),
            ("webforms", "mobileforms", "backend")
        );
        assert_eq!(Category::from_root_component("webforms/sub/x.cfrm"), Some(Category::WebForms));
        assert_eq!(Category::from_root_component("MobileForms"), Some(Category::MobileForms));
        assert_eq!(Category::from_root_component("backend/src"), Some(Category::Backend));
        assert_eq!(Category::from_root_component("forms"), Some(Category::Forms));
        assert!(Category::Forms.is_forms() && Category::WebForms.is_forms() && Category::MobileForms.is_forms());
        assert!(!Category::Backend.is_forms() && Category::Backend.is_addable());
    }

    /// A program or copybook written under `backend/` outside the IDE is in the
    /// project the next time it opens; a Desktop project and listed files are untouched.
    #[test]
    fn unlisted_backend_files_are_adopted_on_load() {
        let dir = std::env::temp_dir().join("prc-ide-adopt-backend");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("backend/src")).unwrap();
        std::fs::create_dir_all(dir.join("backend/COPYBOOKS")).unwrap();
        std::fs::create_dir_all(dir.join("backend/generated/insights")).unwrap();
        for f in [
            "backend/src/a.cbl",
            "backend/COPYBOOKS/r.cpy",
            "backend/COPYBOOKS/notes.txt",
            "backend/generated/insights/insight-service.cbl",
            "backend/generated/insights/INSIGHT-QUERY.cpy",
        ] {
            std::fs::write(dir.join(f), "").unwrap();
        }
        let mut web = CoboltProject::new("W", "");
        web.project.kind = ProjectKind::Web;
        web.files.backend.push("backend/src/a.cbl".into());
        // What an earlier IDE adopted (T45): the generated programs, which never belong in the list.
        web.files.backend.push("backend/generated/insights/insight-service.cbl".into());
        let manifest = dir.join("W.project.toml");
        save_project(&web, &manifest).unwrap();
        let loaded = load_project(&manifest).unwrap();
        assert_eq!(loaded.files.backend, ["backend/src/a.cbl", "backend/COPYBOOKS/r.cpy"], "backend/generated/ is neither adopted nor kept");

        // A Desktop project without insights has no Backend: `backend/src/x.cbl` is Common Code, as it always was.
        let mut desktop = CoboltProject::new("D", "");
        assert!(desktop.adopt_backend_files(&dir).is_empty(), "Desktop without insights has no Backend");
        assert_eq!(desktop.category_of_path("backend/src/a.cbl"), Category::CommonCode);
        assert!(!desktop.top_categories().contains(&Category::Backend));
        // Spec 117 D3 (T14): with its first insight it has one, and adopts the same files the same way.
        desktop.files.insights.push("insights/sales/insight.cins".into());
        assert_eq!(desktop.category_of_path("backend/src/a.cbl"), Category::Backend);
        assert!(desktop.category_accepts(Category::Backend, FileKind::Source));
        assert_eq!(desktop.adopt_backend_files(&dir), ["backend/COPYBOOKS/r.cpy", "backend/src/a.cbl"]);
        assert_eq!(desktop.files.backend, ["backend/COPYBOOKS/r.cpy", "backend/src/a.cbl"]);
        let top = desktop.top_categories();
        assert_eq!(top[..2], [Category::Forms, Category::Backend], "the Backend shows after Forms");
        assert_eq!(top.len(), Category::TOP.len() + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A picked image from outside the project is copied into `Assets/` and stored
    /// relative; a name taken by other content is not overwritten; the same
    /// content is reused; a file inside the project is only made relative.
    #[test]
    fn a_picked_image_from_outside_is_copied_into_assets() {
        let base = std::env::temp_dir().join("prc-ide-import-asset");
        let _ = std::fs::remove_dir_all(&base);
        let (root, out) = (base.join("proj"), base.join("downloads"));
        std::fs::create_dir_all(root.join("Assets")).unwrap();
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("logo.png"), b"one").unwrap();
        assert_eq!(import_asset(&root, &out.join("logo.png")).unwrap(), ("Assets/logo.png".to_owned(), true));
        assert_eq!(std::fs::read(root.join("Assets/logo.png")).unwrap(), b"one");
        assert_eq!(import_asset(&root, &out.join("logo.png")).unwrap(), ("Assets/logo.png".to_owned(), false), "same content: reused");
        std::fs::write(out.join("logo.png"), b"two").unwrap();
        assert_eq!(import_asset(&root, &out.join("logo.png")).unwrap(), ("Assets/logo-2.png".to_owned(), true), "other content: a new name");
        assert_eq!(std::fs::read(root.join("Assets/logo.png")).unwrap(), b"one", "the first is untouched");
        assert_eq!(import_asset(&root, &root.join("Assets/logo.png")).unwrap(), ("Assets/logo.png".to_owned(), false));
        let _ = std::fs::remove_dir_all(&base);
    }

    /// Forms and the Backend go to their lists by the project's kind; a Desktop
    /// project's `backend/` is a folder like any other.
    #[test]
    fn files_are_routed_by_the_projects_kind() {
        let mut web = CoboltProject::new("W", "");
        web.project.kind = ProjectKind::Web;
        for rel in ["webforms/main-form.cfrm", "backend/src/health.cbl", "backend/COPYBOOKS/rec.cpy", "src/shared.cbl", "Assets/logo.png", "indexed/c.cidx"] {
            web.add_file(rel);
        }
        assert_eq!(web.files.forms, ["webforms/main-form.cfrm"]);
        assert_eq!(web.files.backend, ["backend/src/health.cbl", "backend/COPYBOOKS/rec.cpy"]);
        assert_eq!(web.files.sources, ["src/shared.cbl"]);
        assert_eq!(web.files_in(Category::WebForms), web.files_in(Category::Forms), "one list, whichever node shows it");
        assert_eq!(web.category_of_kind(FileKind::Form), Category::WebForms);
        assert!(web.category_accepts(Category::Backend, FileKind::Source) && !web.category_accepts(Category::Backend, FileKind::Form));
        assert!(web.category_accepts(Category::WebForms, FileKind::Form));
        // Folder operations reach the Backend's list.
        web.rename_prefix("backend/src", "backend/programs");
        assert!(web.files.backend.contains(&"backend/programs/health.cbl".to_string()));
        web.move_entry("backend/programs/health.cbl", "backend/health.cbl");
        assert_eq!(web.drain_under("backend"), ["backend/health.cbl", "backend/COPYBOOKS/rec.cpy"]);
        assert!(web.files.backend.is_empty());
        web.add_file("backend/x.cbl");
        web.remove_file("backend/x.cbl");
        assert!(web.files.backend.is_empty());
        assert!(web.all_files().all(|f| !f.starts_with("backend/")));
        web.add_file("backend/y.cbl");
        assert!(web.all_files().any(|f| f == "backend/y.cbl"), "a Backend file is a project file (packaged, listed)");

        let mut desktop = CoboltProject::new("D", "src/main.cbl");
        desktop.add_file("backend/src/x.cbl");
        assert_eq!(desktop.files.sources, ["backend/src/x.cbl"], "Desktop: Common Code, as before");
        assert!(desktop.files.backend.is_empty());
        assert_eq!(desktop.category_of_path("forms/a.cfrm"), Category::Forms);
    }

    /// The directory a recursive walk of "Forms" covers is the project's own.
    #[test]
    fn walking_the_forms_finds_them_in_whichever_folder_the_kind_keeps_them() {
        let dir = scratch("walk");
        std::fs::create_dir_all(dir.join("webforms/sub")).unwrap();
        std::fs::write(dir.join("webforms/sub/a.cfrm"), "<Form/>").unwrap();
        assert_eq!(recursive_category_files(&dir, Category::Forms), ["webforms/sub/a.cfrm"]);
        assert_eq!(recursive_category_files(&dir, Category::WebForms), ["webforms/sub/a.cfrm"]);
        assert!(recursive_category_files(&dir, Category::Backend).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// WASM-001 AC3, the IDE's half: every project the tools create is a
    /// manifest the IDE saves back unchanged (so the first save after opening
    /// rewrites nothing), and the IDE's way of creating — `plan` then
    /// `write_into` — makes the very tree `create_project` makes.
    #[test]
    fn what_the_tools_create_is_what_the_ide_saves_and_the_two_routes_make_one_tree() {
        let base = scratch("agree");
        let catalogue = templates::builtin();
        let mut variants: Vec<CreateRequest> = Vec::new();
        for t in catalogue.iter().filter(|t| t.creatable) {
            variants.push(CreateRequest::new("Shop").template(t.id));
            let mut full = CreateRequest::new("Shop Two").template(t.id);
            full.description = "Everything set".into();
            full.locale = "ja-JP".into();
            full.version = "3.4.5".into();
            full.theme = "spatial".into();
            variants.push(full);
            if t.option("backend").is_some() {
                variants.push(CreateRequest::new("Lean").template(t.id).option("backend", "false").option("sample", "false"));
                variants.push(CreateRequest::new("Stand").template(t.id).option("style", "standalone"));
            }
            if t.option("orientation").is_some() {
                variants.push(CreateRequest::new("Turn").template(t.id).option("orientation", "landscape").option("min_os", t.option("min_os").map(|_| match t.mobile.map(|m| m.0) {
                    Some(MobilePlatform::Ios) => "26.0",
                    _ => "36",
                }).unwrap()));
            }
            if t.id == "desktop" {
                variants.push(CreateRequest::new("Plain").template("desktop").option("window_style", "single").option("high_dpi", "false").option("sample", "false"));
            }
        }
        let mut checked = 0usize;
        let mut named_forms = 0usize;
        for (i, request) in variants.iter().enumerate() {
            // The IDE's route.
            let ide_dir = base.join(format!("ide-{i}"));
            let plan = create::plan(request, &catalogue).unwrap();
            plan.write_into(&ide_dir, &plan.manifest_name).unwrap();
            // The tools' route.
            let tool_dir = base.join(format!("tool-{i}"));
            create::create_project_with(&tool_dir, request).unwrap();
            assert_eq!(tree(&ide_dir), tree(&tool_dir), "variant {i}: the two routes made different trees");
            // The IDE saves it back as it is.
            let manifest = ide_dir.join(&plan.manifest_name);
            let written = std::fs::read_to_string(&manifest).unwrap();
            let loaded = load_project(&manifest).unwrap_or_else(|e| panic!("variant {i} does not load: {e}\n{written}"));
            assert_eq!(loaded.kind(), plan.kind, "variant {i}");
            // WASM-001 Q2: the forms carry the kind's own extension.
            for f in &loaded.files.forms {
                assert!(f.ends_with(&format!(".{}", plan.kind.form_extension())), "variant {i}: {f}");
                named_forms += 1;
            }
            let resaved = scratch(&format!("resave-{i}"));
            // The seal covers the name and the form files: save beside them.
            for f in &loaded.files.forms {
                let to = resaved.join(f);
                std::fs::create_dir_all(to.parent().unwrap()).unwrap();
                std::fs::copy(ide_dir.join(f), to).unwrap();
            }
            let path = resaved.join(&plan.manifest_name);
            save_project(&loaded, &path).unwrap();
            assert_eq!(
                std::fs::read_to_string(&path).unwrap(),
                written,
                "variant {i} ({} {}): the IDE's save is not the manifest the tools wrote",
                request.template,
                request.name
            );
            let _ = std::fs::remove_dir_all(&resaved);
            checked += 1;
        }
        println!("create/save agreement: {checked} requests over 6 templates; each made one tree by both routes, and each manifest saved back byte for byte; {named_forms} forms named with their kind's extension");
        assert!(named_forms > 0, "the Web and Mobile variants make forms");
        let _ = std::fs::remove_dir_all(base);
    }

    /// The headless Desktop default is still the IDE's own serialisation: the
    /// golden template the tools carry (the existing byte-identity guard) and
    /// the default request agree.
    #[test]
    fn the_default_request_is_the_golden_desktop_manifest() {
        let plan = create::plan(&CreateRequest::new("Inventory"), &templates::builtin()).unwrap();
        assert_eq!(plan.manifest, create::render_manifest("Inventory.project", "src/main.cbl"));
        assert_eq!(plan.folders.len(), create::PROJECT_FOLDERS.len());
        assert_eq!(plan.kind, ProjectKind::Desktop);
    }

    /// Create from Template: a copy has the files the developer wrote, none of
    /// the build output, its own name, and a main form the runtime accepts.
    #[test]
    fn a_project_is_copied_from_a_template_project() {
        let base = scratch("clone");
        let src = base.join("Source");
        create::create_project_with(&src, &CreateRequest::new("Source").template("web")).unwrap();
        std::fs::create_dir_all(src.join("dist/web")).unwrap();
        std::fs::write(src.join("dist/web/index.html"), "built").unwrap();
        std::fs::create_dir_all(src.join("temp")).unwrap();
        std::fs::write(src.join("temp/scratch.txt"), "x").unwrap();
        std::fs::write(src.join("docs-note.md"), "keep me").unwrap();
        // A native project is generated and named after the source (WASM-012 R16): it stays behind.
        std::fs::create_dir_all(src.join("android/src-tauri/gen/android")).unwrap();
        std::fs::write(src.join("android/src-tauri/gen/android/settings.gradle"), "rootProject.name = 'Source'").unwrap();
        let before = tree(&src);

        let dest = base.join("Copy");
        let done = create::clone_project(&src.join("Source.project.toml"), &dest, "Copy.project").unwrap();
        assert_eq!(done.manifest, dest.join("Copy.project.toml"));
        assert!(dest.join("webforms/main-form.wcfrm").is_file() && dest.join("backend/src/health.cbl").is_file());
        assert!(dest.join("docs-note.md").is_file(), "the developer's own files");
        assert!(!dest.join("dist/web/index.html").exists() && !dest.join("temp/scratch.txt").exists(), "no build output");
        assert!(!dest.join("android").exists(), "no native project named after the source");
        assert!(!dest.join("Source.project.toml").exists(), "the source's manifest stays behind");
        let copy = load_project(&done.manifest).unwrap();
        assert_eq!(copy.project.name, "Copy.project");
        assert_eq!(copy.kind(), ProjectKind::Web);
        assert_eq!(copy.project.built_with_version, "");
        assert_eq!(
            cobolt_compiler::main_form_guard::authorize_form_start(&dest.join("webforms/main-form.wcfrm"), None),
            cobolt_compiler::main_form_guard::StartVerdict::Allowed,
            "the seal covers the new name"
        );
        assert_eq!(tree(&src), before, "the source is untouched");
        // Refusals.
        assert!(create::clone_project(&src.join("Source.project.toml"), &dest, "Again.project").unwrap_err().contains("not empty"));
        assert!(create::clone_project(&src.join("Source.project.toml"), &src.join("inside"), "In.project").unwrap_err().contains("inside"));
        assert!(create::clone_project(&base.join("nothing.toml"), &base.join("X"), "X.project").is_err());
        println!("create from template: {} files / {} bytes copied, build output and the source's manifest left behind", done.files, done.bytes);
        let _ = std::fs::remove_dir_all(base);
    }
}
