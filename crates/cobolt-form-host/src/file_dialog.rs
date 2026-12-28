// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Non-blocking native file dialogs.
//!
//! A **synchronous** `rfd::FileDialog::pick_file()` runs a nested macOS modal
//! event loop. When called from inside the egui frame (which already runs inside
//! winit's event handler) that re-enters the event loop, and winit 0.30 aborts
//! the process with *"tried to handle event while another event is currently
//! being handled"*.
//!
//! Instead we drive `rfd::AsyncFileDialog` on a worker thread (rfd shows the
//! panel on the main run loop between frames, so nothing is nested) and deliver
//! the result through a keyed inbox that the UI polls on later frames.
//!
//! Shared by every form host (spec 042 R25) — moved here from `cobolt-cli` so
//! run-form and compiled applications get the same dialog capability
//! (open **and** save, filters, directory, suggested name). `cobolt-ide`
//! keeps its own IDE-side copy: the IDE is not a form host and does not
//! depend on this crate.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Mutex, OnceLock};

type Pending = HashMap<String, Receiver<Option<PathBuf>>>;

fn pending() -> &'static Mutex<Pending> {
    static P: OnceLock<Mutex<Pending>> = OnceLock::new();
    P.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Describes a file dialog to open.
#[derive(Clone, Default)]
pub struct DialogSpec {
    save: bool,
    folder: bool,
    filters: Vec<(String, Vec<String>)>,
    directory: Option<PathBuf>,
    file_name: Option<String>,
}

impl DialogSpec {
    /// An "open / pick file" dialog.
    pub fn open() -> Self {
        Self::default()
    }
    /// A "save file" dialog.
    #[allow(dead_code)]
    pub fn save() -> Self {
        Self {
            save: true,
            ..Self::default()
        }
    }
    /// A "choose a folder" dialog.
    pub fn folder() -> Self {
        Self { folder: true, ..Self::default() }
    }
    /// Add a named extension filter (e.g. `("COBOL", &["cbl","cob"])`).
    #[allow(dead_code)]
    pub fn filter(mut self, name: &str, exts: &[&str]) -> Self {
        self.filters.push((
            name.to_owned(),
            exts.iter().map(|s| s.to_string()).collect(),
        ));
        self
    }
    /// Start the dialog in this directory.
    #[allow(dead_code)]
    pub fn directory(mut self, dir: impl Into<PathBuf>) -> Self {
        self.directory = Some(dir.into());
        self
    }
    /// Suggested file name (save dialogs).
    #[allow(dead_code)]
    pub fn file_name(mut self, name: impl Into<String>) -> Self {
        self.file_name = Some(name.into());
        self
    }
}

/// The answers a headless script queued (DESKTOP-WASM-001 R28, the `answer` step): each dialog
/// that opens takes the next one instead of showing a panel, so a scripted run never waits on a
/// person. `None` is a cancel.
fn scripted() -> &'static Mutex<std::collections::VecDeque<Option<PathBuf>>> {
    static S: OnceLock<Mutex<std::collections::VecDeque<Option<PathBuf>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(std::collections::VecDeque::new()))
}

/// Queues `answer` for the next dialog to open: a path picked, or `None` for a cancel.
pub fn queue_answer(answer: Option<PathBuf>) {
    scripted().lock().unwrap_or_else(|e| e.into_inner()).push_back(answer);
}

/// What each program's dialog a script answered asked for, in order (DESKTOP-WASM-001 T32): the
/// headless report lists them, so two hosts can be shown to ask the same.
fn asked() -> &'static Mutex<Vec<serde_json::Value>> {
    static A: OnceLock<Mutex<Vec<serde_json::Value>>> = OnceLock::new();
    A.get_or_init(|| Mutex::new(Vec::new()))
}

/// The program dialogs the script answered since the last call: `kind` (`open`, `save`, `folder`),
/// `title`, `filters` (`[[description, [extensions]]]`), `directory` and `file_name`.
pub fn take_asked() -> Vec<serde_json::Value> {
    std::mem::take(&mut *asked().lock().unwrap_or_else(|e| e.into_inner()))
}

/// Drops the queued answers no dialog took, and says how many there were.
pub fn clear_answers() -> usize {
    let mut q = scripted().lock().unwrap_or_else(|e| e.into_inner());
    let left = q.len();
    q.clear();
    left
}

fn next_answer() -> Option<Option<PathBuf>> {
    scripted().lock().unwrap_or_else(|e| e.into_inner()).pop_front()
}

/// Whether a dialog started under `key` is still open (awaiting the user).
pub fn is_open(key: &str) -> bool {
    pending().lock().unwrap().contains_key(key)
}

/// Begin a native dialog under `key`. Safe to call from inside the egui frame —
/// it never nests the OS event loop. Poll [`take`] on later frames for the
/// result. A no-op if a dialog under `key` is already open.
///
/// `ctx` is the egui context to wake when the user finishes: the worker thread
/// calls `request_repaint` so the polling UI actually runs a frame and collects
/// the result, even on an idle window.
pub fn begin(ctx: &egui::Context, key: &str, spec: DialogSpec) {
    let trace = crate::diagnostics::frame_diagnostics_enabled();
    if is_open(key) {
        // Silent on purpose — a second press while the panel is up must not
        // stack a second panel — but never silent in the trace: this early
        // return is exactly what "the button does nothing" looks like from
        // outside (operator, 2026-10-06: Viewer Save As opened no dialog).
        if trace {
            eprintln!("[prc] file dialog {key}: NOT opened — one under this key is still open (unanswered)");
        }
        return;
    }
    if trace {
        eprintln!(
            "[prc] file dialog {key}: opening {} panel (name {:?}, folder {:?})",
            if spec.folder { "Folder" } else if spec.save { "Save" } else { "Open" },
            spec.file_name,
            spec.directory
        );
    }
    let (tx, rx) = std::sync::mpsc::channel();
    if let Some(answer) = next_answer() {
        if trace {
            eprintln!("[prc] file dialog {key}: answered by the script ({answer:?})");
        }
        let _ = tx.send(answer);
        pending().lock().unwrap().insert(key.to_owned(), rx);
        ctx.request_repaint();
        return;
    }
    let ctx = ctx.clone();
    let traced_key = key.to_owned();
    std::thread::spawn(move || {
        let mut dlg = rfd::AsyncFileDialog::new();
        for (name, exts) in &spec.filters {
            let refs: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
            dlg = dlg.add_filter(name, &refs);
        }
        if let Some(dir) = &spec.directory {
            dlg = dlg.set_directory(dir);
        }
        if let Some(name) = &spec.file_name {
            dlg = dlg.set_file_name(name);
        }
        let handle = if spec.folder {
            pollster::block_on(dlg.pick_folder())
        } else if spec.save {
            pollster::block_on(dlg.save_file())
        } else {
            pollster::block_on(dlg.pick_file())
        };
        let answer = handle.map(|h| h.path().to_path_buf());
        if trace {
            match &answer {
                Some(p) => eprintln!("[prc] file dialog {traced_key}: answered {}", p.display()),
                None => eprintln!("[prc] file dialog {traced_key}: dismissed"),
            }
        }
        let _ = tx.send(answer);
        ctx.request_repaint();
    });
    pending().lock().unwrap().insert(key.to_owned(), rx);
}

/// Stop waiting for the dialog under `key`, answered or not.
///
/// For a form that goes away while its panel is up: nothing will ever
/// [`take`] that answer, so without this the key stays "open" for the rest
/// of the run and every later [`begin`] under it — the next Save As on a
/// Viewer of the same id — returns without opening anything. The panel
/// itself, if still on screen, answers into a receiver that is gone, which
/// is harmless.
pub fn forget(key: &str) {
    if pending().lock().unwrap().remove(key).is_some() && crate::diagnostics::frame_diagnostics_enabled() {
        eprintln!("[prc] file dialog {key}: forgotten — the form that opened it is gone");
    }
}

/// Test hook: a dialog under `key` that is up and not yet answered. Keep the
/// returned sender alive for as long as the dialog should stay open.
#[cfg(test)]
pub fn open_for_test(key: &str) -> std::sync::mpsc::Sender<Option<PathBuf>> {
    let (tx, rx) = std::sync::mpsc::channel();
    pending().lock().unwrap().insert(key.to_owned(), rx);
    tx
}

/// Test hook: behave as if a dialog under `key` had just closed with `answer`,
/// so a test can drive what happens next without an OS dialog.
#[cfg(test)]
pub fn answer_for_test(key: &str, answer: Option<PathBuf>) {
    let (tx, rx) = std::sync::mpsc::channel();
    let _ = tx.send(answer);
    pending().lock().unwrap().insert(key.to_owned(), rx);
}

/// Poll a dialog started under `key`:
/// * `Some(Some(path))` — the user picked a file,
/// * `Some(None)` — the user cancelled,
/// * `None` — still open (or never started).
pub fn take(key: &str) -> Option<Option<PathBuf>> {
    let mut map = pending().lock().unwrap();
    let result = match map.get(key) {
        Some(rx) => match rx.try_recv() {
            Ok(result) => Some(result),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => Some(None),
        },
        None => return None,
    };
    map.remove(key);
    result
}

/// Open the native dialog a COBOL program asked for (`COBOL-OPEN-FILE-DIALOG`,
/// `-SAVE-FILE-DIALOG`, `-FOLDER-DIALOG`) and send the chosen path — or `None`
/// on cancel — to the program, which is waiting on `reply`. Runs on a worker
/// thread for the same reason [`begin`] does: a synchronous dialog from inside
/// the frame would nest the OS event loop.
pub fn answer_program(
    kind: cobolt_runtime::form_host::FileDialogKind,
    title: String,
    filters: Vec<(String, Vec<String>)>,
    directory: Option<String>,
    file_name: Option<String>,
    reply: std::sync::mpsc::Sender<Option<String>>,
) {
    use cobolt_runtime::form_host::FileDialogKind;
    if let Some(answer) = next_answer() {
        let kind_name = match kind {
            FileDialogKind::Open => "open",
            FileDialogKind::Save => "save",
            FileDialogKind::Folder => "folder",
        };
        asked().lock().unwrap_or_else(|e| e.into_inner()).push(serde_json::json!({
            "kind": kind_name,
            "title": title,
            "filters": filters,
            "directory": directory,
            "file_name": file_name,
        }));
        let _ = reply.send(answer.map(|p| p.to_string_lossy().into_owned()));
        return;
    }
    std::thread::spawn(move || {
        let mut dlg = rfd::AsyncFileDialog::new();
        if !title.is_empty() {
            dlg = dlg.set_title(&title);
        }
        for (name, exts) in &filters {
            let refs: Vec<&str> = exts.iter().map(|s| s.as_str()).collect();
            dlg = dlg.add_filter(name, &refs);
        }
        if let Some(dir) = &directory {
            dlg = dlg.set_directory(dir);
        }
        if let Some(name) = &file_name {
            dlg = dlg.set_file_name(name);
        }
        let handle = match kind {
            FileDialogKind::Open => pollster::block_on(dlg.pick_file()),
            FileDialogKind::Save => pollster::block_on(dlg.save_file()),
            FileDialogKind::Folder => pollster::block_on(dlg.pick_folder()),
        };
        let _ = reply.send(handle.map(|h| h.path().to_string_lossy().into_owned()));
    });
}
