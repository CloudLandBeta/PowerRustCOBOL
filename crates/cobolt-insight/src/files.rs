// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The files a data program asks the Backend to read for it (`COBOL::"INSIGHT-FILE-ROWS"`, spec 117 M9, T69): what is
//! asked, and the shape of the reader. The reader itself is the crate `cobolt-insight-files`, which each Backend engine
//! gives its runs: this crate is also the browser's, where no file is read.

use std::path::PathBuf;

/// A row: the values of the columns asked for, in their order.
pub type Row = Vec<Option<String>>;
/// The columns of a table, by the names the file gives them.
pub type Columns = Vec<String>;
/// Takes one row. An error stops the reading, which then answers that error.
pub type Sink<'a> = dyn FnMut(Row) -> Result<(), String> + 'a;
/// Hands the rows of a file to a [`Sink`].
pub type ReadRows = fn(&FileAsk, &mut Sink) -> Result<(), String>;

/// What a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Json,
    Excel,
    Parquet,
}

impl FileKind {
    pub const ALL: [FileKind; 3] = [FileKind::Json, FileKind::Excel, FileKind::Parquet];

    /// Its word in `INSIGHT-FILE-ROWS`.
    pub fn word(self) -> &'static str {
        match self {
            FileKind::Json => "JSON",
            FileKind::Excel => "EXCEL",
            FileKind::Parquet => "PARQUET",
        }
    }

    pub fn of_word(word: &str) -> Option<FileKind> {
        FileKind::ALL.into_iter().find(|k| k.word().eq_ignore_ascii_case(word.trim()))
    }

    /// How the names of its files end.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            FileKind::Json => &["json", "jsonl", "ndjson"],
            FileKind::Excel => &["xlsx", "xlsm", "xlsb", "xls", "ods"],
            FileKind::Parquet => &["parquet"],
        }
    }

    /// What a file is by its name's ending.
    pub fn of_path(path: &str) -> Option<FileKind> {
        let (_, end) = path.rsplit_once('.')?;
        FileKind::ALL.into_iter().find(|k| k.endings().iter().any(|e| e.eq_ignore_ascii_case(end)))
    }
}

impl FileAsk {
    /// The operands of `COBOL::"INSIGHT-FILE-ROWS" ( handle path format table header columns status message )`, as both
    /// engines read them: `header` is `N` for a table with none, `columns` the names separated by a tab.
    pub fn of_operands(path: PathBuf, format: &str, table: &str, header: &str, columns: &str) -> Result<FileAsk, String> {
        let kind = FileKind::of_word(format).ok_or_else(|| format!("COBOL::\"INSIGHT-FILE-ROWS\" reads JSON, EXCEL and PARQUET files, not “{}”", format.trim()))?;
        let columns = columns.trim_end_matches(' ');
        let columns = if columns.is_empty() { Vec::new() } else { columns.split('\t').map(|c| c.trim().to_string()).collect() };
        Ok(FileAsk { path, kind, table: table.trim().to_string(), header: !header.trim().eq_ignore_ascii_case("N"), columns })
    }
}

/// One table of a file, and the columns wanted of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAsk {
    pub path: PathBuf,
    pub kind: FileKind,
    /// JSON: the path of the list of rows, `$.data.items`. Excel: a sheet, or cells of one, `Sales!A4:F`. Parquet: `$`.
    pub table: String,
    /// Excel: whether the first row names the columns; without it a column is its letter.
    pub header: bool,
    pub columns: Columns,
}

/// Brings what a service answers into a file (`COBOL::"INSIGHT-FETCH"`, spec 117 T70), which a data program then reads as
/// any other. The crate `cobolt-insight-files` does it, for the same reason as [`ReadRows`].
pub type FetchFile = fn(&Fetch, &std::path::Path) -> Result<(), String>;

/// How long an answer is kept when the request does not say, in seconds.
pub const KEEP_SECONDS: u32 = 300;
/// How long a service is given to answer when the request does not say.
pub const TIMEOUT_SECONDS: u32 = 30;
/// The longest a service may be given.
pub const LONGEST_TIMEOUT: u32 = 600;

/// How the key is sent: the schemes of a project's REST connections, and AWS's signature for a file of an S3 bucket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignIn {
    /// `Authorization: Bearer <key>`
    Bearer,
    /// `Authorization: Basic <key>`, encoded when the key is `user:password`.
    Basic,
    /// `X-API-Key: <key>`
    ApiKey,
    /// The request is signed with the key, which is not sent: `s3://bucket/file` only.
    Aws,
}

impl SignIn {
    pub fn word(self) -> &'static str {
        match self {
            SignIn::Bearer => "Bearer",
            SignIn::Basic => "Basic",
            SignIn::ApiKey => "APIKey",
            SignIn::Aws => "AWS",
        }
    }

    pub fn of_word(word: &str) -> Option<SignIn> {
        [SignIn::Bearer, SignIn::Basic, SignIn::ApiKey, SignIn::Aws].into_iter().find(|k| k.word().eq_ignore_ascii_case(word.trim()))
    }
}

/// What to ask a service for. It never holds a key: it names the environment variable of the Backend that does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetch {
    pub address: String,
    pub headers: Vec<(String, String)>,
    pub sign_in: Option<(SignIn, String)>,
    /// `AWS`: the bucket's region.
    pub region: Option<String>,
    /// `AWS`: the AWS CLI profile whose keys sign when the variable has none, on a machine that has one.
    pub profile: Option<String>,
    /// How long the answer is used before the service is asked again; 0 asks every time.
    pub keep_seconds: u32,
    pub timeout_seconds: u32,
    /// Follows a redirect that stays on the same host.
    pub redirects: bool,
    pub verify_tls: bool,
}

impl Fetch {
    pub fn new(address: impl Into<String>) -> Fetch {
        Fetch { address: address.into(), headers: Vec::new(), sign_in: None, region: None, profile: None, keep_seconds: KEEP_SECONDS, timeout_seconds: TIMEOUT_SECONDS, redirects: true, verify_tls: true }
    }

    /// The request operand of `COBOL::"INSIGHT-FETCH"`: a line for each thing it says, `name: value`.
    pub fn to_text(&self) -> String {
        let mut out = format!("address: {}\n", self.address);
        for (k, v) in &self.headers {
            out += &format!("header: {k}: {v}\n");
        }
        if let Some((how, variable)) = &self.sign_in {
            out += &format!("sign-in: {} {variable}\n", how.word());
        }
        for (name, value) in [("region", &self.region), ("profile", &self.profile)] {
            if let Some(value) = value {
                out += &format!("{name}: {value}\n");
            }
        }
        out += &format!("keep: {}\ntimeout: {}\n", self.keep_seconds, self.timeout_seconds);
        if !self.redirects {
            out += "redirects: no\n";
        }
        if !self.verify_tls {
            out += "verify-tls: no\n";
        }
        out
    }

    /// Reads [`Fetch::to_text`]'s form, refusing a line it does not know and an address a key must not be sent to.
    pub fn of_text(text: &str) -> Result<Fetch, String> {
        let mut f = Fetch::new("");
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
            let (name, value) = line.split_once(':').map(|(n, v)| (n.trim(), v.trim())).ok_or_else(|| format!("the request's line “{name}” has no value", name = line.split_whitespace().next().unwrap_or_default()))?;
            let number = || value.parse::<u32>().map_err(|_| format!("the request's {name} is a number of seconds"));
            let yes = || match value.to_ascii_lowercase().as_str() {
                "yes" => Ok(true),
                "no" => Ok(false),
                _ => Err(format!("the request's {name} is yes or no")),
            };
            match name.to_ascii_lowercase().as_str() {
                "address" => f.address = value.to_string(),
                "header" => {
                    let (k, v) = value.split_once(':').map(|(k, v)| (k.trim(), v.trim())).filter(|(k, _)| is_header(k)).ok_or("a header of the request is written name: value")?;
                    f.headers.push((k.to_string(), v.to_string()));
                }
                "sign-in" => {
                    let (how, variable) = value.split_once(' ').unwrap_or((value, ""));
                    let how = SignIn::of_word(how).ok_or("the request's sign-in is Bearer, Basic, APIKey or AWS, and the environment variable that holds the key")?;
                    let variable = variable.trim();
                    if variable.is_empty() || !variable.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_') {
                        return Err("the request's sign-in names the environment variable that holds the key: capital letters, digits and _".into());
                    }
                    f.sign_in = Some((how, variable.to_string()));
                }
                "region" => f.region = Some(value.to_string()),
                "profile" => f.profile = Some(value.to_string()),
                "keep" => f.keep_seconds = number()?,
                "timeout" => f.timeout_seconds = number()?.clamp(1, LONGEST_TIMEOUT),
                "redirects" => f.redirects = yes()?,
                "verify-tls" => f.verify_tls = yes()?,
                _ => return Err(format!("the request has a line “{name}”, which is not one of address, header, sign-in, region, profile, keep, timeout, redirects and verify-tls")),
            }
        }
        f.check()?;
        Ok(f)
    }

    /// Whether the address may be asked: `https://`, `http://` when no key is sent or it stays on this machine, or a file of
    /// an S3 bucket.
    pub fn check(&self) -> Result<(), String> {
        let aws = matches!(self.sign_in, Some((SignIn::Aws, _)));
        if aws || self.address.starts_with("s3://") {
            s3_address(&self.address)?;
            let region = self.region.as_deref().unwrap_or_default();
            if region.is_empty() || !region.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
                return Err("a file on S3 needs its bucket's region, such as us-east-1".into());
            }
            return if aws { Ok(()) } else { Err("a file on S3 is asked for with the sign-in AWS".into()) };
        }
        let (scheme, host) = host_of(&self.address).ok_or("the address must start with https:// or http:// and name a server")?;
        if host.contains('@') {
            return Err("the address holds a user or a password: keep them in the REST connection's key".into());
        }
        match scheme.to_ascii_lowercase().as_str() {
            "https" => Ok(()),
            "http" if self.sign_in.is_none() || is_this_machine(host) => Ok(()),
            "http" => Err("http:// would send the key in clear text: use https://".into()),
            _ => Err("the address must start with https:// or http://".into()),
        }
    }
}

/// `COBOL::"INSIGHT-FETCH" ( request file status message )`, as both engines run it: `file` is a path of the Backend's
/// folder, made whole by `anchor`, and never one outside it.
pub fn fetch_operands(request: &str, file: &str, fetch: Option<FetchFile>, anchor: fn(&str) -> String) -> Result<(), String> {
    let fetch = fetch.ok_or("COBOL::\"INSIGHT-FETCH\" is for programs that run on the backend")?;
    let file = file.trim();
    let inside = !file.is_empty() && !file.contains(['\\', ':']) && std::path::Path::new(file).components().all(|c| matches!(c, std::path::Component::Normal(_)));
    if !inside {
        return Err(format!("COBOL::\"INSIGHT-FETCH\" keeps an answer in the Backend's folder, not in “{file}”"));
    }
    fetch(&Fetch::of_text(request)?, std::path::Path::new(&anchor(file)))
}

fn is_header(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// The bucket and the file of `s3://bucket/folder/file`, or what is wrong with it.
pub fn s3_address(address: &str) -> Result<(&str, &str), String> {
    let (bucket, file) = address.strip_prefix("s3://").and_then(|r| r.split_once('/')).ok_or("a file on S3 is written s3://bucket/folder/file")?;
    let named = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '.';
    if !(3..=63).contains(&bucket.len()) || !bucket.chars().all(named) || bucket.contains("..") || !bucket.starts_with(|c: char| c.is_ascii_alphanumeric()) {
        return Err(format!("“{bucket}” is not a bucket's name: a file on S3 is written s3://bucket/folder/file"));
    }
    if file.is_empty() || file.ends_with('/') {
        return Err("name one file of the bucket: s3://bucket/folder/file".into());
    }
    if file.chars().any(char::is_control) || file.split('/').any(|step| step == "." || step == "..") {
        return Err("the file's name on S3 cannot be asked for: it has a step . or .., or a control character".into());
    }
    Ok((bucket, file))
}

/// An address's scheme and host, with its port.
pub fn host_of(address: &str) -> Option<(&str, &str)> {
    let (scheme, rest) = address.split_once("://")?;
    let host = &rest[..rest.find(['/', '?', '#']).unwrap_or(rest.len())];
    (!host.is_empty()).then_some((scheme, host))
}

/// Whether an address's host is this machine.
pub fn is_this_machine(host: &str) -> bool {
    let name = if let Some(v6) = host.strip_prefix('[') { v6.split(']').next().unwrap_or("") } else { host.split(':').next().unwrap_or("") };
    name == "localhost" || name.parse::<std::net::IpAddr>().is_ok_and(|a| a.is_loopback())
}

#[cfg(test)]
mod fetch_tests {
    use super::*;

    #[test]
    fn a_file_on_s3_is_asked_with_its_region_and_the_aws_sign_in() {
        let mut ask = Fetch::new("s3://sales-2026/eu/orders.csv");
        ask.sign_in = Some((SignIn::Aws, "COBOLT_CONNECTION_KEY_STORE".into()));
        assert!(ask.check().unwrap_err().contains("region"));
        ask.region = Some("sa-east-1".into());
        ask.profile = Some("My team".into());
        assert_eq!(Fetch::of_text(&ask.to_text()).unwrap(), ask);
        for (address, says) in [
            ("https://api.example.com/a", "s3://bucket/folder/file"),
            ("s3://sales-2026", "s3://bucket/folder/file"),
            ("s3://sales-2026/", "name one file"),
            ("s3://sales-2026/eu/", "name one file"),
            ("s3://Sales/a.csv", "not a bucket's name"),
            ("s3://a@b.c/a.csv", "not a bucket's name"),
            ("s3://sales-2026/../a.csv", "a step . or .."),
        ] {
            let e = Fetch { address: address.into(), ..ask.clone() }.check().unwrap_err();
            assert!(e.contains(says), "{address}: {e}");
        }
        for region in ["", "us-east-1.evil.example", "US"] {
            assert!(Fetch { region: Some(region.into()), ..ask.clone() }.check().is_err(), "{region}");
        }
        assert!(Fetch { sign_in: None, ..ask }.check().unwrap_err().contains("sign-in AWS"));
    }

    #[test]
    fn an_answer_is_kept_in_the_backends_folder_only() {
        fn kept(_: &Fetch, file: &std::path::Path) -> Result<(), String> {
            Err(file.display().to_string())
        }
        let ask = |file: &str| fetch_operands("address: https://a.example/x\n", file, Some(kept), |p| format!("/srv/app/{p}")).unwrap_err();
        assert_eq!(ask("data/a.json  "), "/srv/app/data/a.json");
        for outside in ["", "/etc/a.json", "../a.json", "data/../../a.json", "C:/a.json", "data\\a.json"] {
            assert!(ask(outside).contains("in the Backend's folder"), "{outside}");
        }
        assert!(fetch_operands("address: https://a.example/x\n", "a.json", None, str::to_string).unwrap_err().contains("on the backend"));
    }

    #[test]
    fn a_request_reads_back_as_it_was_written() {
        let mut f = Fetch::new("https://api.example.com/v1/orders?since=2026-01-01");
        assert_eq!(Fetch::of_text(&f.to_text()), Ok(f.clone()));
        f.headers = vec![("Accept".into(), "application/json".into()), ("X-Shop".into(), "a: b".into())];
        f.sign_in = Some((SignIn::ApiKey, "COBOLT_CONNECTION_KEY_AB_1".into()));
        (f.keep_seconds, f.timeout_seconds, f.redirects, f.verify_tls) = (0, 5, false, false);
        assert_eq!(Fetch::of_text(&f.to_text()), Ok(f));
    }

    #[test]
    fn a_request_that_would_leak_a_key_or_says_nothing_known_is_refused() {
        for (text, says) in [
            ("keep: 5", "must start with"),
            ("address: ftp://a.example/x", "must start with"),
            ("address: https://me:pw@a.example/x", "a user or a password"),
            ("address: http://a.example/x\nsign-in: Bearer SHOP_KEY", "in clear text"),
            ("address: https://a.example\nsign-in: Bearer s3cret-value", "names the environment variable"),
            ("address: https://a.example\nsign-in: Digest KEY", "Bearer, Basic, APIKey or AWS"),
            ("address: https://a.example\nkeep: long", "a number of seconds"),
            ("address: https://a.example\ncolour: red", "is not one of"),
        ] {
            let e = Fetch::of_text(text).unwrap_err();
            assert!(e.contains(says) && !e.contains("s3cret"), "{text}: {e}");
        }
        for ok in ["address: http://127.0.0.1:8080/x\nsign-in: Bearer SHOP_KEY", "address: http://intranet/x"] {
            assert!(Fetch::of_text(ok).is_ok(), "{ok}");
        }
    }
}
