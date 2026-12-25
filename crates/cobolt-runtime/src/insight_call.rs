// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The calls a host makes to `INSIGHT-SERVICE` for an insight it shows or prints (spec 117 T40, T66, T78): as the
//! application, or as the user signed in to a control of the form.

use crate::interpreter::remote;

/// The user a Viewer's data calls are made as (T66): the one signed in to `control`, whose tokens the runtime keeps under
/// `owner`. The token is read at each call and never reaches a page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub control: String,
    pub owner: String,
}

/// Whom the calls are made as: `None` for the application's own identity (an empty `InsightIdentity`), or the user signed
/// in to the AwsCognito control it names, whose `Connection` is `connection`. An error, for `LastError`, when it names
/// anything else: the insight's row and column policies would otherwise be applied to the wrong user, so nothing runs
/// (divergence 55).
pub fn identity(control: &str, connection: Option<&str>) -> Result<Option<Identity>, String> {
    let control = control.trim();
    if control.is_empty() {
        return Ok(None);
    }
    let Some(connection) = connection else {
        return Err(format!(
            "InsightIdentity names {control}, which is not an AwsCognito control of this form, so the insight does not run. Name the AwsCognito control the user signs in with, or leave InsightIdentity empty to show it with the application's identity."
        ));
    };
    owner_of(control, connection).map(|owner| Some(Identity { control: control.to_ascii_uppercase(), owner }))
}

#[cfg(feature = "aws")]
fn owner_of(control: &str, connection: &str) -> Result<String, String> {
    crate::aws::secrets::owner_of(connection, control).map_err(|e| format!("InsightIdentity: {e}, so the insight does not run."))
}

#[cfg(not(feature = "aws"))]
fn owner_of(control: &str, _connection: &str) -> Result<String, String> {
    Err(format!("InsightIdentity names {control}, but this application was built without the AWS controls, so the insight does not run."))
}

/// The token of the user signed in through `identity`, read now.
#[cfg(feature = "aws")]
fn token(identity: &Identity) -> Option<String> {
    crate::aws::secrets::access_token(&identity.owner)
}

#[cfg(not(feature = "aws"))]
fn token(_identity: &Identity) -> Option<String> {
    None
}

/// Which Backend a Viewer's data calls go to, and whom they are made as.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Caller {
    /// The Backend `InsightBackendConfig` names, as [`backend_key`] spells it; `None` for the application's own.
    pub backend: Option<String>,
    pub identity: Option<Identity>,
}

/// The variable that holds the address of the Backend `key`.
pub fn backend_variable(key: &str) -> String {
    format!("COBOLT_BACKEND_{key}_URL")
}

/// The spelling of a Backend's name in the variables that configure it: upper case, `_` for `-`. An error when it is not a
/// name: an address or a token does not belong on a form.
pub fn backend_key(name: &str) -> Result<String, String> {
    let named = name.starts_with(|c: char| c.is_ascii_alphabetic()) && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !named {
        return Err("InsightBackendConfig is the name of a Backend, made of letters, digits, hyphens and underscores, not its address, so the insight does not run. The application's environment holds the address under that name.".to_string());
    }
    Ok(name.to_ascii_uppercase().replace('-', "_"))
}

/// Which Backend, and whom, for a Viewer with these `InsightBackendConfig`, `InsightIdentity` and the `Connection` of the
/// control it names. An error, for `LastError`, when the Backend named is not configured: the application's own is never
/// asked in its place, since it would answer with other data.
pub fn caller(backend: &str, control: &str, connection: Option<&str>) -> Result<Caller, String> {
    let name = backend.trim();
    let backend = match name {
        "" => None,
        name => {
            let key = backend_key(name)?;
            if !remote::named_backends().is_some_and(|b| b.configured(&key)) {
                return Err(format!("InsightBackendConfig names the Backend {name}, but {} is not set, so the insight does not run.", backend_variable(&key)));
            }
            Some(key)
        }
    };
    Ok(Caller { backend, identity: identity(control, connection)? })
}

/// Makes one call: `record` is an `INSIGHT-QUERY`'s JSON. Answers the `RETURNING` group's JSON text.
pub fn call(record: &str, caller: &Caller) -> Result<String, String> {
    use cobolt_wire::call::{ArgMode, ArgPayload, CallRequest};
    let user = match &caller.identity {
        None => None,
        Some(id) => {
            if token(id).is_none() {
                return Err(format!("no one is signed in to {}: the insight reads its data as that user", id.control));
            }
            let reader = id.clone();
            let read: remote::IdentityToken = std::sync::Arc::new(move || token(&reader));
            Some((id.owner.as_str(), read))
        }
    };
    let transport = match (&caller.backend, user) {
        (Some(key), user) => remote::named_backends().and_then(|b| b.transport(key, user)),
        (None, None) => remote::default_transport(),
        (None, Some((owner, read))) => remote::identity_transport(owner, read),
    };
    let mut transport = transport.ok_or("this application has no Backend configured: an insight reads its data through the application's Backend")?;
    let request = CallRequest {
        program: cobolt_insight::player::SERVICE.to_string(),
        args: vec![ArgPayload { mode: ArgMode::Value, json: record.to_string() }],
        wants_returning: true,
        idempotency_key: None,
    };
    let reply = transport.call(&request).map_err(|e| e.to_string())?;
    reply.returning.ok_or_else(|| "the Backend's INSIGHT-SERVICE gave no answer".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Backend is named, never addressed, on a form; one that is not configured stops the insight, naming the variable.
    #[test]
    fn insight_backend_config_names_a_configured_backend_or_the_insight_does_not_run() {
        assert_eq!(caller("  ", "", None), Ok(Caller::default()), "empty: the application's own, as before");
        assert_eq!(backend_key("head-Office_2").as_deref(), Ok("HEAD_OFFICE_2"));
        for not_a_name in ["wss://data.example.com/ws", "2nd", "a b", "-x", "token=abc"] {
            let e = caller(not_a_name, "", None).unwrap_err();
            assert!(e.contains("is the name of a Backend") && !e.contains(not_a_name), "{e}");
        }
        let e = caller("nowhere", "", None).unwrap_err();
        assert!(e.contains("names the Backend nowhere") && e.contains("COBOLT_BACKEND_NOWHERE_URL is not set"), "{e}");
    }
}
