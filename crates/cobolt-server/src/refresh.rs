// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 118 T19 (R14, AC10): the Backend refreshes its **materialized flows**.
//!
//! A materialized flow's queries read its extract, a CSV in the Backend's data folder (`cobolt_insight::extract`). The
//! extract is written by a refresh: a call of the generated INSIGHT-SERVICE with the `@refresh` request, which runs the
//! flow over its data programs with no filter and no policy. Only the Backend asks one (a page's call is refused unless
//! the run is a development one):
//!
//! - **On schedule:** a running server looks every minute for the flows whose extract is due (never written, written by
//!   another definition of the flow, or older than its `every_minutes`) and refreshes them one at a time, each a
//!   `refresh` record in the log.
//!   A refresh that fails is tried again later each time ([`pause`]), so a source or an outside service that is down is
//!   not asked every minute.
//! - **On command:** the operator's `insight refresh <flow>` ([`refresh`], from `rcrun` and from the installed Backend).

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cobolt_insight::service::{refresh_jobs, refresh_query, Drafts, RefreshJob, STATUS_RUN};

use crate::backend::Backend;
use crate::engine::{Engine, ExecOptions};
use crate::log::LogRecord;
use crate::serve::Shared;

/// What one refresh wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refreshed {
    pub flow: String,
    pub rows: u64,
    /// When, `YYYY-MM-DDTHH:MM:SSZ`.
    pub refreshed: String,
}

/// How often a running server looks for a due refresh.
pub const EVERY: Duration = Duration::from_secs(60);

/// How long a running server leaves a refresh that has failed `times` times in a row: two minutes, then twice as long
/// each time, up to a quarter of an hour, so what is mended is soon noticed.
pub fn pause(times: u32) -> Duration {
    (EVERY * 2u32.saturating_pow(times.clamp(1, 5))).min(Duration::from_secs(15 * 60))
}

/// One call of the Backend's own to its INSIGHT-SERVICE: `record` is an `INSIGHT-QUERY`, and the answer an
/// `INSIGHT-ANSWER`, whatever its status.
pub(crate) fn ask_service(engine: &dyn Engine, backend: &Backend, record: &serde_json::Value, opts: ExecOptions) -> Result<serde_json::Value, String> {
    let prog = backend.program(cobolt_insight::player::SERVICE).ok_or("This Backend has no INSIGHT-SERVICE: the project has no insight, or it was built before it had one.")?;
    let r = engine.execute(prog, &[record.to_string()], opts).map_err(|e| e.message)?;
    serde_json::from_str(r.returning.as_deref().unwrap_or("{}")).map_err(|e| format!("INSIGHT-SERVICE answered what is not an INSIGHT-ANSWER: {e}"))
}

/// Refresh `job` now on `engine`: INSIGHT-SERVICE called with the `@refresh` request as the Backend's own call
/// ([`ExecOptions::refreshes`]); `drafts` for a development run's Backend, which serves the drafts. Set `cancel` to stop
/// it. Answers what was written, or why nothing was, in the service's or a data program's words.
pub fn refresh(engine: &dyn Engine, backend: &Backend, job: &RefreshJob, drafts: bool, cancel: Arc<AtomicBool>) -> Result<Refreshed, String> {
    let outside = crate::outside::Http::new(cancel.clone())?;
    let mut opts = ExecOptions::plain(cancel, Duration::from_secs(30));
    opts.drafts = drafts;
    opts.refreshes = true;
    opts.outside = Some(Arc::new(outside));
    let a = ask_service(engine, backend, &refresh_query(&job.insight, &job.version, &job.flow), opts)?;
    let text = |f: &str| a[f].as_str().unwrap_or_default().trim_end().to_string();
    if text("IA-STATUS") != STATUS_RUN {
        return Err(text("IA-MESSAGE"));
    }
    let json: serde_json::Value = serde_json::from_str(&text("IA-JSON")).map_err(|e| format!("The refresh's answer cannot be read: {e}"))?;
    let row = &json["rows"][0];
    let rows = row[1].as_u64().or_else(|| row[1].as_str().and_then(|s| s.parse().ok())).unwrap_or(0);
    Ok(Refreshed { flow: row[0].as_str().unwrap_or(&job.flow).to_string(), rows, refreshed: row[2].as_str().unwrap_or_default().to_string() })
}

/// The flows `root` serves (`insights/` and `data/` under it), as `refresh_jobs` lists them: all of them, or only
/// those due now.
pub fn jobs(root: &std::path::Path, drafts: bool, due_only: bool) -> Vec<RefreshJob> {
    refresh_jobs(root, if drafts { Drafts::Served } else { Drafts::Refused }, unix_now(), due_only)
}

fn unix_now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// A running server's schedule: every [`EVERY`], each due flow refreshed in turn, until the server stops.
pub(crate) async fn run_loop(shared: Arc<Shared>, root: PathBuf) {
    let mut stop = shared.shutdown.clone();
    let drafts = shared.cfg.mode == crate::config::RunMode::Development;
    let timeout = Duration::from_millis(shared.cfg.limits.long_call_timeout_ms.max(shared.cfg.limits.call_timeout_ms));
    let mut tick = tokio::time::interval(EVERY);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    // The refreshes that failed: how many times in a row, and when to try again.
    let mut failing: std::collections::HashMap<(String, String, String), (u32, Instant)> = std::collections::HashMap::new();
    loop {
        tokio::select! {
            _ = tick.tick() => {}
            _ = stop.changed() => return,
        }
        if *stop.borrow() {
            return;
        }
        let r = root.clone();
        let due = tokio::task::spawn_blocking(move || jobs(&r, drafts, true)).await.unwrap_or_default();
        for job in due {
            if *stop.borrow() {
                return;
            }
            let which = (job.insight.clone(), job.version.clone(), job.flow.clone());
            if failing.get(&which).is_some_and(|(_, again)| Instant::now() < *again) {
                continue;
            }
            // One at a time, and within the server's limit of calls: a refresh reads every row of its sources.
            let Ok(_permit) = shared.calls.clone().acquire_owned().await else { return };
            let started = Instant::now();
            let cancel = Arc::new(AtomicBool::new(false));
            let (engine, backend, j, c) = (shared.engine.clone(), shared.backend.clone(), job.clone(), cancel.clone());
            let work = tokio::task::spawn_blocking(move || refresh(engine.as_ref(), &backend, &j, drafts, c));
            let outcome = match tokio::time::timeout(timeout, work).await {
                Ok(Ok(r)) => r,
                Ok(Err(_)) => Err("The refresh failed unexpectedly.".to_string()),
                Err(_) => {
                    cancel.store(true, Ordering::SeqCst);
                    Err(format!("The refresh ran over its time limit of {} ms and was stopped.", timeout.as_millis()))
                }
            };
            shared.sink.emit(&record(&job, &outcome, started.elapsed()));
            if outcome.is_ok() {
                failing.remove(&which);
            } else {
                let times = failing.get(&which).map_or(1, |(n, _)| n.saturating_add(1));
                failing.insert(which, (times, Instant::now() + pause(times)));
            }
        }
    }
}

/// The log's `refresh` record of one refresh: the flow, the insight and version whose definition ran, how long it took,
/// and the rows written or why none were. Nothing a caller sent is in it: the Backend asked it.
pub fn record(job: &RefreshJob, outcome: &Result<Refreshed, String>, took: Duration) -> LogRecord {
    let mut r = LogRecord::new("refresh");
    r.program = Some(cobolt_insight::player::SERVICE.to_string());
    r.insight = Some(job.insight.clone());
    r.version = Some(job.version.clone());
    r.flow = Some(job.flow.clone());
    r.duration_ms = Some(took.as_secs_f64() * 1000.0);
    match outcome {
        Ok(done) => {
            r.outcome = Some("ok".into());
            r.rows = Some(done.rows);
        }
        Err(why) => {
            r.outcome = Some("error".into());
            r.note = Some(why.clone());
        }
    }
    r
}

/// What `insight refresh` and `insight print` run on: the Backend and the engine that runs its programs, and whether it serves the drafts
/// (a project's, through `rcrun`) or published versions only (an installation's).
pub struct Opened {
    pub backend: Backend,
    pub engine: Arc<dyn Engine>,
    pub drafts: bool,
}

/// `insight refresh <flow>|--all [--reason TEXT] [--folder DIR] [--env-file FILE]` (what follows `insight`): refresh one materialized
/// flow, or every one the folder serves, now, whatever their schedule. `open` loads the Backend of the folder. Each
/// refresh is said on `out` and written to the folder's `insights-audit.log` with `actor`. Exit codes: 0 done, 1
/// refused or failed, 2 a usage error.
pub fn command(program: &str, default_root: Option<&std::path::Path>, args: &[String], actor: &str, open: &dyn Fn(&std::path::Path) -> Result<Opened, String>, out: &mut dyn std::io::Write, err: &mut dyn std::io::Write) -> i32 {
    let usage = format!("usage: {program} insight refresh <query>|--all [--reason TEXT] [--folder DIR] [--env-file FILE]");
    let (mut flow, mut all, mut folder, mut reason) = (None::<String>, false, None::<PathBuf>, String::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--all" => all = true,
            "--folder" | "--reason" | "--env-file" => {
                let Some(v) = it.next() else {
                    let _ = writeln!(err, "{a} needs a value.\n{usage}");
                    return 2;
                };
                if a == "--folder" {
                    folder = Some(PathBuf::from(v));
                } else if a == "--env-file" {
                    // The service's environment file: its connections' passwords and its services' keys.
                    if let Err(e) = crate::service::apply_env_file(std::path::Path::new(v)) {
                        let _ = writeln!(err, "{e}");
                        return 1;
                    }
                } else {
                    reason = v.clone();
                }
            }
            "-h" | "--help" => {
                let _ = writeln!(out, "{usage}");
                return 0;
            }
            other if other.starts_with('-') || flow.is_some() => {
                let _ = writeln!(err, "{other} is not what insight refresh takes.\n{usage}");
                return 2;
            }
            other => flow = Some(other.to_string()),
        }
    }
    if all == flow.is_some() {
        let _ = writeln!(err, "Name the query to refresh, or --all.\n{usage}");
        return 2;
    }
    let Some(root) = folder.or_else(|| default_root.map(std::path::Path::to_path_buf)) else {
        let _ = writeln!(err, "--folder names the folder.\n{usage}");
        return 2;
    };
    let opened = match open(&root) {
        Ok(o) => o,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return 1;
        }
    };
    let (listed, problems) = cobolt_insight::service::refresh_plan(&root, if opened.drafts { Drafts::Served } else { Drafts::Refused }, unix_now(), false);
    let chosen: Vec<RefreshJob> = match &flow {
        Some(f) => listed.into_iter().filter(|j| &j.flow == f).collect(),
        None => listed,
    };
    if chosen.is_empty() {
        let _ = match &flow {
            Some(f) => writeln!(err, "{} serves no materialized query {f}.", root.display()),
            None => writeln!(err, "{} serves no materialized query.", root.display()),
        };
        for p in problems {
            let _ = writeln!(err, "  {p}");
        }
        return 1;
    }
    let mut code = 0;
    for job in chosen {
        let started = Instant::now();
        let outcome = refresh(opened.engine.as_ref(), &opened.backend, &job, opened.drafts, Arc::new(AtomicBool::new(false)));
        let took = started.elapsed().as_millis();
        let _ = match &outcome {
            Ok(r) => writeln!(out, "{}: {} rows written at {} ({} {}, {took} ms).", r.flow, r.rows, r.refreshed, job.insight, version_words(&job.version)),
            Err(e) => {
                code = 1;
                writeln!(err, "{}: not refreshed: {e}", job.flow)
            }
        };
        if let Err(e) = cobolt_insight::operate::audit_refresh(&root, actor, &reason, &job.insight, &job.version, &job.flow, &outcome.as_ref().map(|r| r.rows).map_err(Clone::clone)) {
            code = 1;
            let _ = writeln!(err, "{e}");
        }
    }
    code
}

fn version_words(v: &str) -> String {
    if v.eq_ignore_ascii_case("draft") {
        "draft".into()
    } else {
        format!("version {v}")
    }
}
