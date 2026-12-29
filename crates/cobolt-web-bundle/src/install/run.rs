// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Running a package's installer from a window (spec 120): what the IDE's *Install on This Computer* needs to drive the
//! installer the package already carries, so the window and the command line install the same way.
//!
//! The installer is the source of truth. The window reads its facts from the script's own header ([`read_script`]),
//! suggests what the script would suggest ([`Suggested`]), checks the answers with the script's own messages
//! ([`check`]), and runs the script **without questions**, its answers as parameters ([`arguments`]), as the
//! administrator ([`elevated`]): macOS's and Linux's own password window (`osascript … with administrator
//! privileges`, `pkexec`), the Windows elevation prompt (`Start-Process -Verb RunAs`). The window never sees a password.
//! The script's output goes to a log file the window reads as it grows; its exit code to a file of its own.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{msg, msg_for, with_slots, Lang, Serves, TargetOs};

/// What a package's installer says about itself, read from its header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptFacts {
    /// The system the script installs on: `.ps1` is Windows; a shell script says `OS=macos` or `OS=linux`.
    pub os: TargetOs,
    /// The project's name, as the developer sees it.
    pub project: String,
    /// The service's and the site's name.
    pub slug: String,
    pub has_backend: bool,
    /// The page reaches its Backend over `wss://`: a certificate and its key are needed.
    pub wss: bool,
    /// The secrets the Backend reads from its environment file.
    pub required: Vec<String>,
    /// Where the script installs unless told another folder.
    pub install_default: String,
    /// The server name the script falls back to: empty for a Backend project (spec 119) unless the project names its
    /// server, `_` without a Backend.
    pub server_default: String,
    /// Who calls the Backend: the package's own site, or an application installed elsewhere.
    pub serves: Serves,
}

/// `'text'` of a shell script back to `text` (`'\''` is a quote).
fn sh_unquote(v: &str) -> Option<String> {
    let v = v.strip_prefix('\'')?.strip_suffix('\'')?;
    Some(v.replace("'\\''", "'"))
}

/// `'text'` of PowerShell back to `text` (`''` is a quote).
fn ps_unquote(v: &str) -> Option<String> {
    let v = v.strip_prefix('\'')?.strip_suffix('\'')?;
    Some(v.replace("''", "'"))
}

/// The facts of the installer at `script` (`<name>-install.sh` or `<name>-install.ps1`, as the package wrote it).
pub fn read_script(script: &Path) -> Result<ScriptFacts, String> {
    let text = std::fs::read_to_string(script).map_err(|e| format!("{}: {e}", script.display()))?;
    let windows = script.extension().is_some_and(|e| e.eq_ignore_ascii_case("ps1"));
    parse_script(&text, windows).ok_or_else(|| format!("{} is not an installer written by Package Project", script.display()))
}

/// The facts of an installer's text; `None` when a fact is missing.
pub fn parse_script(text: &str, windows: bool) -> Option<ScriptFacts> {
    if windows {
        let get = |name: &str| text.lines().find_map(|l| l.strip_prefix(&format!("${name} = "))).map(str::trim);
        let s = |name: &str| get(name).and_then(ps_unquote);
        let flag = |name: &str| get(name).map(|v| v == "$true");
        let required = get("Required")?.strip_prefix("@(")?.strip_suffix(')')?;
        let required = required.split(", ").filter(|s| !s.is_empty()).filter_map(ps_unquote).collect();
        let folder = s("FolderName")?;
        let program_files = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
        Some(ScriptFacts {
            os: TargetOs::Windows,
            project: s("Project")?,
            slug: s("Slug")?,
            has_backend: flag("HasBackend")?,
            wss: flag("Wss")?,
            required,
            install_default: format!(r"{}\{folder}", program_files.trim_end_matches('\\')),
            server_default: s("ServerNameDefault")?,
            serves: Serves::from_word(&s("Serves").unwrap_or_default()),
        })
    } else {
        let get = |name: &str| text.lines().find_map(|l| l.strip_prefix(&format!("{name}="))).map(str::trim);
        let s = |name: &str| get(name).and_then(sh_unquote);
        let os = match get("OS")? {
            "macos" => TargetOs::MacOs,
            "linux" => TargetOs::Linux,
            _ => return None,
        };
        Some(ScriptFacts {
            os,
            project: s("PROJECT")?,
            slug: s("SLUG")?,
            has_backend: s("HAS_BACKEND")? == "1",
            wss: s("WSS")? == "1",
            required: s("REQUIRED")?.split_whitespace().map(str::to_owned).collect(),
            install_default: s("INSTALL_DEFAULT")?,
            server_default: s("SERVER_NAME_DEFAULT")?,
            serves: Serves::from_word(&s("SERVES").unwrap_or_default()),
        })
    }
}

impl ScriptFacts {
    /// A phone's application calls the server it was built with, and it is none of these names (spec 127 R5). A name may
    /// be nginx's `*.example.com`.
    pub fn is_another_server(&self, names: &str) -> bool {
        let want = self.server_default.to_ascii_lowercase();
        let calls = |n: &str| match n.strip_prefix('*') {
            Some(rest) => want.ends_with(rest),
            None => want == n,
        };
        self.serves == Serves::Mobile && !want.is_empty() && !names.to_ascii_lowercase().split_whitespace().any(calls)
    }

    /// Where the script keeps the answers of the last install and the Backend's environment file.
    pub fn state_dir(&self) -> PathBuf {
        match self.os {
            TargetOs::Windows => PathBuf::from(std::env::var("ProgramData").unwrap_or_else(|_| r"C:\ProgramData".into())).join(&self.slug),
            _ => PathBuf::from("/etc").join(&self.slug),
        }
    }

    /// The last install kept the Backend's secrets: on an update they need not be typed again.
    pub fn secrets_kept(&self) -> bool {
        self.state_dir().join("backend.env").exists()
    }
}

/// What the window starts from: what the last install chose (when its file can be read), else what the script itself
/// would suggest — the first nginx folder of the script's list that holds `nginx.conf`, the script's install folder,
/// this computer's name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Suggested {
    pub nginx: String,
    pub install_dir: String,
    pub server_name: String,
    pub cert: String,
    pub key: String,
    /// The answers came from the last install: this is an update.
    pub remembered: bool,
    /// The last install had a yes for a server the application does not call ([`ScriptFacts::is_another_server`]).
    pub other_server: bool,
}

/// The nginx folders the script looks in, in its order.
pub fn nginx_candidates(os: TargetOs) -> Vec<PathBuf> {
    match os {
        TargetOs::Windows => {
            let pf = std::env::var("ProgramFiles").unwrap_or_else(|_| r"C:\Program Files".into());
            vec![PathBuf::from(r"C:\nginx"), PathBuf::from(r"C:\tools\nginx"), PathBuf::from(pf).join("nginx")]
        }
        _ => ["/etc/nginx", "/opt/homebrew/etc/nginx", "/usr/local/etc/nginx", "/usr/local/nginx/conf", "/opt/nginx/conf", "/usr/local/openresty/nginx/conf"]
            .iter()
            .map(PathBuf::from)
            .collect(),
    }
}

/// The folder holds nginx's settings, as the script checks it: `nginx.conf` in it or in `conf/`.
pub fn holds_nginx(dir: &Path) -> bool {
    dir.join("nginx.conf").is_file() || dir.join("conf").join("nginx.conf").is_file()
}

/// This computer's name, as the script suggests it (`hostname -f`, `GetHostName`).
pub fn this_computer_name() -> String {
    let run = |cmd: &str, args: &[&str]| {
        Command::new(cmd)
            .args(args)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
            .filter(|s| !s.is_empty())
    };
    if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok().or_else(|| run("hostname", &[])).unwrap_or_default()
    } else {
        run("hostname", &["-f"]).or_else(|| run("hostname", &[])).unwrap_or_default()
    }
}

/// What the window starts from for this installer.
pub fn suggest(facts: &ScriptFacts) -> Suggested {
    let mut s = Suggested::default();
    if let Ok(text) = std::fs::read_to_string(facts.state_dir().join("install.conf")) {
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let v = v.trim().to_owned();
            match k.trim() {
                "NGINX" => s.nginx = v,
                "INSTALL_DIR" => s.install_dir = v,
                "SERVER_NAME" => s.server_name = v,
                "APPLICATION_CALLS" => s.other_server = v == facts.server_default,
                "CERT" => s.cert = v,
                "KEY" => s.key = v,
                _ => {}
            }
        }
        s.remembered = !s.nginx.is_empty();
    }
    if s.nginx.is_empty() {
        s.nginx = nginx_candidates(facts.os).into_iter().find(|d| holds_nginx(d)).map(|d| d.display().to_string()).unwrap_or_default();
    }
    if s.install_dir.is_empty() {
        s.install_dir = facts.install_default.clone();
    }
    if s.server_name.is_empty() {
        s.server_name = if facts.server_default.is_empty() { this_computer_name() } else { facts.server_default.clone() };
    }
    s
}

/// The answers of the window: the installer's questions.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Answers {
    pub nginx: String,
    pub install_dir: String,
    pub server_name: String,
    pub cert: String,
    pub key: String,
    /// Install although the application calls another server ([`ScriptFacts::is_another_server`]).
    pub other_server: bool,
    /// Each secret the Backend reads, by name, with what was typed (empty: not typed).
    pub secrets: Vec<(String, String)>,
}

impl Answers {
    /// The window's answers before anything is typed.
    pub fn from_suggested(facts: &ScriptFacts, s: &Suggested) -> Answers {
        Answers {
            nginx: s.nginx.clone(),
            install_dir: s.install_dir.clone(),
            server_name: s.server_name.clone(),
            cert: s.cert.clone(),
            key: s.key.clone(),
            other_server: s.other_server,
            secrets: facts.required.iter().map(|n| (n.clone(), String::new())).collect(),
        }
    }

    /// The first name of the server: the one the page reaches its Backend by, and the address of the site.
    pub fn page_host(&self) -> &str {
        self.server_name.split_whitespace().next().unwrap_or("")
    }

    /// The environment file to hand the script: `NAME=value` lines, or `None` when no secret was typed (an update keeps
    /// the last install's file).
    pub fn env_file_text(&self) -> Option<String> {
        if self.secrets.iter().all(|(_, v)| v.is_empty()) {
            return None;
        }
        Some(self.secrets.iter().map(|(n, v)| format!("{n}={v}\n")).collect())
    }
}

/// The answer a problem is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Nginx,
    InstallDir,
    ServerName,
    Cert,
    Key,
    /// The secret at this index of [`Answers::secrets`].
    Secret(usize),
}

fn fill(key: &str, lang: Lang, values: &[&str]) -> String {
    with_slots(msg(key, lang), |n| values.get(n).copied().unwrap_or("").to_owned())
}

/// What the installer says of a server the application does not call.
pub fn other_server_warning(facts: &ScriptFacts, name: &str, lang: Lang) -> String {
    fill("w_other", lang, &[name.trim(), &facts.server_default])
}

/// Every problem the script would stop on before it changes anything, each with the script's own message in `lang`.
/// `secrets_kept` is [`ScriptFacts::secrets_kept`]: an update may leave the secrets empty.
pub fn check(facts: &ScriptFacts, a: &Answers, secrets_kept: bool, lang: Lang) -> Vec<(Field, String)> {
    let mut out = Vec::new();
    let nginx = a.nginx.trim();
    if nginx.is_empty() {
        out.push((Field::Nginx, msg("e_no_nginx", lang).to_owned()));
    } else if !holds_nginx(Path::new(nginx)) {
        out.push((Field::Nginx, fill("e_bad_nginx", lang, &[nginx])));
    }
    let dir = a.install_dir.trim();
    let dir_ok = match facts.os {
        TargetOs::Windows => {
            let b = dir.as_bytes();
            let rooted = (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || dir.starts_with("\\\\");
            rooted && !dir.chars().any(|c| c.is_control() || "\"*?<>|".contains(c))
        }
        _ => dir.starts_with('/') && dir.chars().all(|c| c.is_ascii_alphanumeric() || "._/+-".contains(c)),
    };
    if !dir_ok {
        out.push((Field::InstallDir, fill("e_path", lang, &[dir])));
    }
    let name = a.server_name.trim();
    let flag = if facts.os == TargetOs::Windows { "-ServerName" } else { "--server-name" };
    if name.is_empty() {
        out.push((Field::ServerName, fill("e_server", lang, &[flag])));
    } else if !name.chars().all(|c| c.is_ascii_alphanumeric() || "._* -".contains(c)) {
        out.push((Field::ServerName, fill("e_name", lang, &[name])));
    } else if facts.has_backend && (a.page_host() == "_" || a.page_host().contains('*')) {
        out.push((Field::ServerName, with_slots(msg_for("e_host", facts.serves, lang), |_| a.page_host().to_owned())));
    } else if facts.is_another_server(name) && !a.other_server {
        out.push((Field::ServerName, other_server_warning(facts, name, lang)));
    }
    if facts.wss {
        for (field, v) in [(Field::Cert, &a.cert), (Field::Key, &a.key)] {
            let v = v.trim();
            if v.is_empty() {
                let (c, k) = if facts.os == TargetOs::Windows { ("-Cert", "-Key") } else { ("--cert", "--key") };
                out.push((field, fill("e_cert", lang, &[c, k])));
            } else if !Path::new(v).is_file() {
                out.push((field, fill("e_file", lang, &[v])));
            }
        }
    }
    if facts.has_backend && !secrets_kept {
        let all = facts.required.join(" ");
        for (i, (_, v)) in a.secrets.iter().enumerate() {
            if v.is_empty() {
                out.push((Field::Secret(i), fill("e_secrets", lang, &[&all])));
            } else if v.contains('\n') || v.contains('\r') {
                out.push((Field::Secret(i), fill("e_secrets", lang, &[&all])));
            }
        }
    }
    out
}

/// The script's parameters for these answers: it asks nothing when it has them. `env_file` is the file of the secrets.
pub fn arguments(facts: &ScriptFacts, a: &Answers, env_file: Option<&Path>) -> Vec<String> {
    let win = facts.os == TargetOs::Windows;
    let flag = |unix: &str, ps: &str| if win { ps.to_owned() } else { unix.to_owned() };
    let mut v = Vec::new();
    if win {
        v.push("-NginxDir".to_owned());
    }
    v.push(a.nginx.trim().to_owned());
    v.push(flag("--install-dir", "-InstallDir"));
    v.push(a.install_dir.trim().trim_end_matches(['/', '\\']).to_owned());
    v.push(flag("--server-name", "-ServerName"));
    v.push(a.server_name.split_whitespace().collect::<Vec<_>>().join(" "));
    if a.other_server && facts.is_another_server(&a.server_name) {
        v.push(flag("--other-server", "-OtherServer"));
    }
    if facts.wss {
        v.push(flag("--cert", "-Cert"));
        v.push(a.cert.trim().to_owned());
        v.push(flag("--key", "-Key"));
        v.push(a.key.trim().to_owned());
    }
    if let Some(f) = env_file {
        v.push(flag("--env-file", "-EnvFile"));
        v.push(f.display().to_string());
    }
    v
}

fn sh_q(s: &str) -> String {
    super::sh_quote(s)
}

/// `"text"` for AppleScript.
fn applescript_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn base64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
        for (i, shift) in [18u32, 12, 6, 0].iter().enumerate() {
            if i <= c.len() {
                out.push(A[((n >> shift) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// The shell line that runs the script with `args`, its output to `log` and its exit code to `exit`.
pub fn shell_line(script: &Path, args: &[String], log: &Path, exit: &Path) -> String {
    let mut line = format!("/bin/bash {}", sh_q(&script.display().to_string()));
    for a in args {
        line.push(' ');
        line.push_str(&sh_q(a));
    }
    format!("{line} >{} 2>&1; echo $? >{}", sh_q(&log.display().to_string()), sh_q(&exit.display().to_string()))
}

/// The PowerShell the elevated process runs: the script with `args`, every stream to `log` (UTF-8), the exit code to `exit`.
pub fn powershell_line(script: &Path, args: &[String], log: &Path, exit: &Path) -> String {
    let q = |s: &str| super::ps_quote(s);
    let call: Vec<String> = args.iter().map(|a| if a.starts_with('-') && !a.contains(' ') { a.clone() } else { q(a) }).collect();
    format!(
        "$c = 1; try {{ & {} {} *>&1 | ForEach-Object {{ \"$_\" }} | Out-File -LiteralPath {} -Encoding utf8; $c = $LASTEXITCODE }} catch {{ \"$_\" | Out-File -LiteralPath {} -Append -Encoding utf8 }}; Set-Content -LiteralPath {} -Value $c",
        q(&script.display().to_string()),
        call.join(" "),
        q(&log.display().to_string()),
        q(&log.display().to_string()),
        q(&exit.display().to_string()),
    )
}

/// The command that runs the installer as the administrator, asking through the system's own window: `osascript`'s
/// administrator prompt on macOS (`prompt` is its sentence), `pkexec` on Linux, the elevation prompt on Windows.
pub fn elevated(os: TargetOs, script: &Path, args: &[String], log: &Path, exit: &Path, prompt: &str) -> Command {
    match os {
        TargetOs::MacOs => {
            let line = shell_line(script, args, log, exit);
            let mut c = Command::new("/usr/bin/osascript");
            c.arg("-e").arg(format!("do shell script {} with prompt {} with administrator privileges", applescript_string(&line), applescript_string(prompt)));
            c
        }
        TargetOs::Linux => {
            let mut c = Command::new("pkexec");
            c.arg("/bin/sh").arg("-c").arg(shell_line(script, args, log, exit));
            c
        }
        TargetOs::Windows => {
            let inner = powershell_line(script, args, log, exit);
            let utf16: Vec<u8> = inner.encode_utf16().flat_map(u16::to_le_bytes).collect();
            let outer = format!(
                "$p = Start-Process -FilePath powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden -ArgumentList @('-NoProfile', '-ExecutionPolicy', 'Bypass', '-EncodedCommand', '{}'); exit $p.ExitCode",
                base64(&utf16)
            );
            let mut c = Command::new("powershell.exe");
            c.args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &outer]);
            c
        }
    }
}

/// The folder of a package that installs on this computer: in `<project>/dist/backend`, the one named for this system
/// (`macos-aarch64`, …) or, for a project with no Backend, for its operating system (`macos`, …), holding an installer.
/// Answers the installer's path.
pub fn installer_for_this_computer(dist_backend: &Path, system: Option<&str>) -> Option<PathBuf> {
    let os = TargetOs::host();
    let os_word = match os {
        TargetOs::Linux => "linux",
        TargetOs::MacOs => "macos",
        TargetOs::Windows => "windows",
    };
    let ext = format!("-install.{}", os.script_ext());
    let folders = system.into_iter().map(str::to_owned).chain(std::iter::once(os_word.to_owned()));
    for folder in folders {
        let dir = dist_backend.join(&folder);
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        let mut found: Vec<PathBuf> = entries.flatten().map(|e| e.path()).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().ends_with(&ext))).collect();
        found.sort();
        if let Some(p) = found.into_iter().next() {
            return Some(p);
        }
    }
    None
}

/// Read what was added to `log` since `offset` bytes: whole lines only (a line still being written waits), without a
/// UTF-8 byte-order mark. Answers the lines and the new offset.
pub fn read_new_lines(log: &Path, offset: u64) -> (Vec<String>, u64) {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(log) else { return (Vec::new(), offset) };
    if f.seek(SeekFrom::Start(offset)).is_err() {
        return (Vec::new(), offset);
    }
    let mut buf = Vec::new();
    if f.read_to_end(&mut buf).is_err() {
        return (Vec::new(), offset);
    }
    let Some(end) = buf.iter().rposition(|b| *b == b'\n') else { return (Vec::new(), offset) };
    let chunk = &buf[..=end];
    let chunk = if offset == 0 { chunk.strip_prefix(&[0xEF, 0xBB, 0xBF][..]).unwrap_or(chunk) } else { chunk };
    let lines = String::from_utf8_lossy(chunk).lines().map(|l| l.trim_end_matches('\r').to_owned()).collect();
    (lines, offset + end as u64 + 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::install::{BackendFacts, Install};

    fn install(os: TargetOs, backend: bool, wss: bool) -> String {
        install_for(os, backend, wss, Serves::Site)
    }

    fn install_for(os: TargetOs, backend: bool, wss: bool, serves: Serves) -> String {
        let headers: Vec<(String, String)> = Vec::new();
        let i = Install {
            project: "Power O'ficina",
            stem: "PowerOficina".into(),
            slug: "power-oficina".into(),
            os,
            lang: Lang::En,
            zip_sha256: "0".repeat(64),
            headers: &headers,
            backend: backend.then(|| BackendFacts { exe: "app-backend".into(), addr: "127.0.0.1:50529".into(), port: 50529, required_secrets: vec!["DB_PASS".into(), "API_KEY".into()], has_kb: false, identity: false }),
            server_name: if backend { String::new() } else { "_".into() },
            wss,
            insights: false,
            serves,
        };
        i.script()
    }

    /// Spec 120 R2: the window reads what each installer says about itself, on every system, with and without a Backend.
    #[test]
    fn the_facts_of_every_installer_are_read_from_its_own_header() {
        let mut checked = 0;
        for os in [TargetOs::Linux, TargetOs::MacOs, TargetOs::Windows] {
            for backend in [true, false] {
                let text = install(os, backend, backend);
                let f = parse_script(&text, os == TargetOs::Windows).unwrap_or_else(|| panic!("{os:?} {backend}: not read"));
                assert_eq!(f.os, os);
                assert_eq!(f.project, "Power O'ficina", "a quote in the name survives the quoting");
                assert_eq!(f.slug, "power-oficina");
                assert_eq!(f.has_backend, backend);
                assert_eq!(f.wss, backend);
                assert_eq!(f.required, if backend { vec!["DB_PASS".to_owned(), "API_KEY".to_owned()] } else { Vec::<String>::new() });
                assert_eq!(f.server_default, if backend { "" } else { "_" });
                match os {
                    TargetOs::Linux => assert_eq!(f.install_default, "/opt/power-oficina"),
                    TargetOs::MacOs => assert_eq!(f.install_default, "/usr/local/power-oficina"),
                    TargetOs::Windows => assert!(f.install_default.ends_with(r"\Power O'ficina"), "{}", f.install_default),
                }
                checked += 1;
            }
        }
        assert!(parse_script("#!/bin/sh\necho hello\n", false).is_none());
        // Who calls the Backend: the word is read back, its messages are the application's, and a script made before the
        // word existed installs a site.
        for os in [TargetOs::Linux, TargetOs::Windows] {
            let win = os == TargetOs::Windows;
            for serves in [Serves::Site, Serves::Desktop, Serves::Mobile] {
                let text = install_for(os, true, true, serves);
                let f = parse_script(&text, win).unwrap();
                assert_eq!(f.serves, serves, "{os:?}");
                for key in ["q_server", "d_address", "e_host"] {
                    let words = msg_for(key, serves, Lang::En).split("{}").next().unwrap();
                    assert!(text.contains(words), "{os:?} {serves:?}: {key}");
                }
                let a = Answers { server_name: "*".into(), ..Default::default() };
                let said = check(&f, &a, true, Lang::En).into_iter().find(|(f, _)| *f == Field::ServerName).unwrap().1;
                assert_eq!(said.contains("the application reaches"), serves.is_app(), "{said}");
                checked += 1;
            }
            let older = install_for(os, true, true, Serves::Site).lines().filter(|l| !l.to_ascii_uppercase().trim_start_matches('$').starts_with("SERVES")).collect::<Vec<_>>().join("\n");
            assert_eq!(parse_script(&older, win).unwrap().serves, Serves::Site);
        }
        println!("installer headers read: {checked} of 12");
    }

    fn facts(os: TargetOs) -> ScriptFacts {
        parse_script(&install(os, true, true), os == TargetOs::Windows).unwrap()
    }

    /// Spec 120 R4: every answer the script would refuse is refused before anything runs, with the script's own message;
    /// good answers pass, and an update may leave the secrets empty.
    #[test]
    fn the_answers_are_checked_with_the_installers_own_messages() {
        let tmp = tempfile::tempdir().unwrap();
        let nginx = tmp.path().join("nginx");
        std::fs::create_dir_all(&nginx).unwrap();
        std::fs::write(nginx.join("nginx.conf"), "http {\n}\n").unwrap();
        let cert = tmp.path().join("site.pem");
        let key = tmp.path().join("site.key");
        std::fs::write(&cert, "c").unwrap();
        std::fs::write(&key, "k").unwrap();
        let f = facts(TargetOs::MacOs);
        let good = Answers {
            nginx: nginx.display().to_string(),
            install_dir: "/usr/local/power-oficina".into(),
            server_name: "MacBook-Pro.local".into(),
            cert: cert.display().to_string(),
            key: key.display().to_string(),
            other_server: false,
            secrets: vec![("DB_PASS".into(), "s3cret".into()), ("API_KEY".into(), "k=1".into())],
        };
        assert!(check(&f, &good, false, Lang::En).is_empty(), "{:?}", check(&f, &good, false, Lang::En));
        let mut rows = 0;
        let mut refused = |change: &dyn Fn(&mut Answers), kept: bool, field: Field, words: &str| {
            let mut a = good.clone();
            change(&mut a);
            let got = check(&f, &a, kept, Lang::En);
            assert!(got.iter().any(|(fl, m)| *fl == field && m.contains(words)), "{field:?} '{words}' in {got:?}");
            rows += 1;
        };
        refused(&|a| a.nginx.clear(), false, Field::Nginx, "nginx folder is required");
        refused(&|a| a.nginx = "/no/such/nginx".into(), false, Field::Nginx, "nginx.conf was not found");
        refused(&|a| a.install_dir = "relative/dir".into(), false, Field::InstallDir, "installation folder");
        refused(&|a| a.install_dir = "/opt/my app".into(), false, Field::InstallDir, "installation folder");
        refused(&|a| a.server_name.clear(), false, Field::ServerName, "--server-name");
        refused(&|a| a.server_name = "http://x".into(), false, Field::ServerName, "letters, digits");
        refused(&|a| a.server_name = "_".into(), false, Field::ServerName, "not * or _");
        refused(&|a| a.server_name = "*.example.com app.example.com".into(), false, Field::ServerName, "not * or _");
        refused(&|a| a.cert.clear(), false, Field::Cert, "--cert");
        refused(&|a| a.key = "/no/key.pem".into(), false, Field::Key, "file not found");
        refused(&|a| a.secrets[1].1.clear(), false, Field::Secret(1), "DB_PASS API_KEY");
        refused(&|a| a.secrets[0].1 = "two\nlines".into(), false, Field::Secret(0), "DB_PASS");
        let mut update = good.clone();
        update.secrets.iter_mut().for_each(|s| s.1.clear());
        assert!(check(&f, &update, true, Lang::En).is_empty(), "an update keeps the secrets");
        assert_eq!(update.env_file_text(), None, "nothing typed: no environment file");
        assert_eq!(good.env_file_text().as_deref(), Some("DB_PASS=s3cret\nAPI_KEY=k=1\n"));
        let pt = check(&f, &Answers { server_name: "_".into(), ..good.clone() }, false, Lang::Pt);
        assert!(pt.iter().any(|(_, m)| m.contains("primeiro nome")), "the messages are in the installer's language: {pt:?}");
        let w = facts(TargetOs::Windows);
        let mut wa = good.clone();
        wa.install_dir = r"C:\Program Files\Power Oficina".into();
        assert!(!check(&w, &wa, false, Lang::En).iter().any(|(f, _)| *f == Field::InstallDir), "a Windows folder may hold spaces");
        wa.server_name.clear();
        assert!(check(&w, &wa, false, Lang::En).iter().any(|(_, m)| m.contains("-ServerName")));
        println!("answers refused: {rows} cases with the script's own words; the good answers and an update pass");
    }

    /// Spec 120 R5: the script is run with its own parameters, so it asks nothing; on Windows with its own names.
    #[test]
    fn the_answers_become_the_installers_own_parameters() {
        let a = Answers {
            nginx: "/opt/homebrew/etc/nginx".into(),
            install_dir: "/usr/local/power-oficina/".into(),
            server_name: " MacBook-Pro.local   192.168.0.10 ".into(),
            cert: "/certs/site.pem".into(),
            key: "/certs/site.key".into(),
            other_server: false,
            secrets: vec![],
        };
        let env = PathBuf::from("/tmp/x/backend.env");
        let unix = arguments(&facts(TargetOs::MacOs), &a, Some(&env));
        assert_eq!(
            unix,
            ["/opt/homebrew/etc/nginx", "--install-dir", "/usr/local/power-oficina", "--server-name", "MacBook-Pro.local 192.168.0.10", "--cert", "/certs/site.pem", "--key", "/certs/site.key", "--env-file", "/tmp/x/backend.env"]
        );
        let win = arguments(&facts(TargetOs::Windows), &a, None);
        assert_eq!(win[0], "-NginxDir");
        assert!(win.contains(&"-InstallDir".to_owned()) && win.contains(&"-ServerName".to_owned()) && win.contains(&"-Cert".to_owned()));
        assert!(!win.contains(&"-EnvFile".to_owned()), "no secrets typed: no environment file");
        let plain = parse_script(&install(TargetOs::Linux, false, false), false).unwrap();
        let no_tls = arguments(&plain, &Answers { server_name: "_".into(), ..a.clone() }, None);
        assert!(!no_tls.iter().any(|s| s == "--cert"), "{no_tls:?}");
    }

    /// Spec 127 R5: the window refuses a server the application does not call until it is told to go on, and then runs the
    /// installer with that yes; an update starts from the yes of the last install.
    #[test]
    fn another_server_than_the_applications_needs_a_yes() {
        for (os, flag) in [(TargetOs::MacOs, "--other-server"), (TargetOs::Windows, "-OtherServer")] {
            let mut f = parse_script(&install_for(os, true, true, Serves::Mobile), os == TargetOs::Windows).unwrap();
            f.server_default = "App.example.com".into();
            for (names, other) in [("app.example.com", false), ("APP.EXAMPLE.COM www.example.com", false), ("x.example.org *.example.com", false), ("", true), ("www.example.com", true), ("app.example.com.br", true)] {
                assert_eq!(f.is_another_server(names), other, "{names:?}");
            }
            let mut a = Answers { server_name: "backup.example.com".into(), ..Default::default() };
            let said = |a: &Answers| check(&f, a, true, Lang::En).into_iter().find(|(fl, _)| *fl == Field::ServerName).map(|(_, t)| t);
            let text = said(&a).expect("refused");
            assert!(text.contains("backup.example.com") && text.contains("App.example.com"), "{text}");
            assert!(!arguments(&f, &a, None).iter().any(|x| x == flag));
            a.other_server = true;
            assert_eq!(said(&a), None);
            assert!(arguments(&f, &a, None).iter().any(|x| x == flag));
            a.server_name = "app.example.com".into();
            assert!(!arguments(&f, &a, None).iter().any(|x| x == flag), "the application's own server needs no yes");
            for serves in [Serves::Site, Serves::Desktop] {
                f.serves = serves;
                assert!(!f.is_another_server("backup.example.com"), "{serves:?}: nothing was built for one server");
            }
        }
    }

    /// Spec 120 R6: the elevated command runs the script with its parameters, every word quoted, its output to the log
    /// and its exit code to a file — and the shell line, run here without elevation, really does so.
    #[test]
    fn the_elevated_command_quotes_every_word_and_the_shell_line_really_runs() {
        let tmp = tempfile::tempdir().unwrap();
        let script = tmp.path().join("my app's-install.sh");
        std::fs::write(&script, "printf '%s\\n' \"$@\"\necho 'to stderr' >&2\nexit 3\n").unwrap();
        let log = tmp.path().join("install.log");
        let exit = tmp.path().join("install.exit");
        let args = vec!["/etc/nginx".to_owned(), "--server-name".to_owned(), "a b".to_owned(), "it's \"x\"".to_owned()];
        let line = shell_line(&script, &args, &log, &exit);
        // The shell line is for macOS and Linux, and only runs where there is a /bin/sh.
        #[cfg(unix)]
        {
            let st = Command::new("/bin/sh").arg("-c").arg(&line).status().unwrap();
            assert!(st.success());
            assert_eq!(std::fs::read_to_string(&log).unwrap(), "/etc/nginx\n--server-name\na b\nit's \"x\"\nto stderr\n");
            assert_eq!(std::fs::read_to_string(&exit).unwrap().trim(), "3");
        }
        #[cfg(not(unix))]
        assert!(line.starts_with("/bin/bash ") && line.contains("'a b'"), "{line}");

        let mac = elevated(TargetOs::MacOs, &script, &args, &log, &exit, "PowerRustCOBOL AI wants to install \"Power Oficina\".");
        let mac_args: Vec<String> = mac.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(mac.get_program(), "/usr/bin/osascript");
        assert!(mac_args[1].starts_with("do shell script \"/bin/bash ") && mac_args[1].ends_with("with administrator privileges"), "{}", mac_args[1]);
        assert!(mac_args[1].contains("\\\"Power Oficina\\\""), "the prompt's quotes are escaped: {}", mac_args[1]);
        let linux = elevated(TargetOs::Linux, &script, &args, &log, &exit, "");
        assert_eq!(linux.get_program(), "pkexec");
        let win = elevated(TargetOs::Windows, Path::new(r"C:\p\X-install.ps1"), &["-NginxDir".into(), r"C:\nginx".into()], Path::new(r"C:\t\l.log"), Path::new(r"C:\t\e.txt"), "");
        let w: Vec<String> = win.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert!(w.last().unwrap().contains("-Verb RunAs") && w.last().unwrap().contains("-EncodedCommand"));
        let ps = powershell_line(Path::new(r"C:\p\X-install.ps1"), &["-NginxDir".into(), r"C:\it's".into()], Path::new(r"C:\t\l.log"), Path::new(r"C:\t\e.txt"));
        assert!(ps.contains(r"& 'C:\p\X-install.ps1' -NginxDir 'C:\it''s'") && ps.contains("Set-Content -LiteralPath 'C:\\t\\e.txt' -Value $c"), "{ps}");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"M"), "TQ==");
    }

    /// Spec 120 R7: the log is read as it grows, whole lines only, without the byte-order mark PowerShell writes.
    #[test]
    fn the_log_is_read_in_whole_lines_as_it_grows() {
        let tmp = tempfile::tempdir().unwrap();
        let log = tmp.path().join("l.log");
        assert_eq!(read_new_lines(&log, 0), (Vec::new(), 0), "no log yet");
        std::fs::write(&log, b"\xEF\xBB\xBF==> one\r\n==> tw").unwrap();
        let (l, off) = read_new_lines(&log, 0);
        assert_eq!(l, ["==> one"]);
        std::fs::write(&log, b"\xEF\xBB\xBF==> one\r\n==> two\n").unwrap();
        let (l, off2) = read_new_lines(&log, off);
        assert_eq!(l, ["==> two"]);
        assert_eq!(read_new_lines(&log, off2).0, Vec::<String>::new());
    }

    /// Spec 120 R1: the installer of this computer is found in `dist/backend`, in the system's folder or the system-less one.
    #[test]
    fn the_installer_of_this_computer_is_found_in_dist_backend() {
        let tmp = tempfile::tempdir().unwrap();
        let ext = TargetOs::host().script_ext();
        assert_eq!(installer_for_this_computer(tmp.path(), Some("sys-x")), None);
        std::fs::create_dir_all(tmp.path().join("sys-x")).unwrap();
        std::fs::write(tmp.path().join("sys-x").join(format!("App-install.{ext}")), "").unwrap();
        std::fs::write(tmp.path().join("sys-x").join("App.zip"), "").unwrap();
        assert_eq!(installer_for_this_computer(tmp.path(), Some("sys-x")), Some(tmp.path().join("sys-x").join(format!("App-install.{ext}"))));
        let os_word = match TargetOs::host() {
            TargetOs::Linux => "linux",
            TargetOs::MacOs => "macos",
            TargetOs::Windows => "windows",
        };
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(other.path().join(os_word)).unwrap();
        std::fs::write(other.path().join(os_word).join(format!("Site-install.{ext}")), "").unwrap();
        assert!(installer_for_this_computer(other.path(), Some("sys-x")).is_some(), "a project with no Backend: the system-less folder");
    }
}
