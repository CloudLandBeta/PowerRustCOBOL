// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The operating-system user a local Backend answers for (spec 117 T66, operator 2026-12-18).
//!
//! With `[auth] local_os_user = true`, a connection on loopback that sent no `Origin` (no browser
//! page) and carries no token is the user this Backend runs as: its name is the subject, and its
//! groups are its roles, so an insight's row and column policies apply to that user. A desktop
//! insight whose Viewer names no `InsightIdentity` reads its data so.
//!
//! The Backend cannot tell which local program is calling: any program on the computer can call it
//! as that user. That is why the setting is refused off loopback, applies to no browser page, and
//! is announced as a warning at every start. A reverse proxy (nginx) is such a program, and it calls
//! for people on the network: a connection it handed over is lent nothing
//! ([`asked_from_this_computer`]), and a package that installs behind nginx refuses the setting.

use std::collections::{BTreeMap, BTreeSet};

use crate::jwt::Claims;

/// The issuer written on the claims of the operating-system user (never a token's).
pub const ISSUER: &str = "os-user";

/// The user this process runs as, with its groups.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OsUser {
    pub name: String,
    /// Group names, sorted, the primary group included.
    pub groups: Vec<String>,
}

impl OsUser {
    /// The user this process runs as, read now.
    pub fn current() -> Result<OsUser, String> {
        current_user()
    }

    /// The claims a call is made with as this user: `sub` its name, its groups as roles and as the
    /// `groups` claim (comma-joined, as every list claim is). They do not expire: the user does not
    /// sign out of the Backend.
    pub fn claims(&self) -> Claims {
        let roles: BTreeSet<String> = self.groups.iter().cloned().collect();
        let mut flat = BTreeMap::new();
        flat.insert("sub".to_string(), self.name.clone());
        flat.insert("iss".to_string(), ISSUER.to_string());
        flat.insert("groups".to_string(), self.groups.join(","));
        Claims { sub: self.name.clone(), issuer: ISSUER.to_string(), exp: i64::MAX / 4, nbf: None, roles, flat, dev: false }
    }

    /// The warning every start prints while the setting is on.
    pub fn warning(&self) -> String {
        let groups = if self.groups.is_empty() { "none".to_string() } else { self.groups.join(", ") };
        format!(
            "auth.local_os_user is on: a call on this computer that carries no token runs as \"{}\", the operating-system user this Backend runs as (groups: {groups}). \
Any program on this computer can call this Backend as that user, so its row and column policies protect nothing from someone who can run a program here. \
Use it only for a Backend that serves one person on their own computer; otherwise name an InsightIdentity and turn it off.",
            self.name
        )
    }
}

/// The headers a proxy adds to say for whom it asks.
const PROXY_HEADERS: [&str; 7] = ["forwarded", "x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-forwarded-server", "x-real-ip", "via"];

/// Do the headers of a request that arrived on loopback say it was made on this computer, by a program that is not a
/// browser page? No `Origin`, a `Host` that names this computer's loopback (a proxy that keeps the name people typed
/// sends that one), and none of the headers a proxy adds.
pub fn asked_from_this_computer(headers: &axum::http::HeaderMap) -> bool {
    use axum::http::header::{HOST, ORIGIN};
    let mut hosts = headers.get_all(HOST).iter();
    let (Some(host), None) = (hosts.next().and_then(|h| h.to_str().ok()), hosts.next()) else { return false };
    !headers.contains_key(ORIGIN) && names_loopback(host) && !PROXY_HEADERS.iter().any(|h| headers.contains_key(*h))
}

/// Does a `Host` value (`name`, `name:port`, `[::1]:port`) name the loopback of the computer it is read on?
fn names_loopback(host: &str) -> bool {
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().unwrap_or(""),
        None => host.split(':').next().unwrap_or(""),
    };
    name.eq_ignore_ascii_case("localhost") || name.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback())
}

#[cfg(unix)]
fn current_user() -> Result<OsUser, String> {
    use std::ffi::{CStr, CString};

    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let mut pwd: libc::passwd = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 16 * 1024];
    let mut found: *mut libc::passwd = std::ptr::null_mut();
    // SAFETY: every pointer is to memory of the size given, alive for the call.
    let rc = unsafe { libc::getpwuid_r(uid, &mut pwd, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() {
        return Err(format!("the operating-system user {uid} has no entry in the user database"));
    }
    // SAFETY: pw_name points into `buf`, NUL-terminated by getpwuid_r.
    let name = unsafe { CStr::from_ptr(pwd.pw_name) }.to_string_lossy().into_owned();
    let primary = pwd.pw_gid;
    let c_name = CString::new(name.clone()).map_err(|_| "the operating-system user's name has a NUL in it".to_string())?;

    // getgrouplist's group type is `int` on Apple systems and `gid_t` elsewhere.
    #[cfg(target_vendor = "apple")]
    type Gid = libc::c_int;
    #[cfg(not(target_vendor = "apple"))]
    type Gid = libc::gid_t;
    let mut gids: Vec<Gid> = vec![0; 64];
    let mut gids_len: Vec<Gid> = Vec::new();
    for _ in 0..8 {
        let mut n = gids.len() as libc::c_int;
        // SAFETY: `gids` holds `n` entries; getgrouplist writes at most `n` and says how many it found.
        let rc = unsafe { libc::getgrouplist(c_name.as_ptr(), primary as Gid, gids.as_mut_ptr(), &mut n) };
        if rc >= 0 {
            gids.truncate(n.max(0) as usize);
            gids_len = std::mem::take(&mut gids);
            break;
        }
        let want = (n.max(0) as usize).max(gids.len() * 2);
        gids = vec![0; want];
    }
    if gids_len.is_empty() {
        gids_len.push(primary as Gid);
    }

    let mut groups = BTreeSet::new();
    for gid in gids_len {
        if let Some(g) = group_name(gid as libc::gid_t) {
            groups.insert(g);
        }
    }
    Ok(OsUser { name, groups: groups.into_iter().collect() })
}

#[cfg(unix)]
fn group_name(gid: libc::gid_t) -> Option<String> {
    let mut grp: libc::group = unsafe { std::mem::zeroed() };
    let mut buf = vec![0 as libc::c_char; 64 * 1024];
    let mut found: *mut libc::group = std::ptr::null_mut();
    // SAFETY: every pointer is to memory of the size given, alive for the call.
    let rc = unsafe { libc::getgrgid_r(gid, &mut grp, buf.as_mut_ptr(), buf.len(), &mut found) };
    if rc != 0 || found.is_null() {
        return None;
    }
    // SAFETY: gr_name points into `buf`, NUL-terminated by getgrgid_r.
    Some(unsafe { std::ffi::CStr::from_ptr(grp.gr_name) }.to_string_lossy().into_owned())
}

#[cfg(not(unix))]
fn current_user() -> Result<OsUser, String> {
    Err("auth.local_os_user is not available on this operating system yet: only Linux and macOS read the user and its groups".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn the_user_is_the_one_this_process_runs_as_with_its_groups() {
        let u = OsUser::current().expect("the user is read");
        let who = std::process::Command::new("id").arg("-un").output().expect("id runs");
        assert_eq!(u.name, String::from_utf8_lossy(&who.stdout).trim());
        let groups = std::process::Command::new("id").arg("-Gn").output().expect("id runs");
        let listed: BTreeSet<String> = String::from_utf8_lossy(&groups.stdout).split_whitespace().map(str::to_string).collect();
        let read: BTreeSet<String> = u.groups.iter().cloned().collect();
        assert!(!read.is_empty(), "at least the primary group");
        assert!(read.is_subset(&listed), "every group read is one `id -Gn` lists: read {read:?}, listed {listed:?}");
    }

    /// BUG-024: only a request a program made on this computer, and not one a proxy handed over.
    #[test]
    fn a_request_is_from_this_computer_only_when_nothing_says_otherwise() {
        let asked = |headers: &[(&'static str, &str)]| {
            let mut h = axum::http::HeaderMap::new();
            for (k, v) in headers {
                h.append(*k, v.parse().unwrap());
            }
            asked_from_this_computer(&h)
        };
        for host in ["127.0.0.1:8443", "127.0.0.1", "localhost:8443", "LOCALHOST", "[::1]:8443", "[::1]", "127.8.0.1:9"] {
            assert!(asked(&[("host", host)]), "{host}");
        }
        for host in ["app.example.com", "app.example.com:8443", "10.0.0.5:8443", "localhost.example.com", "127.0.0.1.example.com", "[2001:db8::1]:8443", "", ":8443"] {
            assert!(!asked(&[("host", host)]), "{host}");
        }
        assert!(!asked(&[]), "no Host at all");
        assert!(!asked(&[("host", "localhost"), ("host", "app.example.com")]), "two of them");
        assert!(!asked(&[("host", "localhost"), ("origin", "https://app.example.com")]), "a browser page");
        for h in PROXY_HEADERS {
            assert!(!asked(&[("host", "127.0.0.1:8443"), (h, "x")]), "{h}");
        }
    }

    #[test]
    fn its_claims_name_it_and_carry_its_groups_as_roles() {
        let u = OsUser { name: "ana".into(), groups: vec!["sales".into(), "staff".into()] };
        let c = u.claims();
        assert_eq!(c.sub, "ana");
        assert_eq!(c.issuer, ISSUER);
        assert!(c.roles.contains("sales") && c.roles.contains("staff"));
        assert_eq!(c.flat.get("groups").map(String::as_str), Some("sales,staff"));
        assert!(c.has_any_role(&["sales".to_string()]) && !c.has_any_role(&["admin".to_string()]));
        assert!(!c.dev);
        let w = u.warning();
        assert!(w.contains("\"ana\"") && w.contains("sales, staff") && w.contains("Any program on this computer"), "{w}");
    }
}
