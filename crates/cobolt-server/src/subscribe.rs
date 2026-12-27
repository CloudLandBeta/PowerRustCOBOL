// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 §13: the Backend delivers its **subscriptions** ([`cobolt_insight::subscribe`]): a page of an insight, as files
//! in a folder, read once for each recipient as that recipient, and handed to a program of the developer's when the
//! subscription names one: what sends them, by e-mail for one, is theirs.
//!
//! - **On schedule:** a running server looks every minute for the runs that are due and makes them one at a time, each a
//!   `delivery` record in the log. One that fails is tried again later each time ([`pause`]), while it is not late.
//! - **On command:** the operator's `insight deliver <subscription>` makes one now and leaves the schedule as it was, and
//!   `insight subscriptions` lists them. Both are [`command`], from `rcrun` and from the installed Backend.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_insight::operate::{audit_print, PrintRun};
use cobolt_insight::print::Job;
use cobolt_insight::service::Drafts;
use cobolt_insight::subscribe::{self, clock_text, Deliver, Last, Minute, Recipient, Run, State};

use crate::backend::{Backend, ExportedProgram};
use crate::engine::{Engine, ExecOptions, WRITE_PAGES};
use crate::log::LogRecord;
use crate::print::{count, read_as};
use crate::refresh::{pause, Opened, EVERY};
use crate::serve::Shared;

/// What one run made.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Delivered {
    pub version: String,
    pub page: String,
    pub rows: usize,
    /// None for an alert with nothing to say.
    pub files: Vec<PathBuf>,
    pub sheets: usize,
    /// Whether the alert's condition holds.
    pub held: bool,
    /// What is not in the files as asked, a line for each.
    pub said: Vec<String>,
    /// The program that was handed the files and ended well.
    pub sent_by: Option<String>,
}

/// Makes `run` now: the page read as its recipient, its files written, and handed to the subscription's program. An alert whose condition does not hold, or
/// that `told` says was delivered and has held since, writes none. `language` is for a subscription that names none.
#[allow(clippy::too_many_arguments)]
pub fn deliver(engine: &dyn Engine, backend: &Backend, drafts: bool, root: &Path, run: &Run, language: &str, told: bool, cancel: &Arc<AtomicBool>) -> Result<Delivered, String> {
    let (s, who) = (&run.subscription, &run.recipient);
    // Before anything is read: a name that is wrong is wrong at the first run, not after the first alert.
    if let Some(name) = &s.deliver {
        sender(backend, name)?;
    }
    let folder = s.folder_of(root, who, run.slot);
    let mut job = Job::open(root, &s.asked(folder.clone(), run.slot), if drafts { Drafts::Served } else { Drafts::Refused })?;
    read_as(engine, backend, drafts, &mut job, &who.name, &who.groups, who.claims.clone().into_iter().collect(), cancel)?;
    let mut done = Delivered { version: job.version().to_string(), page: job.page().id.clone(), rows: job.rows(), ..Delivered::default() };
    if let Some(when) = &s.when {
        done.held = when.holds(&job.tables())?;
        if !done.held || told {
            return Ok(done);
        }
    }
    // The run was stopped while the last answer came: nobody waits for it any more.
    if cancel.load(Ordering::SeqCst) {
        return Err("The delivery was stopped.".into());
    }
    let made = make_folder(&folder)?;
    match s.format {
        Deliver::Pdf => {
            let mut written = Vec::new();
            job.write(WRITE_PAGES, &who.name, s.language.as_deref().unwrap_or(language), &mut written)?;
            done.sheets = written.iter().map(|w| w.sheets).sum();
            done.said = written.iter().flat_map(|w| w.problems.clone()).collect();
            done.files = written.into_iter().map(|w| w.path).collect();
        }
        Deliver::Data(format) => {
            done.files = job.write_data(format)?;
            done.said = job.left_out();
        }
    }
    made.give(&done.files);
    if let Some(name) = &s.deliver {
        let page = job.page().name.clone();
        send(engine, backend, name, &subscribe::delivery(run, &done.version, &page, done.rows, &done.files)?, cancel)?;
        done.sent_by = Some(name.trim().to_ascii_uppercase());
    }
    Ok(done)
}

/// Runs the developer's program `name` with `record`, its one parameter. It has no caller, so no claim: whom the files are
/// for is in the record. A program that ends with `WS-FAIL`, or with a fault, did not send them.
fn send(engine: &dyn Engine, backend: &Backend, name: &str, record: &serde_json::Value, cancel: &Arc<AtomicBool>) -> Result<(), String> {
    let prog = sender(backend, name)?;
    engine.execute(prog, &[record.to_string()], ExecOptions::plain(cancel.clone(), Duration::from_secs(30))).map(|_| ()).map_err(|e| format!("{}: {}", prog.sig.name, e.message))
}

/// The program a subscription's `deliver` names, which takes `INSIGHT-DELIVERY` and nothing else.
fn sender<'a>(backend: &'a Backend, name: &str) -> Result<&'a Arc<ExportedProgram>, String> {
    use cobolt_wire::layout::Kind;
    let prog = backend.internal_program(name).ok_or_else(|| {
        format!("{name} is not a program this Backend can deliver with: write it in backend/src, give it an [[export]] with internal = true in backend/exports.toml, and build the Backend again")
    })?;
    let fits = match &prog.sig.params[..] {
        [one] => matches!(&one.layout.kind, Kind::Group { children } if children.iter().map(|c| c.name.to_ascii_uppercase()).eq(subscribe::DELIVERY_LAYOUT.iter().map(|n| n.to_string()))),
        _ => false,
    };
    if fits { Ok(prog) } else { Err(format!("{} does not take INSIGHT-DELIVERY, of backend/generated/insights/INSIGHT-DELIVERY.cpy, as its one parameter", prog.sig.name)) }
}

/// The folders a run made. The operator's command may run as another user than the Backend, which has to write there next
/// time: they and their files are given to the owner of the folder they are in.
struct Made {
    folders: Vec<PathBuf>,
}

fn make_folder(folder: &Path) -> Result<Made, String> {
    let folders = folder.ancestors().take_while(|f| !f.exists()).map(Path::to_path_buf).collect();
    std::fs::create_dir_all(folder).map_err(|e| format!("{} cannot be made: {e}", folder.display()))?;
    Ok(Made { folders })
}

impl Made {
    #[cfg(unix)]
    fn give(&self, files: &[PathBuf]) {
        use std::os::unix::fs::{chown, MetadataExt};
        let of = self.folders.last().or(files.first()).and_then(|f| f.parent()).and_then(|f| std::fs::metadata(f).ok());
        if let Some(of) = of {
            for path in self.folders.iter().chain(files) {
                // Refused to anybody but the superuser, who is the one it is for.
                let _ = chown(path, Some(of.uid()), Some(of.gid()));
            }
        }
    }

    #[cfg(not(unix))]
    fn give(&self, _files: &[PathBuf]) {}
}

/// Now, on this computer's clock.
#[cfg(unix)]
pub fn local_minute() -> Minute {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    let time = now as libc::time_t;
    // SAFETY: both pointers are to values of this function, and `tm` is plain integers and a pointer nobody reads.
    let offset = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&time, &mut tm).is_null() { 0 } else { tm.tm_gmtoff }
    };
    #[allow(clippy::unnecessary_cast)]
    (now as i64 + offset as i64).div_euclid(60)
}

/// Now, on this computer's clock.
#[cfg(windows)]
pub fn local_minute() -> Minute {
    // SAFETY: the structure is plain integers, filled by the call.
    let t = unsafe {
        let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = std::mem::zeroed();
        windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t);
        t
    };
    subscribe::clock_minute(&format!("{:04}-{:02}-{:02} {:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute)).unwrap_or(0)
}

/// The log's `delivery` record of one run. A recipient's claims are not in it.
pub fn record(run: &Run, outcome: &Result<Delivered, String>, took: Duration) -> LogRecord {
    let mut r = LogRecord::new("delivery");
    r.subscription = Some(run.subscription.name.clone());
    r.subject = Some(run.recipient.name.clone());
    r.insight = Some(run.subscription.insight.clone());
    r.duration_ms = Some(took.as_secs_f64() * 1000.0);
    match outcome {
        Ok(d) => {
            r.version = Some(d.version.clone());
            r.page = Some(d.page.clone());
            r.rows = Some(d.rows as u64);
            r.outcome = Some("ok".into());
            let made = count(d.files.len(), "file");
            r.note = Some(match &d.sent_by {
                _ if d.files.is_empty() => NOTHING.into(),
                Some(program) => format!("{made}, sent by {program}"),
                None => made,
            });
        }
        Err(why) => {
            r.outcome = Some("error".into());
            r.note = Some(why.clone());
        }
    }
    r
}

const NOTHING: &str = "nothing to say";

/// A running server's subscriptions: every [`EVERY`], each due run in turn, until the server stops.
pub(crate) async fn run_loop(shared: Arc<Shared>, root: PathBuf) {
    let mut stop = shared.shutdown.clone();
    let timeout = Duration::from_millis(shared.cfg.limits.long_call_timeout_ms.max(shared.cfg.limits.call_timeout_ms));
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // Held for as long as this runs, with what was delivered. It is kept here too: were its file not to be written, no
    // run would be made again every minute.
    let mut mine: Option<(std::fs::File, State)> = None;
    let mut failing: HashMap<(String, String, Minute), (u32, Instant)> = HashMap::new();
    // What is wrong with the files is said once, not every minute: what was said in the last one, and in this one.
    let (mut said, mut noted) = (Vec::new(), Vec::new());
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = stop.changed() => return,
        }
        if *stop.borrow() {
            return;
        }
        said.clear();
        said.append(&mut noted);
        let mut wrong = |why: String| {
            if !said.contains(&why) {
                let mut r = LogRecord::new("delivery");
                r.outcome = Some("error".into());
                r.note = Some(why.clone());
                shared.sink.emit(&r);
            }
            noted.push(why);
        };
        let all = match subscribe::read(&root) {
            Ok(all) => all,
            Err(e) => {
                wrong(e);
                continue;
            }
        };
        if all.is_empty() && mine.is_none() {
            continue;
        }
        if mine.is_none() {
            match take(&root) {
                Ok(taken) => mine = taken,
                Err(e) => wrong(e),
            }
        }
        let Some((_, state)) = &mut mine else { continue };
        let now = local_minute();
        let before = state.clone();
        state.keep_up(&all, now);
        if *state != before {
            if let Err(e) = state.write(&root) {
                wrong(e);
            }
        }
        let due = subscribe::due(&all, state, now);
        failing.retain(|(s, r, slot), _| due.iter().any(|d| d.subscription.name == *s && d.recipient.name == *r && d.slot == *slot));
        for run in due {
            if *stop.borrow() {
                return;
            }
            let (name, who) = (run.subscription.name.clone(), run.recipient.name.clone());
            let which = (name.clone(), who.clone(), run.slot);
            if failing.get(&which).is_some_and(|(_, again)| Instant::now() < *again) {
                continue;
            }
            // One at a time, and within the server's limit of calls, as a refresh is.
            let Ok(_permit) = shared.calls.clone().acquire_owned().await else { return };
            let started = Instant::now();
            let was = state.of(&name, &who).cloned().unwrap_or_default();
            let cancel = Arc::new(AtomicBool::new(false));
            let (engine, backend, folder, r, c) = (shared.engine.clone(), shared.backend.clone(), root.clone(), run.clone(), cancel.clone());
            let work = tokio::task::spawn_blocking(move || deliver(engine.as_ref(), &backend, false, &folder, &r, "en-US", was.held, &c));
            let outcome = match tokio::time::timeout(timeout, work).await {
                Ok(Ok(r)) => r,
                Ok(Err(_)) => Err("The delivery failed unexpectedly.".to_string()),
                Err(_) => {
                    cancel.store(true, Ordering::SeqCst);
                    Err(format!("The delivery ran over its time limit of {} ms and was stopped.", timeout.as_millis()))
                }
            };
            shared.sink.emit(&record(&run, &outcome, started.elapsed()));
            let slot = clock_text(run.slot);
            let last = match &outcome {
                Ok(d) => {
                    failing.remove(&which);
                    let made = if d.files.is_empty() { NOTHING } else { "delivered" };
                    Last { held: d.held, outcome: format!("{made}, for {slot}"), slot }
                }
                Err(why) => {
                    let times = failing.get(&which).map_or(1, |(n, _)| n.saturating_add(1));
                    failing.insert(which, (times, Instant::now() + pause(times)));
                    Last { outcome: format!("failed, for {slot}: {why}"), ..was }
                }
            };
            state.set(&name, &who, last);
            if let Err(e) = state.write(&root) {
                wrong(e);
            }
        }
    }
}

/// The subscriptions of `root` for this server alone, with what was delivered last; `None` while another has them.
fn take(root: &Path) -> Result<Option<(std::fs::File, State)>, String> {
    let path = root.join(subscribe::LOCK_FILE);
    let cannot = |e: std::io::Error| format!("{} cannot be locked: {e}", subscribe::LOCK_FILE);
    std::fs::create_dir_all(path.parent().unwrap_or(root)).map_err(cannot)?;
    let lock = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(false).open(&path).map_err(cannot)?;
    match lock.try_lock() {
        Ok(()) => Ok(Some((lock, State::read(root)?))),
        Err(std::fs::TryLockError::WouldBlock) => Ok(None),
        Err(std::fs::TryLockError::Error(e)) => Err(cannot(e)),
    }
}

fn usage(program: &str) -> String {
    format!("usage: {program} insight subscriptions [--folder DIR]\n       {program} insight deliver <subscription> [--to RECIPIENT] [--reason TEXT] [--folder DIR] [--env-file FILE]")
}

/// `insight subscriptions` and `insight deliver …`: `verb`, and `args`, what follows it. `open` loads the Backend of the
/// folder, and `language` is what the sheets are written in when a subscription names none. Exit codes: 0 done, 1
/// refused or failed, 2 a usage error.
#[allow(clippy::too_many_arguments)]
pub fn command(
    program: &str,
    default_root: Option<&Path>,
    verb: &str,
    args: &[String],
    actor: &str,
    language: &dyn Fn(&Path) -> String,
    open: &dyn Fn(&Path) -> Result<Opened, String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let list = verb == "subscriptions";
    let (mut name, mut to, mut folder, mut env_file, mut reason) = (None::<String>, None::<String>, None::<PathBuf>, None::<PathBuf>, String::new());
    let mut it = args.iter();
    let mut wrong = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "-h" | "--help" => {
                let _ = writeln!(out, "{}", usage(program));
                return 0;
            }
            "--folder" | "--to" | "--reason" | "--env-file" if !list || a == "--folder" => {
                let Some(v) = it.next() else {
                    wrong = Some(format!("{a} needs a value."));
                    break;
                };
                match a.as_str() {
                    "--folder" => folder = Some(PathBuf::from(v)),
                    "--to" => to = Some(v.clone()),
                    // The service's environment file: its connections' passwords and its services' keys.
                    "--env-file" => env_file = Some(PathBuf::from(v)),
                    _ => reason = v.clone(),
                }
            }
            other if list || other.starts_with('-') || name.is_some() => {
                wrong = Some(format!("{other} is not what insight {verb} takes."));
                break;
            }
            other => name = Some(other.to_string()),
        }
    }
    if wrong.is_none() && !list && name.is_none() {
        wrong = Some("Name the subscription to deliver.".into());
    }
    let root = folder.or_else(|| default_root.map(Path::to_path_buf));
    if wrong.is_none() && root.is_none() {
        wrong = Some("--folder names the folder.".into());
    }
    if let Some(why) = wrong {
        let _ = writeln!(err, "{why}\n{}", usage(program));
        return 2;
    }
    // Loading a Backend enters its folder; the path of the command line is the operator's.
    let root = std::env::current_dir().unwrap_or_default().join(root.unwrap_or_default());
    let mut failed = |why: String| {
        let _ = writeln!(err, "{why}");
        1
    };
    let all = match subscribe::read(&root) {
        Ok(all) => all,
        Err(e) => return failed(e),
    };
    let Some(name) = name else {
        return match State::read(&root) {
            Ok(state) => {
                listed(&all, &state, local_minute(), out);
                0
            }
            Err(e) => failed(e),
        };
    };
    let Some(s) = all.iter().find(|s| s.name.eq_ignore_ascii_case(&name)) else {
        let names: Vec<&str> = all.iter().map(|s| s.name.as_str()).collect();
        return failed(if names.is_empty() { format!("{} has no subscription.", root.join(subscribe::FILE).display()) } else { format!("There is no subscription {name}. There are {}.", names.join(", ")) });
    };
    let recipients: Vec<&Recipient> = s.recipients.iter().filter(|r| to.as_ref().is_none_or(|t| r.name == *t)).collect();
    if recipients.is_empty() {
        return failed(format!("{} is not a recipient of {}.", to.unwrap_or_default(), s.name));
    }
    if let Some(Err(e)) = env_file.map(|f| crate::service::apply_env_file(&f)) {
        return failed(e);
    }
    let opened = match open(&root) {
        Ok(o) => o,
        Err(e) => return failed(e),
    };
    let language = language(&root);
    let mut code = 0;
    let slot = local_minute();
    for r in recipients {
        let run = Run { subscription: s.clone(), recipient: r.clone(), slot };
        let outcome = deliver(opened.engine.as_ref(), &opened.backend, opened.drafts, &root, &run, &language, false, &Arc::new(AtomicBool::new(false)));
        let done = outcome.as_ref().cloned().unwrap_or_default();
        match &outcome {
            Ok(d) if d.files.is_empty() => {
                let _ = writeln!(out, "{}, {}: its condition does not hold, so there is nothing to deliver.", s.name, r.name);
            }
            Ok(d) => {
                let sent = d.sent_by.as_ref().map(|p| format!(", sent by {p}")).unwrap_or_default();
                let _ = writeln!(out, "{}, {}: {}, {}{sent}.", s.name, r.name, count(d.rows, "row"), count(d.files.len(), "file"));
                for line in d.files.iter().map(|f| f.display().to_string()).chain(d.said.iter().cloned()) {
                    let _ = writeln!(out, "  {line}");
                }
            }
            Err(e) => code = failed(format!("{}, {}: not delivered: {e}", s.name, r.name)),
        }
        let audit = PrintRun {
            insight: s.insight.clone(),
            version: if done.version.is_empty() { s.version.clone() } else { done.version },
            page: if done.page.is_empty() { s.page.clone() } else { done.page },
            printed_as: r.name.clone(),
            groups: r.groups.clone(),
            claims: r.claims.keys().cloned().collect(),
            rows: done.rows,
            sheets: done.sheets,
            files: done.files.len(),
            folder: s.folder_of(&root, r, slot).display().to_string(),
            subscription: Some(s.name.clone()),
        };
        if let Err(e) = audit_print(&root, actor, &reason, &audit, outcome.as_ref().err().map(String::as_str)) {
            code = failed(e);
        }
    }
    code
}

/// The subscriptions, each with its next time, and its recipients with their last run.
fn listed(all: &[subscribe::Subscription], state: &State, now: Minute, out: &mut dyn Write) {
    if all.is_empty() {
        let _ = writeln!(out, "There is no subscription. They are written in {}.", subscribe::FILE);
    }
    for s in all {
        let next = if s.paused { "paused".to_string() } else { format!("next {}", clock_text(s.at.next(now))) };
        let _ = writeln!(out, "{}: {} of {}, {next}", s.name, s.page, s.insight);
        for r in &s.recipients {
            let last = match state.of(&s.name, &r.name) {
                Some(l) if !l.outcome.is_empty() => &l.outcome,
                _ => "no run yet",
            };
            let _ = writeln!(out, "  {}: {last}", r.name);
        }
    }
}
