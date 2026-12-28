// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Named service connections a project defines once and its forms point at.
//!
//! A `RestClient` carried its whole connection — base URL, auth, timeouts — on
//! the control, which meant two things. A project talking to the same API from
//! six forms configured it six times and drifted; and the **credential had
//! nowhere to live but the `.cfrm`**, which is a file people commit. That is
//! how a live key reached this repository's own `main`.
//!
//! A connection is now definable once, at project level, and referenced by
//! name. The control keeps its local properties and a `Configuration` property
//! that selects between them:
//!
//! * empty — **local**: the control's own properties, exactly as before, so
//!   every existing form behaves identically and nothing had to be migrated.
//! * a connection id — **project**: that connection's fields are resolved into
//!   the control before the form runs, and the control's own are ignored.
//!
//! **The secret is never part of this.** Like the compiler's `ExternalCrate`,
//! the record here is the non-secret half and round-trips in `cobolt.toml`; the
//! key lives in the machine-local store under `connection::<id>` and reaches a
//! running form through the environment, the same discipline the Maps and Web
//! Search keys have always used (R31). A colleague who checks the project out
//! gets the connections and supplies their own key.
//!
//! The type lives in **`cobolt-forms`** — the crate every form host, the
//! compiler, the CLI and the IDE already share. It began in `cobolt-compiler`
//! (following `ExternalCrate`, so `rcrun build` could read the records with no
//! IDE involved), and moved here the moment the three form hosts had to resolve
//! a connection themselves: `cobolt-form-host` does not depend on the compiler
//! and should not, and a runtime host is exactly who needs this. The compiler
//! still reads the same records from the same `cobolt.toml`.

use serde::{Deserialize, Serialize};

/// The control property that selects local or project configuration.
pub const CONFIGURATION_PROP: &str = "Configuration";

fn default_true() -> bool {
    true
}

fn default_timeout_seconds() -> u32 {
    30
}

fn default_method() -> String {
    "GET".to_string()
}

fn default_auth_type() -> String {
    "None".to_string()
}

/// One named REST connection: everything a `RestClient` needs to reach a
/// service, minus the credential.
///
/// Field names mirror the control's own properties deliberately — the whole
/// operation of "use the project's configuration" is copying these onto the
/// control, and a reader should be able to see that they line up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestConnection {
    /// UUID v4, generated at creation. What a form stores, so renaming a
    /// connection does not break the forms that use it.
    pub id: String,
    /// Unique, human-facing display name — what the properties pane shows and
    /// what a reviewer sees in a diff.
    pub name: String,
    #[serde(default)]
    pub base_url: String,
    #[serde(default = "default_method")]
    pub default_method: String,
    /// `None` | `Bearer` | `Basic` | `APIKey` — the control's own vocabulary.
    #[serde(default = "default_auth_type")]
    pub auth_type: String,
    /// `key: value` pairs, newline-separated, as on the control.
    #[serde(default)]
    pub default_headers: String,
    #[serde(default = "default_timeout_seconds")]
    pub timeout_seconds: u32,
    #[serde(default = "default_true")]
    pub follow_redirects: bool,
    #[serde(default = "default_true")]
    pub verify_tls: bool,
}

impl RestConnection {
    /// A new connection with the control's own defaults, so "add a connection"
    /// starts from what a fresh `RestClient` would have done.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            base_url: String::new(),
            default_method: default_method(),
            auth_type: default_auth_type(),
            default_headers: String::new(),
            timeout_seconds: default_timeout_seconds(),
            follow_redirects: true,
            verify_tls: true,
        }
    }
}

/// The machine-local credential slot holding one connection's secret.
///
/// Deliberately keyed by **id**, not by name: renaming a connection must not
/// orphan its key. Same shape as the model providers' `providerkey::<id>`.
pub fn connection_key_slot(id: &str) -> String {
    format!("connection::{}", id.trim())
}

/// One named **web search** connection: which provider answers, and how it is
/// configured — minus the credential.
///
/// The same shape and the same discipline as [`RestConnection`], for the same
/// reason. A project searching from several forms configured the provider,
/// engine id and result count on each of them, and the key had one
/// project-wide slot that could hold exactly one provider's credential — so
/// "search Brave here and a private SearXNG there" was not expressible at all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchConnection {
    /// UUID v4. What a form stores, so a rename does not break it.
    pub id: String,
    pub name: String,
    /// One of `Google`, `Brave`, `Serper`, `Tavily`, `SearXNG` — the same
    /// vocabulary the control's own `Provider` property uses.
    #[serde(default = "default_provider")]
    pub provider: String,
    /// The SearXNG instance's base URL. Ignored by the hosted providers.
    #[serde(default)]
    pub endpoint: String,
    /// Google's Programmable Search Engine `cx`. Read only when `provider` is
    /// Google, and **not a secret** — it travels in the request URL, which is
    /// why it lives in the project file with the rest of the record.
    #[serde(default)]
    pub search_engine_id: String,
}

// NOTE: a connection deliberately carries **no `num_results` and no
// `safe_search`**. It is *where and how to reach a service* — the provider, its
// address, its engine id, and (machine-locally) its credential. How many
// results this call wants, and how strictly to filter them, are **per-call**
// settings that belong to the control: a form changes them at run time, and the
// PowerDemo3 buttons do exactly that.
//
// They were fields here at first, and the cost was immediate: a bound control's
// designed `NumResults` was silently overwritten at seed time, so a button
// whose whole job was `MOVE 10 TO Web-Find::NumResults` could not change
// anything, and the safe-search toggle fought the connection (operator,
// 2026-09-08: "Ask for ten does not work / Safe search on/off does not work").
// A default that overwrites what the developer set is not a default.

fn default_provider() -> String {
    "Google".to_string()
}

impl SearchConnection {
    /// A new connection with the control's own defaults.
    pub fn new(id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            provider: default_provider(),
            endpoint: String::new(),
            search_engine_id: String::new(),
        }
    }
}

/// Copy a search connection's fields onto a control, replacing its local ones.
///
/// `ApiKey` is **not** set here — it is not in this record, and arrives from
/// the environment like every other credential.
pub fn apply_search(ctrl: &mut crate::Control, conn: &SearchConnection) {
    use crate::PropValue as P;
    ctrl.set_prop("Provider", P::String(conn.provider.clone()));
    ctrl.set_prop("Endpoint", P::String(conn.endpoint.clone()));
    ctrl.set_prop("SearchEngineId", P::String(conn.search_engine_id.clone()));
    // NumResults and SafeSearch are deliberately NOT touched — see the note on
    // `SearchConnection`. They are the control's, and the form changes them.
}

/// Resolve every `WebSearch` bound to a project connection, returning the
/// `(control id, missing connection id)` pairs that named nothing.
///
/// The mirror of [`resolve_all`], and it refuses the same silent fallback: a
/// control told to ignore its own settings must not quietly use them.
pub fn resolve_search_all(
    controls: &mut [crate::Control],
    connections: &[SearchConnection],
) -> Vec<(String, String)> {
    let mut dangling = Vec::new();
    for ctrl in controls.iter_mut() {
        if ctrl.control_type != crate::ControlType::WebSearch {
            continue;
        }
        let Some(id) = configuration_id(ctrl) else {
            continue;
        };
        match connections.iter().find(|c| c.id == id).cloned() {
            Some(conn) => apply_search(ctrl, &conn),
            None => dangling.push((ctrl.id.clone(), id)),
        }
    }
    dangling
}

/// One configured **model provider**, as an `AgentObject` sees it.
///
/// Unlike the other two this is **not stored in the project**. It is assembled
/// from the machine's own Model Providers (spec 048), which are deliberately
/// machine-wide — "configuring Anthropic once should serve every project" —
/// and it exists here only to carry the resolved provider and endpoint to a
/// running form by the same route the other kinds take.
///
/// The consequence is deliberate and was chosen with open eyes: an
/// `AgentObject` bound to a provider resolves on a machine that has that
/// provider configured, and reports a clear "no such provider configured" on
/// one that does not. What it buys is that **an agent's API key stops living
/// in the `.cfrm`**, which is how a live key reached this repository's `main`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentConnection {
    /// The provider id — `anthropic`, `openai`, `ollama` … — which is also
    /// what the control stores, so a `.cfrm` reads legibly.
    pub id: String,
    /// Display label for the properties pane.
    pub name: String,
    /// The provider id again, in the vocabulary `AgentAPI` speaks. Kept
    /// separate from `id` so the two can diverge without breaking forms.
    #[serde(default)]
    pub provider: String,
    #[serde(default)]
    pub endpoint: String,
}

impl AgentConnection {
    pub fn new(id: impl Into<String>, name: impl Into<String>, endpoint: impl Into<String>) -> Self {
        let id = id.into();
        Self {
            provider: id.clone(),
            id,
            name: name.into(),
            endpoint: endpoint.into(),
        }
    }
}

/// The environment variable carrying the machine's model providers to a
/// running form, as JSON.
///
/// The other two catalogues live in `cobolt.toml` and so reach a form through
/// the project; these do not exist there at all, so the environment is their
/// only route — and it is one route rather than two, serving both the IDE's
/// Run Form child and a deployed application whose operator sets it.
pub const AGENT_PROVIDERS_ENV: &str = "COBOLT_AGENT_PROVIDERS";

/// The model providers as JSON, for [`AGENT_PROVIDERS_ENV`].
pub fn agent_to_json(connections: &[AgentConnection]) -> String {
    serde_json::to_string(connections).unwrap_or_else(|_| "[]".to_owned())
}

/// Read them back. Unparseable text yields none rather than failing a launch.
pub fn agent_from_json(raw: &str) -> Vec<AgentConnection> {
    serde_json::from_str(raw.trim()).unwrap_or_default()
}

/// Copy a provider's connection onto an `AgentObject`.
///
/// Only the **connection**: `AgentModel`, `Temperature`, `MaximumTokens` and
/// `TimeoutSeconds` stay the control's own, because spec 048 put tuning on the
/// agent rather than the provider — one provider offers many models, and which
/// one this control uses is a property of this control.
///
/// `AgentAPIKey` is not set here; it arrives from the environment.
pub fn apply_agent(ctrl: &mut crate::Control, conn: &AgentConnection) {
    use crate::PropValue as P;
    // Spec 068 — a KnowledgeBase's endpoint embedder takes a provider the same
    // way, into its own `Embedding…` properties; its model stays its own.
    let (api, url) = if ctrl.control_type == crate::ControlType::KnowledgeBase {
        ("EmbeddingAPI", "EmbeddingURL")
    } else {
        ("AgentAPI", "AgentURL")
    };
    ctrl.set_prop(api, P::String(conn.provider.clone()));
    ctrl.set_prop(url, P::String(conn.endpoint.clone()));
}

/// Resolve every `AgentObject` bound to a configured provider.
pub fn resolve_agent_all(
    controls: &mut [crate::Control],
    connections: &[AgentConnection],
) -> Vec<(String, String)> {
    let mut dangling = Vec::new();
    for ctrl in controls.iter_mut() {
        if !matches!(
            ctrl.control_type,
            crate::ControlType::AgentObject | crate::ControlType::KnowledgeBase
        ) {
            continue;
        }
        let Some(id) = configuration_id(ctrl) else {
            continue;
        };
        match connections.iter().find(|c| c.id == id).cloned() {
            Some(conn) => apply_agent(ctrl, &conn),
            None => dangling.push((ctrl.id.clone(), id)),
        }
    }
    dangling
}

/// One project AWS connection (spec 078 R12): an AWS CLI profile NAME and a
/// region, the Lambda functions the application may reach, and an optional
/// route-table override — and nothing secret. The credential chain is the AWS
/// CLI's own (a profile, SSO, `aws login`), read by the AWS MCP server
/// process, never by the application. Keys a running program hands a
/// connection (`AWS-SET-CREDENTIALS`, spec 092 A6) live in the runtime's
/// memory, never in this record.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwsConnection {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub profile: String,
    #[serde(default)]
    pub region: String,
    /// Lambda functions whose names start with this are reachable (the
    /// server's `FUNCTION_PREFIX`).
    #[serde(default)]
    pub function_prefix: String,
    /// …or these, comma-separated (`FUNCTION_LIST`).
    #[serde(default)]
    pub function_list: String,
    /// A TOML fragment replacing route-table entries for this connection.
    #[serde(default)]
    pub routes_override: String,
}

impl AwsConnection {
    /// A connection field by the name a route-table placeholder uses
    /// (`{Connection.FunctionPrefix}`).
    pub fn field(&self, name: &str) -> String {
        match name {
            "Name" => self.name.clone(),
            "Profile" => self.profile.clone(),
            "Region" => self.region.clone(),
            "FunctionPrefix" => self.function_prefix.clone(),
            "FunctionList" => self.function_list.clone(),
            _ => String::new(),
        }
    }
}

/// Every named connection a project defines, in one record.
///
/// One record rather than one per kind because a built application carries the
/// whole thing as a single baked constant: adding a kind then costs a field
/// here and nothing at the fifteen places that construct the generated main.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalogue {
    #[serde(default)]
    pub rest: Vec<RestConnection>,
    #[serde(default)]
    pub search: Vec<SearchConnection>,
    /// Assembled from the machine's Model Providers rather than read from the
    /// project — see [`AgentConnection`].
    #[serde(default)]
    pub agent: Vec<AgentConnection>,
    /// Spec 078: the project's AWS connections.
    #[serde(default)]
    pub aws: Vec<AwsConnection>,
}

impl Catalogue {
    /// For baking into a built application.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned())
    }

    /// Read one back. Unparseable text yields an empty catalogue rather than
    /// failing the launch: a broken record must not stop an application whose
    /// forms may not use a connection at all.
    pub fn from_json(raw: &str) -> Self {
        serde_json::from_str(raw.trim()).unwrap_or_default()
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty() && self.search.is_empty() && self.agent.is_empty() && self.aws.is_empty()
    }
}

/// Read a catalogue back from the JSON a built application carries.
///
/// A shipped binary has no `cobolt.toml` to read, so the compiler bakes the
/// connections in as JSON and the generated main hands them straight to the
/// form host. Unparseable text yields none rather than failing the launch: a
/// broken catalogue must not stop an application whose forms may not use one.
pub fn from_json(raw: &str) -> Vec<RestConnection> {
    serde_json::from_str(raw.trim()).unwrap_or_default()
}

/// The catalogue as the JSON [`from_json`] reads.
pub fn to_json(connections: &[RestConnection]) -> String {
    serde_json::to_string(connections).unwrap_or_else(|_| "[]".to_owned())
}

/// The environment variable carrying ONE named connection's credential to a
/// running form.
///
/// One variable per connection rather than a single encoded map: no parsing,
/// no separator a key could contain, and a deployer setting up a built
/// application can see exactly which value goes where. Dashes become
/// underscores because a UUID carries them and environment names may not.
///
/// Lives here, beside [`connection_key_slot`], because the two ends of the
/// same journey must agree and they sit in different crates: the IDE reads the
/// key from the local store under the slot and sets this variable on the
/// child, and the form host reads the variable back.
pub fn connection_key_env(id: &str) -> String {
    format!(
        "COBOLT_CONNECTION_KEY_{}",
        id.trim().replace('-', "_").to_ascii_uppercase()
    )
}

// ── A control's OWN credential (R31) ────────────────────────────────────────

/// The control properties that hold a **credential** rather than a setting.
///
/// Exactly the three the System KB documents as `secret string` — a WebSearch's
/// `ApiKey`, an AgentObject's `AgentAPIKey`, a RestClient's `AuthToken`. The
/// KB's own wording is the authority, so the two cannot drift: a fourth secret
/// property added there belongs here in the same change.
///
/// `SearchEngineId` is deliberately absent. The KB is explicit that a `cx`
/// value is "a plain, non-secret id, not the API key", and `ConnectionString`
/// is an ADDRESS a form cannot reach its database without — withholding either
/// would break working forms to protect nothing.
pub const CREDENTIAL_PROPS: [&str; 4] = ["AgentAPIKey", "ApiKey", "AuthToken", "EmbeddingAPIKey"];

/// Is `name` one of [`CREDENTIAL_PROPS`]? Case-insensitive, because a property
/// name reaches this from XML a human may have edited.
pub fn is_credential_prop(name: &str) -> bool {
    CREDENTIAL_PROPS
        .iter()
        .any(|p| p.eq_ignore_ascii_case(name.trim()))
}

/// The local-store slot holding ONE control's own credential.
///
/// A control on LOCAL settings — not bound to a named connection — still needs
/// somewhere for its key to live, and that somewhere is never the `.cfrm`: a
/// form file is committed, and a key typed into the designer's API Key box
/// reached `origin/main` in the clear exactly that way (2026-09-07). The
/// form and the control together name the slot, so two forms may each keep
/// their own key for a control of the same name.
pub fn control_key_slot(form: &str, control_id: &str) -> String {
    format!(
        "control::{}::{}",
        form.trim().to_ascii_uppercase(),
        control_id.trim()
    )
}

/// The environment variable carrying one control's own credential to a running
/// form — the local-settings sibling of [`connection_key_env`], and the same
/// contract: the IDE reads the slot and sets the variable, the form host reads
/// the variable back.
///
/// Every character an environment name may not carry becomes `_`, and the two
/// halves are joined by a DOUBLE underscore so `A_B`+`C` and `A`+`B_C` cannot
/// collide on one name.
pub fn control_key_env(form: &str, control_id: &str) -> String {
    let clean = |s: &str| -> String {
        s.trim()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
            .collect()
    };
    format!(
        "COBOLT_CONTROL_KEY_{}__{}",
        clean(form),
        clean(control_id)
    )
}

/// The connection a control is bound to, or `None` when it is on its own
/// local settings.
///
/// An id that names no connection also yields `None` *and* is reported by
/// [`unresolved_configuration`], because silently falling back to the local
/// settings of a control that was configured to ignore them would send a
/// request somewhere the developer did not choose.
pub fn bound_connection<'a>(
    ctrl: &crate::Control,
    connections: &'a [RestConnection],
) -> Option<&'a RestConnection> {
    let id = configuration_id(ctrl)?;
    connections.iter().find(|c| c.id == id)
}

/// The `Configuration` id set on a control, if any. Empty means local.
pub fn configuration_id(ctrl: &crate::Control) -> Option<String> {
    ctrl.get_prop(CONFIGURATION_PROP)
        .map(|v| v.as_str().trim().to_owned())
        .filter(|s| !s.is_empty())
}

/// `Some(id)` when a control names a configuration that does not exist.
///
/// A dangling reference is a configuration error, not a silent fallback: the
/// project once had that connection and no longer does, so the honest outcome
/// is to say so rather than quietly use settings the developer overrode.
pub fn unresolved_configuration(
    ctrl: &crate::Control,
    connections: &[RestConnection],
) -> Option<String> {
    let id = configuration_id(ctrl)?;
    connections.iter().all(|c| c.id != id).then_some(id)
}

/// Copy a connection's fields onto a control, replacing its local ones.
///
/// Applied before the form runs, so the interpreter reads `BaseURL`,
/// `AuthType` and the rest exactly as it always has and needs to know nothing
/// about connections. `AuthToken` is **not** set here — it is not in this
/// record; it arrives separately from the machine-local store.
pub fn apply(ctrl: &mut crate::Control, conn: &RestConnection) {
    use crate::PropValue as P;
    ctrl.set_prop("BaseURL", P::String(conn.base_url.clone()));
    ctrl.set_prop("DefaultMethod", P::String(conn.default_method.clone()));
    ctrl.set_prop("AuthType", P::String(conn.auth_type.clone()));
    ctrl.set_prop("DefaultHeaders", P::String(conn.default_headers.clone()));
    ctrl.set_prop("TimeoutSeconds", P::Int(conn.timeout_seconds as i64));
    ctrl.set_prop("FollowRedirects", P::Bool(conn.follow_redirects));
    ctrl.set_prop("VerifyTLS", P::Bool(conn.verify_tls));
}

/// Resolve every `RestClient` in `controls` that is bound to a project
/// connection, returning the ids that named nothing.
///
/// The caller decides what an unresolved id means; the compiler refuses the
/// build, and the IDE reports it rather than running a form at an address
/// nobody chose.
pub fn resolve_all(
    controls: &mut [crate::Control],
    connections: &[RestConnection],
) -> Vec<(String, String)> {
    let mut dangling = Vec::new();
    for ctrl in controls.iter_mut() {
        if ctrl.control_type != crate::ControlType::RestClient {
            continue;
        }
        if let Some(id) = unresolved_configuration(ctrl, connections) {
            dangling.push((ctrl.id.clone(), id));
            continue;
        }
        if let Some(conn) = bound_connection(ctrl, connections).cloned() {
            apply(ctrl, &conn);
        }
    }
    dangling
}

// ── SQL connections (spec 087 R33–R39) ───────────────────────────────────────

fn default_sql_backend() -> String {
    "sqlite".to_string()
}

fn is_false(b: &bool) -> bool {
    !*b
}

/// One of a project's named SQL connections: what embedded SQL's
/// `CONNECT TO name` and an `SqlDatabase` control's `SqlConnection` reach.
///
/// The **non-secret half only**, as with [`RestConnection`]: no user name or
/// password ever lives in the project file (R33). In the IDE they are kept in
/// the credential vault; a running application takes them from the
/// environment ([`sql_env_var`]) or its own key store. The same record is a
/// `[[connection]]` of the deployment file beside a built binary, where a
/// `user` may be written (R39) but never a password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SqlConnection {
    /// Unique within the project, compared without regard to case.
    pub name: String,
    /// `sqlite`, `postgresql` or `mysql`.
    #[serde(default = "default_sql_backend")]
    pub backend: String,
    /// SQLite: the database file, relative to the project (or, in the
    /// deployment file, absolute).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    /// PostgreSQL and MySQL: where the server is.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub database: String,
    /// The deployment file only: the user name, overridable by
    /// `<APP>_SQL_<NAME>_USER`. Never written to the project file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub user: String,
    /// The connection SQL uses when no `CONNECT` was made (R35).
    #[serde(default, skip_serializing_if = "is_false")]
    pub default: bool,
    /// SQLite: create the file when it does not exist; otherwise a missing
    /// file is an error rather than a new empty database.
    #[serde(default, rename = "create-if-missing", skip_serializing_if = "is_false")]
    pub create_if_missing: bool,
    /// What the connection holds and what it is for, written for an AI agent ("Definition for AI"). Never part
    /// of the deployment file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub definition: String,
}

impl SqlConnection {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            backend: default_sql_backend(),
            path: String::new(),
            host: String::new(),
            port: None,
            database: String::new(),
            user: String::new(),
            default: false,
            create_if_missing: false,
            definition: String::new(),
        }
    }
}

/// `name` as it appears in an environment variable: upper-cased, every
/// character other than a letter or a digit replaced by `_` (R39).
pub fn sql_env_name(name: &str) -> String {
    name.trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_uppercase() } else { '_' })
        .collect()
}

/// The environment variable that overrides `part` (`URL`, `USER`,
/// `PASSWORD`) of SQL connection `name` of application `app`:
/// `<APP>_SQL_<NAME>_<PART>` (R39).
pub fn sql_env_var(app: &str, name: &str, part: &str) -> String {
    format!("{}_SQL_{}_{}", sql_env_name(app), sql_env_name(name), part.to_ascii_uppercase())
}

/// The IDE credential-vault slot that keeps `part` (`user` or `password`) of
/// SQL connection `name` of application `app` (spec 087 R33) — never the
/// project file.
pub fn sql_credential_slot(app: &str, name: &str, part: &str) -> String {
    format!("sql::{}::{}::{}", sql_env_name(app), sql_env_name(name), part.to_ascii_lowercase())
}

/// The SQL connections in a TOML document's `table` array — the project
/// file's `sql-connections`, or the deployment file's `connection` — and the
/// names of those that carry a `password` key, which is never honoured (R39):
/// the caller refuses them with a message naming the file.
pub fn parse_sql_connections(text: &str, table: &str) -> Result<(Vec<SqlConnection>, Vec<String>), String> {
    let value: toml::Value = toml::from_str(text).map_err(|e| e.to_string())?;
    let Some(items) = value.get(table).and_then(|v| v.as_array()) else {
        return Ok((Vec::new(), Vec::new()));
    };
    let mut out = Vec::new();
    let mut with_password = Vec::new();
    for item in items {
        let conn: SqlConnection = item.clone().try_into().map_err(|e: toml::de::Error| e.to_string())?;
        if item.get("password").is_some() {
            with_password.push(conn.name.clone());
        }
        out.push(conn);
    }
    Ok((out, with_password))
}

/// The `application` a deployment file names: the project whose `<APP>_SQL_<NAME>_*` variables go over its connections.
pub fn deployment_application(text: &str) -> Option<String> {
    let value: toml::Value = toml::from_str(text).ok()?;
    value.get("application")?.as_str().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Control, ControlType, PropValue};

    fn conn() -> RestConnection {
        RestConnection {
            id: "11111111-2222-3333-4444-555555555555".into(),
            name: "Billing API (prod)".into(),
            base_url: "https://billing.example.com".into(),
            default_method: "POST".into(),
            auth_type: "Bearer".into(),
            default_headers: "Accept: application/json".into(),
            timeout_seconds: 45,
            follow_redirects: false,
            verify_tls: false,
        }
    }

    /// Every property, sorted — `Control` has no `PartialEq`, and "was this
    /// control left alone?" is exactly a question about its properties.
    fn snapshot(c: &Control) -> Vec<(String, String)> {
        let mut v: Vec<(String, String)> = c
            .properties
            .iter()
            .map(|(k, p)| (k.clone(), p.to_xml_string()))
            .collect();
        v.sort();
        v
    }

    fn rest(configuration: &str) -> Control {
        let mut c = Control::new("REST-1", ControlType::RestClient, 0, 0);
        c.set_prop("BaseURL", PropValue::String("https://local.invalid".into()));
        c.set_prop("DefaultMethod", PropValue::String("GET".into()));
        c.set_prop("AuthType", PropValue::String("None".into()));
        if !configuration.is_empty() {
            c.set_prop(
                CONFIGURATION_PROP,
                PropValue::String(configuration.to_owned()),
            );
        }
        c
    }

    /// **An unset Configuration keeps the control's own settings, untouched.**
    ///
    /// Every form in existence is on this path, so it is the one that must not
    /// move: the feature is opt-in per control, and a project that defines no
    /// connections behaves exactly as it did.
    #[test]
    fn a_control_with_no_configuration_is_left_entirely_alone() {
        let mut controls = vec![rest("")];
        let before = snapshot(&controls[0]);
        let dangling = resolve_all(&mut controls, &[conn()]);
        assert!(dangling.is_empty());
        assert_eq!(snapshot(&controls[0]), before, "local control must not be rewritten");
        assert_eq!(configuration_id(&controls[0]), None);
    }

    /// **A bound control takes the project's connection, all of it.**
    #[test]
    fn a_bound_control_takes_every_field_of_its_connection() {
        let c = conn();
        let mut controls = vec![rest(&c.id)];
        assert!(resolve_all(&mut controls, &[c.clone()]).is_empty());
        let got = &controls[0];
        let s = |k: &str| got.get_prop(k).map(|v| v.as_str().to_owned()).unwrap_or_default();
        assert_eq!(s("BaseURL"), c.base_url, "the local URL must be replaced");
        assert_eq!(s("DefaultMethod"), "POST");
        assert_eq!(s("AuthType"), "Bearer");
        assert_eq!(s("DefaultHeaders"), "Accept: application/json");
        assert_eq!(got.get_prop("TimeoutSeconds").unwrap().as_i64(), 45);
        assert!(!got.get_prop("FollowRedirects").unwrap().as_bool());
        assert!(!got.get_prop("VerifyTLS").unwrap().as_bool());
        // The credential is not in the record and must not have been invented.
        assert_eq!(s("AuthToken"), "");
    }

    /// **A Configuration naming nothing is reported, not silently ignored.**
    ///
    /// The control was explicitly told to ignore its own settings. Falling
    /// back to them would send the request to an address the developer had
    /// already overridden — quietly, and only on the machine where the
    /// connection was missing.
    #[test]
    fn a_dangling_configuration_is_reported_and_nothing_is_applied() {
        let mut controls = vec![rest("no-such-connection")];
        let before = snapshot(&controls[0]);
        let dangling = resolve_all(&mut controls, &[conn()]);
        assert_eq!(
            dangling,
            vec![("REST-1".to_owned(), "no-such-connection".to_owned())],
            "a dangling reference must name the control and the missing id"
        );
        assert_eq!(
            snapshot(&controls[0]),
            before,
            "nothing may be applied from a connection that does not exist"
        );
    }

    /// Spec 068 — a KnowledgeBase bound to a model provider takes its
    /// endpoint into its own `Embedding…` properties and keeps its model; an
    /// AgentObject beside it resolves exactly as before.
    #[test]
    fn a_knowledge_base_takes_its_provider_into_its_embedding_settings() {
        let provider = AgentConnection {
            id: "ollama_local".into(),
            name: "Ollama".into(),
            provider: "Ollama".into(),
            endpoint: "http://gpu-box:11434".into(),
        };
        let mut kb = Control::new("KB-1", ControlType::KnowledgeBase, 0, 0);
        kb.set_prop(CONFIGURATION_PROP, PropValue::String("ollama_local".into()));
        let mut agent = Control::new("AGT-1", ControlType::AgentObject, 0, 0);
        agent.set_prop(CONFIGURATION_PROP, PropValue::String("ollama_local".into()));
        let mut controls = vec![kb, agent];
        assert!(resolve_agent_all(&mut controls, &[provider]).is_empty());
        let get = |c: &Control, p: &str| c.get_prop(p).map(|v| v.as_str().to_owned()).unwrap_or_default();
        assert_eq!(get(&controls[0], "EmbeddingURL"), "http://gpu-box:11434");
        assert_eq!(get(&controls[0], "EmbeddingAPI"), "Ollama");
        assert_eq!(get(&controls[0], "EmbeddingModel"), "nomic-embed-text", "its model stays its own");
        assert!(controls[0].get_prop("AgentURL").is_none(), "no agent property invented");
        assert_eq!(get(&controls[1], "AgentURL"), "http://gpu-box:11434");
        assert!(is_credential_prop("EmbeddingAPIKey"), "never written into a form");
    }

    /// **Only RestClients are touched.**
    #[test]
    fn controls_of_other_types_are_never_rewritten() {
        let mut other = Control::new("AGENT-1", ControlType::AgentObject, 0, 0);
        other.set_prop(
            CONFIGURATION_PROP,
            PropValue::String(conn().id.clone()),
        );
        let before = snapshot(&other);
        let mut controls = vec![other];
        assert!(resolve_all(&mut controls, &[conn()]).is_empty());
        assert_eq!(
            snapshot(&controls[0]),
            before,
            "AgentObject is a later pass and must not be half-resolved now"
        );
    }

    /// **The credential slot is keyed by id, so a rename cannot orphan a key.**
    #[test]
    fn the_key_slot_follows_the_id_not_the_name() {
        let mut c = conn();
        let slot = connection_key_slot(&c.id);
        c.name = "Billing API (renamed)".into();
        assert_eq!(connection_key_slot(&c.id), slot);
        assert!(slot.starts_with("connection::"), "{slot}");
    }

    /// **The record round-trips through `cobolt.toml` and carries no secret.**
    #[test]
    fn the_record_round_trips_and_holds_no_credential() {
        let c = conn();
        let toml = toml::to_string(&c).expect("serialize");
        assert!(
            !toml.to_lowercase().contains("token") && !toml.to_lowercase().contains("secret"),
            "a connection record must carry no credential field: {toml}"
        );
        let back: RestConnection = toml::from_str(&toml).expect("deserialize");
        assert_eq!(back, c);

        // A minimal record fills in the control's own defaults, not zeroes —
        // a connection written by hand with two lines must not silently
        // disable TLS verification.
        let minimal: RestConnection =
            toml::from_str("id = \"x\"\nname = \"Minimal\"\n").expect("minimal");
        assert!(minimal.verify_tls, "TLS verification defaults ON");
        assert!(minimal.follow_redirects);
        assert_eq!(minimal.timeout_seconds, 30);
        assert_eq!(minimal.default_method, "GET");
        assert_eq!(minimal.auth_type, "None");
    }
}

// ── A credential never reaches the file (R31) ───────────────────────────────
#[cfg(test)]
mod credential_serialisation_tests {
    use crate::model::{Control, ControlType as CT, PropValue};
    use crate::{connections, Form};

    /// A key nothing else in a form would produce, so finding it anywhere in
    /// the text is unambiguous.
    const SECRET: &str = "6160-NOT-A-REAL-KEY-but-shaped-like-one-0123456789ab";

    fn form_with_typed_keys() -> Form {
        let mut form = Form::new("AGENT-FORM", "Agent", 800, 600);
        for (id, ct, prop) in [
            ("Agent-Helper", CT::AgentObject, "AgentAPIKey"),
            ("Web-Find", CT::WebSearch, "ApiKey"),
            ("Rest-1", CT::RestClient, "AuthToken"),
            ("KB-1", CT::KnowledgeBase, "EmbeddingAPIKey"),
        ] {
            let mut c = Control::new(id, ct, 10, 10);
            c.set_prop(prop, PropValue::String(SECRET.into()));
            form.controls.push(c);
        }
        form
    }

    /// **A credential typed into a control never reaches the `.cfrm`.**
    ///
    /// It did: an Ollama key typed into the AgentObject's API Key box was
    /// serialised with every other property and pushed to a public
    /// `origin/main` (`f2541c9`, `PowerDemo3/forms/Non-Visual/agent-form.cfrm`
    /// line 266). Nothing stripped it — the only guard that existed kept
    /// `AgentAPIKey` out of Copy Style, which is a different journey entirely.
    ///
    /// The property is still written, so the file's shape does not change and
    /// a form round-trips exactly as before. What is withheld is the value.
    #[test]
    fn a_typed_credential_is_never_written_to_the_form_file() {
        let text = crate::xml::form_to_string(&form_with_typed_keys()).expect("serialises");

        assert!(
            !text.contains(SECRET),
            "the credential reached the .cfrm:\n{text}"
        );
        // …and it is withheld by being EMPTY, not by being dropped: a reader
        // that expects the property still finds it.
        for prop in connections::CREDENTIAL_PROPS {
            assert!(
                text.contains(&format!("<Property name=\"{prop}\"></Property>"))
                    || text.contains(&format!("<Property name=\"{prop}\"/>")),
                "{prop} should still be present and empty:\n{text}"
            );
        }
    }

    /// The refusal is narrow: everything that is NOT a credential is written
    /// exactly as before. A rule that quietly ate settings would be a worse
    /// bug than the one it fixes.
    #[test]
    fn only_the_credentials_are_withheld() {
        let mut form = Form::new("F", "F", 400, 300);
        let mut c = Control::new("Web-Find", CT::WebSearch, 10, 10);
        // The neighbours a WebSearch keeps beside its key, including the two
        // that LOOK secret and are not: a `cx` id and a connection id.
        for (k, v) in [
            ("ApiKey", SECRET),
            ("SearchEngineId", "0123456789abcdef0:aq1sw2de3"),
            ("Configuration", "5fe1cd6d-1551-49d0-ba18-38dfb9804eb2"),
            ("Query", "rust cobol"),
            ("Provider", "Brave"),
        ] {
            c.set_prop(k, PropValue::String(v.into()));
        }
        form.controls.push(c);
        let text = crate::xml::form_to_string(&form).expect("serialises");

        assert!(!text.contains(SECRET), "the key still leaked:\n{text}");
        for kept in [
            "0123456789abcdef0:aq1sw2de3",
            "5fe1cd6d-1551-49d0-ba18-38dfb9804eb2",
            "rust cobol",
            "Brave",
        ] {
            assert!(text.contains(kept), "{kept} must survive the save:\n{text}");
        }
    }

    /// The slot and the variable are one journey with two ends in different
    /// crates: the IDE writes the store under the slot, the form host reads
    /// the variable. A control id carrying a dash — which every designed id
    /// may — must not produce a name the environment cannot hold.
    #[test]
    fn a_controls_own_key_has_a_slot_and_a_variable() {
        let slot = connections::control_key_slot("agent-form", "Agent-Helper");
        assert_eq!(slot, "control::AGENT-FORM::Agent-Helper");

        let var = connections::control_key_env("agent-form", "Agent-Helper");
        assert_eq!(var, "COBOLT_CONTROL_KEY_AGENT_FORM__AGENT_HELPER");
        assert!(
            var.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'),
            "an environment name may hold nothing else: {var}"
        );
        // The double underscore is what stops two different (form, control)
        // pairs landing on one variable.
        assert_ne!(
            connections::control_key_env("a_b", "c"),
            connections::control_key_env("a", "b_c"),
        );
    }
}

// ── SQL connections (spec 087 T21) ──────────────────────────────────────────
#[cfg(test)]
mod sql_connection_tests {
    use super::*;

    #[derive(Serialize, Deserialize, PartialEq, Debug)]
    struct Holder {
        #[serde(default, rename = "sql-connections", skip_serializing_if = "Vec::is_empty")]
        sql_connections: Vec<SqlConnection>,
    }

    /// The record round-trips through TOML, writing only what is set — and
    /// never a password, which it has no field for.
    #[test]
    fn an_sql_connection_round_trips_and_writes_only_what_is_set() {
        let mut sales = SqlConnection::new("SALES");
        sales.path = "data/sales.db".into();
        sales.default = true;
        let mut wh = SqlConnection::new("Warehouse");
        wh.backend = "postgresql".into();
        wh.host = "db.example.local".into();
        wh.port = Some(5432);
        wh.database = "stock".into();
        let h = Holder { sql_connections: vec![sales, wh] };
        let text = toml::to_string(&h).unwrap();
        println!("{text}");
        assert!(text.contains("[[sql-connections]]"));
        assert!(!text.contains("password") && !text.contains("user"), "{text}");
        assert!(!text.contains("create-if-missing"), "an unset flag is not written");
        let back: Holder = toml::from_str(&text).unwrap();
        assert_eq!(back, h);
        let empty = toml::to_string(&Holder { sql_connections: vec![] }).unwrap();
        assert_eq!(empty.trim(), "", "a project without SQL connections writes nothing");
        let minimal: Holder = toml::from_str("[[sql-connections]]\nname = \"X\"\n").unwrap();
        assert_eq!(minimal.sql_connections[0].backend, "sqlite");
    }

    #[test]
    fn a_password_in_the_file_is_named_not_read() {
        let text = "[[connection]]\nname = \"SALES\"\nbackend = \"postgresql\"\nhost = \"h\"\npassword = \"oops\"\n\n[[connection]]\nname = \"LOCAL\"\npath = \"/tmp/l.db\"\n";
        let (conns, with_pw) = parse_sql_connections(text, "connection").unwrap();
        assert_eq!(conns.len(), 2);
        assert_eq!(with_pw, ["SALES"]);
        assert_eq!(parse_sql_connections("[project]\nname = \"x\"\n", "sql-connections").unwrap().0, vec![]);
    }

    #[test]
    fn environment_variable_names_are_normalised() {
        assert_eq!(sql_env_var("My App", "sales-db", "url"), "MY_APP_SQL_SALES_DB_URL");
        assert_eq!(sql_env_var("powerchat", "SALES", "PASSWORD"), "POWERCHAT_SQL_SALES_PASSWORD");
        assert_eq!(sql_env_name("a.b c"), "A_B_C");
    }
}
