// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The ABI host** — the player's side of `specs/WASM-ABI-v1.md`.
//!
//! [`Host`] is a pure state machine. It owns the live form instances ([`FormTree`]), decodes and
//! applies the command batches the module flushes (§5), answers its queries (§6), keeps the
//! event queue and the task table, and decides what call into the module comes next. It never
//! touches the DOM, a socket or a timer: what the outside world must do is left in [`Effect`]s,
//! [`Outbound`] requests and the trees' change logs, and what the outside world learned is told
//! back through methods ([`Host::remote_answer`], [`Host::dialog_result`], [`Host::dom_event`]).
//! That is why the whole contract runs natively against a real module (`tests/abi_host.rs`).
//!
//! # The driving loop
//!
//! ```text
//! while let Some(call) = host.next_call() {        // pops the next piece of work
//!     let result = link.perform(&call);            // the module runs; its imports re-enter the host
//!     host.complete(call, result);                 // statuses, tasks, waits
//! }
//! ```
//!
//! The host is never borrowed across `perform`: the module's imports (`flush`, `query`, `remote`,
//! `abort`) re-enter it, which is why the browser driver keeps it in an `Rc<RefCell<_>>` and takes
//! the borrow for one call at a time.
//!
//! # Tasks (ABI §4 and amendment A5)
//!
//! A *task* is one run of a handler. It ends `DONE`, or it is left `SUSPENDED` (waiting for an
//! answer, a dialog, a child form) or `YIELDED` (budget exhausted). Tasks of **different form
//! instances** interleave — a modal child form's handlers must run while the caller's task waits
//! for it — while the events of **one instance** are serialised: they queue behind that
//! instance's live task and run in order once it is done (WASM-005 R9, WASM-010 AC5).

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::rc::Rc;

use cobolt_forms::exceptions;
use cobolt_forms::model::{ControlType, Form};
use cobolt_wasm_abi::batch::{encode_event_args, BatchReader, Command, DecodeError, Parts, Path};
use cobolt_wasm_abi::codes::{ctrl, err, Status};
use cobolt_wasm_abi::manifest::{ArenaLayout, Manifest};

use crate::methods::{self, MethodError};
use crate::tree::{Change, EventReq, FormTree, LiveSize};

/// The parameters a form was opened with, in order: `(name, value)` (WASM-011 R4). They are the query of
/// the form's route in a single-page application and of its address in a window of its own.
pub type Params = Vec<(String, String)>;

/// The most parameters one open may carry, the longest name and the longest value: an address has a limit,
/// and a parameter is a short identifier or choice, not a document.
pub const MAX_PARAMS: usize = 16;
pub const MAX_PARAM_NAME: usize = 64;
pub const MAX_PARAM_VALUE: usize = 512;

/// The shortest text of a password-mode control that an error report is cleaned of (WASM-013 R13, T18).
const SECRET_FLOOR: usize = 3;

/// The form event the player raises when the connection to the backend gave up (WASM-016 R21; the form catalogue's
/// "Error Handling" group, `cobolt_forms::model::FORM_EVENT_GROUPS`).
pub const ON_BACKEND_UNREACHABLE: &str = "onBackendUnreachable";
/// The backend's `hello` was not ok (WASM-014 R2, T9).
pub const ON_BACKEND_VERSION: &str = "onBackendVersion";
/// A call's reply carried a warning (WASM-014 R6, T9).
pub const ON_BACKEND_WARNING: &str = "onBackendWarning";
/// A stream the form subscribed to delivered an item, or ended (WASM-014 R14, T14).
pub const ON_STREAM_ITEM: &str = "onStreamItem";
pub const ON_STREAM_END: &str = "onStreamEnd";

/// The form event raised on the main form when the page's address names no form the application has (WASM-011 R6);
/// its argument is the name the address gave.
pub const ON_ROUTE_NOT_FOUND: &str = "onRouteNotFound";

/// The form event raised on the opener when the browser refused the window a standalone open asked for (WASM-011
/// R10); its argument is the name of the form that did not open.
pub const ON_POPUP_BLOCKED: &str = "onPopupBlocked";

/// Why `name=value` is not an acceptable parameter, if it is not: a name is letters, digits, `-`, `_` and `.`
/// and at most [`MAX_PARAM_NAME`] long; a value is at most [`MAX_PARAM_VALUE`] characters.
fn param_problem(k: &str, v: &str) -> Option<ParamProblem> {
    if k.is_empty() || k.len() > MAX_PARAM_NAME || !k.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) {
        return Some(ParamProblem::Name);
    }
    if v.chars().count() > MAX_PARAM_VALUE {
        return Some(ParamProblem::Value);
    }
    None
}

/// What is wrong with a parameter. The refusal names the parameter by its **position**, never by its text: the argument
/// may be a data item the program passed by mistake (a password-mode control's text among them), and an error report
/// is read by whoever has the console (WASM-013 R13, T18).
enum ParamProblem {
    Name,
    Value,
}

impl ParamProblem {
    fn describe(&self, n: usize) -> String {
        match self {
            ParamProblem::Name => format!("the name of parameter {n} is not a parameter name (letters, digits, - _ . up to {MAX_PARAM_NAME})"),
            ParamProblem::Value => format!("the value of parameter {n} is longer than {MAX_PARAM_VALUE} characters"),
        }
    }
}

/// The reserved parameter that chooses where one `OpenFormAsync` / `OpenFormSync` shows its form (WASM-011 T22).
pub const WINDOW_PARAM: &str = "pr-window";

/// Take the window choice out of `params`: `same` (this page is replaced), `new` or none (a window of its own, as
/// before). Any other value is the program's mistake and is refused.
fn take_window_choice(params: &mut Params) -> Result<bool, String> {
    let Some(at) = params.iter().position(|(k, _)| k.eq_ignore_ascii_case(WINDOW_PARAM)) else { return Ok(false) };
    let (_, v) = params.remove(at);
    match v.trim().to_ascii_lowercase().as_str() {
        "same" => Ok(true),
        "new" | "" => Ok(false),
        _ => Err(format!("`{WINDOW_PARAM}` is `new` or `same`")),
    }
}

/// The parameters that come from outside the program (an address, a link someone typed): the acceptable
/// ones, at most [`MAX_PARAMS`], the first of a repeated name. The program's own are checked by
/// [`parse_params`] and refused loudly; these are the user's, so a bad one is left out.
pub fn sanitize_params(params: Params) -> Params {
    let mut out: Params = Vec::new();
    for (k, v) in params {
        if out.len() < MAX_PARAMS && param_problem(&k, &v).is_none() && !out.iter().any(|(n, _)| n.eq_ignore_ascii_case(&k)) {
            out.push((k, v));
        }
    }
    out
}

/// Read the arguments of an open verb after the form's name: each is `name=value`. Anything else is
/// refused with the reason (a bad argument is a bad argument, never silently dropped).
pub fn parse_params(args: &[&str]) -> Result<Params, String> {
    if args.len() > MAX_PARAMS {
        return Err(format!("at most {MAX_PARAMS} parameters can be passed to a form"));
    }
    let mut out: Params = Vec::new();
    for (i, a) in args.iter().enumerate() {
        let n = i + 1;
        let a = a.trim();
        if a.is_empty() {
            continue;
        }
        let (k, v) = a.split_once('=').ok_or_else(|| format!("parameter {n} is not name=value"))?;
        let k = k.trim();
        if let Some(p) = param_problem(k, v) {
            return Err(p.describe(n));
        }
        if out.iter().any(|(m, _)| m.eq_ignore_ascii_case(k)) {
            return Err(format!("the name of parameter {n} is given twice"));
        }
        out.push((k.to_owned(), v.to_owned()));
    }
    Ok(out)
}

/// A request to call into the module. The driver performs it and reports a [`CallResult`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModuleCall {
    OpenForm { form: u32, opener: i32 },
    CloseForm { inst: u32 },
    /// `args` are `argc` encoded texts (§7) to be written at the start of the answer region.
    Event { inst: u32, ctrl: u32, event: u32, args: Vec<u8>, argc: u32 },
    /// `frame` is the answer frame to place in frame-in (a suspension on a remote call), if any.
    Resume { task: i32, frame: Option<Vec<u8>> },
    Cancel { task: i32 },
}

/// What performing a call produced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallResult {
    /// `pr_open_form` returned `inst` (or an error), and `pr_status` said `status`.
    Opened { inst: i32, status: i32, task: i32 },
    /// `pr_event` / `pr_resume` / `pr_close_form` returned `status`; `task` is `pr_tick()` when it is
    /// `SUSPENDED` or `YIELDED`.
    Status { status: i32, task: i32 },
    /// `pr_cancel` returned.
    Unit,
    /// The module trapped (`unreachable`, an out-of-bounds access, …).
    Trapped(String),
}

/// What a suspended task waits for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wait {
    /// A remote request; `answer` is filled when it arrives.
    Remote { id: u32, answer: Option<Vec<u8>> },
    /// A dialog the shell shows (message box, input box).
    Dialog { id: u32, done: bool },
    /// `OpenFormSync`: the child form (a handle) must close.
    Child { handle: String, done: bool },
    /// A timed wait (`Sleep`); `done` when the shell's timer fired.
    Timer { id: u32, done: bool },
    /// The module suspended with nothing registered: it resumes on the next turn.
    Turn,
    /// `super::` reads that wait for the window that opened this one (ABI A24, WASM-011 T17): `ids` are
    /// the requests still unanswered; `done` once none is (an answer, an error, a timeout or the
    /// opener's `closed` each settle one).
    Super { ids: Vec<u32>, done: bool },
    /// A command of the phone shell (ABI A26, WASM-012 T15): `done` when its promise settled.
    Shell { id: u32, done: bool },
}

impl Wait {
    fn ready(&self) -> bool {
        match self {
            Wait::Remote { answer, .. } => answer.is_some(),
            Wait::Dialog { done, .. } | Wait::Child { done, .. } | Wait::Timer { done, .. } | Wait::Super { done, .. } | Wait::Shell { done, .. } => *done,
            Wait::Turn => true,
        }
    }
}

/// A run-time error report: what the user (and a developer) is told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunError {
    pub code: i32,
    pub message: String,
    pub form: Option<String>,
    pub event: Option<String>,
    pub unit: u32,
    pub line: u32,
}

impl RunError {
    /// `Run-time error 1001 in form main-form, onClick (unit 1, line 42): subscript out of range`.
    pub fn describe(&self) -> String {
        let mut s = format!("Run-time error {}", self.code);
        if let Some(f) = &self.form {
            s.push_str(&format!(" in form {f}"));
            if let Some(e) = &self.event {
                s.push_str(&format!(", {e}"));
            }
        }
        if self.line > 0 {
            s.push_str(&format!(" (unit {}, line {})", self.unit, self.line));
        }
        if !self.message.is_empty() {
            s.push_str(&format!(": {}", self.message));
        }
        s
    }
}

/// A file dialog a desktop program waits on (DESKTOP-WASM-001 T32, ABI A33): `COBOL::"OPEN-FILE-DIALOG"`,
/// `"SAVE-FILE-DIALOG"` or `"FOLDER-DIALOG"`, with its arguments as text, the path's item left out. The
/// runner reads them as the interpreter does and answers with [`Host::file_dialog_answer`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileDialogAsk {
    pub id: u32,
    pub inst: u32,
    pub verb: String,
    pub args: Vec<String>,
}

/// The desktop's sound player (DESKTOP-WASM-001 T49, ABI A36), which the runner gives the host in
/// [`Host::audio`]: the host answers `COBOL::"AUDIO-PLAY"`, `"AUDIO-PAUSE"`, `"AUDIO-RESUME"`,
/// `"AUDIO-STOP"` and `"AUDIO-STATE"` through it at once, as the interpreter's player answers them.
/// A desktop host with none answers as an interpreter built without sound: `NOFEATURE`, and `IDLE`.
pub trait AudioPort {
    /// `AUDIO-PLAY` (with the file as the program wrote it), `AUDIO-PAUSE`, `AUDIO-RESUME` or
    /// `AUDIO-STOP` for the form instance `inst`: the status word.
    fn command(&mut self, inst: u32, verb: &str, file: &str) -> String;
    /// `AUDIO-STATE`: the state word, then the position and the length in milliseconds.
    fn state(&mut self, inst: u32) -> (String, u64, u64);
    /// The instance `inst` ended: the sound it started stops, as when an interpreter ends.
    fn release(&mut self, inst: u32);
}

/// The desktop's files a FileDropZone holds (DESKTOP-WASM-001 T39c), which the runner gives the host in
/// [`Host::drop_zones`]: `CommitFiles()` copies a staged drop as the interpreter does
/// ([`cobolt_forms::dropzone::commit_staged`]). A page has none: its zones hand their files to the backend.
pub trait DropZonePort {
    /// `CommitFiles()` of a zone holding `staged` (its `StagedFiles`), with its review list's ticked rows
    /// (`None` when the zone names no list) and its `DestinationFolder`.
    fn commit(&mut self, staged: &str, ticked: Option<&str>, destination: &str) -> cobolt_forms::dropzone::StagedCommit;
}

mod aws;
pub use self::aws::{AwsControl, AwsEffects, AwsEvent, AwsPort};
mod sql;
pub use self::sql::{SqlControl, SqlEffects, SqlPort};
mod rest;
pub use self::rest::{RestControl, RestEffects, RestPort};
mod kb;
pub use self::kb::{KbControl, KbEffects, KbEvent, KbPort};
mod agent;
pub use self::agent::{AgentControl, AgentEffects, AgentPort, ModelsPort};
mod partiql;
pub use self::partiql::{PartiqlControl, PartiqlEffects, PartiqlPort};
mod scripted;
mod viewer;
pub use self::viewer::{ViewerAccess, ViewerPort};
mod insight;
pub use self::insight::{InsightAnswered, InsightReply};

/// Where a form a program opens on the desktop wants its window, read from `OpenFormSync`'s and
/// `OpenFormAsync`'s arguments after the form's name as the interpreter reads them (spec 037 R21):
/// window state, x, y, width, height, then, for a Sync open, whether it is modal. An empty or absent
/// one is the form's designed value, which the form host's supervisor applies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Placement {
    pub sync: bool,
    pub window_state: Option<String>,
    pub x: Option<i64>,
    pub y: Option<i64>,
    pub width: Option<i64>,
    pub height: Option<i64>,
    /// A Sync open is modal unless its seventh argument says otherwise; an Async one never is.
    pub modal: bool,
}

impl Placement {
    pub fn from_args(sync: bool, rest: &[&str]) -> Placement {
        let text = |i: usize| rest.get(i).map(|s| s.trim()).filter(|s| !s.is_empty());
        let number = |i: usize| text(i).and_then(|s| s.parse::<i64>().ok());
        let modal = sync
            && text(5).map(|s| s == "1" || s.eq_ignore_ascii_case("true") || s.eq_ignore_ascii_case("yes")).unwrap_or(true);
        Placement { sync, window_state: text(0).map(str::to_owned), x: number(1), y: number(2), width: number(3), height: number(4), modal }
    }

    /// The caller waits until the form closes: a modal Sync open (spec 037 R28).
    pub fn waits(&self) -> bool {
        self.sync && self.modal
    }
}

/// A window a program asked for on the desktop ([`HostOptions::desktop`]): the form opens in the
/// module only once the form host has made it ([`Host::open_held`]), so its program starts in its
/// window and the window shows from its first frame, as the interpreter's does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowAsk {
    /// The handle the program was answered with.
    pub handle: String,
    /// The instance that opened the form.
    pub opener: u32,
    pub form: usize,
    pub placement: Placement,
}

/// How a form opens (WASM-011 R2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenMode {
    /// SPA, `OpenFormSync`: an in-page modal dialog.
    Modal,
    /// SPA, `OpenFormAsync`: an in-page modeless panel.
    Panel,
    /// Standalone: a tab or window of its own.
    Window,
    /// The shell's ContentPane (a SideMenu load).
    Embedded,
    /// The first form of the application.
    Root,
}

/// Something the shell must do.
#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    Display(String),
    Log { level: u32, text: String },
    RuntimeError(RunError),
    /// A form instance now exists and wants a place on the page.
    Opened { inst: u32, form: usize, mode: OpenMode, handle: Option<String> },
    /// An instance was destroyed: drop its DOM, listeners and timers.
    Closed { inst: u32 },
    /// A standalone open: open `url` in a tab/window of its own (WASM-011 R9/R10).
    /// With `same` the form replaces this page instead (WASM-011 T22): no opener, no `super::`, nothing to wait for.
    OpenWindow { handle: String, form: usize, sync: bool, params: Params, opener: u32, same: bool },
    /// `SET super::Prop = value` in a window that another window opened (WASM-011 R11): the opener applies it.
    SuperSet { prop: String, value: String },
    /// `CALL super::Method(args)` in such a window: the opener runs it.
    SuperCall { name: String, args: Vec<String> },
    /// A read of `super::Prop` that waits (ABI A24): ask the opener for the property's text; its answer
    /// settles request `id` ([`Host::super_reply`]).
    SuperGet { id: u32, prop: String },
    /// A read of `super::Method(args)` that waits: the opener runs it and answers request `id` with the result.
    SuperCallR { id: u32, name: String, args: Vec<String> },
    Dialog { id: u32, kind: DialogKind, text: String, title: String, buttons: String, default: String },
    /// A timed wait of `ms` started.
    Timer { id: u32, ms: u64 },
    /// `STOP RUN`: the application is over.
    Stopped,
    /// Move the keyboard focus (also available as a tree command; this is the form-level one).
    Title(String),
    /// A file the program offers for download.
    Download { name: String, text: String },
    Clipboard(String),
    Navigate { url: String, target: String },
    /// A Hyperlink's click went through its handlers and nobody cancelled it: carry out `plan`
    /// (WASM-006 R5, R6) and raise `onNavigated` where the application survives it.
    FollowLink { inst: u32, ctl: usize, plan: crate::hyperlink::NavPlan },
    Fullscreen(bool),
    /// A spec-055 snackbar `Show()` etc. is a tree command; this is the host-level notice.
    Notice(String),
    /// An Authentication control needs a backend call made (WASM-009 R7); the answer comes back
    /// through [`Host::auth_answer`] under the same `id`.
    AuthCall { id: u32, call: crate::auth::BackendCall },
    /// An Authentication control needs a reCAPTCHA v3 token for `action`; the answer comes back
    /// through [`Host::auth_captcha`] (`None` when the script could not be loaded or did not answer).
    AuthCaptcha { id: u32, site_key: String, action: &'static str },
    /// Call the phone shell's command `command` with `args` (ABI A26): the page invokes it and gives
    /// the answer to [`Host::shell_answer`] under the same `id`.
    Shell { id: u32, command: &'static str, args: Vec<(&'static str, String)> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogKind {
    Message,
    Confirm,
    Input,
}

/// A request for the transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outbound {
    Request { id: u32, frame: Vec<u8> },
    Cancel { id: u32 },
}

/// A remote grid's call in flight (WASM-005 T16).
#[derive(Debug, Clone)]
struct GridCall {
    inst: u32,
    ctl: usize,
    op: GridOp,
}

#[derive(Debug, Clone)]
enum GridOp {
    /// A window of a refresh: the rows gathered so far.
    Read { rows: Vec<Vec<String>> },
    /// A save: how many changes, the grid row each concerns (`None` for a deleted row), and the rows
    /// the grid showed when it was sent — what the grid holds once the backend has written them.
    Save { changes: usize, rows: Vec<Option<usize>>, shown: Vec<Vec<String>> },
}

/// Counters the tests and the Build report read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Stats {
    pub flushes: u64,
    /// Display lists handed to the Canvas part (ABI A23 `DRAW`).
    pub draws: u64,
    pub queries: u64,
    pub remotes: u64,
    pub aborts: u64,
    pub commands: u64,
    pub sets: u64,
    pub calls: u64,
    pub events_queued: u64,
    pub events_delivered: u64,
    pub events_coalesced: u64,
    pub events_dropped: u64,
    pub module_calls: u64,
    pub yields: u64,
    pub traps: u64,
    pub bytes_in: u64,
    pub bytes_out: u64,
}

#[derive(Debug, Clone)]
pub struct HostOptions {
    /// `LOG` commands at or below this level are kept.
    pub debug_level: u32,
    /// SPA or standalone (WASM-011).
    pub standalone: bool,
    /// The longest event queue before the oldest *movement* events are dropped.
    pub max_queue: usize,
    /// The desktop's form host shows the forms (the runner, DESKTOP-WASM-001 T30, T31), not a page.
    /// The form host raises a write's observer events (`onChange`, `onValueChanged`, …) and a form's
    /// `onShow` and `onActivate` itself, as it does for the interpreter, so this host does not and a
    /// handler runs once. A layer a program writes is recorded by layer, as the interpreter writes an
    /// object of the layer's name. `OpenFormSync` and `OpenFormAsync` read the arguments after the
    /// form's name as the desktop does (window state, x, y, width, height, and modal for a Sync
    /// open), not as route parameters. Such a form opens only once the form host's supervisor has
    /// made its window ([`Host::take_window_asks`], [`Host::open_held`]), so its program starts in
    /// its window, as the interpreter's does; a Sync open waits for its form only when it is modal.
    pub desktop: bool,
}

impl Default for HostOptions {
    fn default() -> Self {
        HostOptions { debug_level: 0, standalone: false, max_queue: 4096, desktop: false }
    }
}

#[derive(Debug, Clone)]
struct QueuedEvent {
    inst: u32,
    ctrl: u32,
    event: u32,
    args: Vec<String>,
}

#[derive(Debug, Clone)]
enum Work {
    Open { form: usize, opener: Option<u32>, mode: OpenMode, handle: Option<String>, params: Params },
    Close { inst: u32 },
    Event(QueuedEvent),
    /// Discard the run that trapped (`pr_cancel(-1)`).
    Cancel,
    /// The next step of an intercepted link click (WASM-006 D1, D2): it waits, like an event, behind the
    /// handler of the step before, and makes no call of its own.
    Link(crate::hyperlink::LinkStep),
    /// An AWS operation's values (T48): written as the queue reaches them, then the event they belong
    /// to follows when a handler is bound to it. Like a link's step, it makes no call of its own.
    Apply(aws::AwsApply),
    /// An AgentObject's `onToolCall` (T47c): its handler runs as the queue reaches it, and the port hears
    /// when it has returned (`Host::agent_tool_call`).
    ToolCall { inst: u32, ctl: usize },
}

#[derive(Debug, Clone)]
enum TaskState {
    Suspended(Wait),
    Yielded { resume: bool },
}

#[derive(Debug, Clone)]
struct Task {
    inst: u32,
    state: TaskState,
    /// A `pr_close_form` task: the instance is destroyed when it finishes.
    closing: bool,
    /// The form and event the task runs (`onLoad`, `BTN-GO onClick`): a run-time error after a
    /// resume is reported under them.
    desc: Option<(String, String)>,
}

#[derive(Debug, Clone)]
struct Handle {
    inst: Option<u32>,
    closed: bool,
}

/// The call in flight, so that what the module does during it (the imports) is attributed.
#[derive(Debug, Clone)]
struct InFlight {
    /// The instance the call acts on, when known (`Event`, `Resume`, `CloseForm`).
    inst: Option<u32>,
    /// The form being opened, for `OpenForm`.
    opening: Option<(usize, Option<u32>, OpenMode, Option<String>, Params)>,
    /// A wait registered during the call.
    wait: Option<Wait>,
    /// The resume was for this task.
    task: Option<i32>,
    event_desc: Option<(String, String)>,
}

/// What the Canvas part answered to a read-back of a Canvas2D.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GfxAnswer {
    /// The answer, as text.
    Answer(String),
    /// The part refused the call, or could not run: the reason.
    Refused(String),
    /// The part has not loaded yet: nothing can be answered now.
    NotLoaded,
    /// The call runs somewhere else (a worker, WASM-018 T30); the page answers later with `Host::finish_deferred`.
    Deferred,
}

/// A heavy graphics call is running off the page's thread: what the host was doing waits here, in order, until it is answered.
struct Stall {
    inst: u32,
    idx: usize,
    name: String,
    /// The call is the batch's final query: its answer is the module's.
    is_query: bool,
    /// What follows the call in its batch.
    rest: Vec<u8>,
    want_query: bool,
    gfx: Option<Vec<u8>>,
}

/// A batch that arrived while a call was away; it runs, in order, once the call is answered.
struct Held {
    bytes: Vec<u8>,
    want_query: bool,
    gfx: Option<Vec<u8>>,
}

/// The ABI host.
pub struct Host {
    pub manifest: Rc<Manifest>,
    /// The display list a `flush` brought with it, read from the graphics region by the page (ABI A23); the batch's
    /// `DRAW` names a part of it. Taken by the first `DRAW` that uses it.
    gfx: Option<Vec<u8>>,
    /// The pieces of long arguments sent ahead of the command whose path they belong to (ABI A37).
    parts: Parts,
    /// Answers a read-back of a Canvas2D (`GetPixel`, `ToImage`, `MeasureText` ...) with the picture the Canvas part
    /// holds; set by the page. `None` in a host with no page (the tests of the host alone).
    pub gfx_sync: Option<Rc<dyn Fn(u32, usize, &str, &str, (f64, f64), &str, &[String], Vec<(usize, crate::tree::GfxItem)>) -> GfxAnswer>>,
    layout: ArenaLayout,
    forms: Vec<Option<Rc<Form>>>,
    pub trees: BTreeMap<u32, FormTree>,
    /// Streams: who subscribed, the latest item, and the subscriptions of closed instances (WASM-014 T15).
    stream_owners: BTreeMap<u32, u32>,
    stream_items: BTreeMap<u32, (String, bool)>,
    closed_streams: Vec<u32>,
    /// Where each pending call's progress is shown (`WS-SHOW-PROGRESS`).
    progress_shown: BTreeMap<u32, streams::ProgressTargets>,
    work: VecDeque<Work>,
    tasks: BTreeMap<i32, Task>,
    /// The `onFrame` pacing of each canvas (instance, control) that has `TargetFps` above zero (WASM-018 T30, R14).
    frame_clocks: HashMap<(u32, usize), cobolt_forms::frame_clock::FrameClock>,
    inflight: Option<InFlight>,
    next_id: u32,
    handles: HashMap<String, Handle>,
    next_handle: u32,
    /// The windows programs asked for on the desktop, for the runner ([`HostOptions::desktop`]).
    window_asks: Vec<WindowAsk>,
    /// The opens that wait for their window, by handle: `(form, opener, mode)`.
    held_opens: HashMap<String, (usize, u32, OpenMode)>,
    /// A form's own properties another form wrote on the desktop (`super::Title`, `super::"SetProperty"`), as
    /// `(the written form's instance, property, value)`: the runner sends each to the supervisor as the interpreter does.
    form_writes: Vec<(u32, String, String)>,
    /// The main form a program opened again on the desktop while it runs, as `(the opener's instance, the form, where it
    /// wanted it)`: the runner asks the supervisor, which focuses the running one, as for the interpreter (spec 037 R10).
    refocused: Vec<(u32, usize, Placement)>,
    /// The file dialogs programs opened on the desktop and wait on (A33), for the runner to show.
    file_dialogs: Vec<FileDialogAsk>,
    /// The desktop's sound player, which the runner gives the host (A36); `None` in a page.
    pub audio: Option<Box<dyn AudioPort>>,
    /// The desktop's AWS, which the runner gives the host (T48, A38); `None` in a page.
    pub aws: Option<Box<dyn AwsPort>>,
    /// The desktop's SqlDatabase, which the runner gives the host (T41c, A43); `None` in a page.
    pub sql: Option<Box<dyn SqlPort>>,
    /// The desktop's RestClient, which the runner gives the host (T42b, A46); `None` in a page.
    pub rest: Option<Box<dyn RestPort>>,
    /// The desktop's KnowledgeBase, which the runner gives the host (T47b, A49); `None` in a page.
    pub kb: Option<Box<dyn KbPort>>,
    /// The desktop's AgentObject, which the runner gives the host (T47c, A50); `None` in a page.
    pub agent: Option<Box<dyn AgentPort>>,
    /// The application's model list, its keys and the model providers, which the runner gives the host
    /// (T48, A53); `None` in a page.
    pub models: Option<Box<dyn ModelsPort>>,
    /// The desktop's IndexedFile control, whose PartiQL members the runner runs on its file store
    /// (T48, A55); `None` in a page.
    pub partiql: Option<Box<dyn PartiqlPort>>,
    /// The desktop's Viewer, whose documents, conversation, saves and hand-offs the runner carries out by the
    /// interpreter's own rules (T50); `None` in a page.
    pub viewer: Option<Box<dyn ViewerPort>>,
    /// The `onToolCall` handlers handed to the program and not yet heard back from, `(inst, control)`
    /// (T47c): the port hears of each when its instance is free again.
    tool_waits: Vec<(u32, usize)>,
    /// The desktop's FileDropZone copying, which the runner gives the host (T39c); `None` in a page.
    pub drop_zones: Option<Box<dyn DropZonePort>>,
    /// Each instance's animation sequences (DESKTOP-WASM-001 T49, A57), as each form's interpreter keeps its own.
    sequences: BTreeMap<u32, cobolt_forms::sequence::SequenceSet>,
    /// The sequences' clock, in whole milliseconds, which the runner gives the host ([`Host::set_clock`]).
    clock: Option<fn() -> u64>,
    /// What the window wrote to a control the form does not hold, by instance and upper-case name (T39c):
    /// a FileDropZone's `FileListControl` may name a list that is not there, and the interpreter keeps
    /// what a drop writes to it and reads it back at `CommitFiles()`, so the desktop host does too.
    absent: HashMap<(u32, String), Vec<(String, String)>>,
    /// The program's writes to such a control, `(inst, name, property, value)`, for the runner to hand to
    /// the window before the changes of [`Host::take_changes`], as the interpreter's reach it.
    pub absent_out: Vec<(u32, String, String, String)>,
    pub effects: Vec<Effect>,
    pub outbox: Vec<Outbound>,
    /// The ids of the requests made by a Timer's `onTick` handler and not yet handed to the transport (2.0.413): an
    /// automatic refresh, which the loading effect ignores. [`Host::take_automatic`] reads and forgets each.
    automatic_requests: std::collections::HashSet<u32>,
    pub stats: Stats,
    pub opts: HostOptions,
    stopped: bool,
    /// The application object's own properties (`DialogResult`, `Locale`, …).
    app: HashMap<String, String>,
    last_error: i32,
    /// A read asked by a statement that has an `ON EXCEPTION` is being answered (ABI A25): a failure is the
    /// program's to handle, so it is not reported to the page.
    quiet_errors: bool,
    /// The call that has gone to a worker, with the rest of its batch (WASM-018 T30).
    stall: Option<Stall>,
    /// The batches that arrived while it was away.
    held: VecDeque<Held>,
    /// The call a command has just handed to a worker, before the batch is parked.
    pending_call: Option<(u32, usize, String)>,
    /// A `query` was answered `deferred`: its answer is `final_answer` once it exists.
    query_waiting: bool,
    final_answer: Option<Result<Vec<u8>, i32>>,
    /// The signed-in session (WASM-009): the access token lives here, in memory only.
    pub auth: crate::auth::Session,
    /// The project's extra link schemes (WASM-006 R7), copied into every form instance.
    pub policy: crate::hyperlink::Policy,
    /// The page runs inside the PowerRustCOBOL mobile shell (WASM-012): the device verbs of ABI A26
    /// are answered by it. Outside the shell they are refused with `-6`.
    pub shell: bool,
    /// The platform whose modifier-key table links follow (WASM-006 Q2), copied into every form instance.
    pub platform: crate::hyperlink::Platform,
    /// Counts the changes of the session's token: the page gives the connection the new one when it moves.
    pub auth_epoch: u64,
    /// What the page says about Authentication controls that leave it open: the flow, the reCAPTCHA site key.
    auth_defaults: (crate::auth::Flow, String),
    /// Backend calls the Authentication controls made and are waiting for: `id → (instance, control, call)`.
    auth_calls: BTreeMap<u32, (u32, usize, crate::auth::BackendCall)>,
    /// reCAPTCHA tokens being obtained: `id → (instance, control)`.
    auth_captchas: BTreeMap<u32, (u32, usize)>,
    next_auth_id: u32,
    /// What the program asked of an Authentication control (`SignOut`, `Refresh`), until the driver gives the time.
    auth_queue: Vec<(u32, usize, crate::auth::Action)>,
    /// The page's language (the player's configuration, `set_locale`); the application's `Locale`
    /// property, when the program sets it, wins (WASM-009 D12).
    page_locale: String,
    /// The program granted reCAPTCHA consent on this page (D10): it holds for the page's lifetime.
    auth_consent: bool,
    /// The form the Build named the sign-in form (`[web] sign_in_form`, WASM-009 D11), when it named one.
    sign_in_named: Option<usize>,
    /// A protected form asked for while signed out, opened once the user signs in: `(form, opener, mode, params)`.
    pending_sign_in: Option<(usize, Option<u32>, OpenMode, Params)>,
    /// Remote-bound grids (WASM-005 R13, T16): what the player knows of each, per instance and control.
    grids: BTreeMap<(u32, usize), crate::grid::RemoteGrid>,
    /// The grids' backend calls in flight: `id → what was asked`.
    grid_calls: BTreeMap<u32, GridCall>,
    next_grid_id: u32,
    /// Viewers showing an insight's page in a frame (spec 117 T61), per instance and control.
    insight_frames: BTreeMap<(u32, usize), self::insight::InsightFrame>,
    /// The pages' data calls in flight: `id → which frame asked`.
    insight_calls: BTreeMap<u32, self::insight::InsightCall>,
    /// The pages' data calls waiting their turn, oldest first.
    insight_waiting: std::collections::VecDeque<self::insight::InsightWaiting>,
    next_insight_id: u32,
    /// Instances whose close was requested while their own task was running.
    close_after: Vec<u32>,
    /// A form whose start-up trapped (a run-time error in `onLoad`): the `pr_cancel(-1)` that
    /// follows lets the module continue it to its event loop, and the instance it names is opened.
    recovering: Option<(usize, Option<u32>, OpenMode, Option<String>, Params)>,
    started: bool,
    /// `abort` was called during the call in flight: the trap that follows is already reported.
    aborted: bool,
    /// An error was already reported during the call in flight (an ERROR command, a bad command).
    reported_in_call: bool,
    /// On the desktop, the first failure of the handler that is running (a refused command, a failed read, a run-time
    /// error). The handler stops at it, as the interpreter's does, and once its run is over the failure is the form's
    /// unhandled exception ([`Host::settle_unhandled`]).
    unhandled: Option<RunError>,
    /// That failure, when the handler was a start-up (`onLoad`): it waits for the cancel that names the instance.
    unhandled_at_open: Option<RunError>,
    /// The call that is ending is a handler's run whose failure the desktop owns ([`Host::owns_failure`]).
    completing: bool,
    /// The form that opened this standalone window, living in another window (WASM-011 R11).
    pub remote_opener: Option<RemoteOpener>,
    /// The room the page gives a form, measured before it opens: the application's window (the page's main area) and the
    /// shell's ContentPane, in CSS pixels. What a new instance's `me::Width`, `me::Height` and `me::Breakpoint` start at
    /// ([`Host::set_viewport`]); `None` until the page has measured it (a headless run never does).
    viewport: Option<(f64, f64)>,
    pane: Option<(f64, f64)>,
    /// The instances whose program said they hold unsaved changes (`me::SetUnsavedChanges(1)`, WASM-011 R8).
    unsaved: std::collections::BTreeSet<u32>,
    /// The windows the runner is about to open, by form, in the order it asks for them
    /// ([`Host::name_window`]): each one's handle in the window supervisor, and whether it is embedded in
    /// a ContentPane. The form's next instance takes the first.
    window_names: HashMap<usize, VecDeque<(String, bool)>>,
    /// Each desktop instance's window, as [`Host::name_window`] named it (T50).
    windows: HashMap<u32, (String, bool)>,
    /// The page was opened for a form the application does not have: `onRouteNotFound` is raised with this name once the
    /// form the page starts with is open (WASM-011 R6).
    not_found: Option<String>,
    /// The menus the bundle carries, as the page has them (`Player::add_menu`): what `SideMenu::ActivateItem`
    /// answers from, as the interpreter answers from the designed menu.
    pub menus: crate::menus::MenuStore,
}

/// What a standalone window knows of the form that opened it in another window: a **replica** of that
/// form's own properties, kept up to date by the opener's messages. A read of `super::Prop` is answered from
/// it at once (the program's call is synchronous, a round trip to another window is not); a write is applied
/// to it at once and forwarded.
#[derive(Debug, Default, Clone)]
pub struct RemoteOpener {
    /// The opener form's properties, by lower-cased name.
    pub props: BTreeMap<String, String>,
    /// The opener went away (its window closed, or it never answered): `super::` fails with `ON EXCEPTION`.
    pub closed: bool,
    /// The opener answers requests by id (its `state` said so, ABI A24). One that does not — an older
    /// player — is read from the replica, as it always was, and never waited for.
    pub waits: bool,
    /// The requests the module's waiting reads made, by id.
    pub reqs: BTreeMap<u32, SuperReq>,
    /// The id the next request takes.
    pub next_req: u32,
}

/// A request to the opener that a waiting `super::` read made, and what became of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperReq {
    /// The instance whose handler asked.
    pub inst: u32,
    /// What was asked, as text: the module asks the same read again after the resume and finds its answer by this.
    pub key: String,
    pub state: SuperState,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuperState {
    /// Sent; no answer yet.
    Pending,
    /// The answer (or the reason there is none), kept for the module's next ask of the same read.
    Answered(Result<String, String>),
    /// The module has been given the answer in the run that is under way: asks of the same read in that run
    /// are answered the same, and the entry goes when the run ends ([`Host::complete`]).
    Served(Result<String, String>),
}

/// Events that fire in floods; a newer one replaces a queued one of the same target.
const COALESCE: &[&str] = &["onmousemove", "onmousewheel", "onresize", "onresizing", "onresized", "onmove", "onmoved", "onscroll"];

impl Host {
    pub fn new(manifest: Manifest, opts: HostOptions) -> Host {
        let layout = manifest.layout();
        let n = manifest.forms.len();
        Host {
            manifest: Rc::new(manifest),
            gfx: None,
            parts: Parts::new(),
            gfx_sync: None,
            layout,
            forms: vec![None; n],
            trees: BTreeMap::new(),
            stream_owners: BTreeMap::new(),
            stream_items: BTreeMap::new(),
            closed_streams: Vec::new(),
            progress_shown: BTreeMap::new(),
            work: VecDeque::new(),
            tasks: BTreeMap::new(),
            frame_clocks: HashMap::new(),
            inflight: None,
            next_id: 1,
            handles: HashMap::new(),
            next_handle: 1,
            window_asks: Vec::new(),
            held_opens: HashMap::new(),
            form_writes: Vec::new(),
            refocused: Vec::new(),
            file_dialogs: Vec::new(),
            audio: None,
            aws: None,
            sql: None,
            rest: None,
            kb: None,
            agent: None,
            models: None,
            partiql: None,
            viewer: None,
            tool_waits: Vec::new(),
            drop_zones: None,
            sequences: BTreeMap::new(),
            clock: None,
            absent: HashMap::new(),
            absent_out: Vec::new(),
            effects: Vec::new(),
            outbox: Vec::new(),
            automatic_requests: std::collections::HashSet::new(),
            stats: Stats::default(),
            opts,
            stopped: false,
            app: HashMap::new(),
            last_error: 0,
            quiet_errors: false,
            stall: None,
            held: VecDeque::new(),
            pending_call: None,
            query_waiting: false,
            final_answer: None,
            auth: crate::auth::Session::default(),
            policy: crate::hyperlink::Policy::default(),
            shell: false,
            platform: crate::hyperlink::Platform::Other,
            auth_epoch: 0,
            auth_defaults: (crate::auth::Flow::InApp, String::new()),
            auth_calls: BTreeMap::new(),
            auth_captchas: BTreeMap::new(),
            next_auth_id: crate::auth::https::ID_BASE,
            auth_queue: Vec::new(),
            page_locale: "en".into(),
            auth_consent: false,
            sign_in_named: None,
            pending_sign_in: None,
            grids: BTreeMap::new(),
            grid_calls: BTreeMap::new(),
            next_grid_id: crate::grid::ID_BASE,
            insight_frames: BTreeMap::new(),
            insight_calls: BTreeMap::new(),
            insight_waiting: std::collections::VecDeque::new(),
            next_insight_id: crate::insight::ID_BASE,
            close_after: Vec::new(),
            recovering: None,
            viewport: None,
            pane: None,
            unsaved: std::collections::BTreeSet::new(),
            window_names: HashMap::new(),
            windows: HashMap::new(),
            not_found: None,
            started: false,
            aborted: false,
            reported_in_call: false,
            unhandled: None,
            unhandled_at_open: None,
            completing: false,
            remote_opener: None,
            menus: crate::menus::MenuStore::default(),
        }
    }

    pub fn layout(&self) -> ArenaLayout {
        self.layout
    }

    /// Register the description of form `name` (a parsed `.cfrm`).
    pub fn add_form(&mut self, form: Form) -> Result<(), String> {
        let Some(entry) = self.manifest.form_named(&form.name) else {
            return Err(format!("the form description `{}` is not a form of this program: rebuild the application", form.name));
        };
        let idx = entry.id as usize;
        self.forms[idx] = Some(Rc::new(form));
        Ok(())
    }

    /// Register a form from its description as the Build wrote it (WASM-016 R3; JSON, versioned): a
    /// description of another format is refused with both numbers named.
    pub fn add_description(&mut self, json: &str) -> Result<(), String> {
        let d = cobolt_forms::description::from_json(json).map_err(|e| e.to_string())?;
        let form = cobolt_forms::description::to_form(&d).map_err(|e| e.to_string())?;
        if d.form.sign_in_form {
            self.sign_in_named = self.manifest.form_named(&d.name).map(|e| e.id as usize);
        }
        self.add_form(form)
    }

    // ── RequiresSignIn (WASM-009 R11, D11) ──────────────────────────────────

    /// The part of the player that holds the graphics objects of form `form`: the smallest of `canvas`, `graphics` and
    /// `graphics3d` that has every kind its controls use (WASM-018 T26), or `None` for a form with no graphics object.
    pub fn graphics_part(&self, form: usize) -> Option<&'static str> {
        cobolt_forms::web_class::graphics_part_of(&self.forms.get(form)?.as_ref()?.controls)
    }

    /// The sign-in form: the one the Build named, else the first form holding an Authentication control.
    pub fn sign_in_form(&self) -> Option<usize> {
        fn has_auth(cs: &[cobolt_forms::model::Control]) -> bool {
            cs.iter().any(|c| c.control_type == cobolt_forms::model::ControlType::Authentication || has_auth(&c.children))
        }
        self.sign_in_named.or_else(|| self.manifest.forms.iter().map(|f| f.id as usize).find(|i| self.forms[*i].as_ref().is_some_and(|f| has_auth(&f.controls))))
    }

    fn requires_sign_in(&self, form: usize) -> bool {
        self.forms.get(form).and_then(|f| f.as_ref()).is_some_and(|f| f.requires_sign_in)
    }

    /// An open about to happen, seen by the sign-in rule. A protected form asked for while signed out
    /// is remembered (its name and parameters) and the sign-in form opens instead, unless it is open
    /// already. UX only: the backend's token check is the boundary (D11).
    fn sign_in_gate(&mut self, w: Work) -> Option<Work> {
        let Work::Open { form, opener, mode, handle, params } = w else { return Some(w) };
        let sign_in = self.sign_in_form();
        if !self.requires_sign_in(form) || self.auth.is_signed_in() || sign_in == Some(form) {
            return Some(Work::Open { form, opener, mode, handle, params });
        }
        // An opener waiting for this form's result is told it did not open.
        self.finish_failed_open(handle.as_deref());
        self.pending_sign_in = Some((form, opener, mode, params));
        let Some(sign_in) = sign_in else {
            let name = self.manifest.forms[form].name.clone();
            self.report(RunError {
                code: err::GENERIC,
                message: format!("form `{name}` requires sign-in and the application has no sign-in form (a form with an Authentication control)"),
                form: Some(name),
                event: None,
                unit: 0,
                line: 0,
            });
            return None;
        };
        if self.trees.values().any(|t| t.form_idx == sign_in) {
            return None;
        }
        Some(Work::Open { form: sign_in, opener: None, mode: OpenMode::Root, handle: None, params: Vec::new() })
    }

    /// The user signed in: the protected form asked for meanwhile opens, behind `onSignedIn`'s handler.
    fn after_signed_in(&mut self) {
        if let Some((form, opener, mode, params)) = self.pending_sign_in.take() {
            let opener = opener.filter(|o| self.trees.contains_key(o));
            let mode = if opener.is_some() { mode } else { OpenMode::Root };
            self.work.push_back(Work::Open { form, opener, mode, handle: None, params });
        }
    }

    /// The user signed out: every open protected form closes, and the sign-in form shows.
    fn after_signed_out(&mut self) {
        let protected: Vec<u32> = self.trees.values().filter(|t| self.requires_sign_in(t.form_idx)).map(|t| t.inst).collect();
        for inst in protected {
            self.close_instance(inst);
        }
        if let Some(sign_in) = self.sign_in_form() {
            if !self.trees.values().any(|t| t.form_idx == sign_in) && !self.work.iter().any(|w| matches!(w, Work::Open { form, .. } if *form == sign_in)) {
                self.work.push_back(Work::Open { form: sign_in, opener: None, mode: OpenMode::Root, handle: None, params: Vec::new() });
            }
        }
    }

    /// Every form the program has must have a description before the application starts.
    pub fn missing_forms(&self) -> Vec<String> {
        self.manifest.forms.iter().filter(|f| self.forms[f.id as usize].is_none()).map(|f| f.name.clone()).collect()
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn last_error(&self) -> i32 {
        self.last_error
    }

    pub fn app_property(&self, name: &str) -> Option<&String> {
        self.app.get(&name.to_ascii_lowercase())
    }

    pub fn set_app_property(&mut self, name: &str, value: &str) {
        self.app.insert(name.to_ascii_lowercase(), value.to_owned());
    }

    // ── starting ────────────────────────────────────────────────────────────

    /// Queue the opening of the main form.
    pub fn start(&mut self) {
        if self.started {
            return;
        }
        self.started = true;
        let main = self.manifest.main_form().id as usize;
        self.work.push_back(Work::Open { form: main, opener: None, mode: OpenMode::Root, handle: None, params: Vec::new() });
    }

    /// Queue the opening of a specific form (a deep link, a standalone page's start form) with the
    /// parameters its address carried (WASM-011 R4).
    pub fn start_with(&mut self, form: usize, params: Params) {
        if self.started {
            return;
        }
        self.started = true;
        self.work.push_back(Work::Open { form, opener: None, mode: OpenMode::Root, handle: None, params: sanitize_params(params) });
    }

    pub fn open_form(&mut self, form: usize, opener: Option<u32>, mode: OpenMode) {
        self.open_form_with(form, opener, mode, Vec::new());
    }

    /// As [`Host::open_form`], with the route parameters the form was opened with (a deep link, `Back`).
    pub fn open_form_with(&mut self, form: usize, opener: Option<u32>, mode: OpenMode, params: Params) {
        self.work.push_back(Work::Open { form, opener, mode, handle: None, params: sanitize_params(params) });
    }

    /// Ask for an instance to be destroyed (the user closed its dialog, navigated away, …).
    pub fn close_instance(&mut self, inst: u32) {
        if self.trees.contains_key(&inst) {
            self.work.push_back(Work::Close { inst });
        }
    }

    // ── events from the outside ─────────────────────────────────────────────

    /// A DOM event on control `ctl` (index in the tree) of instance `inst`, named as the model
    /// names it (`onClick`). Delivered only when the manifest binds a handler to it.
    pub fn dom_event(&mut self, inst: u32, ctl: usize, event: &str, args: Vec<String>) -> bool {
        let Some(tree) = self.trees.get(&inst) else { return false };
        let Some(c) = tree.ctls.get(ctl) else { return false };
        let Some(abi) = c.abi_id else { return false };
        if !c.has_handler(event) {
            return false;
        }
        let Some(ev) = self.manifest.event_index(event) else { return false };
        self.enqueue(inst, abi, ev, args);
        true
    }

    /// Is any canvas open? The page looks at the browser's pads while one is: a handler bound to `onGamepadButton` or `onGamepadAxis`
    /// needs the changes, and `GamepadAxis` / `GamepadButton` are readable at any time, bound or not (as on the desktop).
    pub fn wants_gamepad(&self) -> bool {
        self.trees.values().any(|t| t.ctls.iter().any(|c| matches!(crate::kinds::player_kind(c), Some(crate::kinds::PlayerKind::Canvas2D | crate::kinds::PlayerKind::Canvas3D))))
    }

    /// The pads changed (WASM-018 T28, R13): each event of [`cobolt_forms::gamepad::diff`] is raised on every canvas that has
    /// a handler bound to it, with the argument text the desktop raises. Answers how many events were queued.
    pub fn gamepad_events(&mut self, events: &[cobolt_forms::gamepad::PadEvent]) -> usize {
        let canvases: Vec<(u32, usize)> = self
            .trees
            .iter()
            .flat_map(|(inst, t)| {
                t.ctls
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| matches!(crate::kinds::player_kind(c), Some(crate::kinds::PlayerKind::Canvas2D | crate::kinds::PlayerKind::Canvas3D)))
                    .map(|(i, _)| (*inst, i))
                    .collect::<Vec<_>>()
            })
            .collect();
        let mut queued = 0;
        for e in events {
            for &(inst, ctl) in &canvases {
                if self.dom_event(inst, ctl, e.name(), vec![e.argument()]) {
                    queued += 1;
                }
            }
        }
        queued
    }

    /// Does any open canvas have `TargetFps` above zero and an `onFrame` handler? The page runs its frame loop only while one does.
    pub fn wants_frames(&self) -> bool {
        self.trees.values().any(|t| t.ctls.iter().any(Self::paced_canvas))
    }

    fn paced_canvas(c: &crate::tree::Ctl) -> bool {
        matches!(crate::kinds::player_kind(c), Some(crate::kinds::PlayerKind::Canvas2D | crate::kinds::PlayerKind::Canvas3D))
            && c.has_handler("onFrame")
            && c.props.get("targetfps").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0) > 0.0
    }

    /// A display frame at `now_ms` (WASM-018 T30, R14, AC12): every canvas with `TargetFps` and an `onFrame` handler raises the frames
    /// the shared [`cobolt_forms::frame_clock::FrameClock`] says are due, with the elapsed milliseconds as the event's argument
    /// (three decimals, as the desktop writes `ElapsedMs`). A hidden page is not a frame: the clocks forget the past, so showing the
    /// page again does not repay it. Answers how many events were queued.
    pub fn frame_tick(&mut self, now_ms: f64, visible: bool) -> usize {
        let canvases: Vec<(u32, usize, f64, bool)> = self
            .trees
            .iter()
            .flat_map(|(inst, t)| {
                t.ctls
                    .iter()
                    .enumerate()
                    .filter(|(_, c)| Self::paced_canvas(c))
                    .map(|(i, c)| {
                        let fps = c.props.get("targetfps").and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
                        let fixed = c.props.get("fixedstep").is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on"));
                        (*inst, i, fps, fixed)
                    })
                    .collect::<Vec<_>>()
            })
            .collect();
        self.frame_clocks.retain(|k, _| canvases.iter().any(|(inst, i, _, _)| (*inst, *i) == *k));
        let mut queued = 0;
        for (inst, ctl, fps, fixed) in canvases {
            let clock = self.frame_clocks.entry((inst, ctl)).or_default();
            if !visible {
                clock.pause();
                continue;
            }
            for dt in clock.advance(now_ms, fps, fixed) {
                if self.dom_event(inst, ctl, "onFrame", vec![format!("{dt:.3}")]) {
                    queued += 1;
                }
            }
        }
        queued
    }

    /// The connection gave up: three attempts failed (WASM-003 R25, WASM-016 R21). `onBackendUnreachable` is raised on the
    /// form the page started with — the oldest open instance no other instance opened, the main form of a single-page
    /// application — when a handler is bound to it. Answers whether it was queued.
    pub fn backend_unreachable(&mut self) -> bool {
        let Some(inst) = self.trees.values().filter(|t| t.opener.is_none()).map(|t| t.inst).min() else { return false };
        self.dom_event(inst, 0, ON_BACKEND_UNREACHABLE, Vec::new())
    }

    /// The backend's `hello` was not ok (WASM-014 R2): `onBackendVersion` is raised on the main form - the form the page started
    /// with - with `state` (`warn` or `refused`), the backend's message and the contract to update to, when a handler is bound.
    pub fn backend_version(&mut self, state: &str, message: &str, update_to: &str) -> bool {
        let Some(inst) = self.trees.values().filter(|t| t.opener.is_none()).map(|t| t.inst).min() else { return false };
        self.dom_event(inst, 0, ON_BACKEND_VERSION, vec![state.to_owned(), message.to_owned(), update_to.to_owned()])
    }

    /// A call's reply carried a warning (WASM-014 R6): `onBackendWarning` is raised on the main form with the program's name and
    /// the text, when a handler is bound.
    pub fn backend_warning(&mut self, program: &str, message: &str) -> bool {
        let Some(inst) = self.trees.values().filter(|t| t.opener.is_none()).map(|t| t.inst).min() else { return false };
        self.dom_event(inst, 0, ON_BACKEND_WARNING, vec![program.to_owned(), message.to_owned()])
    }

    /// The address named `form`, which the application does not have (WASM-011 R6): `onRouteNotFound` is raised on the
    /// form the page started with, as `onBackendUnreachable` is, with the name the address gave. The page has already
    /// told the user and taken the address back. Answers whether it was queued (a handler is bound).
    pub fn route_not_found(&mut self, form: &str) -> bool {
        let Some(inst) = self.trees.values().filter(|t| t.opener.is_none()).map(|t| t.inst).min() else { return false };
        self.dom_event(inst, 0, ON_ROUTE_NOT_FOUND, vec![form.to_owned()])
    }

    /// The page's address named `form`, which the application does not have, before any form was open (a standalone
    /// page's `pr-form`): `onRouteNotFound` is raised on the first form once it is open.
    pub fn not_found_at_start(&mut self, form: &str) {
        self.not_found = Some(form.to_owned());
    }

    /// The browser refused the window that `opener`'s open of `form` asked for (WASM-011 R10): the waiting caller, if
    /// any, is released with a failure, and `onPopupBlocked` is raised on the opener with the form's name.
    pub fn popup_blocked(&mut self, handle: &str, opener: u32, form: usize) -> bool {
        self.child_closed(handle);
        let name = self.manifest.forms.get(form).map(|f| f.name.clone()).unwrap_or_default();
        self.dom_event(opener, 0, ON_POPUP_BLOCKED, vec![name])
    }

    /// An intercepted click on a Hyperlink (WASM-006 D1): `Cancel` reset, `onClick` raised with the modifier
    /// keys, and the rest of the sequence queued behind its handler ([`crate::hyperlink::advance`]).
    pub fn link_click(&mut self, inst: u32, ctl: usize, plan: crate::hyperlink::NavPlan, click: crate::hyperlink::Click) {
        let ((prop, value), (event, arg), step) = crate::hyperlink::start(inst, ctl, plan, click);
        self.ui_set(inst, ctl, prop, value);
        self.dom_event(inst, ctl, event, vec![arg]);
        self.work.push_back(Work::Link(step));
    }

    fn link_step(&mut self, step: crate::hyperlink::LinkStep) {
        let cancelled = self.trees.get(&step.inst).map(|t| step.ctl < t.ctls.len() && crate::hyperlink::cancelled(t, step.ctl)).unwrap_or(true);
        let (inst, ctl) = (step.inst, step.ctl);
        match crate::hyperlink::advance(step, cancelled) {
            crate::hyperlink::Next::Stop => {}
            crate::hyperlink::Next::Raise { event, arg, then } => {
                self.dom_event(inst, ctl, event, vec![arg]);
                self.work.push_back(Work::Link(then));
            }
            crate::hyperlink::Next::Follow(plan) => self.effects.push(Effect::FollowLink { inst, ctl, plan }),
        }
    }

    /// The user changed a property (typed in a box, ticked a check box, picked an item): store it
    /// without echoing it back to the DOM, then raise the observer events the property has — the
    /// same `onChange`/`onTextChanged`/… the desktop host raises for a user edit — for the handlers
    /// that are bound.
    pub fn user_change(&mut self, inst: u32, ctl: usize, prop: &str, value: &str) {
        let events: Vec<&'static str> = {
            let Some(tree) = self.trees.get_mut(&inst) else { return };
            if ctl >= tree.ctls.len() {
                return;
            }
            let changed = tree.get(ctl, prop) != value;
            tree.set_from_ui(ctl, prop, value);
            if !changed {
                return;
            }
            match tree.ctls[ctl].control_type() {
                Some(t) => t.observer_events_for(prop).into_iter().filter(|e| tree.ctls[ctl].has_handler(e)).collect(),
                None => Vec::new(),
            }
        };
        for e in events {
            self.dom_event(inst, ctl, e, Vec::new());
        }
    }

    /// The desktop's NumericUpDown puts its `Value` on the `Step` ladder every frame it is drawn, enabled and not
    /// `ReadOnly` (`render.rs` CT::NumericUpDown): a program's write off the ladder becomes the nearest rung on the next
    /// frame, raising the field's change events. The page does it when a handler of the instance has finished (no frame
    /// falls inside a handler on the desktop either), for every such field that is shown.
    pub fn snap_numerics(&mut self, inst: u32) {
        let writes: Vec<(usize, String)> = {
            let Some(tree) = self.trees.get(&inst) else { return };
            (0..tree.ctls.len())
                .filter(|&i| matches!(tree.ctls[i].control_type(), Some(ControlType::NumericUpDown)))
                .filter(|&i| tree.ctls[i].enabled() && !tree.ctls[i].flag("ReadOnly") && Self::drawn(tree, i))
                .filter_map(|i| {
                    let c = &tree.ctls[i];
                    let mut m = cobolt_forms::model::Control::new(c.name.clone(), ControlType::NumericUpDown, 0, 0);
                    for k in ["Minimum", "Maximum", "Step", "DecimalPlaces", "Value"] {
                        m.set_prop(k, tree.get(i, k));
                    }
                    cobolt_forms::fieldtext::numeric_updown_snap_write(&m).map(|s| (i, s))
                })
                .collect()
        };
        for (i, s) in writes {
            self.user_change(inst, i, "Value", &s);
        }
    }

    /// Control `i` and every container above it are visible, and its layer is shown: the desktop paints it.
    fn drawn(tree: &FormTree, i: usize) -> bool {
        let mut at = Some(i);
        while let Some(k) = at.filter(|&k| k != 0) {
            if !tree.ctls[k].visible() {
                return false;
            }
            at = tree.ctls[k].parent;
        }
        !tree.in_hidden_layer(i)
    }

    /// The user's act changed a property whose observer events the act raises itself (a click on a
    /// list row sets `SelectedIndex` and then raises `onChange` and `onSelectedIndexChanged` in the
    /// order the desktop raises them): store it, raise nothing, and let the page redraw the control.
    /// The window wrote `prop` of `name`, a control instance `inst`'s form does not hold (T39c): kept, as
    /// the interpreter keeps it, for a FileDropZone whose review list is not there.
    pub fn ui_set_absent(&mut self, inst: u32, name: &str, prop: &str, value: &str) {
        let props = self.absent.entry((inst, name.trim().to_ascii_uppercase())).or_default();
        match props.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(prop)) {
            Some(kv) => kv.1 = value.to_owned(),
            None => props.push((prop.to_owned(), value.to_owned())),
        }
    }

    /// What the window or the program last wrote to `prop` of a control the form does not hold; empty
    /// when nothing did, as the interpreter reads such a control.
    fn absent_get(&self, inst: u32, name: &str, prop: &str) -> String {
        self.absent
            .get(&(inst, name.trim().to_ascii_uppercase()))
            .and_then(|props| props.iter().find(|(k, _)| k.eq_ignore_ascii_case(prop)))
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    pub fn ui_set(&mut self, inst: u32, ctl: usize, prop: &str, value: &str) {
        if let Some(tree) = self.trees.get_mut(&inst) {
            if ctl < tree.ctls.len() {
                tree.set_from_ui(ctl, prop, value);
            }
        }
    }

    fn enqueue(&mut self, inst: u32, ctrl: u32, event: u32, args: Vec<String>) {
        if self.stopped {
            return;
        }
        let name = self.manifest.events.get(event as usize).map(|e| e.to_ascii_lowercase()).unwrap_or_default();
        if COALESCE.contains(&name.as_str()) {
            if let Some(Work::Event(last)) = self.work.iter_mut().rev().find(|w| matches!(w, Work::Event(e) if e.inst == inst)) {
                if last.ctrl == ctrl && last.event == event {
                    last.args = args;
                    self.stats.events_coalesced += 1;
                    return;
                }
            }
        }
        if self.work.len() >= self.opts.max_queue {
            // Drop the oldest movement event; if there is none, refuse the newest.
            if let Some(pos) = self.work.iter().position(|w| {
                matches!(w, Work::Event(e) if COALESCE.contains(&self.manifest.events.get(e.event as usize).map(|n| n.to_ascii_lowercase()).unwrap_or_default().as_str()))
            }) {
                self.work.remove(pos);
                self.stats.events_dropped += 1;
            } else {
                self.stats.events_dropped += 1;
                return;
            }
        }
        self.stats.events_queued += 1;
        self.work.push_back(Work::Event(QueuedEvent { inst, ctrl, event, args }));
    }

    fn enqueue_requests(&mut self, inst: u32, reqs: Vec<EventReq>) {
        for r in reqs {
            let abi = self.trees.get(&inst).and_then(|t| t.ctls.get(r.ctl)).and_then(|c| c.abi_id);
            if let (Some(abi), Some(ev)) = (abi, self.manifest.event_index(r.event)) {
                self.enqueue(inst, abi, ev, Vec::new());
            }
        }
    }

    // ── the transport tells the host ────────────────────────────────────────

    /// A remote request was answered (or failed: the frame then carries the error, ABI A6).
    pub fn remote_answer(&mut self, id: u32, frame: Vec<u8>) {
        self.progress_shown.remove(&id);
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(Wait::Remote { id: rid, answer }) = &mut t.state {
                if *rid == id {
                    *answer = Some(frame);
                    return;
                }
            }
        }
        // The answer can beat the module's own return from the suspending call.
        if let Some(f) = &mut self.inflight {
            if let Some(Wait::Remote { id: rid, answer }) = &mut f.wait {
                if *rid == id {
                    *answer = Some(frame);
                }
            }
        }
    }

    /// The shell closed a dialog.
    pub fn dialog_result(&mut self, id: u32, result: &str) {
        self.app.insert("dialogresult".into(), result.to_owned());
        self.settle_dialog(id);
    }

    /// The task waiting on dialog `id` may go on.
    fn settle_dialog(&mut self, id: u32) {
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(Wait::Dialog { id: did, done }) = &mut t.state {
                if *did == id {
                    *done = true;
                }
            }
        }
        if let Some(f) = &mut self.inflight {
            if let Some(Wait::Dialog { id: did, done }) = &mut f.wait {
                if *did == id {
                    *done = true;
                }
            }
        }
    }

    /// The phone shell answered command `id` (ABI A26): `status` is `0` done, `1` the key holds no
    /// value, negative a refusal (`-6`); `value` is what `SecureLoad` found. The program reads them as
    /// the application's `SecureStatus` and `SecureValue`; the task that waited goes on.
    pub fn shell_answer(&mut self, id: u32, status: i32, value: &str) {
        self.app.insert("securestatus".into(), status.to_string());
        self.app.insert("securevalue".into(), value.to_owned());
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(Wait::Shell { id: sid, done }) = &mut t.state {
                if *sid == id {
                    *done = true;
                }
            }
        }
        if let Some(f) = &mut self.inflight {
            if let Some(Wait::Shell { id: sid, done }) = &mut f.wait {
                if *sid == id {
                    *done = true;
                }
            }
        }
    }

    /// A timed wait ended.
    pub fn timer_fired(&mut self, id: u32) {
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(Wait::Timer { id: tid, done }) = &mut t.state {
                if *tid == id {
                    *done = true;
                }
            }
        }
    }

    /// A child form opened with `OpenFormSync` was closed (or its window was).
    pub fn child_closed(&mut self, handle: &str) {
        if let Some(h) = self.handles.get_mut(handle) {
            h.closed = true;
        }
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(Wait::Child { handle: h, done }) = &mut t.state {
                if h == handle {
                    *done = true;
                }
            }
        }
    }

    /// Let a yielded task run again (the driver calls this after giving the browser a turn).
    pub fn allow_yielded(&mut self) {
        for t in self.tasks.values_mut() {
            if let TaskState::Yielded { resume } = &mut t.state {
                *resume = true;
            }
        }
    }

    pub fn has_yielded(&self) -> bool {
        self.tasks.values().any(|t| matches!(t.state, TaskState::Yielded { .. }))
    }

    /// Is any task waiting on something that has not arrived?
    pub fn has_waiting(&self) -> bool {
        self.tasks.values().any(|t| matches!(&t.state, TaskState::Suspended(w) if !w.ready()))
    }

    /// The calls whose answer has reached the host but whose handler has not gone on with it yet, so the data is not on the
    /// page. The loading effect keeps its stripes through this, until the handler has shown what the answer carried.
    pub fn answers_to_use(&self) -> Vec<u32> {
        let mut ids: Vec<u32> = self
            .tasks
            .values()
            .filter_map(|t| match &t.state {
                TaskState::Suspended(Wait::Remote { id, answer: Some(_) }) => Some(*id),
                _ => None,
            })
            .collect();
        // The answer can beat the module's own return from the suspending call (`remote_answer`).
        if let Some(InFlight { wait: Some(Wait::Remote { id, answer: Some(_) }), .. }) = &self.inflight {
            ids.push(*id);
        }
        ids
    }

    pub fn is_idle(&self) -> bool {
        self.inflight.is_none() && self.work.is_empty() && self.tasks.is_empty()
    }

    pub fn pending_work(&self) -> usize {
        self.work.len()
    }

    /// Whether [`Host::next_call`] has a call to give now: a task whose wait is over, or work that is not
    /// held behind its instance's live task. An event queued behind a task that waits for the backend is
    /// pending work but cannot run until the answer comes, so a driver that restarted itself on pending
    /// work alone would spin without ever giving the page a turn.
    pub fn can_run(&self) -> bool {
        self.inflight.is_none() && (self.ready_task().is_some() || self.runnable_work().is_some())
    }

    /// The task whose wait is satisfied (or whose yield may go on), first by id.
    fn ready_task(&self) -> Option<i32> {
        self.tasks.iter().find_map(|(id, t)| match &t.state {
            TaskState::Suspended(w) if w.ready() => Some(*id),
            TaskState::Yielded { resume: true } => Some(*id),
            _ => None,
        })
    }

    /// The first queued work that may run: an event waits behind the live task of its own instance.
    fn runnable_work(&self) -> Option<usize> {
        let blocked: Vec<u32> = self.tasks.values().map(|t| t.inst).collect();
        self.work.iter().position(|w| match w {
            Work::Event(e) => !blocked.contains(&e.inst) && self.trees.contains_key(&e.inst),
            Work::Link(s) => !blocked.contains(&s.inst) && self.trees.contains_key(&s.inst),
            Work::Apply(a) => !blocked.contains(&a.inst) && self.trees.contains_key(&a.inst),
            Work::ToolCall { inst, .. } => !blocked.contains(inst) && self.trees.contains_key(inst),
            Work::Close { .. } | Work::Open { .. } | Work::Cancel => true,
        })
    }

    /// A form is waiting to be opened, or is being opened.
    pub fn is_opening(&self) -> bool {
        self.recovering.is_some()
            || self.work.iter().any(|w| matches!(w, Work::Open { .. }))
            || self.inflight.as_ref().map(|f| f.opening.is_some()).unwrap_or(false)
    }

    pub fn live_tasks(&self) -> usize {
        self.tasks.len()
    }

    /// Instance `inst` is inside a handler: one of its runs is suspended (a wait, a dialog, a form it
    /// opened and waits for) or yielded. Its program takes no other event until it is free, as the
    /// interpreter's does not while it is inside one (the desktop runner holds them, T31).
    pub fn busy(&self, inst: u32) -> bool {
        self.tasks.values().any(|t| t.inst == inst)
    }

    // ── choosing the next call ──────────────────────────────────────────────

    /// The next call to make into the module, or `None` when there is nothing to do right now.
    pub fn next_call(&mut self) -> Option<ModuleCall> {
        if self.inflight.is_some() {
            return None;
        }
        self.aborted = false;
        self.reported_in_call = false;
        // 0. An AgentObject's `onToolCall` handler that has returned: the conversation goes on before the
        //    program takes another event, as the interpreter takes the handler's result at its next wait.
        if !self.tool_waits.is_empty() {
            self.agent_tools_returned();
        }
        // 1. A task whose wait is satisfied.
        if let Some(id) = self.ready_task() {
            let t = self.tasks.get_mut(&id).unwrap();
            let frame = match &mut t.state {
                TaskState::Suspended(Wait::Remote { answer, .. }) => answer.take(),
                _ => None,
            };
            let inst = t.inst;
            let event_desc = t.desc.clone();
            // The task stays in the table until the module says it is done; its state is "running".
            t.state = TaskState::Yielded { resume: false };
            self.inflight = Some(InFlight { inst: Some(inst), opening: None, wait: None, task: Some(id), event_desc });
            self.stats.module_calls += 1;
            return Some(ModuleCall::Resume { task: id, frame });
        }
        // 2. New work, in order; an event waits behind the live task of its own instance. A link's step
        //    makes no call: it is taken here and the search goes on.
        let w = loop {
            let pos = self.runnable_work()?;
            match self.work.remove(pos)? {
                Work::Link(step) => self.link_step(step),
                Work::Apply(a) => {
                    if let Some(e) = self.aws_applied(a) {
                        break Work::Event(e);
                    }
                }
                Work::ToolCall { inst, ctl } => {
                    if let Some(e) = self.agent_tool_call(inst, ctl) {
                        break Work::Event(e);
                    }
                }
                w @ Work::Open { .. } => {
                    if let Some(w) = self.sign_in_gate(w) {
                        break w;
                    }
                }
                w => break w,
            }
        };
        self.stats.module_calls += 1;
        match w {
            Work::Link(_) | Work::Apply(_) | Work::ToolCall { .. } => unreachable!("taken above"),
            Work::Event(e) => {
                self.stats.events_delivered += 1;
                let desc = self.describe_event(e.inst, e.ctrl, e.event);
                self.inflight = Some(InFlight { inst: Some(e.inst), opening: None, wait: None, task: None, event_desc: Some(desc) });
                let refs: Vec<&str> = e.args.iter().map(String::as_str).collect();
                Some(ModuleCall::Event { inst: e.inst, ctrl: e.ctrl, event: e.event, args: encode_event_args(&refs), argc: e.args.len() as u32 })
            }
            Work::Open { form, opener, mode, handle, params } => {
                self.inflight = Some(InFlight {
                    inst: None,
                    opening: Some((form, opener, mode, handle, params)),
                    wait: None,
                    task: None,
                    event_desc: Some((self.manifest.forms[form].name.clone(), "onLoad".into())),
                });
                Some(ModuleCall::OpenForm { form: form as u32, opener: opener.map(|o| o as i32).unwrap_or(-1) })
            }
            Work::Cancel => {
                self.inflight = Some(InFlight { inst: None, opening: None, wait: None, task: None, event_desc: None });
                Some(ModuleCall::Cancel { task: -1 })
            }
            Work::Close { inst } => {
                // Cancel the instance's own tasks first (pending requests are the transport's to cancel).
                let own: Vec<i32> = self.tasks.iter().filter(|(_, t)| t.inst == inst).map(|(id, _)| *id).collect();
                if let Some(task) = own.first().copied() {
                    let t = self.tasks.remove(&task).unwrap();
                    if let TaskState::Suspended(Wait::Remote { id, .. }) = t.state {
                        self.outbox.push(Outbound::Cancel { id });
                    }
                    self.work.push_front(Work::Close { inst });
                    self.inflight = Some(InFlight { inst: Some(inst), opening: None, wait: None, task: None, event_desc: None });
                    return Some(ModuleCall::Cancel { task });
                }
                self.inflight = Some(InFlight {
                    inst: Some(inst),
                    opening: None,
                    wait: None,
                    task: None,
                    event_desc: self.trees.get(&inst).map(|t| (t.form_name.clone(), "onClose".to_owned())),
                });
                Some(ModuleCall::CloseForm { inst })
            }
        }
    }

    fn describe_event(&self, inst: u32, ctrl_id: u32, event: u32) -> (String, String) {
        let form = self.trees.get(&inst).map(|t| t.form_name.clone()).unwrap_or_default();
        let ev = self.manifest.events.get(event as usize).cloned().unwrap_or_default();
        let ctl = self.trees.get(&inst).and_then(|t| t.by_abi(ctrl_id).map(|i| t.ctls[i].name.clone())).unwrap_or_default();
        (form, if ctl.is_empty() || ctrl_id == ctrl::FORM { ev } else { format!("{ctl} {ev}") })
    }

    // ── a call finished ─────────────────────────────────────────────────────

    pub fn complete(&mut self, call: &ModuleCall, result: CallResult) {
        let flight = self.inflight.as_ref();
        let desc = flight.and_then(|f| f.event_desc.clone());
        // The instance the run that ends here belongs to, once it is known.
        let inst = match (call, &result) {
            (ModuleCall::Event { inst, .. }, _) => Some(*inst),
            (ModuleCall::Resume { .. }, _) => flight.and_then(|f| f.inst),
            (ModuleCall::OpenForm { .. }, CallResult::Opened { inst, .. }) => u32::try_from(*inst).ok(),
            // A start-up that trapped: its instance is the one the cancel that follows names.
            (ModuleCall::Cancel { task: -1 }, CallResult::Status { status, task }) if self.recovering.is_some() && *status >= 0 => {
                u32::try_from(*task).ok()
            }
            _ => None,
        };
        let open_trapped = matches!((call, &result), (ModuleCall::OpenForm { .. }, CallResult::Trapped(_)));
        self.completing = self.owns_failure(desc.as_ref());
        self.complete_call(call, result);
        self.completing = false;
        if open_trapped {
            self.unhandled_at_open = self.unhandled.take();
            return;
        }
        if inst.is_some() && self.unhandled.is_none() && matches!(call, ModuleCall::Cancel { .. }) {
            self.unhandled = self.unhandled_at_open.take();
        }
        match inst {
            Some(i) => self.settle_unhandled(i, desc.as_ref()),
            // Nothing to show it on.
            None => {
                if let Some(e) = self.unhandled.take().or_else(|| self.unhandled_at_open.take()) {
                    self.effects.push(Effect::RuntimeError(e));
                }
            }
        }
    }

    /// Whether a failure in the run `desc` describes is the form's unhandled exception: on the desktop, any handler's
    /// run but `onClose`'s, whose form is going. Elsewhere a failure is reported where it happens, and the run goes on.
    fn owns_failure(&self, desc: Option<&(String, String)>) -> bool {
        self.opts.desktop && desc.is_some_and(|(_, ev)| !ev.eq_ignore_ascii_case("onClose"))
    }

    /// The failure a desktop handler stopped at, now that its run is over: what the interpreter does with an exception
    /// nobody caught (`handle_unhandled_exception`). The form keeps it as `LastException` and goes on. When the form
    /// binds `onUnhandledException`, that runs next, before anything else waiting; otherwise the window shows the
    /// critical notice in the interpreter's words. A failure of `onUnhandledException` itself is reported as any
    /// run-time error is, as the interpreter does not hand it to itself again.
    fn settle_unhandled(&mut self, inst: u32, desc: Option<&(String, String)>) {
        let Some(e) = self.unhandled.take() else { return };
        let again = desc.is_some_and(|(_, ev)| ev.eq_ignore_ascii_case(exceptions::UNHANDLED_EXCEPTION_EVENT));
        let Some(form) = self.trees.get(&inst).map(|t| t.form_idx).filter(|_| !again) else {
            self.effects.push(Effect::RuntimeError(e));
            return;
        };
        let bound = self.manifest.events.iter().position(|n| n.eq_ignore_ascii_case(exceptions::UNHANDLED_EXCEPTION_EVENT)).filter(|&ev| {
            self.manifest.forms[form].handlers.iter().any(|h| h.ctrl == ctrl::FORM && h.event as usize == ev)
        });
        // A run-time error the module raised with no text of its own is named by its code and place.
        let detail = if e.message.is_empty() { e.describe() } else { e.message.clone() };
        let tree = self.trees.get_mut(&inst).expect("looked up above");
        let _ = tree.set(0, "LastException", &detail);
        match bound {
            Some(ev) => {
                // After the cancel that discards the run that stopped.
                let at = self.work.iter().take_while(|w| matches!(w, Work::Cancel)).count();
                self.work.insert(at, Work::Event(QueuedEvent { inst, ctrl: ctrl::FORM, event: ev as u32, args: Vec::new() }));
            }
            None => tree.command(0, crate::tree::ORDERED_WRITES, vec![exceptions::CRITICAL_EXCEPTION_PROP.to_owned(), exceptions::critical_exception_text(&detail)]),
        }
    }

    fn complete_call(&mut self, call: &ModuleCall, result: CallResult) {
        let flight = self.inflight.take();
        let inst = flight.as_ref().and_then(|f| f.inst);
        let wait = flight.as_ref().and_then(|f| f.wait.clone());
        let desc = flight.as_ref().and_then(|f| f.event_desc.clone());
        let resumed_task = flight.as_ref().and_then(|f| f.task);
        // The run is over: what it was told about the opener's answers is not for the next one to reuse.
        if let (Some(i), Some(r)) = (inst, self.remote_opener.as_mut()) {
            r.reqs.retain(|_, q| !(q.inst == i && matches!(q.state, SuperState::Served(_))));
        }
        match (call, result) {
            (ModuleCall::OpenForm { .. }, CallResult::Opened { inst: id, status, task }) => {
                let (form, opener, mode, handle, params) = flight.as_ref().and_then(|f| f.opening.clone()).expect("open in flight");
                if id < 0 {
                    self.report(RunError {
                        code: id,
                        message: format!(
                            "{}: form `{}` allows {} instance(s) and all are in use",
                            err::name(id),
                            self.manifest.forms[form].name,
                            self.manifest.forms[form].instances
                        ),
                        form: Some(self.manifest.forms[form].name.clone()),
                        event: None,
                        unit: 0,
                        line: 0,
                    });
                    self.finish_failed_open(handle.as_deref());
                    return;
                }
                let id = id as u32;
                // The start-up handler may already have written to the new instance.
                if !self.trees.contains_key(&id) {
                    if let Err(e) = self.create_tree_as(id, form, opener, params, mode) {
                        self.fail(e);
                        return;
                    }
                }
                if let Some(h) = &handle {
                    if let Some(hd) = self.handles.get_mut(h) {
                        hd.inst = Some(id);
                    }
                }
                self.effects.push(Effect::Opened { inst: id, form, mode, handle });
                // As the desktop host does once the form is up: `onShow`, then `onActivate`, each once and only
                // when the form binds it (WASM-016 T17). On the desktop the form host raises them itself.
                let lifecycle: &[&str] = if self.opts.desktop { &[] } else { &["onShow", "onActivate"] };
                for name in lifecycle {
                    if let Some(event) = self.manifest.events.iter().position(|e| e.eq_ignore_ascii_case(name)) {
                        self.enqueue(id, ctrl::FORM, event as u32, Vec::new());
                    }
                }
                self.after_status(Status::from_code(status), task, id, false, wait, desc, None);
                // Queued behind the form's own start-up, which it waits for as any event of the instance does.
                if let Some(name) = self.not_found.take() {
                    self.route_not_found(&name);
                }
            }
            (ModuleCall::OpenForm { .. }, CallResult::Trapped(msg)) => {
                self.trapped(msg, desc);
                // As on the desktop, a run-time error in `onLoad` abandons the handler, not the form: the
                // module goes on to the form's event loop when the run that trapped is cancelled.
                self.recovering = flight.as_ref().and_then(|f| f.opening.clone());
                self.work.push_front(Work::Cancel);
            }
            (ModuleCall::CloseForm { inst }, CallResult::Trapped(msg)) => {
                self.trapped(msg, desc);
                self.destroy(*inst);
            }
            (ModuleCall::CloseForm { inst: i }, CallResult::Status { status, task }) => {
                self.after_status(Status::from_code(status), task, *i, true, wait, desc, None);
            }
            (ModuleCall::Event { inst: i, .. }, CallResult::Status { status, task }) => {
                self.after_status(Status::from_code(status), task, *i, false, wait, desc, None);
                // The module has no such instance (its start-up stopped and could not be taken on to its
                // event loop): every later event of it, a Timer's every tick, would fail the same way. It is
                // reported once, and the form is closed.
                if status == err::UNKNOWN_TARGET && self.trees.contains_key(i) {
                    self.destroy(*i);
                }
            }
            (ModuleCall::Resume { task: t, .. }, CallResult::Status { status, task }) => {
                let i = inst.unwrap_or(0);
                let closing = self.tasks.get(t).map(|x| x.closing).unwrap_or(false);
                let st = Status::from_code(status);
                // The task that was running is accounted for below.
                self.tasks.remove(t);
                let _ = resumed_task;
                self.after_status(st, task, i, closing, wait, desc, Some(closing));
            }
            (ModuleCall::Event { .. }, CallResult::Trapped(msg)) | (ModuleCall::Resume { .. }, CallResult::Trapped(msg)) => {
                if let ModuleCall::Resume { task, .. } = call {
                    self.tasks.remove(task);
                }
                self.trapped(msg, desc);
                // Best effort (ABI A5): `pr_cancel(-1)` discards the run that trapped, so the next
                // one starts from a clean batch cursor.
                self.work.push_front(Work::Cancel);
            }
            (ModuleCall::Cancel { task: -1 }, CallResult::Status { status, task }) => {
                // `pr_tick()` names the instance whose stopped start-up the module took on to its event loop.
                if let Some((form, opener, mode, handle, params)) = self.recovering.take() {
                    if task >= 0 && status >= 0 {
                        let id = task as u32;
                        if !self.trees.contains_key(&id) {
                            if let Err(e) = self.create_tree_as(id, form, opener, params, mode) {
                                self.fail(e);
                                return;
                            }
                        }
                        if let Some(h) = &handle {
                            if let Some(hd) = self.handles.get_mut(h) {
                                hd.inst = Some(id);
                            }
                        }
                        self.effects.push(Effect::Opened { inst: id, form, mode, handle });
                        self.after_status(Status::from_code(status), task, id, false, None, None, None);
                    } else {
                        self.finish_failed_open(handle.as_deref());
                    }
                }
            }
            (ModuleCall::Cancel { .. }, _) => {
                if let Some((_, _, _, handle, _)) = self.recovering.take() {
                    self.finish_failed_open(handle.as_deref());
                }
            }
            (call, result) => {
                self.report(RunError {
                    code: err::GENERIC,
                    message: format!("the driver reported {result:?} for {call:?}"),
                    form: None,
                    event: None,
                    unit: 0,
                    line: 0,
                });
            }
        }
        self.apply_deferred_closes();
    }

    fn apply_deferred_closes(&mut self) {
        let list = std::mem::take(&mut self.close_after);
        for inst in list {
            if !self.tasks.values().any(|t| t.inst == inst) {
                self.close_instance(inst);
            } else {
                self.close_after.push(inst);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn after_status(
        &mut self,
        st: Status,
        task: i32,
        inst: u32,
        closing: bool,
        wait: Option<Wait>,
        desc: Option<(String, String)>,
        _resumed: Option<bool>,
    ) {
        match st {
            Status::Done => {
                if closing {
                    self.destroy(inst);
                } else if !self.tasks.values().any(|t| t.inst == inst) {
                    self.snap_numerics(inst);
                }
            }
            Status::Suspended => {
                let w = wait.unwrap_or(Wait::Turn);
                self.tasks.insert(task, Task { inst, state: TaskState::Suspended(w), closing, desc: desc.clone() });
            }
            Status::Yielded => {
                self.stats.yields += 1;
                self.tasks.insert(task, Task { inst, state: TaskState::Yielded { resume: false }, closing, desc: desc.clone() });
            }
            Status::Stopped => {
                self.stopped = true;
                self.work.clear();
                self.effects.push(Effect::Stopped);
            }
            Status::Error(code) => {
                // The module flushed an ERROR command first; make sure there is a report either way.
                if !self.reported_in_call {
                    self.report(RunError {
                        code,
                        message: err::name(code).to_owned(),
                        form: desc.as_ref().map(|d| d.0.clone()),
                        event: desc.as_ref().map(|d| d.1.clone()),
                        unit: 0,
                        line: 0,
                    });
                }
                if closing {
                    self.destroy(inst);
                }
            }
        }
        if closing && matches!(st, Status::Done) {
            // destroyed above
        }
    }

    fn trapped(&mut self, msg: String, desc: Option<(String, String)>) {
        self.stats.traps += 1;
        // `abort` reported the error first and the module then trapped, as ABI §3 says it does.
        if std::mem::take(&mut self.aborted) {
            return;
        }
        self.report(RunError {
            code: err::TRAPPED,
            message: format!("{} ({msg})", err::name(err::TRAPPED)),
            form: desc.as_ref().map(|d| d.0.clone()),
            event: desc.as_ref().map(|d| d.1.clone()),
            unit: 0,
            line: 0,
        });
    }

    fn fail(&mut self, e: String) {
        self.report(RunError { code: err::GENERIC, message: e, form: None, event: None, unit: 0, line: 0 });
    }

    fn finish_failed_open(&mut self, handle: Option<&str>) {
        if let Some(h) = handle {
            self.child_closed(h);
        }
    }

    fn report(&mut self, mut e: RunError) {
        e.message = self.without_secrets(&e.message);
        self.last_error = e.code;
        self.reported_in_call = true;
        // On the desktop a handler stops at its first failure, which waits for the end of its run.
        if self.completing || self.owns_failure(self.inflight.as_ref().and_then(|f| f.event_desc.as_ref())) {
            self.unhandled.get_or_insert(e);
            return;
        }
        self.effects.push(Effect::RuntimeError(e));
    }

    /// The handler that is running failed on the desktop: the runner traps the module, so that the run ends at the
    /// failure, as the interpreter's handler does ([`Host::flush`] applies nothing after it).
    pub fn halted(&self) -> bool {
        self.unhandled.is_some()
    }

    /// `text` with the text of every password-mode control in it replaced by `<redacted>` (WASM-013 R13, T18). An error
    /// report is read by whoever has the console, and a message that quotes an argument or a value would quote what a
    /// user typed into a password box. The messages are written so that they quote none (`parse_params`); this is the
    /// net under them, so that one that does is not a leak. A value shorter than [`SECRET_FLOOR`] characters is left:
    /// replacing one or two letters would garble every message while it sits in the box.
    fn without_secrets(&self, text: &str) -> String {
        let mut out = text.to_owned();
        for tree in self.trees.values() {
            for i in 0..tree.ctls.len() {
                if tree.get(i, "PasswordCharacter").is_empty() {
                    continue;
                }
                let value = tree.get(i, "Text");
                if value.chars().count() >= SECRET_FLOOR {
                    out = out.replace(&value, "<redacted>");
                }
            }
        }
        out
    }

    fn create_tree(&mut self, inst: u32, form: usize, opener: Option<u32>, params: Params) -> Result<(), String> {
        let mode = self.inflight.as_ref().and_then(|f| f.opening.as_ref()).map(|o| o.2).or(self.recovering.as_ref().map(|r| r.2)).unwrap_or(OpenMode::Root);
        self.create_tree_as(inst, form, opener, params, mode)
    }

    fn create_tree_as(&mut self, inst: u32, form: usize, opener: Option<u32>, params: Params, mode: OpenMode) -> Result<(), String> {
        let Some(desc) = self.forms.get(form).cloned().flatten() else {
            return Err(format!("form `{}` has no description loaded", self.manifest.forms[form].name));
        };
        let mut tree = FormTree::build(&desc, &self.manifest.forms[form], &self.manifest, inst, opener).map_err(|e| e.to_string())?;
        let locale = self.auth_locale();
        tree.init_auth(self.auth_defaults.0, &self.auth_defaults.1, &self.auth, &locale, self.auth_consent);
        tree.policy = self.policy.clone();
        tree.platform = self.platform;
        tree.params = params;
        tree.live = self.live_at_open(&tree, mode);
        tree.desktop = self.opts.desktop;
        self.trees.insert(inst, tree);
        if let Some(window) = self.window_names.get_mut(&form).and_then(VecDeque::pop_front) {
            self.windows.insert(inst, window);
        }
        // The grids the backend serves (WASM-005 R13, T16), from the form's own bindings.
        for (id, grid) in crate::grid::remote_grids(&desc) {
            if let Some(ctl) = self.trees[&inst].by_name(&id) {
                self.grids.insert((inst, ctl), grid);
            }
        }
        self.viewers_opened(inst);
        Ok(())
    }

    /// Drop an instance: its tree, its queued events, its tasks and their pending requests. When it is the
    /// application's main window, the application ends with it ([`Host::end_application`]).
    fn destroy(&mut self, inst: u32) {
        let main_window = self.trees.get(&inst).is_some_and(|t| t.main && t.opener.is_none());
        if self.trees.remove(&inst).is_some() {
            self.effects.push(Effect::Closed { inst });
        }
        self.drop_streams_of(inst);
        self.unsaved.remove(&inst);
        self.windows.remove(&inst);
        self.sequences.remove(&inst);
        if let Some(a) = self.audio.as_mut() {
            a.release(inst);
        }
        if let Some(a) = self.aws.as_mut() {
            a.release(inst);
        }
        if let Some(s) = self.sql.as_mut() {
            s.release(inst);
        }
        if let Some(r) = self.rest.as_mut() {
            r.release(inst);
        }
        if let Some(k) = self.kb.as_mut() {
            k.release(inst);
        }
        if let Some(a) = self.agent.as_mut() {
            a.release(inst);
        }
        if let Some(p) = self.partiql.as_mut() {
            p.release(inst);
        }
        if let Some(v) = self.viewer.as_mut() {
            v.release(inst);
        }
        self.tool_waits.retain(|(i, _)| *i != inst);
        self.work.retain(|w| {
            !matches!(w, Work::Event(e) if e.inst == inst) && !matches!(w, Work::Apply(a) if a.inst == inst) && !matches!(w, Work::ToolCall { inst: i, .. } if *i == inst)
        });
        self.auth_calls.retain(|_, (i, _, _)| *i != inst);
        self.auth_captchas.retain(|_, (i, _)| *i != inst);
        self.auth_queue.retain(|(i, _, _)| *i != inst);
        if let Some(r) = self.remote_opener.as_mut() {
            r.reqs.retain(|_, q| q.inst != inst);
        }
        // A grid's answer that arrives after its form closed has nowhere to go.
        self.grids.retain(|(i, _), _| *i != inst);
        self.grid_calls.retain(|_, c| c.inst != inst);
        self.insight_frames.retain(|(i, _), _| *i != inst);
        self.insight_calls.retain(|_, c| c.inst != inst);
        self.insight_waiting.retain(|w| w.inst != inst);
        let dead: Vec<i32> = self.tasks.iter().filter(|(_, t)| t.inst == inst).map(|(id, _)| *id).collect();
        for id in dead {
            if let Some(t) = self.tasks.remove(&id) {
                if let TaskState::Suspended(Wait::Remote { id, .. }) = t.state {
                    self.outbox.push(Outbound::Cancel { id });
                }
            }
        }
        let closed: Vec<String> =
            self.handles.iter().filter(|(_, h)| h.inst == Some(inst)).map(|(k, _)| k.clone()).collect();
        for h in closed {
            self.child_closed(&h);
        }
        if main_window && !self.stopped {
            self.end_application();
        }
    }

    /// The main window closed, and the program ends with it as the desktop's does (`program_ended`): the windows
    /// still open close without running their `onClose` (the desktop runs none), nothing queued runs, and the page
    /// says that the application has ended, as after `STOP RUN`.
    fn end_application(&mut self) {
        self.stopped = true;
        self.work.clear();
        let open: Vec<u32> = self.trees.keys().copied().collect();
        for inst in open {
            self.destroy(inst);
        }
        self.effects.push(Effect::Stopped);
    }

    /// The whole application is being unmounted: drop everything and say what the module must be
    /// told (WASM-017 R5). Returns the calls to make: cancel every task, close every instance.
    /// A closing call answered `result` on a page that is going away for good (a standalone window closed, WASM-011
    /// R12): a closing handler that suspended or yielded cannot be resumed — the page gets no other turn — so its task
    /// is abandoned with `pr_cancel`. The calls themselves are [`Host::teardown`]'s.
    pub fn abandon_on_hide(result: &CallResult) -> Option<ModuleCall> {
        match result {
            CallResult::Status { status, task } if matches!(Status::from_code(*status), Status::Suspended | Status::Yielded) => {
                Some(ModuleCall::Cancel { task: *task })
            }
            _ => None,
        }
    }

    pub fn teardown(&mut self) -> Vec<ModuleCall> {
        let mut calls = Vec::new();
        for (task, t) in std::mem::take(&mut self.tasks) {
            if let TaskState::Suspended(Wait::Remote { id, .. }) = t.state {
                self.outbox.push(Outbound::Cancel { id });
            }
            calls.push(ModuleCall::Cancel { task });
        }
        for inst in std::mem::take(&mut self.trees).keys() {
            self.effects.push(Effect::Closed { inst: *inst });
            calls.push(ModuleCall::CloseForm { inst: *inst });
        }
        self.work.clear();
        self.handles.clear();
        self.inflight = None;
        self.stopped = true;
        calls
    }

    // ── imports: the module calls the host ──────────────────────────────────

    /// `flush(len)`: apply a batch. Errors in a command are reported and the rest still apply; on the desktop a
    /// handler's first failure ends the batch there ([`Host::halted`]).
    pub fn flush(&mut self, bytes: &[u8]) {
        self.stats.flushes += 1;
        self.stats.bytes_in += bytes.len() as u64;
        if self.stall.is_some() {
            self.held.push_back(Held { bytes: bytes.to_vec(), want_query: false, gfx: self.gfx.take() });
            return;
        }
        self.apply_batch(bytes, false);
        self.gfx = None;
    }

    /// The display list of this flush (ABI A23), from the graphics region: set by the page before `flush` or `query`
    /// when the module sent one.
    pub fn set_gfx(&mut self, list: Vec<u8>) {
        self.gfx = Some(list);
    }

    fn cmd_draw(&mut self, inst: u32, ctrl: u32, offset: u32, len: u32) -> Result<(), CmdError> {
        let Some(tree) = self.trees.get_mut(&inst) else {
            return Err(CmdError::Unknown(format!("DRAW names instance {inst}, which is not open")));
        };
        let Some(idx) = tree.by_abi(ctrl) else {
            return Err(CmdError::Unknown(format!("DRAW names control {ctrl}, which the form does not have")));
        };
        let (o, l) = (offset as usize, len as usize);
        let list = self.gfx.as_ref().and_then(|g| g.get(o..o.checked_add(l)?));
        let Some(list) = list else {
            return Err(CmdError::Bad(format!("DRAW names {len} bytes at {offset} of the graphics region, which this flush did not bring")));
        };
        let list = list.to_vec();
        self.stats.draws += 1;
        self.trees.get_mut(&inst).expect("checked").draw(idx, list);
        Ok(())
    }

    /// `query(len)`: apply the commands, evaluate the final query, return its answer text as bytes.
    pub fn query(&mut self, bytes: &[u8]) -> Result<Vec<u8>, i32> {
        self.stats.queries += 1;
        self.stats.bytes_in += bytes.len() as u64;
        if self.stall.is_some() {
            self.held.push_back(Held { bytes: bytes.to_vec(), want_query: true, gfx: self.gfx.take() });
            self.query_waiting = true;
            return Err(err::BAD_ARGUMENT);
        }
        let answer = self.apply_batch(bytes, true);
        self.gfx = None;
        if self.stall.is_some() {
            self.query_waiting = true;
            return Err(err::BAD_ARGUMENT);
        }
        self.shape_answer(answer)
    }

    /// The answer of a query as the bytes the module reads, or the code of the error.
    fn shape_answer(&mut self, answer: Option<Result<String, i32>>) -> Result<Vec<u8>, i32> {
        match answer {
            Some(Ok(text)) => {
                if text.len() > self.layout.answer_size as usize {
                    self.last_error = err::PAYLOAD_TOO_LARGE;
                    return Err(err::PAYLOAD_TOO_LARGE);
                }
                self.stats.bytes_out += text.len() as u64;
                Ok(text.into_bytes())
            }
            // "On its way" (ABI A24) is not an error: the module suspends and asks again. The page's glue answers
            // the module with `last_error()` whenever the player's `query` has no bytes (hostpage.rs), so the code
            // is kept there: left at its old value the module read an empty answer and ran its statement at once
            // (found by the first real-browser run of AC5, WASM-011 T25).
            Some(Err(code)) if code == err::SUSPENDED_QUERY => {
                self.last_error = code;
                Err(code)
            }
            Some(Err(code)) => {
                self.last_error = code;
                Err(code)
            }
            None => {
                self.last_error = err::BAD_ARGUMENT;
                Err(err::BAD_ARGUMENT)
            }
        }
    }

    /// Whether the last `query` was parked (its call is running in a worker): its answer comes from [`Host::take_final_answer`].
    pub fn query_waiting(&self) -> bool {
        self.query_waiting
    }

    /// The answer of the parked query, once it exists.
    pub fn take_final_answer(&mut self) -> Option<Result<Vec<u8>, i32>> {
        let a = self.final_answer.take();
        if a.is_some() {
            self.query_waiting = false;
        }
        a
    }

    /// The call that went to a worker is answered: finish it as the in-place call would have, run the rest of its batch and the
    /// batches that waited, in order (WASM-018 T30). A later call may go away too, and the order holds.
    pub fn finish_deferred(&mut self, answer: GfxAnswer) {
        let Some(st) = self.stall.take() else { return };
        let text = match answer {
            GfxAnswer::Answer(a) => {
                if self.trees.get(&st.inst).is_some_and(|t| !t.get(st.idx, "LastError").is_empty()) {
                    let _ = self.trees.get_mut(&st.inst).map(|t| t.set(st.idx, "LastError", ""));
                }
                a
            }
            GfxAnswer::Refused(why) => {
                if let Some(t) = self.trees.get_mut(&st.inst) {
                    let _ = t.set(st.idx, "LastError", &format!("{} refused: {why}", st.name));
                }
                String::new()
            }
            GfxAnswer::NotLoaded | GfxAnswer::Deferred => String::new(),
        };
        if st.is_query {
            self.final_answer = Some(self.shape_answer(Some(Ok(text))));
        } else {
            self.gfx = st.gfx;
            let r = self.apply_batch(&st.rest, st.want_query);
            self.gfx = None;
            if self.stall.is_some() {
                return;
            }
            if st.want_query {
                self.final_answer = Some(self.shape_answer(r));
            }
        }
        while self.stall.is_none() {
            let Some(h) = self.held.pop_front() else { break };
            self.gfx = h.gfx;
            let r = self.apply_batch(&h.bytes, h.want_query);
            self.gfx = None;
            if self.stall.is_some() {
                return;
            }
            if h.want_query {
                self.final_answer = Some(self.shape_answer(r));
            }
        }
    }

    /// `remote(len)`: register the request and give the module its id.
    pub fn remote(&mut self, frame: &[u8]) -> Result<u32, i32> {
        self.stats.remotes += 1;
        if frame.len() > self.layout.frame_size as usize {
            return Err(err::PAYLOAD_TOO_LARGE);
        }
        let id = self.next_id;
        self.next_id += 1;
        self.outbox.push(Outbound::Request { id, frame: frame.to_vec() });
        // A call made while a Timer's `onTick` handler runs (or runs on, after an answer) is an automatic refresh.
        if self.inflight.as_ref().and_then(|f| f.event_desc.as_ref()).is_some_and(|(_, ev)| is_timer_tick(ev)) {
            self.automatic_requests.insert(id);
        }
        if let Some(f) = &mut self.inflight {
            f.wait = Some(Wait::Remote { id, answer: None });
        }
        Ok(id)
    }

    /// Was request `id` made by a Timer's `onTick` handler, an automatic refresh the loading effect ignores (2.0.413)? Asked
    /// once, when the request goes to the transport: the answer is true at most one time for an id.
    pub fn take_automatic(&mut self, id: u32) -> bool {
        self.automatic_requests.remove(&id)
    }

    /// `abort(len)`: the batch holds an ERROR command. Report it; the module then traps.
    pub fn abort(&mut self, bytes: &[u8]) {
        self.stats.aborts += 1;
        self.aborted = true;
        self.apply_batch(bytes, false);
        // Pieces of an argument whose command never came (ABI A37) belong to no later command.
        self.parts.clear();
    }

    // ── applying commands ───────────────────────────────────────────────────

    /// Returns the answer of the final query, when `want_query`.
    fn apply_batch(&mut self, bytes: &[u8], want_query: bool) -> Option<Result<String, i32>> {
        let mut answer: Option<Result<String, i32>> = None;
        let mut reader = BatchReader::new(bytes);
        while let Some(item) = reader.next() {
            // On the desktop nothing after a handler's failure is applied: the interpreter's handler never ran it.
            if self.unhandled.is_some() {
                self.parts.clear();
                break;
            }
            let cmd = match item {
                Ok(c) => c,
                Err(e) => {
                    self.report_decode(e);
                    if want_query {
                        return Some(Err(err::BAD_ARGUMENT));
                    }
                    return None;
                }
            };
            // ABI A37: a piece of a long argument waits for the next command with a path, which gets the whole text.
            if let Command::Part { seg, arg, text } = cmd {
                self.parts.add(seg, arg, text);
                continue;
            }
            let mut whole = Vec::new();
            let cmd = match self.parts.join(cmd, &mut whole) {
                Ok(c) => c,
                Err(m) => {
                    self.report_cmd_error(CmdError::Bad(m));
                    continue;
                }
            };
            // ABI A40: a path on a window handle is a path on that window's form.
            let cmd = self.window_handle_path(cmd);
            self.stats.commands += 1;
            let is_q = matches!(&cmd, Command::Get(_) | Command::CallR(_) | Command::Count(_) | Command::GetWait(_) | Command::CallRWait(_) | Command::GetWaitSoft(_) | Command::CallRWaitSoft(_));
            match cmd {
                Command::Set { path, value } => {
                    self.stats.sets += 1;
                    if let Err(e) = self.cmd_set(&path, value) {
                        self.report_cmd_error(e);
                    }
                }
                Command::Call { path } => {
                    self.stats.calls += 1;
                    if let Err(e) = self.cmd_call(&path).map(|_| ()) {
                        self.report_cmd_error(e);
                    }
                }
                Command::SetNamed { inst, ctrl, name, value } => {
                    self.stats.sets += 1;
                    if let Err(e) = self.cmd_set_named(inst, ctrl, name, value) {
                        self.report_cmd_error(e);
                    }
                }
                Command::Raise { inst, ctrl, event, arg } => {
                    if let Err(e) = self.cmd_raise(inst, ctrl, event, arg) {
                        self.report_cmd_error(e);
                    }
                }
                // ABI A23: the list is in the graphics region, which the page read for this flush; the canvas part
                // draws it, in order with the control's other commands.
                Command::Draw { inst, ctrl, offset, len } => {
                    if let Err(e) = self.cmd_draw(inst, ctrl, offset, len) {
                        self.report_cmd_error(e);
                    }
                }
                Command::Display(t) => self.effects.push(Effect::Display(t.to_owned())),
                // Kept above, before the command they belong to.
                Command::Part { .. } => {}
                Command::Log { level, text } => {
                    if level <= self.opts.debug_level {
                        self.effects.push(Effect::Log { level, text: text.to_owned() });
                    }
                }
                Command::Error { code, message, unit, line, form, event } => {
                    // The handler the player started or resumed is the one that stopped: the module's event
                    // number is the last event it was given, which is not `onLoad` during a start-up nor the
                    // event of a task resumed after another one ran.
                    let (form_name, ev) = match self.inflight.as_ref().and_then(|f| f.event_desc.clone()) {
                        Some((f, e)) => (Some(f), Some(e)),
                        None => (self.manifest.forms.get(form as usize).map(|f| f.name.clone()), self.manifest.events.get(event as usize).cloned()),
                    };
                    // ABI amendment A4: below 1000 the code is the magnitude of a §9 code.
                    let (c, m) = if code < 1000 {
                        (-(code as i32), if message.is_empty() { err::name(-(code as i32)).to_owned() } else { message.to_owned() })
                    } else {
                        (code as i32, message.to_owned())
                    };
                    self.report(RunError { code: c, message: m, form: form_name, event: ev, unit, line });
                }
                q @ (Command::Get(_) | Command::CallR(_) | Command::Count(_) | Command::GetWait(_) | Command::CallRWait(_) | Command::GetWaitSoft(_) | Command::CallRWaitSoft(_)) => {
                    if want_query {
                        answer = Some(self.eval_query(&q));
                    } else {
                        self.report(RunError {
                            code: err::BAD_ARGUMENT,
                            message: "a query was flushed instead of being asked with `query`".into(),
                            form: None,
                            event: None,
                            unit: 0,
                            line: 0,
                        });
                    }
                }
            }
            // A call went to a worker: the rest of this batch waits for its answer (WASM-018 T30).
            if let Some((inst, idx, name)) = self.pending_call.take() {
                let rest = bytes[reader.position()..].to_vec();
                self.stall = Some(Stall { inst, idx, name, is_query: is_q, rest, want_query, gfx: self.gfx.take() });
                return Some(Err(err::BAD_ARGUMENT));
            }
        }
        if want_query && answer.is_none() {
            return Some(Err(err::BAD_ARGUMENT));
        }
        answer
    }

    fn report_decode(&mut self, e: DecodeError) {
        self.report(RunError { code: err::BAD_ARGUMENT, message: format!("the module sent a malformed batch: {e}"), form: None, event: None, unit: 0, line: 0 });
    }

    fn report_cmd_error(&mut self, e: CmdError) {
        let (code, message) = match e {
            CmdError::Unknown(m) => (err::UNKNOWN_TARGET, m),
            CmdError::Refused(m) => (err::HOST_REFUSED, m),
            CmdError::Bad(m) => (err::BAD_ARGUMENT, m),
            CmdError::Deferred => return,
        };
        let form = self.inflight.as_ref().and_then(|f| f.event_desc.clone());
        self.report(RunError { code, message, form: form.as_ref().map(|d| d.0.clone()), event: form.map(|d| d.1), unit: 0, line: 0 });
    }

    fn name_of(&self, id: u32) -> Result<String, CmdError> {
        self.manifest.names.get(id as usize).cloned().ok_or_else(|| CmdError::Unknown(format!("name id {id} is not in the manifest's names table")))
    }

    /// Find the tree a path's `inst` names, creating it when an open of that form is in flight.
    fn ensure_tree(&mut self, inst: u32) -> Result<(), CmdError> {
        if self.trees.contains_key(&inst) {
            return Ok(());
        }
        if let Some((form, opener, _, _, params)) = self.inflight.as_ref().and_then(|f| f.opening.clone()) {
            return self.create_tree(inst, form, opener, params).map_err(CmdError::Unknown);
        }
        Err(CmdError::Unknown(format!("instance {inst} does not exist")))
    }

    fn resolve(&mut self, path: &Path<'_>) -> Result<Target, CmdError> {
        match path.ctrl {
            ctrl::APP => Ok(Target::App),
            ctrl::SUPER => {
                self.ensure_tree(path.inst)?;
                if self.trees[&path.inst].opener.is_none() {
                    if let Some(r) = &self.remote_opener {
                        if r.closed {
                            return Err(CmdError::Refused("the window that opened this one has been closed".into()));
                        }
                        return Ok(Target::Remote);
                    }
                }
                // On the desktop the failure is the interpreter's, in its words: they are the critical notice's.
                let desktop = self.opts.desktop;
                let opener = self.trees[&path.inst].opener.ok_or_else(|| {
                    CmdError::Refused(if desktop { exceptions::SUPER_IS_NULL } else { "`super::` was used in a form that nothing opened (it is the first form)" }.into())
                })?;
                if !self.trees.contains_key(&opener) {
                    return Err(CmdError::Refused(if desktop { exceptions::SUPER_IS_NULL } else { "the form that opened this one has been closed" }.into()));
                }
                Ok(Target::Ctl { inst: opener, idx: 0 })
            }
            // A40: a handle whose window is open was made a path on that window (`window_handle_path`).
            ctrl::HANDLE => {
                let name = path.segs.first().and_then(|s| self.manifest.names.get(s.name as usize)).map_or("", String::as_str);
                Err(CmdError::Refused(exceptions::window_handle_is_null(name)))
            }
            c => {
                self.ensure_tree(path.inst)?;
                let t = &self.trees[&path.inst];
                if let Some(idx) = t.by_abi(c) {
                    return Ok(Target::Ctl { inst: path.inst, idx });
                }
                // A layer's ids follow the form's controls (A9).
                let layer = t.layer_by_abi(c).ok_or_else(|| CmdError::Unknown(format!("control id {c} is not in form `{}`", t.form_name)))?;
                Ok(Target::Layer { inst: path.inst, layer })
            }
        }
    }

    fn cmd_set(&mut self, path: &Path<'_>, value: &str) -> Result<(), CmdError> {
        let target = self.resolve(path)?;
        let [seg] = path.segs.as_slice() else {
            return Err(CmdError::Bad(format!("a SET path of {} segments is not supported (one property per SET)", path.segs.len())));
        };
        let name = self.name_of(seg.name)?;
        match target {
            Target::App => {
                if !seg.args.is_empty() {
                    return Err(CmdError::Bad("the application object has no indexed properties".into()));
                }
                self.app_set(&name, value);
                Ok(())
            }
            Target::Remote => {
                if !seg.args.is_empty() {
                    return Err(CmdError::Bad("a property of the opener form takes no subscript in a SET".into()));
                }
                if let Some(r) = &mut self.remote_opener {
                    r.props.insert(name.to_ascii_lowercase(), value.to_owned());
                }
                self.effects.push(Effect::SuperSet { prop: name, value: value.to_owned() });
                Ok(())
            }
            Target::Ctl { inst, idx } => {
                let ev;
                {
                    let tree = self.trees.get_mut(&inst).unwrap();
                    if seg.args.is_empty() {
                        ev = tree.set(idx, &name, value);
                    } else if seg.args.len() == 1 {
                        // `LST::Items(3) = x`: replace the nth line of a newline-separated property.
                        let Some(n) = crate::value::index1(seg.args[0]) else {
                            return Err(CmdError::Bad(format!("`{name}(…)`: an index is a whole number counting from 1")));
                        };
                        let cur = tree.get(idx, &name);
                        let mut lines: Vec<String> = cur.lines().map(str::to_owned).collect();
                        while lines.len() <= n {
                            lines.push(String::new());
                        }
                        lines[n] = value.to_owned();
                        ev = tree.set(idx, &name, &lines.join("\n"));
                    } else {
                        return Err(CmdError::Bad(format!("`{name}` takes at most one subscript in a SET")));
                    }
                }
                self.enqueue_requests(inst, ev);
                if idx == 0 && seg.args.is_empty() {
                    self.note_form_write(path.inst, inst, &name, value);
                }
                if seg.args.is_empty() {
                    self.viewer_member_written(inst, idx, &name);
                }
                Ok(())
            }
            Target::Layer { inst, layer } => {
                if !seg.args.is_empty() {
                    return Err(CmdError::Bad(format!("a layer's `{name}` takes no subscript")));
                }
                self.trees.get_mut(&inst).unwrap().layer_set(layer, &name, value).map_err(layer_error)
            }
        }
    }

    /// `SET_NAMED` (ABI A14): a control's property named by text — the module's
    /// `COBOL::"SET-PROPERTY"` with the property in a data item (WASM-005 T14).
    fn cmd_set_named(&mut self, inst: u32, ctrl: u32, name: &str, value: &str) -> Result<(), CmdError> {
        if name.trim().is_empty() {
            return Ok(());
        }
        let path = Path { inst, ctrl, segs: Vec::new() };
        match self.resolve(&path)? {
            Target::Ctl { inst, idx } => {
                let ev = self.trees.get_mut(&inst).unwrap().set(idx, name.trim(), value);
                self.enqueue_requests(inst, ev);
                Ok(())
            }
            Target::App => {
                self.app_set(name.trim(), value);
                Ok(())
            }
            Target::Remote => {
                if let Some(r) = &mut self.remote_opener {
                    r.props.insert(name.trim().to_ascii_lowercase(), value.to_owned());
                }
                self.effects.push(Effect::SuperSet { prop: name.trim().to_owned(), value: value.to_owned() });
                Ok(())
            }
            Target::Layer { inst, layer } => self.trees.get_mut(&inst).unwrap().layer_set(layer, name.trim(), value).map_err(layer_error),
        }
    }

    /// `RAISE` (ABI A14): queue an event of a control as the control would raise
    /// it — after the running task, in order, and only when a handler is bound
    /// (`COBOL::"RAISE-EVENT"`; WASM-005 T14 raises the events the backend's
    /// control raised).
    fn cmd_raise(&mut self, inst: u32, ctrl: u32, event: &str, arg: &str) -> Result<(), CmdError> {
        let path = Path { inst, ctrl, segs: Vec::new() };
        let (inst, idx) = match self.resolve(&path)? {
            Target::Ctl { inst, idx } => (inst, idx),
            _ => return Err(CmdError::Bad("RAISE names a control of the form".into())),
        };
        let args = if arg.is_empty() { Vec::new() } else { vec![arg.to_owned()] };
        self.dom_event(inst, idx, event.trim(), args);
        Ok(())
    }

    /// Call a method of a control from outside the program (the host page, the tests): the same call
    /// the program's `CALL` command makes, with the same events and the same answers.
    pub fn invoke(&mut self, inst: u32, control: &str, method: &str, args: &[&str]) -> Result<Option<String>, String> {
        let Some(idx) = self.trees.get(&inst).and_then(|t| t.by_name(control)) else {
            return Err(format!("no control `{control}` in instance {inst}"));
        };
        if crate::kinds::is_authentication(&self.trees[&inst].ctls[idx]) {
            return self.auth_method(inst, idx, method, args).map_err(|e| match e {
                CmdError::Unknown(m) | CmdError::Refused(m) | CmdError::Bad(m) => m,
                CmdError::Deferred => String::new(),
            });
        }
        // A grid the backend serves: its binding methods are the host's (WASM-005 T16).
        if self.grids.contains_key(&(inst, idx)) {
            if let Some(r) = self.grid_method(inst, idx, method) {
                return r.map_err(|e| match e {
                    CmdError::Unknown(m) | CmdError::Refused(m) | CmdError::Bad(m) => m,
                CmdError::Deferred => String::new(),
                });
            }
        }
        if let Some(r) = self.gfx_sync_call(inst, idx, method, args) {
            return r.map_err(|e| match e {
                CmdError::Unknown(m) | CmdError::Refused(m) | CmdError::Bad(m) => m,
                CmdError::Deferred => String::new(),
            });
        }
        let r = self.control_method(inst, idx, method, args);
        match r {
            Ok(o) => {
                self.enqueue_requests(inst, o.events);
                Ok(o.value)
            }
            Err(e) => Err(e.to_string()),
        }
    }

    /// A read-back of a Canvas2D is answered by the Canvas part, with the picture it holds (WASM-018 T25); `None`
    /// when the call is not one, or when no page asked to answer them.
    fn gfx_sync_call(&mut self, inst: u32, idx: usize, name: &str, args: &[&str]) -> Option<Result<Option<String>, CmdError>> {
        if !methods::is_gfx_sync_call(&self.trees[&inst].ctls[idx], name) {
            return None;
        }
        let read = self.gfx_sync.clone()?;
        let texts: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let tree = &self.trees[&inst];
        let kind = crate::kinds::player_kind(&tree.ctls[idx]).map(|k| k.name()).unwrap_or("Canvas2D");
        let size = (tree.get(idx, "Width").trim().parse::<f64>().unwrap_or(300.0), tree.get(idx, "Height").trim().parse::<f64>().unwrap_or(150.0));
        let part = self.graphics_part(tree.form_idx).unwrap_or("canvas");
        let queued = self.trees.get_mut(&inst).map(|t| t.drain_canvas_commands()).unwrap_or_default();
        Some(match read(inst, idx, part, kind, size, name, &texts, queued) {
            // The interpreter's rule (cobolt-runtime `graphics_method`): an answer clears `LastError`; a refusal leaves the
            // objects as they were, writes the reason there and answers nothing, so a program reads it like on the desktop.
            GfxAnswer::Answer(a) => {
                if !self.trees[&inst].get(idx, "LastError").is_empty() {
                    let _ = self.trees.get_mut(&inst).expect("checked").set(idx, "LastError", "");
                }
                Ok(Some(a))
            }
            GfxAnswer::Refused(why) => {
                let _ = self.trees.get_mut(&inst).expect("checked").set(idx, "LastError", &format!("{name} refused: {why}"));
                Ok(Some(String::new()))
            }
            GfxAnswer::Deferred => {
                self.pending_call = Some((inst, idx, name.to_owned()));
                Err(CmdError::Deferred)
            }
            GfxAnswer::NotLoaded => Err(CmdError::Refused(format!("{name} needs the graphics part of the player, which is not available (it loads when the form opens)"))),
        })
    }

    fn cmd_call(&mut self, path: &Path<'_>) -> Result<Option<String>, CmdError> {
        let target = self.resolve(path)?;
        let Some(seg) = path.last() else {
            return Err(CmdError::Bad("a CALL needs a method name".into()));
        };
        let name = self.name_of(seg.name)?;
        let args: Vec<&str> = seg.args.clone();
        match target {
            Target::App => self.verb(path.inst, ctrl::APP, &name, &args),
            Target::Remote => {
                // The opener runs it in its own window; what it answers is not waited for (see `RemoteOpener`).
                self.effects.push(Effect::SuperCall { name, args: args.iter().map(|a| (*a).to_owned()).collect() });
                Ok(None)
            }
            Target::Ctl { inst, idx } => {
                let r = self.call_ctl(inst, idx, &name, &args);
                if idx == 0 && r.is_ok() && name.trim().eq_ignore_ascii_case("SetProperty") {
                    self.note_form_write(path.inst, inst, args.first().copied().unwrap_or(""), args.get(1).copied().unwrap_or(""));
                }
                r
            }
            Target::Layer { inst, layer } => Err(CmdError::Unknown(format!("layer `{}` has no method `{name}`", self.trees[&inst].layers[layer].name))),
        }
    }

    /// A method of a control, as [`methods::call`] runs it — except a SideMenu's, which need the menu. `ActivateItem`
    /// (spec 049): the interpreter answers it from the designed rows and the program's own, `0` for an empty or unknown
    /// id, else `1` and the shell does what a click on that row does. Here the answer comes from the same rows, and the
    /// click is a command for the page, which holds the menu and the ContentPane (the page leaves a disabled row alone,
    /// as the shell does). The row methods (spec 066) are [`cobolt_forms::menu::runtime::row_method`], as in the
    /// interpreter.
    fn control_method(&mut self, inst: u32, idx: usize, name: &str, args: &[&str]) -> Result<methods::Outcome, MethodError> {
        use cobolt_forms::menu::runtime as rt;
        let menus = &self.menus;
        let tree = self.trees.get_mut(&inst).expect("the instance is open");
        if matches!(tree.ctls[idx].control_type(), Some(ControlType::SideMenu)) {
            let m = name.trim().to_ascii_uppercase();
            let designed = menus.get(&tree.form_name, &tree.ctl(idx).name).map(|d| d.menu.as_slice()).unwrap_or(&[]);
            let mut rows = rt::parse_rows(&tree.get(idx, rt::RUNTIME_ROWS_PROP));
            let answer = |v: &str| Ok(methods::Outcome { value: Some(v.into()), events: Vec::new() });
            if m == "ACTIVATEITEM" {
                let id = args.first().map(|s| s.trim()).unwrap_or("");
                if id.is_empty() || !rt::has_item(designed, &rows, id) {
                    return answer("0");
                }
                if tree.desktop {
                    // The desktop's shell watches a request, a new one for each activation, as the
                    // interpreter writes it (spec 049).
                    tree.menu_activations += 1;
                    let token = format!("{id}#{}", tree.menu_activations);
                    let _ = tree.set(idx, rt::ACTIVATE_ITEM_PROP, &token);
                } else {
                    tree.command(idx, "activate-item", vec![id.to_owned()]);
                }
                return answer("1");
            }
            // The rail itself, as the interpreter folds and opens it (049 R44): `Collapsed`, not a
            // Panel's `Expanded`.
            if m == "COLLAPSE" || m == "OPEN" {
                let _ = tree.set(idx, "Collapsed", if m == "COLLAPSE" { "1" } else { "0" });
                return answer("1");
            }
            // The rows the program adds and edits (spec 066): the one function every host calls, the
            // interpreter's own dispatch, so a program gets the same rows and the same answers on every
            // surface. Its arguments are trimmed, as the interpreter trims them; a change hands back the
            // events of the write, so the browser draws the new rows (2.0.611).
            let arg = |i: usize| args.get(i).map(|s| s.trim().to_owned()).unwrap_or_default();
            if let Some(row) = rt::row_method(designed, &mut rows, &m, &arg) {
                let events = if row.changed { tree.set(idx, rt::RUNTIME_ROWS_PROP, &rt::rows_json(&rows)) } else { Vec::new() };
                return Ok(methods::Outcome { value: Some(row.value), events });
            }
        }
        methods::call(tree, idx, name, args)
    }

    /// Call a method of control `idx` of instance `inst` (the form itself when `idx` is 0).
    fn call_ctl(&mut self, inst: u32, idx: usize, name: &str, args: &[&str]) -> Result<Option<String>, CmdError> {
        // Window-level verbs live on the form itself (ctrl 0) and on `super`.
        if idx == 0 {
            if let Some(r) = self.form_verb(inst, name, args)? {
                return Ok(r);
            }
        }
        // Authentication is the host's: it holds the session (WASM-009).
        if crate::kinds::is_authentication(&self.trees[&inst].ctls[idx]) {
            return self.auth_method(inst, idx, name, args);
        }
        // A grid the backend serves: its binding methods are the host's (WASM-005 T16).
        if self.grids.contains_key(&(inst, idx)) {
            if let Some(r) = self.grid_method(inst, idx, name) {
                return r;
            }
        }
        if let Some(r) = self.gfx_sync_call(inst, idx, name, args) {
            return r;
        }
        // A KnowledgeBase's methods are the runner's, on the desktop (T47b): routed by class first, as
        // `Search`, `Refresh` and `Cancel` mean something else on other controls.
        if let Some(r) = self.kb_call(inst, idx, name, args) {
            return r;
        }
        // An AgentObject's `Ask`, its tools and `Cancel` are the runner's, on the desktop (T47c).
        if let Some(r) = self.agent_call(inst, idx, name, args) {
            return r;
        }
        // An AWS control's operations are the runner's (T48).
        if let Some(r) = self.aws_call(inst, idx, name, args) {
            return r;
        }
        // A SqlDatabase's statements are the runner's, on the desktop (T41c).
        if let Some(r) = self.sql_call(inst, idx, name, args) {
            return r;
        }
        // An IndexedFile's PartiQL members are the runner's, on the desktop (T48).
        if let Some(r) = self.partiql_call(inst, idx, name, args) {
            return r;
        }
        // A RestClient's requests are the runner's, on the desktop (T42b).
        if let Some(r) = self.rest_call(inst, idx, name, args) {
            return r;
        }
        // A FileDropZone's `CommitFiles()` copies files: the runner's, on the desktop (T39c).
        if let Some(r) = self.drop_zone_call(inst, idx, name) {
            return r;
        }
        // A Viewer's documents, conversation, saves and hand-offs are the runner's, on the desktop (T50).
        if let Some(r) = self.viewer_call(inst, idx, name, args) {
            return r;
        }
        let r = self.control_method(inst, idx, name, args);
        match r {
            Ok(o) => {
                self.enqueue_requests(inst, o.events);
                self.viewer_set_property(inst, idx, name, args);
                Ok(o.value)
            }
            Err(MethodError::Unsupported(m)) => Err(CmdError::Unknown(m)),
            Err(MethodError::Refused(m)) => Err(CmdError::Refused(m)),
        }
    }

    /// `CommitFiles()` on a FileDropZone of a desktop program (T39c): the runner copies the staged files,
    /// and the answers are written as the interpreter writes them, in its order: the review list's
    /// `Items` and `CheckedItems`, then the zone's `DroppedFiles` and `CommitSummary`, which is also the
    /// method's answer. A zone naming a list the form does not hold reads and writes what was last
    /// written to that name, as the interpreter does ([`Host::ui_set_absent`]): the rows a drop staged
    /// there count as ticked, and after a commit only the committed ones are. `None` for any other call,
    /// and in a page.
    fn drop_zone_call(&mut self, inst: u32, idx: usize, name: &str) -> Option<Result<Option<String>, CmdError>> {
        if !name.trim().eq_ignore_ascii_case("CommitFiles") {
            return None;
        }
        if !matches!(self.trees.get(&inst)?.ctls[idx].control_type(), Some(ControlType::FileDropZone)) {
            return None;
        }
        self.drop_zones.as_ref()?;
        let tree = self.trees.get(&inst)?;
        let list = tree.get(idx, "FileListControl").trim().to_owned();
        let list_idx = if list.is_empty() { None } else { tree.by_name(&list) };
        let ticked = match list_idx {
            Some(l) => Some(tree.get(l, "CheckedItems")),
            None => (!list.is_empty()).then(|| self.absent_get(inst, &list, "CheckedItems")),
        };
        let (staged, destination) = (tree.get(idx, "StagedFiles"), tree.get(idx, "DestinationFolder"));
        let done = self.drop_zones.as_mut()?.commit(&staged, ticked.as_deref(), &destination);
        if let (Some((items, checked)), None) = (&done.list, list_idx) {
            for (prop, value) in [("Items", items), ("CheckedItems", checked)] {
                self.ui_set_absent(inst, &list, prop, value);
                self.absent_out.push((inst, list.clone(), prop.to_owned(), value.clone()));
            }
        }
        let tree = self.trees.get_mut(&inst)?;
        let mut events = Vec::new();
        if let (Some((items, checked)), Some(l)) = (done.list, list_idx) {
            events.extend(tree.set(l, "Items", &items));
            events.extend(tree.set(l, "CheckedItems", &checked));
        }
        events.extend(tree.set(idx, "DroppedFiles", &done.dropped));
        events.extend(tree.set(idx, "CommitSummary", &done.summary));
        self.enqueue_requests(inst, events);
        Some(Ok(Some(done.summary)))
    }

    // ── `super::` across windows (WASM-011 R11) ─────────────────────────────

    /// This window was opened by another: from now on `super::` in its first form is that form.
    pub fn attach_remote_opener(&mut self) {
        self.remote_opener = Some(RemoteOpener::default());
    }

    /// The opener's properties, as it last sent them.
    pub fn remote_opener_state(&mut self, props: BTreeMap<String, String>) {
        if let Some(r) = &mut self.remote_opener {
            r.props = props.into_iter().map(|(k, v)| (k.to_ascii_lowercase(), v)).collect();
            r.closed = false;
        }
    }

    /// The opener says it answers requests by id (ABI A24): from now on a waiting `super::` read is sent to it.
    pub fn remote_opener_waits(&mut self, waits: bool) {
        if let Some(r) = &mut self.remote_opener {
            r.waits = waits;
        }
    }

    /// The opener's window closed, or never answered: what the module waits for from it fails, and the
    /// task is let go to see the error.
    pub fn remote_opener_closed(&mut self) {
        let mut settled = Vec::new();
        if let Some(r) = &mut self.remote_opener {
            r.closed = true;
            for (id, q) in r.reqs.iter_mut() {
                if q.state == SuperState::Pending {
                    q.state = SuperState::Answered(Err("the window that opened this one is closed".into()));
                    settled.push(*id);
                }
            }
        }
        for id in settled {
            self.super_settled(id);
        }
    }

    /// The opener answered request `id` (or said why it cannot). `false` when nothing waits for it.
    pub fn super_reply(&mut self, id: u32, answer: Result<String, String>) -> bool {
        let Some(q) = self.remote_opener.as_mut().and_then(|r| r.reqs.get_mut(&id)) else { return false };
        if q.state != SuperState::Pending {
            return false;
        }
        q.state = SuperState::Answered(answer);
        self.super_settled(id);
        true
    }

    /// Request `id` has been waiting for the longest the application allows: it fails.
    pub fn super_timeout(&mut self, id: u32) -> bool {
        self.super_reply(id, Err("the window that opened this one did not answer in time".into()))
    }

    /// Request `id` is settled: the task that waits for it, if it waits for nothing else, may go on.
    fn super_settled(&mut self, id: u32) {
        let settle = |w: &mut Wait| {
            if let Wait::Super { ids, done } = w {
                ids.retain(|i| *i != id);
                if ids.is_empty() {
                    *done = true;
                }
            }
        };
        for t in self.tasks.values_mut() {
            if let TaskState::Suspended(w) = &mut t.state {
                settle(w);
            }
        }
        if let Some(w) = self.inflight.as_mut().and_then(|f| f.wait.as_mut()) {
            settle(w);
        }
    }

    /// The run in flight is to suspend until request `id` is answered.
    fn wait_on_super(&mut self, id: u32) {
        let Some(f) = self.inflight.as_mut() else { return };
        match &mut f.wait {
            Some(Wait::Super { ids, done }) => {
                if !ids.contains(&id) {
                    ids.push(id);
                }
                *done = false;
            }
            w => *w = Some(Wait::Super { ids: vec![id], done: false }),
        }
    }

    /// A read the module can wait for (`GET_WAIT` / `CALLR_WAIT`, ABI A24). In a window another window opened,
    /// whose opener answers by id, the answer is that window's: the first ask sends the request and answers
    /// "on its way" (`SUSPENDED_QUERY`), the module suspends, and when the request is settled the same ask is
    /// answered from it. Everything else is answered at once, as the plain `GET` / `CALLR` is — a window with
    /// no opener window, an opener that is gone (the plain read says so), an older opener (the replica).
    fn eval_wait_query(&mut self, q: &Command<'_>) -> Result<String, i32> {
        let (path, call) = match q {
            Command::GetWait(p) => (p, false),
            Command::CallRWait(p) => (p, true),
            _ => return Err(err::BAD_ARGUMENT),
        };
        let remote = path.ctrl == ctrl::SUPER && self.remote_opener.as_ref().is_some_and(|r| r.waits && !r.closed);
        let single = path.segs.len() == 1;
        if !(remote && single) {
            return self.eval_query(&if call { Command::CallR(path.clone()) } else { Command::Get(path.clone()) });
        }
        let seg = &path.segs[0];
        let name = match self.name_of(seg.name) {
            Ok(n) => n,
            Err(e) => return Err(self.query_error(e)),
        };
        let args: Vec<String> = seg.args.iter().map(|a| (*a).to_owned()).collect();
        // A property is asked whole (a subscript picks a line of the answer here); a method with its arguments.
        let key = if call { format!("c|{}|{}", name.to_ascii_lowercase(), args.join("\u{1}")) } else { format!("g|{}", name.to_ascii_lowercase()) };
        let inst = path.inst;
        let found = self.remote_opener.as_ref().and_then(|r| r.reqs.iter().find(|(_, q)| q.inst == inst && q.key == key).map(|(id, q)| (*id, q.state.clone())));
        match found {
            Some((id, SuperState::Answered(res) | SuperState::Served(res))) => {
                if let Some(q) = self.remote_opener.as_mut().and_then(|r| r.reqs.get_mut(&id)) {
                    q.state = SuperState::Served(res.clone());
                }
                match res {
                    Ok(text) if call => Ok(text),
                    Ok(text) => Ok(match seg.args.first() {
                        None => text,
                        Some(a) => crate::value::index1(a).and_then(|n| text.lines().nth(n).map(str::to_owned)).unwrap_or_default(),
                    }),
                    Err(m) => Err(self.query_error(CmdError::Refused(m))),
                }
            }
            Some((id, SuperState::Pending)) => {
                self.wait_on_super(id);
                Err(err::SUSPENDED_QUERY)
            }
            None => {
                let r = self.remote_opener.as_mut().expect("checked above");
                r.next_req += 1;
                let id = r.next_req;
                r.reqs.insert(id, SuperReq { inst, key, state: SuperState::Pending });
                self.effects.push(if call { Effect::SuperCallR { id, name, args } } else { Effect::SuperGet { id, prop: name } });
                self.wait_on_super(id);
                Err(err::SUSPENDED_QUERY)
            }
        }
    }

    /// The window this one opened reads `prop` of instance `inst` (its waiting `super::Prop`): the form's own.
    pub fn apply_super_get(&mut self, inst: u32, prop: &str) -> Result<String, String> {
        let tree = self.trees.get(&inst).ok_or_else(|| format!("instance {inst} is closed"))?;
        if let Some(v) = self.form_get(inst, prop) {
            return Ok(v);
        }
        Ok(tree.get(0, prop))
    }

    /// The window this one opened calls `name` of instance `inst` and wants the answer (its waiting `super::Method(…)`).
    pub fn apply_super_call_result(&mut self, inst: u32, name: &str, args: &[&str]) -> Result<String, String> {
        if !self.trees.contains_key(&inst) {
            return Err(format!("instance {inst} is closed"));
        }
        self.call_ctl(inst, 0, name, args).map(Option::unwrap_or_default).map_err(|e| match e {
            CmdError::Unknown(m) | CmdError::Refused(m) | CmdError::Bad(m) => m,
            CmdError::Deferred => String::new(),
        })
    }

    /// The form properties instance `inst` publishes to the window it opened (its own, by name).
    pub fn form_props(&self, inst: u32) -> Option<BTreeMap<String, String>> {
        let tree = self.trees.get(&inst)?;
        Some(tree.ctls.first()?.props.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
    }

    /// The window this one opened asks for `prop` of instance `inst` to be set (its `SET super::Prop`).
    pub fn apply_super_set(&mut self, inst: u32, prop: &str, value: &str) -> Result<(), String> {
        let tree = self.trees.get_mut(&inst).ok_or_else(|| format!("instance {inst} is closed"))?;
        let ev = tree.set(0, prop, value);
        self.enqueue_requests(inst, ev);
        Ok(())
    }

    /// The window this one opened asks for `name` of instance `inst` to be called (its `CALL super::Name`).
    pub fn apply_super_call(&mut self, inst: u32, name: &str, args: &[&str]) -> Result<(), String> {
        if !self.trees.contains_key(&inst) {
            return Err(format!("instance {inst} is closed"));
        }
        self.call_ctl(inst, 0, name, args).map(|_| ()).map_err(|e| match e {
            CmdError::Unknown(m) | CmdError::Refused(m) | CmdError::Bad(m) => m,
                CmdError::Deferred => String::new(),
        })
    }

    fn eval_query(&mut self, q: &Command<'_>) -> Result<String, i32> {
        match q {
            Command::Get(path) => {
                let r = (|| -> Result<String, CmdError> {
                    let target = self.resolve(path)?;
                    let [seg] = path.segs.as_slice() else {
                        return Err(CmdError::Bad("a GET path names exactly one property".into()));
                    };
                    let name = self.name_of(seg.name)?;
                    match target {
                        Target::App => Ok(self.app_get(&name)),
                        Target::Remote => {
                            let text = self.remote_opener.as_ref().and_then(|r| r.props.get(&name.to_ascii_lowercase()).cloned()).unwrap_or_default();
                            match seg.args.first() {
                                None => Ok(text),
                                Some(a) => Ok(crate::value::index1(a).and_then(|n| text.lines().nth(n).map(str::to_owned)).unwrap_or_default()),
                            }
                        }
                        Target::Ctl { inst, idx } => {
                            let tree = &self.trees[&inst];
                            if seg.args.is_empty() {
                                if idx == 0 {
                                    if let Some(v) = self.form_get(inst, &name) {
                                        return Ok(v);
                                    }
                                }
                                Ok(tree.get(idx, &name))
                            } else {
                                // A subscripted read: the nth line of a newline-separated property.
                                let Some(n) = crate::value::index1(seg.args[0]) else { return Ok(String::new()) };
                                Ok(tree.get(idx, &name).lines().nth(n).unwrap_or("").to_owned())
                            }
                        }
                        Target::Layer { inst, layer } => self.trees[&inst].layer_get(layer, &name).map_err(layer_error),
                    }
                })();
                r.map_err(|e| self.query_error(e))
            }
            Command::CallR(path) => match self.cmd_call(path) {
                Ok(v) => Ok(v.unwrap_or_default()),
                Err(e) => Err(self.query_error(e)),
            },
            Command::GetWait(_) | Command::CallRWait(_) => self.eval_wait_query(q),
            // ABI A25: the same read, for a statement that has an `ON EXCEPTION`. A failure is not reported (no run-time
            // error on the page): the code goes back to the module, which runs the clause.
            Command::GetWaitSoft(p) | Command::CallRWaitSoft(p) => {
                let plain = if matches!(q, Command::GetWaitSoft(_)) { Command::GetWait(p.clone()) } else { Command::CallRWait(p.clone()) };
                let was = std::mem::replace(&mut self.quiet_errors, true);
                let answer = self.eval_wait_query(&plain);
                self.quiet_errors = was;
                answer
            }
            Command::Count(path) => {
                let r = (|| -> Result<String, CmdError> {
                    let target = self.resolve(path)?;
                    let name = self.name_of(path.last().map(|s| s.name).unwrap_or(0))?;
                    match target {
                        Target::App => Ok("0".into()),
                        Target::Remote => {
                            let text = self.remote_opener.as_ref().and_then(|r| r.props.get(&name.to_ascii_lowercase()).cloned()).unwrap_or_default();
                            Ok((if text.trim().is_empty() { 0 } else { text.lines().count() }).to_string())
                        }
                        Target::Ctl { inst, idx } => {
                            let text = self.trees[&inst].get(idx, &name);
                            let n = if text.trim().is_empty() { 0 } else { text.lines().count() };
                            Ok(n.to_string())
                        }
                        Target::Layer { .. } => Ok("0".into()),
                    }
                })();
                r.map_err(|e| self.query_error(e))
            }
            _ => Err(err::BAD_ARGUMENT),
        }
    }

    fn query_error(&mut self, e: CmdError) -> i32 {
        let code = match &e {
            CmdError::Unknown(_) => err::UNKNOWN_TARGET,
            CmdError::Refused(_) => err::HOST_REFUSED,
            CmdError::Bad(_) => err::BAD_ARGUMENT,
            CmdError::Deferred => return 0,
        };
        // A statement with an `ON EXCEPTION` (ABI A25) handles the failure itself: nothing is put on the page.
        if !self.quiet_errors {
            self.report_cmd_error(e);
        }
        code
    }

    // ── the application object and the form's window verbs ──────────────────

    fn app_get(&self, name: &str) -> String {
        match name.to_ascii_lowercase().as_str() {
            "dialogresult" => self.app.get("dialogresult").cloned().unwrap_or_default(),
            "standalone" => if self.opts.standalone { "1" } else { "0" }.to_owned(),
            other => self.app.get(other).cloned().unwrap_or_default(),
        }
    }

    fn app_set(&mut self, name: &str, value: &str) {
        let lower = name.to_ascii_lowercase();
        if lower == "title" {
            self.effects.push(Effect::Title(value.to_owned()));
        }
        let relocale = lower == "locale";
        self.app.insert(lower, value.to_owned());
        if relocale {
            self.auth_relocale();
        }
    }

    /// A form's `FormState` as `GetFormState` answers it. On the desktop, the interpreter's supervisor
    /// answer (spec 037 R16, R23): `Waiting` while the form's program has written `Waiting` to it, else
    /// `Ready`. A page answers `Normal`.
    fn form_state(&self, inst: u32) -> Option<String> {
        if !self.opts.desktop {
            return Some("Normal".to_owned());
        }
        let waiting = self.trees.get(&inst).is_some_and(|t| t.get(0, "FormState").trim().eq_ignore_ascii_case("Waiting"));
        Some(if waiting { "Waiting" } else { "Ready" }.to_owned())
    }

    fn form_get(&self, inst: u32, name: &str) -> Option<String> {
        match name.to_ascii_lowercase().as_str() {
            "formstate" => self.form_state(inst),
            "instance" => Some(inst.to_string()),
            // The room the form has, as the desktop host mirrors it (`LiveSize`): whole design pixels.
            "width" | "height" => {
                let live = &self.trees.get(&inst)?.live;
                let (w, h) = live.size.filter(|_| live.sized)?;
                Some(format!("{}", (if name.eq_ignore_ascii_case("width") { w } else { h }).round() as i64))
            }
            "breakpoint" => self.trees.get(&inst)?.live.bp.clone(),
            // `mirror_layout` writes the font factor with two decimals.
            "fontscale" => {
                let t = self.trees.get(&inst)?;
                t.live.bp.as_ref()?;
                Some(((t.font_factor * 100.0).round() / 100.0).to_string())
            }
            _ => None,
        }
    }

    // ── the room a form has (P4: me::Width, me::Height, me::Breakpoint, onResize, onBreakpointChanged) ──

    /// The page measured the room it gives a form: `main`, the application's window (its main area), and `pane`, the
    /// shell's ContentPane when it is on the page. A form opened from now on starts with these.
    pub fn set_viewport(&mut self, main: Option<(f64, f64)>, pane: Option<(f64, f64)>) {
        let ok = |s: Option<(f64, f64)>| s.filter(|(w, h)| *w >= 1.0 && *h >= 1.0);
        if let Some(m) = ok(main) {
            self.viewport = Some(m);
        }
        if let Some(p) = ok(pane) {
            self.pane = Some(p);
        }
    }

    /// What a new instance's program reads before anything is measured: the application's window starts at the page's
    /// main area; a dialog or a panel at its designed size (the page opens it at that size, as the desktop opens a child
    /// window); a ContentPane form in the pane. Nothing at all before the page has measured (a headless run): the
    /// program then reads the stored, designed values, as it always did.
    fn live_at_open(&self, tree: &FormTree, mode: OpenMode) -> LiveSize {
        let design = (tree.design_size.0 as f64, tree.design_size.1 as f64);
        let room = match mode {
            OpenMode::Root | OpenMode::Window => self.viewport,
            OpenMode::Embedded => self.pane.or(self.viewport),
            OpenMode::Modal | OpenMode::Panel => self.viewport.map(|_| design),
        };
        let sized = matches!(mode, OpenMode::Root | OpenMode::Window);
        let Some(size) = room else { return LiveSize { sized, ..LiveSize::default() } };
        LiveSize { sized, size: Some(size), reported: Some(size), pending: false, bp: tree.breakpoint_at(size.0) }
    }

    /// The page measured instance `inst`'s surface at `w` × `h`. As the desktop host does when a window's size changes
    /// (form-host `host.rs`, the size pass and `mirror_layout`): the application's window mirrors its new size and raises
    /// `onResizing`; a responsive form whose breakpoint this changes writes it and raises `onBreakpointChanged`. Answers
    /// whether an `onResize` is now owed: the page calls [`Host::surface_settled`] once the size has stopped changing.
    pub fn surface_resized(&mut self, inst: u32, w: f64, h: f64) -> bool {
        if w < 1.0 || h < 1.0 {
            return false;
        }
        let mut events: Vec<&'static str> = Vec::new();
        let owed = {
            let Some(tree) = self.trees.get_mut(&inst) else { return false };
            let bp = tree.breakpoint_at(w);
            let live = &mut tree.live;
            if live.sized {
                let moved = live.size.is_none_or(|(sw, sh)| (sw - w).hypot(sh - h) > 0.5);
                if moved {
                    live.size = Some((w, h));
                    live.pending = true;
                    if live.reported.is_some() {
                        events.push("onResizing");
                    } else {
                        // The first size ever seen is where the window opened: no event (`window_size_actual: None`).
                        live.reported = Some((w, h));
                        live.pending = false;
                    }
                }
            }
            if bp.is_some() && bp != live.bp {
                let first = live.bp.is_none();
                live.bp = bp;
                if !first {
                    events.push("onBreakpointChanged");
                }
            }
            live.pending
        };
        for e in events {
            self.dom_event(inst, 0, e, Vec::new());
        }
        owed
    }

    /// The size of instance `inst` has stopped changing: when it is not the size last reported, `onResize` (the desktop
    /// raises it once, on the frame after the last change).
    pub fn surface_settled(&mut self, inst: u32) {
        let raise = {
            let Some(tree) = self.trees.get_mut(&inst) else { return };
            let live = &mut tree.live;
            if !live.pending {
                return;
            }
            live.pending = false;
            match (live.size, live.reported) {
                (Some(now), Some(was)) if (now.0 - was.0).hypot(now.1 - was.1) <= 0.5 => false,
                (Some(now), _) => {
                    live.reported = Some(now);
                    true
                }
                _ => false,
            }
        };
        if raise {
            self.dom_event(inst, 0, "onResize", Vec::new());
        }
    }

    /// The form's `FormFormat` as its description says (spec 049 R1); `None` before the description is loaded.
    pub fn form_format(&self, form: usize) -> Option<cobolt_forms::model::FormFormat> {
        self.forms.get(form).and_then(|f| f.as_ref()).map(|f| f.form_format)
    }

    /// May `OpenFormSync` / `OpenFormAsync` open `form` (a dialog, a panel or a window of its own)? Not an
    /// `Embedded` one (049 R17, WASM-011 R3).
    pub fn may_open_standalone(&self, form: usize) -> Result<(), String> {
        match self.form_format(form) {
            Some(f) if !f.allows_standalone() => Err(format!(
                "form `{}` has FormFormat Embedded: it is loaded from a sidebar menu, never opened as a window",
                self.manifest.forms[form].name
            )),
            _ => Ok(()),
        }
    }

    /// An open of `form` the page refused (a menu item whose target's FormFormat forbids the path): reported as a
    /// run-time error under the form's name, as the program's own refused open is.
    pub fn refuse_open(&mut self, form: usize, message: &str) {
        let name = self.manifest.forms.get(form).map(|f| f.name.clone());
        self.report(RunError { code: err::HOST_REFUSED, message: message.to_owned(), form: name, event: None, unit: 0, line: 0 });
    }

    /// Does an instance hold unsaved changes — any of `among`, or any at all (WASM-011 R8)?
    pub fn has_unsaved(&self, among: Option<&[u32]>) -> bool {
        match among {
            Some(insts) => insts.iter().any(|i| self.unsaved.contains(i)),
            None => !self.unsaved.is_empty(),
        }
    }

    /// May a menu load `form` into the shell's ContentPane? Not a `Standalone` one (049 R17, WASM-011 R3).
    pub fn may_load_in_pane(&self, form: usize) -> Result<(), String> {
        match self.form_format(form) {
            Some(f) if !f.allows_embedded() => Err(format!(
                "form `{}` has FormFormat Standalone: it opens as a window, never in the ContentPane",
                self.manifest.forms[form].name
            )),
            _ => Ok(()),
        }
    }

    /// The form properties other forms wrote since the last call, on the desktop ([`HostOptions::desktop`]).
    pub fn take_form_writes(&mut self) -> Vec<(u32, String, String)> {
        std::mem::take(&mut self.form_writes)
    }

    /// On the desktop, a write by `writer` to the form object of instance `target` is the
    /// supervisor's to carry, as the interpreter's `super::` writes are (spec 049 R30): the target's
    /// tree holds it (its program reads it at once) but its window is not told of it here.
    fn note_form_write(&mut self, writer: u32, target: u32, key: &str, value: &str) {
        if !self.opts.desktop || writer == target || key.contains('.') {
            return;
        }
        if let Some(tree) = self.trees.get_mut(&target) {
            tree.forget_change(0, key);
        }
        self.form_writes.push((target, key.trim().to_owned(), value.to_owned()));
    }

    /// The file dialogs programs opened since the last call, on the desktop ([`HostOptions::desktop`]).
    pub fn take_file_dialogs(&mut self) -> Vec<FileDialogAsk> {
        std::mem::take(&mut self.file_dialogs)
    }

    /// The operator chose `path` in file dialog `id`, or cancelled it (`None`): the program reads the
    /// application's `DialogPath` (empty when cancelled) and its task goes on (A33).
    pub fn file_dialog_answer(&mut self, id: u32, path: Option<&str>) {
        self.app.insert("dialogpath".into(), path.unwrap_or_default().to_owned());
        self.settle_dialog(id);
    }

    /// The main form programs opened again since the last call, on the desktop ([`HostOptions::desktop`]).
    pub fn take_refocused(&mut self) -> Vec<(u32, usize, Placement)> {
        std::mem::take(&mut self.refocused)
    }

    /// The windows programs asked for since the last call, on the desktop ([`HostOptions::desktop`]).
    pub fn take_window_asks(&mut self) -> Vec<WindowAsk> {
        std::mem::take(&mut self.window_asks)
    }

    /// The window asked for under `handle` is made: the form opens in the module now. False when
    /// nothing waits under that handle.
    pub fn open_held(&mut self, handle: &str) -> bool {
        let Some((form, opener, mode)) = self.held_opens.remove(handle) else { return false };
        // An opener closed meanwhile is no one's `super::` any more.
        let opener = self.trees.contains_key(&opener).then_some(opener);
        self.work.push_back(Work::Open { form, opener, mode, handle: Some(handle.to_owned()), params: Vec::new() });
        true
    }

    /// On the desktop (T50): the next instance of `form` opens in the window the supervisor knows as
    /// `handle`, embedded in a ContentPane when `embedded`. Called before the open is asked for
    /// ([`Host::start`], [`Host::open_form`], [`Host::open_held`]), as its `onLoad` runs inside it: a
    /// method that needs a window of its own is refused on an embedded form in the interpreter's words,
    /// which name the handle.
    pub fn name_window(&mut self, form: usize, handle: &str, embedded: bool) {
        self.window_names.entry(form).or_default().push_back((handle.to_owned(), embedded));
    }

    /// The window asked for under `handle` will never come (its opener's window is gone): the form
    /// does not open, and a caller waiting for it goes on.
    pub fn drop_held(&mut self, handle: &str) {
        if self.held_opens.remove(handle).is_some() {
            self.child_closed(handle);
        }
    }

    /// A command whose path is on a window handle (ABI A40: control `HANDLE`, the first segment naming the
    /// windowHandler and carrying the handle) as the same command on that window's form object, as
    /// `super::` is on the opener's (spec 037 R23, 049 R28). A handle whose window is not open now
    /// (closed, never opened, or not made yet) is left as it is: [`Self::resolve`] refuses it.
    fn window_handle_path<'a>(&self, cmd: Command<'a>) -> Command<'a> {
        let Some(p) = cmd.path() else { return cmd };
        if p.ctrl != ctrl::HANDLE || p.segs.is_empty() {
            return cmd;
        }
        let handle = p.segs[0].args.first().map(|s| s.trim()).unwrap_or("");
        let open = self.handles.get(handle).filter(|h| !h.closed).and_then(|h| h.inst).filter(|i| self.trees.contains_key(i));
        match open {
            Some(inst) => {
                let path = Path { inst, ctrl: ctrl::FORM, segs: p.segs[1..].to_vec() };
                cmd.with_path(path)
            }
            None => cmd,
        }
    }

    fn new_handle(&mut self) -> String {
        let h = format!("H{}", self.next_handle);
        self.next_handle += 1;
        self.handles.insert(h.clone(), Handle { inst: None, closed: false });
        h
    }

    /// Verbs of the form object (`me::`): opening other forms, closing this one, window state.
    /// `Ok(None)` when `name` is not a form verb (the control methods then apply to the form).
    fn form_verb(&mut self, inst: u32, name: &str, args: &[&str]) -> Result<Option<Option<String>>, CmdError> {
        let m = name.to_ascii_uppercase();
        // A form embedded in the ContentPane has no window of its own: the methods that act on one are
        // refused, as the interpreter's supervisor refuses them (spec 051).
        if let Some((handle, true)) = self.windows.get(&inst) {
            if cobolt_forms::exceptions::WINDOW_ONLY_METHODS.contains(&m.trim()) {
                return Err(CmdError::Refused(cobolt_forms::exceptions::window_method_needs_a_window(handle, m.trim())));
            }
        }
        match m.as_str() {
            "OPENFORMSYNC" | "OPENFORMASYNC" => {
                let sync = m == "OPENFORMSYNC";
                let id = args.first().map(|s| s.trim()).unwrap_or("");
                if id.is_empty() {
                    return Err(CmdError::Bad(format!("{name}: the form id argument is required")));
                }
                let form = self
                    .manifest
                    .form_by_name(id)
                    .map(|f| f.id as usize)
                    .ok_or_else(|| CmdError::Unknown(format!("{name}: the program has no form `{id}`")))?;
                // FormFormat (spec 049 R17, WASM-011 R3): the Build refuses a literal `Embedded` target; a target
                // held in a data item is only known here. A dialog or panel of an SPA is not a pane load.
                if let Err(e) = self.may_open_standalone(form) {
                    return Err(CmdError::Bad(format!("{name}: {e}")));
                }
                // On the desktop the arguments after the form's name place its window, as the interpreter
                // reads them (spec 037 R21): the form host's supervisor shows it.
                if self.opts.desktop {
                    let placement = Placement::from_args(sync, &args[1..]);
                    // The main form is one window (spec 037 R10): opened again while it runs, no second instance
                    // starts and the caller never waits. The handle answered is the running instance's.
                    if form == self.manifest.main_form().id as usize {
                        if let Some(running) = self.trees.values().find(|t| t.form_idx == form).map(|t| t.inst) {
                            let handle = self.new_handle();
                            if let Some(h) = self.handles.get_mut(&handle) {
                                h.inst = Some(running);
                            }
                            self.refocused.push((inst, form, placement));
                            return Ok(Some(Some(handle)));
                        }
                    }
                    let handle = self.new_handle();
                    let mode = if sync { OpenMode::Modal } else { OpenMode::Panel };
                    let waits = placement.waits();
                    // The form opens once the form host has made its window (`open_held`): its program
                    // starts in its window, as the interpreter's does.
                    self.held_opens.insert(handle.clone(), (form, inst, mode));
                    self.window_asks.push(WindowAsk { handle: handle.clone(), opener: inst, form, placement });
                    if waits {
                        if let Some(f) = &mut self.inflight {
                            f.wait = Some(Wait::Child { handle: handle.clone(), done: false });
                        }
                    }
                    return Ok(Some(Some(handle)));
                }
                // The arguments after the form's name are its route parameters, `name=value` (WASM-011 R4).
                let mut params = parse_params(&args[1..]).map_err(|e| CmdError::Bad(format!("{name}: {e}")))?;
                // `pr-window=same|new` is not a parameter of the form: it is the choice of this one opening
                // (operator, 2026-11-02, PQ1). Only a standalone application has windows to choose between.
                let same_window = take_window_choice(&mut params).map_err(|e| CmdError::Bad(format!("{name}: {e}")))?;
                let handle = self.new_handle();
                let standalone = self.opts.standalone;
                // PQ2: in the same window the caller's page is gone, so `OpenFormSync` cannot wait and behaves
                // as `OpenFormAsync`.
                let same = standalone && same_window;
                let sync = sync && !same;
                if standalone {
                    if same {
                        if let Some(h) = self.handles.get_mut(&handle) {
                            h.closed = true;
                        }
                    }
                    self.effects.push(Effect::OpenWindow { handle: handle.clone(), form, sync, params, opener: inst, same });
                } else {
                    let mode = if sync { OpenMode::Modal } else { OpenMode::Panel };
                    self.work.push_back(Work::Open { form, opener: Some(inst), mode, handle: Some(handle.clone()), params });
                }
                if sync {
                    if let Some(f) = &mut self.inflight {
                        f.wait = Some(Wait::Child { handle: handle.clone(), done: false });
                    }
                }
                Ok(Some(Some(handle)))
            }
            "CLOSE" => {
                // Closed after the running handler finishes: the handler may still be using it.
                if !self.close_after.contains(&inst) {
                    self.close_after.push(inst);
                }
                Ok(Some(None))
            }
            "SETTITLE" => {
                let t = args.first().copied().unwrap_or("").to_owned();
                if let Some(tree) = self.trees.get_mut(&inst) {
                    tree.set(0, "Title", &t);
                }
                Ok(Some(None))
            }
            // On the desktop the form's own window goes full screen: the supervisor's, as the other window
            // methods (T50). A page asks the browser.
            "SETFULLSCREEN" if !self.opts.desktop => {
                self.effects.push(Effect::Fullscreen(crate::value::truthy(args.first().copied().unwrap_or("1"))));
                Ok(Some(None))
            }
            "SETFOCUS" | "FOCUS" | "SETTITLEVISIBLE" | "SETWINDOWSTATE" | "SETFULLSCREEN" | "SETBREADCRUMBDETAIL" | "CLEARBREADCRUMBDETAIL" => {
                if let Some(tree) = self.trees.get_mut(&inst) {
                    tree.command(0, &m.to_ascii_lowercase(), args.iter().map(|s| (*s).to_owned()).collect());
                }
                Ok(Some(None))
            }
            "GETFORMSTATE" => Ok(Some(self.form_state(inst))),
            // The form holds changes the user has not saved (WASM-011 R8): leaving it by Back, a menu or closing the tab
            // asks the user first. `1` marks it, `0` clears the mark; the mark goes with the instance.
            "SETUNSAVEDCHANGES" => {
                if crate::value::truthy(args.first().copied().unwrap_or("1")) {
                    self.unsaved.insert(inst);
                } else {
                    self.unsaved.remove(&inst);
                }
                Ok(Some(None))
            }
            // What this form was opened with (WASM-011 R4): one parameter by name (empty when absent), or all
            // of them as `name=value` lines. Read at `onLoad` already: the tree is made before the handler runs.
            "GETPARAM" => {
                let want = args.first().copied().unwrap_or("").trim();
                let value = self.trees.get(&inst).and_then(|t| t.params.iter().find(|(k, _)| k.eq_ignore_ascii_case(want)).map(|(_, v)| v.clone()));
                Ok(Some(Some(value.unwrap_or_default())))
            }
            "GETPARAMS" => {
                let all = self.trees.get(&inst).map(|t| t.params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("\n")).unwrap_or_default();
                Ok(Some(Some(all)))
            }
            _ => Ok(None),
        }
    }

    /// Verbs of the application object (`COBOL::`): dialogs, waits, navigation, downloads.
    fn verb(&mut self, inst: u32, _ctrl: u32, name: &str, args: &[&str]) -> Result<Option<String>, CmdError> {
        let m = name.to_ascii_uppercase();
        let arg = |i: usize| args.get(i).map(|s| s.to_string()).unwrap_or_default();
        match m.as_str() {
            "OPENFORMSYNC" | "OPENFORMASYNC" => Ok(self.form_verb(inst, name, args)?.flatten()),
            "MESSAGEBOX" | "ALERT" | "CONFIRM" | "INPUTBOX" => {
                let kind = match m.as_str() {
                    "CONFIRM" => DialogKind::Confirm,
                    "INPUTBOX" => DialogKind::Input,
                    _ => DialogKind::Message,
                };
                let id = self.next_id;
                self.next_id += 1;
                let (text, title, buttons, default) = if kind == DialogKind::Input {
                    (arg(0), arg(1), String::new(), arg(2))
                } else {
                    (arg(0), arg(1), arg(2), String::new())
                };
                self.effects.push(Effect::Dialog { id, kind, text, title, buttons, default });
                if let Some(f) = &mut self.inflight {
                    f.wait = Some(Wait::Dialog { id, done: false });
                }
                Ok(None)
            }
            // The desktop's file dialogs (A33): the runner shows them through its form host.
            "OPEN-FILE-DIALOG" | "SAVE-FILE-DIALOG" | "FOLDER-DIALOG" if self.opts.desktop => {
                let id = self.next_id;
                self.next_id += 1;
                self.file_dialogs.push(FileDialogAsk { id, inst, verb: m.clone(), args: args.iter().map(|a| a.to_string()).collect() });
                if let Some(f) = &mut self.inflight {
                    f.wait = Some(Wait::Dialog { id, done: false });
                }
                Ok(None)
            }
            // The desktop's sound player (A36): the runner's player answers at once, and the program's
            // receivers read the answers from the application object.
            "AUDIO-PLAY" | "AUDIO-PAUSE" | "AUDIO-RESUME" | "AUDIO-STOP" if self.opts.desktop => {
                let status = match self.audio.as_mut() {
                    Some(a) => a.command(inst, &m, &arg(0)),
                    None => "NOFEATURE".to_owned(),
                };
                self.app.insert("audiostatus".into(), status);
                Ok(None)
            }
            // The keys an AWS connection is given at run time (A38): the runner keeps them, and the
            // program's receiver reads the answer from the application object.
            "AWS-SET-CREDENTIALS" | "AWS-CLEAR-CREDENTIALS" | "AWS-CREDENTIALS-SET" if self.opts.desktop => {
                self.aws_credentials(&m, args);
                Ok(None)
            }
            // The application's model list, its keys and the providers (A53): the runner answers with
            // the interpreter's own rules, and the program's receivers read each answer from the
            // application object. The arguments, a key among them, are never logged.
            v if self.opts.desktop && cobolt_wasm_abi::codes::model_verb(v).is_some() => {
                self.models_call(inst, v, args);
                Ok(None)
            }
            // A form's animation sequences (A57): kept per instance and fired on the runner's clock
            // ([`Host::sequences_tick`]); `Status` answers in the application's `BuiltinAnswer3`.
            "ANIMATIONSEQUENCE" if self.opts.desktop => self.sequence_call(inst, args).map(|()| None),
            // A container's layout script (A57): the form's `_LayoutScript`, which the form host installs.
            "LAYOUT" if self.opts.desktop => self.layout_call(inst, args).map(|()| None),
            // The MCP search (A54): the runner searches the files the instance's AgentObjects allowed,
            // and the program's receiver reads the result from the application object.
            "MCP-SEARCH" if self.opts.desktop => {
                self.mcp_search(inst, args);
                Ok(None)
            }
            "AUDIO-STATE" if self.opts.desktop => {
                let (state, position, length) = match self.audio.as_mut() {
                    Some(a) => a.state(inst),
                    None => ("IDLE".to_owned(), 0, 0),
                };
                self.app.insert("audiostate".into(), state);
                self.app.insert("audioposition".into(), position.to_string());
                self.app.insert("audioduration".into(), length.to_string());
                Ok(None)
            }
            "SLEEP" | "WAIT" => {
                let ms = arg(0).trim().parse::<u64>().unwrap_or(0);
                let id = self.next_id;
                self.next_id += 1;
                self.effects.push(Effect::Timer { id, ms });
                if let Some(f) = &mut self.inflight {
                    f.wait = Some(Wait::Timer { id, done: false });
                }
                Ok(None)
            }
            "NAVIGATE" | "OPENURL" => {
                self.effects.push(Effect::Navigate { url: arg(0), target: arg(1) });
                Ok(None)
            }
            "DOWNLOAD" => {
                self.effects.push(Effect::Download { name: arg(0), text: arg(1) });
                Ok(None)
            }
            "COPYTOCLIPBOARD" => {
                self.effects.push(Effect::Clipboard(arg(0)));
                Ok(None)
            }
            // The phone shell's secure storage (ABI A26, WASM-012 R9): the shell keeps the value in
            // the Android Keystore or the iOS Keychain; the task waits for its answer.
            "SECURESTORE" | "SECURELOAD" | "SECUREDELETE" => {
                let verb = match m.as_str() {
                    "SECURESTORE" => "SecureStore",
                    "SECURELOAD" => "SecureLoad",
                    _ => "SecureDelete",
                };
                // Outside the shell (the Preview in a browser, a page opened by hand) there is no
                // secure store: the answer is the status -6, as a FILE STATUS tells a program of a
                // file it cannot use, so one form runs in the Preview and on the phone and decides
                // for itself (A26). Nothing is kept anywhere else; the console says why.
                if !self.shell {
                    self.app.insert("securestatus".into(), err::HOST_REFUSED.to_string());
                    self.app.insert("securevalue".into(), String::new());
                    self.effects.push(Effect::Log {
                        level: 1,
                        text: format!(
                            "COBOL::{verb} answered SecureStatus -6: the phone's secure storage exists only inside the PowerRustCOBOL mobile shell, and this page is not running in it"
                        ),
                    });
                    return Ok(None);
                }
                let key = arg(0).trim().to_owned();
                let (command, args) = match m.as_str() {
                    "SECURESTORE" => ("secure_store", vec![("key", key), ("value", arg(1).trim_end().to_owned())]),
                    "SECURELOAD" => ("secure_load", vec![("key", key)]),
                    _ => ("secure_delete", vec![("key", key)]),
                };
                let id = self.next_id;
                self.next_id += 1;
                self.app.insert("securestatus".into(), String::new());
                self.app.insert("securevalue".into(), String::new());
                self.effects.push(Effect::Shell { id, command, args });
                if let Some(f) = &mut self.inflight {
                    f.wait = Some(Wait::Shell { id, done: false });
                }
                Ok(None)
            }
            "SETTITLE" => {
                self.effects.push(Effect::Title(arg(0)));
                Ok(None)
            }
            "STOPRUN" | "EXIT" => {
                self.stopped = true;
                self.effects.push(Effect::Stopped);
                Ok(None)
            }
            "GETPROPERTY" => Ok(Some(self.app_get(&arg(0)))),
            "SETPROPERTY" => {
                self.app_set(&arg(0), &arg(1));
                Ok(None)
            }
            // The charts' built-ins, on a chart of the calling form.
            "CHART-SET-TABLE" | "CHART-ADD-POINT" | "CHART-CLEAR" | "CHART-REFRESH" => self.chart_builtin(inst, &m, args),
            other => Err(CmdError::Unknown(format!("the application object has no verb `{other}`"))),
        }
    }

    /// `COBOL::"CHART-SET-TABLE" ( chart table count )`, `"CHART-ADD-POINT" ( chart label value
    /// [more…] )`, `"CHART-CLEAR" ( chart )` and `"CHART-REFRESH" ( chart )`, as the interpreter runs
    /// them. What it keeps of a chart (its points, their further series' values, a ScatterChart's
    /// bubble sizes) and sends whole after each is the chart's `__ChartData` and `__ChartSizes`, which
    /// here are the store. A name that is not a control of the form changes nothing on screen, as
    /// under the interpreter.
    fn chart_builtin(&mut self, inst: u32, verb: &str, args: &[&str]) -> Result<Option<String>, CmdError> {
        let need = if matches!(verb, "CHART-SET-TABLE" | "CHART-ADD-POINT") { 3 } else { 1 };
        if args.len() < need {
            return Err(CmdError::Bad(format!("COBOL::\"{verb}\" takes the chart and {} more", need - 1)));
        }
        let Some(tree) = self.trees.get_mut(&inst) else {
            return Ok(None);
        };
        let Some(ctl) = tree.by_name(args[0]) else {
            return Ok(None);
        };
        // The interpreter's `as_f64` of a value's text: 0 when it is not a number.
        let num = |s: &str| crate::value::parse_f64(s).unwrap_or(0.0);
        match verb {
            "CHART-SET-TABLE" => {
                // A chart that names its table's fields is read by those names, which only the
                // interpreter can look up; reading it as the fixed rows would draw another chart.
                let named = |p: &str| !tree.get(ctl, p).trim().is_empty();
                if named("LabelField") && tree.get(ctl, "ValueFields").split(',').any(|f| !f.trim().is_empty()) {
                    return Err(CmdError::Refused(format!(
                        "COBOL::\"CHART-SET-TABLE\" on {}: the chart names its table's fields (LabelField, ValueFields), which a WebAssembly program does not look up by name",
                        args[0].trim()
                    )));
                }
                methods::chart_set_table(tree, ctl, args[1], num(args[2]) as usize);
            }
            "CHART-ADD-POINT" => {
                let rest: Vec<f64> = args[3..].iter().map(|a| num(a)).collect();
                methods::chart_add_point(tree, ctl, args[1], num(args[2]), &rest);
            }
            "CHART-CLEAR" => methods::chart_clear(tree, ctl),
            _ => methods::chart_refresh(tree, ctl),
        }
        Ok(None)
    }

    /// The Authentication control's methods (WASM-009 R3): `SignOut`, `Refresh`, `GetClaim`,
    /// `GrantConsent`, `DenyConsent`.
    fn auth_method(&mut self, inst: u32, idx: usize, name: &str, args: &[&str]) -> Result<Option<String>, CmdError> {
        match name.to_ascii_uppercase().as_str() {
            "GETCLAIM" => Ok(Some(self.auth.claim(args.first().copied().unwrap_or("")))),
            // The machine acts when the driver next gives it the time (`auth_flush`): the module is
            // in the middle of a call now, and the answer of a backend is not its business.
            "SIGNOUT" => {
                self.auth_queue.push((inst, idx, crate::auth::Action::SignOut));
                Ok(None)
            }
            "REFRESH" => {
                self.auth_queue.push((inst, idx, crate::auth::Action::Refresh));
                Ok(None)
            }
            // D10: the program's answer to `onConsentRequired`.
            "GRANTCONSENT" => {
                self.auth_queue.push((inst, idx, crate::auth::Action::GrantConsent));
                Ok(None)
            }
            "DENYCONSENT" => {
                self.auth_queue.push((inst, idx, crate::auth::Action::DenyConsent));
                Ok(None)
            }
            other => {
                match self.control_method(inst, idx, other, args) {
                    Ok(o) => Ok(o.value),
                    Err(e) => Err(CmdError::Unknown(e.to_string())),
                }
            }
        }
    }

    // ── the Authentication control (WASM-009) ───────────────────────────────

    /// What the page says for controls that leave it open: the flow (`Mode`) and the reCAPTCHA site key.
    pub fn set_auth_defaults(&mut self, flow: crate::auth::Flow, site_key: &str) {
        self.auth_defaults = (flow, site_key.to_owned());
    }

    /// The page's language changed (`set_locale`): the Authentication controls' defaults follow it,
    /// unless the program set the application's `Locale`.
    pub fn set_page_locale(&mut self, locale: &str) {
        self.page_locale = locale.to_owned();
        self.auth_relocale();
    }

    /// The language of the Authentication controls' defaults: the application's `Locale`, else the page's.
    fn auth_locale(&self) -> String {
        match self.app.get("locale").map(|l| l.trim()).filter(|l| !l.is_empty()) {
            Some(l) => l.to_owned(),
            None => self.page_locale.clone(),
        }
    }

    fn auth_relocale(&mut self) {
        let locale = self.auth_locale();
        for t in self.trees.values_mut() {
            t.relocale_auth(&locale);
        }
    }

    /// The user acted on Authentication control `ctl` of instance `inst`.
    pub fn auth_act(&mut self, inst: u32, ctl: usize, action: crate::auth::Action) {
        self.auth_do(inst, ctl, action, true);
    }

    /// `by_user`: the screen made next takes the keyboard focus, because the one the user was in is replaced.
    /// What the program or the clock asks for (`SignOut`, `Refresh`, a tick) never moves the focus.
    fn auth_do(&mut self, inst: u32, ctl: usize, action: crate::auth::Action, by_user: bool) {
        use crate::auth::Action;
        let Some(ui) = self.trees.get_mut(&inst).and_then(|t| t.auth_mut(ctl)) else { return };
        if by_user {
            ui.interacted = true;
        }
        match &action {
            Action::SignIn { user, .. } | Action::SignUp { user, .. } | Action::Forgot { user } | Action::Confirm { user, .. } | Action::Reset { user, .. } => {
                ui.user_hint = user.clone();
            }
            _ => {}
        }
        if matches!(action, Action::Show(_) | Action::SignOut | Action::Hosted) {
            ui.message.clear();
        }
        let ops = ui.machine.act(action);
        self.auth_run(inst, ctl, ops);
    }

    /// Do what the program asked of its Authentication controls (`SignOut`, `Refresh`).
    pub fn auth_flush(&mut self) {
        for (inst, ctl, action) in std::mem::take(&mut self.auth_queue) {
            self.auth_do(inst, ctl, action, false);
        }
    }

    /// The control that owns the session: the first signed-in one.
    fn auth_owner(&self) -> Option<(u32, usize)> {
        self.trees.iter().find_map(|(inst, t)| t.auths.iter().find(|(_, ui)| ui.machine.session.is_signed_in()).map(|(c, _)| (*inst, *c)))
    }

    /// The page was loaded again in a tab that was signed in: the first Authentication control asks for the session
    /// back. `false` when no control exists (yet).
    pub fn auth_restore(&mut self) -> bool {
        let Some((inst, ctl)) = self.first_auth() else { return false };
        self.auth_do(inst, ctl, crate::auth::Action::Restore, false);
        true
    }

    fn first_auth(&self) -> Option<(u32, usize)> {
        self.trees.iter().find_map(|(inst, t)| t.auths.keys().next().map(|c| (*inst, *c)))
    }

    /// The protected form that waits for a sign-in, with the parameters it was asked for with: where a sign-in on the
    /// provider's page comes back to.
    pub fn asked_form(&self) -> Option<(&str, &Params)> {
        self.pending_sign_in.as_ref().map(|(form, _, _, params)| (self.manifest.forms[*form].name.as_str(), params))
    }

    /// The connection says the token expired: refresh it now (R5).
    pub fn auth_refresh(&mut self) {
        if let Some((inst, ctl)) = self.auth_owner() {
            self.auth_do(inst, ctl, crate::auth::Action::Refresh, false);
        }
    }

    /// The clock ticked: the owner refreshes a token that is about to expire (R5).
    pub fn auth_tick(&mut self, now_ms: f64) {
        if let Some((inst, ctl)) = self.auth_owner() {
            self.auth_do(inst, ctl, crate::auth::Action::Tick { now_ms }, false);
        }
    }

    /// When [`Host::auth_tick`] next has something to do (ms since the epoch), if a session is open.
    pub fn auth_deadline(&self) -> Option<f64> {
        let (inst, ctl) = self.auth_owner()?;
        let ui = self.trees.get(&inst)?.auth(ctl)?;
        ui.machine.session.expires_at_ms.map(|e| e - 60_000.0)
    }

    /// The backend answered call `id`; answers which call it was (`None` when nobody was waiting).
    pub fn auth_answer(&mut self, id: u32, result: crate::auth::AuthResult, now_ms: f64) -> Option<crate::auth::BackendCall> {
        let (inst, ctl, call) = self.auth_calls.remove(&id)?;
        // The form that asked may have been closed meanwhile: a late answer has nowhere to go.
        let Some(ui) = self.trees.get_mut(&inst).and_then(|t| t.auth_mut(ctl)) else { return Some(call) };
        ui.attempt += 1;
        ui.message.clear();
        let ops = ui.machine.on_result(&call, result, now_ms);
        self.auth_run(inst, ctl, ops);
        Some(call)
    }

    /// The hosted flow came back to the page with an authorisation code: give it to the first
    /// Authentication control there is. `false` when no control exists (yet).
    pub fn auth_hosted_return(&mut self, code: &str, state: &str) -> bool {
        let Some((inst, ctl)) = self.first_auth() else { return false };
        self.auth_do(inst, ctl, crate::auth::Action::HostedFinish { code: code.to_owned(), state: state.to_owned() }, false);
        true
    }

    /// Is there anything for the driver to hand on: effects to carry out, requests to send?
    pub fn has_outgoing(&self) -> bool {
        !self.effects.is_empty() || !self.outbox.is_empty()
    }

    /// reCAPTCHA gave a token for the call that waited for it (or `None`).
    pub fn auth_captcha(&mut self, id: u32, token: Option<String>) {
        let Some((inst, ctl)) = self.auth_captchas.remove(&id) else { return };
        let Some(ui) = self.trees.get_mut(&inst).and_then(|t| t.auth_mut(ctl)) else { return };
        ui.attempt += 1;
        ui.message.clear();
        let ops = ui.machine.captcha_token(token);
        self.auth_run(inst, ctl, ops);
    }

    /// Carry out what a machine asked for.
    fn auth_run(&mut self, inst: u32, ctl: usize, ops: Vec<crate::auth::Op>) {
        use crate::auth::{AuthEvent, Op};
        for op in ops {
            match op {
                Op::Backend(call) => {
                    let id = self.next_auth_id;
                    self.next_auth_id = crate::auth::https::next_id(self.next_auth_id);
                    self.auth_calls.insert(id, (inst, ctl, call.clone()));
                    self.effects.push(Effect::AuthCall { id, call });
                }
                Op::Captcha { action } => {
                    let id = self.next_auth_id;
                    self.next_auth_id = crate::auth::https::next_id(self.next_auth_id);
                    let site_key = self.trees.get(&inst).and_then(|t| t.auth(ctl)).map(|u| u.machine.cfg.recaptcha_site_key.clone()).unwrap_or_default();
                    self.auth_captchas.insert(id, (inst, ctl));
                    self.effects.push(Effect::AuthCaptcha { id, site_key, action });
                }
                Op::Notify(ev) => {
                    // The detail of an error is the class and code of the backend's answer (never its text).
                    let args = match &ev {
                        AuthEvent::Error(detail) => vec![detail.clone()],
                        _ => Vec::new(),
                    };
                    self.dom_event(inst, ctl, ev.handler_name(), args);
                    // RequiresSignIn (D11): after the developer's handler, which was queued first.
                    match ev {
                        AuthEvent::SignedIn => self.after_signed_in(),
                        AuthEvent::SignedOut => self.after_signed_out(),
                        _ => {}
                    }
                }
                Op::Message(m) => {
                    if let Some(ui) = self.trees.get_mut(&inst).and_then(|t| t.auth_mut(ctl)) {
                        ui.message = m;
                    }
                }
                Op::Redirect(url) => {
                    if crate::auth::redirect_allowed(&url) {
                        self.effects.push(Effect::Navigate { url, target: "_self".into() });
                    } else {
                        // The provider's address came over the network: refuse anything but https.
                        let generic = self.trees.get(&inst).and_then(|t| t.auth(ctl)).map(|u| u.machine.cfg.texts.generic_error.clone()).unwrap_or_default();
                        if let Some(ui) = self.trees.get_mut(&inst).and_then(|t| t.auth_mut(ctl)) {
                            ui.message = generic;
                        }
                        self.dom_event(inst, ctl, AuthEvent::Error(String::new()).handler_name(), vec!["redirect refused".into()]);
                    }
                }
            }
        }
        self.auth_share_consent(inst, ctl);
        self.auth_sync(inst, ctl);
    }

    /// Consent given to one control is the page's (D10): every control, and every form opened
    /// later, has it.
    fn auth_share_consent(&mut self, inst: u32, ctl: usize) {
        if self.auth_consent || !self.trees.get(&inst).and_then(|t| t.auth(ctl)).is_some_and(|u| u.machine.consent_given) {
            return;
        }
        self.auth_consent = true;
        for t in self.trees.values_mut() {
            for ui in t.auths.values_mut() {
                ui.machine.consent_given = true;
            }
        }
    }

    /// After a machine moved: publish its properties, make the application's session the same, and
    /// let the other Authentication controls follow it.
    fn auth_sync(&mut self, inst: u32, ctl: usize) {
        let Some(session) = self.trees.get(&inst).and_then(|t| t.auth(ctl)).map(|u| u.machine.session.clone()) else { return };
        let moved = self.auth.token() != session.token();
        self.auth = session.clone();
        if moved {
            self.auth_epoch += 1;
        }
        if let Some(t) = self.trees.get_mut(&inst) {
            t.sync_auth_props(ctl);
        }
        if moved {
            for (i, t) in self.trees.iter_mut() {
                let others: Vec<usize> = t.auths.keys().copied().filter(|c| !(*i == inst && *c == ctl)).collect();
                for c in others {
                    if let Some(ui) = t.auth_mut(c) {
                        ui.machine.adopt(&session);
                        ui.message.clear();
                    }
                    t.sync_auth_props(c);
                }
            }
        }
    }

    // ── the renderer reads ──────────────────────────────────────────────────

    /// Collect every tree's pending changes: `(instance, change)` in order.
    pub fn take_changes(&mut self) -> Vec<(u32, Change)> {
        let mut out = Vec::new();
        for (inst, t) in self.trees.iter_mut() {
            for c in t.take_changes() {
                out.push((*inst, c));
            }
        }
        out
    }

    pub fn has_changes(&self) -> bool {
        self.trees.values().any(FormTree::has_changes)
    }

    pub fn take_effects(&mut self) -> Vec<Effect> {
        std::mem::take(&mut self.effects)
    }

    pub fn take_outbox(&mut self) -> Vec<Outbound> {
        std::mem::take(&mut self.outbox)
    }

    // ── remote-bound grids (WASM-005 R13, T16) ──────────────────────────────

    /// Is `ctl` of `inst` a DataGrid the backend serves?
    pub fn is_remote_grid(&self, inst: u32, ctl: usize) -> bool {
        self.grids.contains_key(&(inst, ctl))
    }

    /// Send one call of a grid: an id of the grids' range, the frame to the outbox.
    fn grid_send(&mut self, inst: u32, ctl: usize, frame: Vec<u8>, op: GridOp) -> u32 {
        let id = self.next_grid_id;
        self.next_grid_id = self.next_grid_id.wrapping_add(1).max(crate::grid::ID_BASE);
        self.grid_calls.insert(id, GridCall { inst, ctl, op });
        self.outbox.push(Outbound::Request { id, frame });
        id
    }

    fn grid_set(&mut self, inst: u32, ctl: usize, prop: &str, value: &str) {
        let events = match self.trees.get_mut(&inst) {
            Some(t) => t.set(ctl, prop, value),
            None => return,
        };
        self.enqueue_requests(inst, events);
    }

    fn grid_rows(&self, inst: u32, ctl: usize) -> Vec<Vec<String>> {
        self.trees.get(&inst).map(|t| cobolt_forms::datagrid::parse_rows(&t.get(ctl, "Rows"))).unwrap_or_default()
    }

    fn grid_set_rows(&mut self, inst: u32, ctl: usize, rows: &[Vec<String>]) {
        let text = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
        self.grid_set(inst, ctl, "Rows", &text);
    }

    fn grid_pending(&self, inst: u32, ctl: usize, save: bool) -> bool {
        self.grid_calls.values().any(|c| c.inst == inst && c.ctl == ctl && matches!(c.op, GridOp::Save { .. }) == save)
    }

    /// The binding methods of a remote grid — `RefreshBinding`, `Save` / `CommitEdit`,
    /// `DiscardEdit`; `None` for any other method, which the tree answers as for every grid.
    ///
    /// A module's call is synchronous and the backend is not: `RefreshBinding()` answers the count
    /// the grid shows now and the rows arrive with the backend's answer; `Save()` answers `98`
    /// (pending) once the unit is on its way, and `CommitStatus`, `SavedRows`, `onSaved` or
    /// `onCommitError` carry the outcome (`specs/WASM-PARITY.md`).
    fn grid_method(&mut self, inst: u32, ctl: usize, name: &str) -> Option<Result<Option<String>, CmdError>> {
        match name.trim().to_ascii_uppercase().as_str() {
            "REFRESHBINDING" => {
                // One refresh at a time: a second request while one is on its way joins it.
                if !self.grid_pending(inst, ctl, false) {
                    let read = self.grids[&(inst, ctl)].read.clone();
                    let frame = crate::grid::read_frame(&read, 0, cobolt_wire::controls::MAX_WINDOW_ROWS);
                    self.grid_send(inst, ctl, frame, GridOp::Read { rows: Vec::new() });
                }
                Some(Ok(Some(self.grid_rows(inst, ctl).len().to_string())))
            }
            "SAVE" | "COMMITEDIT" => Some(Ok(Some(self.grid_save(inst, ctl)))),
            "DISCARDEDIT" => {
                let loaded = self.grids[&(inst, ctl)].loaded.clone();
                self.grid_set_rows(inst, ctl, &loaded);
                self.grid_set(inst, ctl, "CommitStatus", "00");
                self.grid_set(inst, ctl, "LastError", "");
                self.grid_set(inst, ctl, "_FailedCells", "");
                Some(Ok(Some("00".into())))
            }
            _ => None,
        }
    }

    /// `Save()`: the difference between what was loaded and what the grid shows, as one unit to the
    /// backend. Answers the status the grid holds once the call is on its way.
    fn grid_save(&mut self, inst: u32, ctl: usize) -> String {
        let grid = self.grids[&(inst, ctl)].clone();
        let shown = self.grid_rows(inst, ctl);
        if !grid.writable {
            // A grid that does not write back writes nothing, as on the desktop.
            self.grid_set(inst, ctl, "CommitStatus", "00");
            self.grid_set(inst, ctl, "SavedRows", "0");
            return "00".into();
        }
        if self.grid_pending(inst, ctl, true) {
            return "98".into();
        }
        let changes = match crate::grid::plan_changes(&grid, &shown) {
            Ok(c) => c,
            Err(message) => {
                self.grid_failed(inst, ctl, "91", &message, None);
                return "91".into();
            }
        };
        if changes.is_empty() {
            self.grid_set(inst, ctl, "CommitStatus", "00");
            self.grid_set(inst, ctl, "LastError", "");
            self.grid_set(inst, ctl, "SavedRows", "0");
            return "00".into();
        }
        let limit = cobolt_wire::controls::MAX_CHANGES;
        if changes.len() > limit {
            let message = format!("the save carries {} changes; the backend takes at most {limit} in one unit", changes.len());
            self.grid_failed(inst, ctl, "92", &message, None);
            return "92".into();
        }
        let frame = crate::grid::save_frame(&grid.save, &changes.frames);
        self.grid_send(inst, ctl, frame, GridOp::Save { changes: changes.len(), rows: changes.rows, shown });
        self.grid_set(inst, ctl, "CommitStatus", "98");
        self.grid_set(inst, ctl, "LastError", "the save is on its way to the backend");
        "98".into()
    }

    /// A unit that failed: the status and the message, the grid put back as loaded, the refused cell
    /// marked (`row,column` from 1), `onCommitError` raised.
    fn grid_failed(&mut self, inst: u32, ctl: usize, code: &str, message: &str, mark: Option<(usize, usize)>) {
        let loaded = self.grids.get(&(inst, ctl)).map(|g| g.loaded.clone()).unwrap_or_default();
        self.grid_set_rows(inst, ctl, &loaded);
        self.grid_set(inst, ctl, "CommitStatus", code);
        self.grid_set(inst, ctl, "LastError", message);
        self.grid_set(inst, ctl, "SavedRows", "0");
        let mark = mark.map(|(row, col)| format!("{},{}", row + 1, col + 1)).unwrap_or_default();
        self.grid_set(inst, ctl, "_FailedCells", &mark);
        self.enqueue_requests(inst, vec![EventReq { ctl, event: "onCommitError" }]);
    }

    /// The backend answered a remote grid's call `id` (or the connection failed it: the frame then
    /// carries the error).
    pub fn grid_answer(&mut self, id: u32, frame: Vec<u8>) {
        let Some(call) = self.grid_calls.remove(&id) else { return };
        let (inst, ctl) = (call.inst, call.ctl);
        if !self.grids.contains_key(&(inst, ctl)) {
            return; // the form closed meanwhile
        }
        let answer = crate::grid::parse_answer(&frame);
        match call.op {
            GridOp::Read { mut rows } => match answer {
                crate::grid::Answer::Error { message, .. } => self.grid_unreadable(inst, ctl, &message),
                crate::grid::Answer::Result(v) => {
                    let w = crate::grid::parse_window(&v);
                    if w.status != "00" {
                        self.grid_unreadable(inst, ctl, &w.message);
                        return;
                    }
                    let got = w.rows.len();
                    rows.extend(w.rows);
                    if crate::grid::last_window(got, rows.len(), w.total) {
                        self.grid_set_rows(inst, ctl, &rows);
                        self.grid_set(inst, ctl, "LastError", "");
                        if let Some(g) = self.grids.get_mut(&(inst, ctl)) {
                            g.loaded = rows;
                        }
                    } else {
                        let read = self.grids[&(inst, ctl)].read.clone();
                        let frame = crate::grid::read_frame(&read, rows.len() as u64, cobolt_wire::controls::MAX_WINDOW_ROWS);
                        self.grid_send(inst, ctl, frame, GridOp::Read { rows });
                    }
                }
            },
            GridOp::Save { changes, rows: blame, shown } => match answer {
                crate::grid::Answer::Error { class, code, message } => {
                    if crate::grid::may_retry(&class, code) {
                        // The backend was not reached, or is busy: the changes stay for the next Save().
                        self.grid_set(inst, ctl, "CommitStatus", "90");
                        self.grid_set(inst, ctl, "LastError", &format!("the backend did not take the save: {message}"));
                        self.grid_set(inst, ctl, "SavedRows", "0");
                    } else {
                        let code = if class == "validation" || class == "limit" { "92" } else { "90" };
                        let mark = blame.iter().flatten().next().map(|row| (*row, 0));
                        self.grid_failed(inst, ctl, code, &message, mark);
                    }
                }
                crate::grid::Answer::Result(v) => {
                    let s = crate::grid::parse_save(&v);
                    if s.status == "00" {
                        if let Some(g) = self.grids.get_mut(&(inst, ctl)) {
                            g.loaded = shown;
                        }
                        self.grid_set(inst, ctl, "CommitStatus", "00");
                        self.grid_set(inst, ctl, "LastError", "");
                        self.grid_set(inst, ctl, "SavedRows", &changes.to_string());
                        self.grid_set(inst, ctl, "_FailedCells", "");
                        self.enqueue_requests(inst, vec![EventReq { ctl, event: "onSaved" }]);
                    } else {
                        // The backend names the field it refused (`CUST-NAME: …`): that cell carries the mark.
                        let fields = self.grids[&(inst, ctl)].fields.clone();
                        let named_col = s.message.split_once(':').and_then(|(f, _)| fields.iter().position(|x| x.eq_ignore_ascii_case(f.trim())));
                        let mark = s.failed_change.checked_sub(1).and_then(|i| blame.get(i)).copied().flatten().map(|row| (row, named_col.unwrap_or(0)));
                        let code = if s.status.is_empty() { "90".to_owned() } else { s.status.clone() };
                        self.grid_failed(inst, ctl, &code, &s.message, mark);
                    }
                }
            },
        }
    }

    /// A refresh the backend refused or could not serve: an empty grid, and why, in `LastError`.
    fn grid_unreadable(&mut self, inst: u32, ctl: usize, message: &str) {
        self.grid_set_rows(inst, ctl, &[]);
        self.grid_set(inst, ctl, "LastError", message);
        if let Some(g) = self.grids.get_mut(&(inst, ctl)) {
            g.loaded.clear();
        }
    }

    /// The state of every instance, for tests: `{"<inst>": {"form": …, "controls": {…}}}`.
    pub fn snapshot(&self) -> serde_json::Value {
        let mut m = serde_json::Map::new();
        for (inst, t) in &self.trees {
            let mut o = serde_json::Map::new();
            o.insert("form".into(), t.form_name.clone().into());
            o.insert("controls".into(), t.snapshot());
            m.insert(inst.to_string(), serde_json::Value::Object(o));
        }
        serde_json::Value::Object(m)
    }
}

/// Is `event` (the text a handler run is described by: `onTick`, or `TMR-REFRESH onTick`) a Timer's tick?
fn is_timer_tick(event: &str) -> bool {
    event.split_whitespace().last().is_some_and(|w| w.eq_ignore_ascii_case("ontick"))
}

/// The steps of a [`Host`] that its own tests take directly, for the player's view tests, which draw
/// what a form becomes (the `testing` feature; DESKTOP-WASM-001 T27).
#[cfg(any(test, feature = "testing"))]
pub mod testing {
    use super::{CmdError, Host, Path};

    /// Opens form `form` as instance `inst`, with no opener and no parameters.
    pub fn create_tree(h: &mut Host, inst: u32, form: usize) -> Result<(), String> {
        h.create_tree(inst, form, None, Vec::new())
    }

    /// A `SET` the module sends.
    pub fn cmd_set(h: &mut Host, path: &Path<'_>, value: &str) -> Result<(), CmdError> {
        h.cmd_set(path, value)
    }

    /// Instance `inst` released.
    pub fn destroy(h: &mut Host, inst: u32) {
        h.destroy(inst)
    }
}

#[cfg(test)]
mod automatic_tests;

#[cfg(test)]
mod graphics_tests;

#[cfg(test)]
mod auth_tests;
#[cfg(test)]
mod shell_tests;
#[cfg(test)]
mod link_tests;
#[cfg(test)]
mod description_tests;
#[cfg(test)]
mod layer_tests;
#[cfg(test)]
mod params_tests;
#[cfg(test)]
mod raise_tests;
#[cfg(test)]
mod long_args_tests;
#[cfg(test)]
mod aws_tests;
#[cfg(test)]
mod sql_tests;
#[cfg(test)]
mod rest_tests;
#[cfg(test)]
mod kb_tests;
#[cfg(test)]
mod agent_tests;
#[cfg(test)]
mod partiql_tests;
#[cfg(test)]
mod scripted_tests;
#[cfg(test)]
mod viewer_tests;
#[cfg(test)]
mod insight_tests;
#[cfg(test)]
mod window_tests;
#[cfg(test)]
mod unhandled_tests;
#[cfg(test)]
mod resize_tests;
#[cfg(test)]
mod unreachable_tests;
mod streams;
#[cfg(test)]
mod streams_tests;
#[cfg(test)]
mod backend_version_tests;
#[cfg(test)]
mod numeric_tests;
#[cfg(test)]
mod nav_tests;
#[cfg(test)]
mod super_tests;
#[cfg(test)]
mod handle_tests;

#[derive(Debug)]
enum Target {
    App,
    Ctl { inst: u32, idx: usize },
    /// `super::` in a window another window opened: the replica of that form (WASM-011 R11).
    Remote,
    /// A layer of a form instance (A9), by its index in the stack.
    Layer { inst: u32, layer: usize },
}

/// A layer write the program cannot make: `Name` is read-only (`-2`, A9); an unknown property is an unknown target.
fn layer_error(e: crate::tree::LayerWriteError) -> CmdError {
    match e {
        crate::tree::LayerWriteError::ReadOnly(m) => CmdError::Bad(m),
        crate::tree::LayerWriteError::Unknown(m) => CmdError::Unknown(m),
    }
}

#[derive(Debug)]
pub enum CmdError {
    Unknown(String),
    Refused(String),
    Bad(String),
    /// The call went to a worker; nothing is wrong (WASM-018 T30).
    Deferred,
}
