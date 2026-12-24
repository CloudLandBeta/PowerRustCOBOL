// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A file of an Amazon S3 bucket, asked for with a signature (spec 117 M9, T71).
//!
//! **Signed here.** The Backend runner links no AWS SDK (its dependency guard says so), and one `GET` needs only the
//! published Signature Version 4: a canonical request, its hash, and a chain of HMACs. The key itself is never sent.
//!
//! **Whose keys**, the first that is there:
//!
//! 1. the connection's own variable, `COBOLT_CONNECTION_KEY_<ID>`, as `<key id>:<secret>` or `<key id>:<secret>:<token>`;
//! 2. where a program that has the AWS SDK gave its sign-in ([`sign_in_with`]; the IDE and `rcrun` do), the connection's
//!    AWS CLI profile: static keys, `aws login`, IAM Identity Center, a role;
//! 3. the standard variables `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`;
//! 4. the role of the container (ECS, EKS Pod Identity), then that of the EC2 machine. Its keys last some hours and are
//!    asked for again five minutes before they end.
//!
//! `AWS_ENDPOINT_URL_S3` or `AWS_ENDPOINT_URL`, the AWS tools' own variables, name another service that speaks S3.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cobolt_insight::files::{is_this_machine, Fetch};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

/// Keys to sign with. Never printed: it has no `Debug`.
#[derive(Clone)]
pub struct AwsKeys {
    pub id: String,
    pub secret: String,
    pub token: Option<String>,
}

/// The keys an AWS CLI profile (none is the default one) stands for, asked with a region.
pub type AwsSignIn = fn(profile: Option<&str>, region: &str) -> Result<AwsKeys, String>;

static SIGN_IN: OnceLock<AwsSignIn> = OnceLock::new();

/// Gives this process a sign-in that reads AWS CLI profiles. The first one given stays.
pub fn sign_in_with(sign_in: AwsSignIn) {
    let _ = SIGN_IN.set(sign_in);
}

/// How long the machine's own service that gives a role's keys may take. Off AWS nothing answers.
const ROLE_WAIT: Duration = Duration::from_secs(2);

/// How long before their end a role's keys are asked for again.
const ROLE_MARGIN: u64 = 300;

type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The address to ask for `ask`'s file (`s3://bucket/key`), and the headers that sign it.
pub(crate) fn signed(ask: &Fetch, variable: &str, env: Env) -> Result<(url::Url, Vec<(String, String)>), String> {
    let region = ask.region.as_deref().unwrap_or_default();
    let at = address(ask, region, env)?;
    let keys = keys(ask, variable, region, env)?;
    let host = match at.port() {
        Some(port) => format!("{}:{port}", at.host_str().unwrap_or_default()),
        None => at.host_str().unwrap_or_default().to_string(),
    };
    let (_, stamp) = stamps(now());
    let mut headers = vec![("host".to_string(), host), ("x-amz-content-sha256".to_string(), hex(&Sha256::digest(b""))), ("x-amz-date".to_string(), stamp.clone())];
    if let Some(token) = &keys.token {
        headers.push(("x-amz-security-token".to_string(), token.clone()));
    }
    let authorization = authorization(&keys, region, &stamp, at.path(), &headers);
    headers.remove(0); // the HTTP client writes the same Host itself
    headers.push(("Authorization".to_string(), authorization));
    Ok((at, headers))
}

/// Where the file is: its bucket's own server, or one path of the region's server when the bucket's name has a dot, which
/// no certificate covers, or of the service the environment names.
fn address(ask: &Fetch, region: &str, env: Env) -> Result<url::Url, String> {
    let (bucket, key) = ask.address.strip_prefix("s3://").and_then(|r| r.split_once('/')).ok_or("the address is not one")?;
    let key = key.split('/').map(encoded).collect::<Vec<_>>().join("/");
    let other = ["AWS_ENDPOINT_URL_S3", "AWS_ENDPOINT_URL"].iter().find_map(|v| given(env, v).map(|a| (v, a)));
    let text = match other {
        Some((variable, at)) => {
            let good = cobolt_insight::files::host_of(&at).is_some_and(|(scheme, host)| scheme == "https" || scheme == "http" && is_this_machine(host));
            if !good {
                return Err(format!("{variable} must start with https://"));
            }
            format!("{}/{bucket}/{key}", at.trim_end_matches('/'))
        }
        None => {
            let suffix = if region.starts_with("cn-") { "amazonaws.com.cn" } else { "amazonaws.com" };
            if bucket.contains('.') { format!("https://s3.{region}.{suffix}/{bucket}/{key}") } else { format!("https://{bucket}.s3.{region}.{suffix}/{key}") }
        }
    };
    url::Url::parse(&text).map_err(|_| "the address is not one".to_string())
}

fn given(env: Env, variable: &str) -> Option<String> {
    env(variable).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// One step of a key as the signature has it: every byte but letters, digits and `-_.~` as `%XX`.
fn encoded(step: &str) -> String {
    step.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// The `Authorization` of a `GET` of `path` with `headers`, which are in lower case and in order, and no body.
fn authorization(keys: &AwsKeys, region: &str, stamp: &str, path: &str, headers: &[(String, String)]) -> String {
    let named = headers.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>().join(";");
    let lines: String = headers.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let canonical = format!("GET\n{path}\n\n{lines}\n{named}\n{}", hex(&Sha256::digest(b"")));
    let day = &stamp[..8];
    let scope = format!("{day}/{region}/s3/aws4_request");
    let text = format!("AWS4-HMAC-SHA256\n{stamp}\n{scope}\n{}", hex(&Sha256::digest(canonical.as_bytes())));
    let key = [day, region, "s3", "aws4_request"].iter().fold(format!("AWS4{}", keys.secret).into_bytes(), |key, part| mac(&key, part.as_bytes()));
    format!("AWS4-HMAC-SHA256 Credential={}/{scope},SignedHeaders={named},Signature={}", keys.id, hex(&mac(&key, text.as_bytes())))
}

fn mac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = Hmac::<Sha256>::new_from_slice(key).expect("an HMAC takes a key of any length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// A second since 1970 as AWS writes it in an answer (`2026-12-24T03:04:05Z`) and in a signature (`20261224T030405Z`).
fn stamps(at: u64) -> (String, String) {
    let (days, s) = ((at / 86_400) as i64, at % 86_400);
    // Howard Hinnant's days-to-civil, for days since 1970.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    let long = format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", s / 3600, s / 60 % 60, s % 60);
    let short = long.replace(['-', ':'], "");
    (long, short)
}

fn keys(ask: &Fetch, variable: &str, region: &str, env: Env) -> Result<AwsKeys, String> {
    if let Some(text) = given(env, variable) {
        let mut parts = text.splitn(3, ':').map(str::to_string);
        return match (parts.next().filter(|p| !p.is_empty()), parts.next().filter(|p| !p.is_empty()), parts.next()) {
            (Some(id), Some(secret), token) if !text.contains(char::is_whitespace) => Ok(AwsKeys { id, secret, token: token.filter(|t| !t.is_empty()) }),
            _ => Err(format!("the keys in {variable} are written <key id>:<secret>, or <key id>:<secret>:<token>")),
        };
    }
    if let Some(sign_in) = SIGN_IN.get() {
        return sign_in(ask.profile.as_deref(), region);
    }
    if let (Some(id), Some(secret)) = (given(env, "AWS_ACCESS_KEY_ID"), given(env, "AWS_SECRET_ACCESS_KEY")) {
        return Ok(AwsKeys { id, secret, token: given(env, "AWS_SESSION_TOKEN") });
    }
    role(env)?.ok_or_else(|| format!("no AWS keys were found: give the machine a role that may read the bucket, or set {variable} to <key id>:<secret>"))
}

/// The keys of the container's role or the machine's; none where there is no such service.
fn role(env: Env) -> Result<Option<AwsKeys>, String> {
    let agent = ureq::AgentBuilder::new().redirects(0).timeout(ROLE_WAIT).build();
    if let Some(at) = container(env)? {
        return held(&at, || {
            let token = given(env, "AWS_CONTAINER_AUTHORIZATION_TOKEN_FILE").and_then(|f| std::fs::read_to_string(f).ok()).or_else(|| given(env, "AWS_CONTAINER_AUTHORIZATION_TOKEN"));
            let mut r = agent.get(&at);
            if let Some(t) = token.as_deref().map(str::trim) {
                r = r.set("Authorization", t);
            }
            r.call().ok().and_then(|a| a.into_string().ok()).ok_or_else(|| "the container's role gave no AWS keys".to_string())
        })
        .map(Some);
    }
    if given(env, "AWS_EC2_METADATA_DISABLED").is_some_and(|v| v.eq_ignore_ascii_case("true")) {
        return Ok(None);
    }
    let at = given(env, "AWS_EC2_METADATA_SERVICE_ENDPOINT").unwrap_or_else(|| "http://169.254.169.254".into());
    let at = at.trim_end_matches('/');
    if let Some(keys) = still_good(at) {
        return Ok(Some(keys));
    }
    // No answer here is a machine that is not on AWS.
    let Some(token) = agent.put(&format!("{at}/latest/api/token")).set("X-aws-ec2-metadata-token-ttl-seconds", "60").call().ok().and_then(|a| a.into_string().ok()) else { return Ok(None) };
    let get = |path: &str| agent.get(&format!("{at}/latest/meta-data/iam/security-credentials/{path}")).set("X-aws-ec2-metadata-token", token.trim()).call().ok().and_then(|a| a.into_string().ok());
    let Some(name) = get("").and_then(|names| names.lines().next().map(|n| n.trim().to_string())).filter(|n| !n.is_empty()) else { return Ok(None) };
    held(at, || get(&name).ok_or_else(|| "the machine's role gave no AWS keys".to_string())).map(Some)
}

/// Where a container asks for its role's keys. Anything but AWS's own two addresses and this machine must be `https`.
fn container(env: Env) -> Result<Option<String>, String> {
    if let Some(path) = given(env, "AWS_CONTAINER_CREDENTIALS_RELATIVE_URI") {
        return Ok(Some(format!("http://169.254.170.2/{}", path.trim_start_matches('/'))));
    }
    let Some(at) = given(env, "AWS_CONTAINER_CREDENTIALS_FULL_URI") else { return Ok(None) };
    let good = cobolt_insight::files::host_of(&at).is_some_and(|(scheme, host)| {
        scheme == "https" || scheme == "http" && (is_this_machine(host) || ["169.254.170.2", "169.254.170.23", "[fd00:ec2::23]"].contains(&host))
    });
    if good { Ok(Some(at)) } else { Err("AWS_CONTAINER_CREDENTIALS_FULL_URI must start with https://".into()) }
}

/// Roles' keys by where they came from, and when they end, as AWS wrote it.
fn roles() -> std::sync::MutexGuard<'static, HashMap<String, (AwsKeys, String)>> {
    static ROLES: OnceLock<Mutex<HashMap<String, (AwsKeys, String)>>> = OnceLock::new();
    ROLES.get_or_init(Default::default).lock().unwrap_or_else(PoisonError::into_inner)
}

fn still_good(at: &str) -> Option<AwsKeys> {
    // Both are written alike, so their order as text is their order in time.
    roles().get(at).filter(|(_, ends)| *ends > stamps(now() + ROLE_MARGIN).0).map(|(k, _)| k.clone())
}

/// The keys held from `at`, or those `ask` answers, read from AWS's JSON.
fn held(at: &str, ask: impl FnOnce() -> Result<String, String>) -> Result<AwsKeys, String> {
    if let Some(keys) = still_good(at) {
        return Ok(keys);
    }
    let answer: serde_json::Value = serde_json::from_str(&ask()?).map_err(|_| "the role's AWS keys could not be read".to_string())?;
    let text = |name: &str| answer[name].as_str().filter(|v| !v.is_empty()).map(str::to_string);
    let (Some(id), Some(secret)) = (text("AccessKeyId"), text("SecretAccessKey")) else { return Err("the role's AWS keys could not be read".into()) };
    let keys = AwsKeys { id, secret, token: text("Token") };
    if let Some(ends) = text("Expiration") {
        roles().insert(at.to_string(), (keys.clone(), ends));
    }
    Ok(keys)
}

/// What a refusal of S3 means: its answer names a code.
pub(crate) fn refusal(status: u16, answer: &str) -> String {
    let code = answer.split_once("<Code>").and_then(|(_, r)| r.split_once("</Code>")).map_or("", |(c, _)| c);
    match code {
        "NoSuchKey" => "the bucket has no such file".into(),
        "NoSuchBucket" => "there is no such bucket".into(),
        "PermanentRedirect" | "AuthorizationHeaderMalformed" | "IllegalLocationConstraintException" => "the bucket is in another region: correct the AWS connection's region".into(),
        "ExpiredToken" => "the AWS keys have ended: sign in again".into(),
        "InvalidAccessKeyId" | "SignatureDoesNotMatch" | "InvalidToken" => "the AWS keys are wrong".into(),
        "RequestTimeTooSkewed" => "this machine's clock is wrong, and AWS refuses its signature".into(),
        // Without the right to list the bucket, a file that is not there is refused too.
        _ if status == 403 => "it refused the request: the file is not there, or the AWS keys may not read it (s3:GetObject)".into(),
        _ if status == 301 => "the bucket is in another region: correct the AWS connection's region".into(),
        _ if status == 404 => "the bucket has no such file".into(),
        _ => format!("it answered HTTP {status}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AWS's own published example, "GET Object" of *Signature Calculations for the Authorization Header*.
    #[test]
    fn a_signature_is_the_one_aws_publishes_for_its_example() {
        let keys = AwsKeys { id: format!("AKIA{}", "IOSFODNN7EXAMPLE"), secret: format!("wJalrXUtnFEMI/K7MDENG/{}", "bPxRfiCYEXAMPLEKEY"), token: None };
        let headers: Vec<(String, String)> = [("host", "examplebucket.s3.amazonaws.com"), ("range", "bytes=0-9"), ("x-amz-content-sha256", "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"), ("x-amz-date", "20130524T000000Z")]
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .to_vec();
        let a = authorization(&keys, "us-east-1", "20130524T000000Z", "/test.txt", &headers);
        assert!(a.ends_with("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"), "{a}");
        assert!(a.contains("/20130524/us-east-1/s3/aws4_request,SignedHeaders=host;range;x-amz-content-sha256;x-amz-date,"), "{a}");
    }

    #[test]
    fn a_time_is_written_as_aws_writes_it() {
        for (at, long, short) in [(0, "1970-01-01T00:00:00Z", "19700101T000000Z"), (951_782_400, "2000-02-29T00:00:00Z", "20000229T000000Z"), (1_369_353_599, "2013-05-23T23:59:59Z", "20130523T235959Z")] {
            assert_eq!(stamps(at), (long.to_string(), short.to_string()));
        }
    }

    #[test]
    fn a_file_is_asked_of_its_buckets_own_server() {
        let at = |address: &str, region: &str, env: Env| super::address(&Fetch::new(address), region, env).map(|u| u.to_string());
        let none: Env = &|_| None;
        assert_eq!(at("s3://sales/2026/pão & café+1.csv", "sa-east-1", none).unwrap(), "https://sales.s3.sa-east-1.amazonaws.com/2026/p%C3%A3o%20%26%20caf%C3%A9%2B1.csv");
        assert_eq!(at("s3://my.sales/a.csv", "us-east-1", none).unwrap(), "https://s3.us-east-1.amazonaws.com/my.sales/a.csv");
        assert_eq!(at("s3://sales/a.csv", "cn-north-1", none).unwrap(), "https://sales.s3.cn-north-1.amazonaws.com.cn/a.csv");
        assert_eq!(at("s3://sales/a.csv", "us-east-1", &|v| (v == "AWS_ENDPOINT_URL_S3").then(|| "https://store.example.com/".into())).unwrap(), "https://store.example.com/sales/a.csv");
        assert!(at("s3://sales/a.csv", "us-east-1", &|v| (v == "AWS_ENDPOINT_URL").then(|| "http://store.example.com".into())).unwrap_err().contains("AWS_ENDPOINT_URL must start with https://"));
    }
}
