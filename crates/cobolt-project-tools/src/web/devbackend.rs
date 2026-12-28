// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **Where the Backend of a development run listens, and what the page is
//! built to call** (WASM-008 R6, WASM-003 R20).
//!
//! A Web page connects to the Backend address baked into its bundle by the
//! Build (`config.json` `backend.origins` and the `connect-src` of its
//! Content-Security-Policy). So a Preview that starts the project's Backend
//! must know the address the Backend **actually** listens on before it
//! builds. The rules, decided here without a process or a socket of their own
//! (the caller says which ports are free):
//!
//! * `[web] backend_url` **set** in the manifest is honoured as it is: the
//!   page is built for it. When it names this machine, the Backend is started
//!   on its port; when that port is already taken, it is not started (the
//!   page calls whatever listens there, and the developer is told); when it
//!   names another machine, no local Backend is started.
//! * `[web] backend_url` **empty**: the Backend is started on the port of
//!   `backend/backend.toml` `[server] listen` (the developer sets it in the
//!   project's properties), on loopback. There is **no fallback**: when that
//!   port is taken, or none is set, the Backend is not started and the
//!   Preview says why, so the address a page was built for stays the address
//!   the Backend has after a restart.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::path::Path;
use std::time::{Duration, Instant};

/// What a Preview does about the project's Backend before it builds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DevBackendPlan {
    /// Start the Backend with `--listen <listen>` and wait for its address.
    Start {
        /// `host:port` for `rcrun backend run --listen`.
        listen: String,
        /// Build the page for the address the Backend reports (the manifest
        /// names none); `false` keeps the manifest's.
        bake_reported: bool,
    },
    /// The port the project defines is in use by another process: the Backend is **not** started, and no other
    /// port is tried — the page's address must not change between runs.
    PortBusy { port: u16 },
    /// The project defines no usable port (`[server] listen` absent, `0` or unreadable): the Backend is not started.
    NoPort,
    /// The manifest's loopback address is already in use: no Backend is
    /// started; the page is built for that address.
    Taken { url: String },
    /// The manifest names another machine: no local Backend is started.
    Remote { url: String },
}

/// `[server] listen` of `backend/backend.toml` in `project_dir`, if it says one.
pub fn configured_listen(project_dir: &Path) -> Option<String> {
    let text = std::fs::read_to_string(project_dir.join("backend").join("backend.toml")).ok()?;
    let table = text.parse::<toml::Table>().ok()?;
    table.get("server")?.get("listen")?.as_str().map(|s| s.trim().to_owned()).filter(|s| !s.is_empty())
}

/// Can a socket be bound on `127.0.0.1:port` now? (A port in use answers `false`.)
pub fn loopback_port_is_free(port: u16) -> bool {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, port))).is_ok()
}

/// Wait up to `allowance` for a socket to be bindable on `127.0.0.1:port`; `true` as soon as one is (the port is
/// looked at least once, whatever the allowance). For the moment a system keeps a port after the server that held it
/// has stopped.
pub fn wait_for_loopback_port(port: u16, allowance: Duration) -> bool {
    let end = Instant::now() + allowance;
    loop {
        if loopback_port_is_free(port) {
            return true;
        }
        if Instant::now() >= end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

/// Any free loopback port. The Preview's page does not use one: its port is the project's, the same on every run.
/// The port is released at once.
pub fn free_loopback_port() -> Option<u16> {
    TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).ok().and_then(|l| l.local_addr().ok()).map(|a| a.port())
}

/// The origin of a page served on `port` by the Preview's dev server.
pub fn page_origin_of(port: u16) -> String {
    format!("http://127.0.0.1:{port}")
}

/// The port of an origin written by [`page_origin_of`].
pub fn page_port_of(origin: &str) -> Option<u16> {
    origin.strip_prefix("http://127.0.0.1:")?.parse().ok()
}

/// Is `host` a name or address of this machine?
fn is_loopback_host(host: &str) -> bool {
    let h = host.trim().trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "::1" || h.ends_with(".localhost")
}

/// The host and the port of a `ws://` / `wss://` address (the scheme's default port when none is written).
fn host_and_port(url: &str) -> Option<(String, u16)> {
    let (scheme, rest) = url.trim().split_once("://")?;
    let default = match scheme.to_ascii_lowercase().as_str() {
        "ws" => 80,
        "wss" => 443,
        _ => return None,
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    if let Some(v6) = authority.strip_prefix('[') {
        let (host, after) = v6.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => default,
        };
        return Some((host.to_owned(), port));
    }
    match authority.rsplit_once(':') {
        Some((h, p)) => Some((h.to_owned(), p.parse().ok()?)),
        None => Some((authority.to_owned(), default)),
    }
    .filter(|(h, _)| !h.is_empty())
}

/// The port of a `ws://` / `wss://` address of this machine (`ws://127.0.0.1:8443/ws` → 8443); `None` for another
/// machine's address or one that does not read as an address.
pub fn loopback_port_of(url: &str) -> Option<u16> {
    host_and_port(url).filter(|(h, _)| is_loopback_host(h)).map(|(_, p)| p)
}

/// `url` with its port replaced by `port`, when it is a plain `ws://` address of this machine — the address a
/// development run starts the Backend at (see [`plan`]), so it must follow the Backend port of the project's
/// properties. The scheme, host and path are kept as written. `None` for an empty address, a `wss://` one or one of
/// another machine: those are not the IDE run's to change.
pub fn with_loopback_port(url: &str, port: u16) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = url.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("ws") {
        return None;
    }
    let (host, _) = host_and_port(url)?;
    if !is_loopback_host(&host) {
        return None;
    }
    let (authority, tail) = rest.split_at(rest.find(['/', '?', '#']).unwrap_or(rest.len()));
    let (userinfo, host_port) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let host_part = if host_port.starts_with('[') {
        &host_port[..=host_port.find(']')?]
    } else {
        host_port.rsplit_once(':').map_or(host_port, |(h, _)| h)
    };
    let userinfo = userinfo.map(|u| format!("{u}@")).unwrap_or_default();
    Some(format!("{scheme}://{userinfo}{host_part}:{port}{tail}"))
}

/// The port of a `host:port` listen address; `None` when it is not one.
fn listen_port(listen: &str) -> Option<u16> {
    let (_, port) = listen.trim().rsplit_once(':')?;
    port.parse().ok()
}

/// Decide what a Preview does about the Backend (see the module comment).
/// `manifest_url` is `[web] backend_url`; `configured` is
/// [`configured_listen`]; `port_is_free` answers for a loopback port.
pub fn plan(manifest_url: &str, configured: Option<&str>, port_is_free: impl Fn(u16) -> bool) -> DevBackendPlan {
    let manifest_url = manifest_url.trim();
    if !manifest_url.is_empty() {
        return match host_and_port(manifest_url) {
            Some((host, port)) if is_loopback_host(&host) => {
                if port_is_free(port) {
                    DevBackendPlan::Start { listen: format!("127.0.0.1:{port}"), bake_reported: false }
                } else {
                    DevBackendPlan::Taken { url: manifest_url.to_owned() }
                }
            }
            _ => DevBackendPlan::Remote { url: manifest_url.to_owned() },
        };
    }
    // A development run listens on this machine only, on the port the project defines — never on a random one.
    match configured.and_then(listen_port).filter(|p| *p != 0) {
        Some(port) if port_is_free(port) => {
            DevBackendPlan::Start { listen: format!("127.0.0.1:{port}"), bake_reported: true }
        }
        Some(port) => DevBackendPlan::PortBusy { port },
        None => DevBackendPlan::NoPort,
    }
}

/// The origin (`scheme://host:port`) of a `ws://` / `wss://` address, to compare two of them.
pub fn origin(url: &str) -> Option<String> {
    let (scheme, _) = url.trim().split_once("://")?;
    let (host, port) = host_and_port(url)?;
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    Some(format!("{}://{}:{port}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FREE: fn(u16) -> bool = |_| true;
    const TAKEN: fn(u16) -> bool = |_| false;

    /// A plain `ws://` address of this machine follows the Backend port, keeping how it was written; any other
    /// address is not the IDE run's and is left alone.
    #[test]
    fn a_loopback_ws_address_takes_the_new_backend_port_and_nothing_else_does() {
        let follow = |url: &str| with_loopback_port(url, 8447);
        assert_eq!(follow("ws://127.0.0.1:8443").as_deref(), Some("ws://127.0.0.1:8447"));
        assert_eq!(follow(" ws://localhost:8443/ws?x=1 ").as_deref(), Some("ws://localhost:8447/ws?x=1"));
        assert_eq!(follow("ws://[::1]:8443/ws").as_deref(), Some("ws://[::1]:8447/ws"));
        assert_eq!(follow("WS://app.localhost/ws").as_deref(), Some("WS://app.localhost:8447/ws"), "no port written");
        assert_eq!(follow("ws://[::1]").as_deref(), Some("ws://[::1]:8447"));
        assert_eq!(follow("ws://127.0.0.1:8447").as_deref(), Some("ws://127.0.0.1:8447"), "already there");
        for kept in ["", "wss://127.0.0.1:8443", "wss://api.example.com/ws", "ws://192.168.1.10:8443", "ws://localhost.evil.com:8443", "http://127.0.0.1:8443"] {
            assert_eq!(follow(kept), None, "{kept:?}");
        }
        // What it writes is what a run then starts the Backend at.
        assert_eq!(
            plan(&follow("ws://127.0.0.1:8443/ws").unwrap(), Some("127.0.0.1:8447"), FREE),
            DevBackendPlan::Start { listen: "127.0.0.1:8447".into(), bake_reported: false }
        );
    }

    #[test]
    fn an_empty_manifest_address_starts_the_backend_on_its_configured_port_and_bakes_what_it_reports() {
        assert_eq!(
            plan("", Some("127.0.0.1:8443"), FREE),
            DevBackendPlan::Start { listen: "127.0.0.1:8443".into(), bake_reported: true }
        );
        // A network address in backend.toml: a development run still listens on loopback.
        assert_eq!(
            plan("  ", Some("0.0.0.0:9000"), FREE),
            DevBackendPlan::Start { listen: "127.0.0.1:9000".into(), bake_reported: true }
        );
    }

    #[test]
    fn a_configured_port_in_use_is_refused_never_replaced_by_a_random_one() {
        assert_eq!(plan("", Some("127.0.0.1:8443"), TAKEN), DevBackendPlan::PortBusy { port: 8443 });
        // Only the configured port is asked about.
        assert_eq!(plan("", Some("127.0.0.1:8443"), |p| p != 8443), DevBackendPlan::PortBusy { port: 8443 });
        assert!(matches!(plan("", Some("127.0.0.1:8443"), |p| p == 8443), DevBackendPlan::Start { .. }));
    }

    #[test]
    fn no_configured_port_is_refused() {
        for configured in [None, Some("127.0.0.1:0"), Some("not an address")] {
            assert_eq!(plan("", configured, FREE), DevBackendPlan::NoPort, "{configured:?}");
            assert_eq!(plan("", configured, TAKEN), DevBackendPlan::NoPort, "{configured:?}");
        }
    }

    #[test]
    fn a_manifest_address_on_this_machine_is_honoured_and_the_backend_started_there() {
        for url in ["ws://127.0.0.1:8750/ws", "ws://localhost:8750", "ws://[::1]:8750/ws", "ws://app.localhost:8750"] {
            assert_eq!(
                plan(url, Some("127.0.0.1:8443"), FREE),
                DevBackendPlan::Start { listen: "127.0.0.1:8750".into(), bake_reported: false },
                "{url}"
            );
        }
        assert_eq!(
            plan("ws://127.0.0.1", None, FREE),
            DevBackendPlan::Start { listen: "127.0.0.1:80".into(), bake_reported: false },
            "the scheme's port"
        );
    }

    #[test]
    fn a_manifest_address_in_use_is_not_started_and_never_moved() {
        assert_eq!(plan("ws://127.0.0.1:8750/ws", None, TAKEN), DevBackendPlan::Taken { url: "ws://127.0.0.1:8750/ws".into() });
    }

    #[test]
    fn a_manifest_address_elsewhere_starts_nothing() {
        for url in ["wss://api.example.com/ws", "wss://api.example.com:8443", "ws://10.0.0.5:8443"] {
            assert_eq!(plan(url, Some("127.0.0.1:8443"), FREE), DevBackendPlan::Remote { url: url.into() }, "{url}");
        }
    }

    #[test]
    fn the_configured_listen_is_read_from_backend_toml() {
        let dir = std::env::temp_dir().join(format!("prc-devbackend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("backend")).unwrap();
        assert_eq!(configured_listen(&dir), None, "no backend.toml");
        std::fs::write(dir.join("backend/backend.toml"), "# c\n[server]\nlisten = \"127.0.0.1:8443\"\n").unwrap();
        assert_eq!(configured_listen(&dir).as_deref(), Some("127.0.0.1:8443"));
        std::fs::write(dir.join("backend/backend.toml"), "[auth]\nissuer = []\n").unwrap();
        assert_eq!(configured_listen(&dir), None, "no [server] listen");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A held port is never free. A released one is, unless another program of this computer (a test beside this one) takes it
    /// in between: then another port is tried.
    #[test]
    fn a_port_in_use_is_seen() {
        let freed = (0..10).any(|_| {
            let held = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
            let port = held.local_addr().unwrap().port();
            assert!(!loopback_port_is_free(port), "port {port} is held");
            drop(held);
            loopback_port_is_free(port)
        });
        assert!(freed, "ten released ports were all seen as in use");
    }

    /// A port held for a moment is waited for; one held for good is refused when the allowance is spent; a free one
    /// answers at once. Measured, not assumed.
    #[test]
    fn a_port_that_is_released_during_the_wait_is_given_and_one_that_is_not_is_refused() {
        let free = free_loopback_port().expect("a free port");
        let t = Instant::now();
        assert!(wait_for_loopback_port(free, Duration::from_secs(5)));
        let on_free = t.elapsed();
        assert!(on_free < Duration::from_millis(500), "a free port answers at once: {on_free:?}");

        let held = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = held.local_addr().unwrap().port();
        let t = Instant::now();
        assert!(!wait_for_loopback_port(port, Duration::from_millis(300)));
        let refused = t.elapsed();
        assert!(refused >= Duration::from_millis(300) && refused < Duration::from_secs(3), "refused after the allowance: {refused:?}");

        let release = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(250));
            drop(held);
        });
        let t = Instant::now();
        assert!(wait_for_loopback_port(port, Duration::from_secs(5)));
        let released = t.elapsed();
        release.join().unwrap();
        assert!(released >= Duration::from_millis(150) && released < Duration::from_secs(2), "given once released: {released:?}");
        println!(
            "wait_for_loopback_port: a free port in {} ms; a held one refused after {} ms (allowance 300); one released after 250 ms given in {} ms",
            on_free.as_millis(),
            refused.as_millis(),
            released.as_millis()
        );
    }

    #[test]
    fn origins_compare_addresses_not_spellings() {
        assert_eq!(origin("ws://127.0.0.1:8443/ws").as_deref(), Some("ws://127.0.0.1:8443"));
        assert_eq!(origin("WS://127.0.0.1:8443").as_deref(), Some("ws://127.0.0.1:8443"));
        assert_eq!(origin("wss://Api.Example.com/ws").as_deref(), Some("wss://api.example.com:443"));
        assert_eq!(origin("ws://[::1]:9/ws").as_deref(), Some("ws://[::1]:9"));
        assert_ne!(origin("ws://127.0.0.1:8443/ws"), origin("ws://127.0.0.1:8444/ws"));
    }
}
