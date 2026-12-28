// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T82 (§11.4, §12.7, R11): the operator's `insight print`, a **page written as PDF files** with no
//! browser and no window: a paper report page, or a dashboard as the sheets it prints on.
//!
//! The rows come from the generated INSIGHT-SERVICE and from nowhere else, called as the identity the operator names
//! (`--as`, `--group`, `--claim`), so a batch run prints what the policies let that identity see and no more (A13). The
//! sheets are laid out and written by the code a desktop form's Viewer uses (A12).
//!
//! What a run is, and how its files are written, is [`cobolt_insight::print`], which INSIGHT-PRINT uses too. Who may run it is who may write
//! the installation folder, as for the other commands (`cobolt_insight::operate`); the audit line names the operator and
//! the identity printed as.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use cobolt_insight::operate::{audit_print, PrintRun};
use cobolt_insight::print::{self, Job};
use cobolt_insight::service::Drafts;

use crate::backend::Backend;
use crate::engine::{Engine, ExecOptions, WRITE_PAGES};
use crate::refresh::{ask_service, Opened};

/// What the command line asks.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Asked {
    job: print::Asked,
    user: String,
    groups: Vec<String>,
    claims: Vec<(String, String)>,
    language: Option<String>,
    reason: String,
    folder: Option<PathBuf>,
}

fn usage(program: &str) -> String {
    format!(
        "usage: {program} insight print <id> --page NAME --as USER --out PATH\n         [--version live|N|draft] [--group NAME]... [--claim NAME=VALUE]... [--filter FIELD=VALUE[,VALUE...]]...\n         [--param NAME=VALUE[,VALUE...]]... [--split-by FIELD] [--format pdf] [--language TAG] [--reason TEXT] [--folder DIR] [--env-file FILE]"
    )
}

/// Reads the arguments that follow `insight print`: what is asked, or the exit code and what to say.
fn read(args: &[String]) -> Result<Asked, (i32, String)> {
    let wrong = |what: String| (2, what);
    let mut a = Asked { job: print::Asked { version: "live".into(), now: cobolt_insight_pdf::clock(), ..print::Asked::default() }, ..Asked::default() };
    let (mut insight, mut page, mut user, mut out) = (None, None, None, None);
    let mut it = args.iter();
    while let Some(arg) = it.next() {
        if !arg.starts_with('-') {
            if insight.replace(arg.clone()).is_some() {
                return Err(wrong(format!("{arg}: one insight is printed at a time.")));
            }
            continue;
        }
        const TAKES: [&str; 14] =
            ["--page", "--as", "--out", "--version", "--group", "--claim", "--filter", "--param", "--split-by", "--format", "--language", "--reason", "--folder", "--env-file"];
        if !TAKES.contains(&arg.as_str()) {
            return Err(wrong(format!("{arg} is not what insight print takes.")));
        }
        let v = it.next().ok_or_else(|| wrong(format!("{arg} needs a value.")))?.clone();
        let pair = || match v.split_once('=') {
            Some((name, value)) if !name.trim().is_empty() => Ok((name.trim().to_string(), value.trim().to_string())),
            _ => Err(wrong(format!("{arg} takes NAME=VALUE, not {v}."))),
        };
        match arg.as_str() {
            "--page" => page = Some(v),
            "--as" => user = Some(v).filter(|v| !v.trim().is_empty()),
            "--out" => out = Some(v).filter(|v| !v.is_empty()),
            "--version" => a.job.version = v,
            "--group" => a.groups.push(v),
            "--claim" => a.claims.push(pair()?),
            "--filter" => a.job.filters.push(pair()?),
            "--param" => a.job.params.push(pair()?),
            "--split-by" => a.job.split_by = Some(v),
            "--format" if v.eq_ignore_ascii_case("pdf") => {}
            "--format" => return Err(wrong(format!("A page is printed as pdf, not {v}."))),
            "--language" => a.language = Some(v),
            "--reason" => a.reason = v,
            "--folder" => a.folder = Some(PathBuf::from(v)),
            // The service's environment file: its connections' passwords and its services' keys.
            "--env-file" => {
                crate::service::apply_env_file(Path::new(&v)).map_err(|e| (1, e))?;
            }
            _ => unreachable!("every option of TAKES is read above"),
        }
    }
    a.job.insight = insight.ok_or_else(|| wrong("Name the insight to print.".into()))?;
    a.job.page = page.ok_or_else(|| wrong("--page names the page to print.".into()))?;
    a.user = user.ok_or_else(|| wrong("--as names the identity to print as: the rows are the ones its policies allow.".into()))?;
    a.job.out = out.map(PathBuf::from).ok_or_else(|| wrong("--out names the folder, or the .pdf file, to write.".into()))?;
    Ok(a)
}

/// `insight print …` (what follows `insight print`): `open` loads the Backend of the folder, and `language` is what the
/// sheets are written in when the command names none. Exit codes: 0 done, 1 refused or failed, 2 a usage error.
pub fn command(
    program: &str,
    default_root: Option<&Path>,
    args: &[String],
    actor: &str,
    language: &dyn Fn(&Path) -> String,
    open: &dyn Fn(&Path) -> Result<Opened, String>,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        let _ = writeln!(out, "{}", usage(program));
        return 0;
    }
    let mut asked = match read(args) {
        Ok(a) => a,
        Err((code, why)) => {
            let _ = writeln!(err, "{why}");
            if code == 2 {
                let _ = writeln!(err, "{}", usage(program));
            }
            return code;
        }
    };
    let Some(root) = asked.folder.clone().or_else(|| default_root.map(Path::to_path_buf)) else {
        let _ = writeln!(err, "--folder names the folder.\n{}", usage(program));
        return 2;
    };
    // Loading a Backend enters its folder; the paths of the command line are the operator's.
    let here = std::env::current_dir().unwrap_or_default();
    asked.job.out = here.join(&asked.job.out);
    let root = here.join(root);
    let opened = match open(&root) {
        Ok(o) => o,
        Err(e) => {
            let _ = writeln!(err, "{e}");
            return 1;
        }
    };
    let language = asked.language.clone().unwrap_or_else(|| language(&root));
    let mut run = PrintRun {
        insight: asked.job.insight.clone(),
        version: asked.job.version.clone(),
        page: asked.job.page.clone(),
        printed_as: asked.user.clone(),
        groups: asked.groups.clone(),
        claims: asked.claims.iter().map(|(n, _)| n.clone()).collect(),
        ..PrintRun::default()
    };
    let printed = print(&opened, &root, &asked, &language, &mut run, out);
    let mut code = 0;
    if let Err(e) = &printed {
        code = 1;
        let _ = writeln!(err, "{}: not printed: {e}", asked.job.insight);
    }
    if let Err(e) = audit_print(&root, actor, &asked.reason, &run, printed.as_ref().err().map(String::as_str)) {
        code = 1;
        let _ = writeln!(err, "{e}");
    }
    code
}

/// Prints what is asked, says each file on `out` and counts it in `run`.
fn print(opened: &Opened, root: &Path, asked: &Asked, language: &str, run: &mut PrintRun, out: &mut dyn Write) -> Result<(), String> {
    let mut job = Job::open(root, &asked.job, if opened.drafts { Drafts::Served } else { Drafts::Refused })?;
    run.version = job.version().to_string();
    run.page.clone_from(&job.page().id);

    read_as(opened.engine.as_ref(), &opened.backend, opened.drafts, &mut job, &asked.user, &asked.groups, asked.claims.iter().cloned().collect(), &Arc::new(AtomicBool::new(false)))?;
    run.rows = job.rows();
    run.folder = asked.job.out.display().to_string();

    let mut written = Vec::new();
    let outcome = job.write(WRITE_PAGES, &asked.user, language, &mut written);
    run.files = written.len();
    run.sheets = written.iter().map(|w| w.sheets).sum();
    for w in &written {
        let _ = writeln!(out, "{}: {}", w.path.display(), count(w.sheets, "sheet"));
        // What did not print as asked is on the sheet, as its reason; here it is said too.
        for p in &w.problems {
            let _ = writeln!(out, "  {p}");
        }
    }
    outcome?;
    let name = &job.page().name;
    if written.is_empty() {
        let _ = writeln!(out, "{name}: no rows for {}, so no file was written.", asked.user);
        return Ok(());
    }
    let _ = writeln!(out, "{name} of {} ({}): {}, {}, {}, as {}.", asked.job.insight, version_words(&run.version), count(run.rows, "row"), count(run.sheets, "sheet"), count(run.files, "file"), asked.user);
    Ok(())
}

/// Reads the page of `job` as the identity `user`: every row, and no more than its policies allow. Set `cancel` to stop it.
#[allow(clippy::too_many_arguments)]
pub(crate) fn read_as(engine: &dyn Engine, backend: &Backend, drafts: bool, job: &mut Job, user: &str, groups: &[String], mut claims: HashMap<String, String>, cancel: &Arc<AtomicBool>) -> Result<(), String> {
    claims.insert("sub".into(), user.to_string());
    while let Some(record) = job.ask() {
        let mut opts = ExecOptions::plain(cancel.clone(), Duration::from_secs(30));
        opts.drafts = drafts;
        opts.claims = claims.clone();
        opts.roles = groups.to_vec();
        job.answered(&ask_service(engine, backend, &record, opts)?)?;
    }
    Ok(())
}

pub(crate) fn count(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

fn version_words(v: &str) -> String {
    if v == "draft" { "draft".into() } else { format!("version {v}") }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(line: &str) -> Vec<String> {
        line.split_whitespace().map(String::from).collect()
    }

    #[test]
    fn the_command_line_is_read_whole_or_refused() {
        let a = read(&args("invoices --page Invoice --as svc --group staff --group billing --claim regions=South --filter total=10..20 --split-by invoice_no --out /tmp/x")).unwrap();
        assert_eq!((a.job.insight.as_str(), a.job.page.as_str(), a.job.version.as_str(), a.user.as_str()), ("invoices", "Invoice", "live", "svc"));
        assert_eq!((a.groups, a.claims), (vec!["staff".to_string(), "billing".into()], vec![("regions".to_string(), "South".to_string())]));
        assert_eq!((a.job.filters, a.job.split_by), (vec![("total".to_string(), "10..20".to_string())], Some("invoice_no".into())));
        for (line, why) in [
            ("--page P --as u --out o", "Name the insight"),
            ("i --as u --out o", "--page names"),
            ("i --page P --out o", "--as names"),
            ("i --page P --as u", "--out names"),
            ("i --page P --as u --out", "--out needs a value"),
            ("i j --page P --as u --out o", "one insight"),
            ("i --page P --as u --out o --format xlsx", "printed as pdf"),
            ("i --page P --as u --out o --claim regions", "NAME=VALUE"),
            ("i --page P --as u --out o --all", "is not what insight print takes"),
        ] {
            let (code, said) = read(&args(line)).unwrap_err();
            assert!(code == 2 && said.contains(why), "{line}: {code} {said}");
        }
    }
}
