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

/// Makes one call: `record` is an `INSIGHT-QUERY`'s JSON. Answers the `RETURNING` group's JSON text.
pub fn call(record: &str, identity: Option<&Identity>) -> Result<String, String> {
    use cobolt_wire::call::{ArgMode, ArgPayload, CallRequest};
    const NO_BACKEND: &str = "this application has no Backend configured: an insight reads its data through the application's Backend";
    let mut transport = match identity {
        None => remote::default_transport().ok_or(NO_BACKEND)?,
        Some(id) => {
            if token(id).is_none() {
                return Err(format!("no one is signed in to {}: the insight reads its data as that user", id.control));
            }
            let reader = id.clone();
            let read: remote::IdentityToken = std::sync::Arc::new(move || token(&reader));
            remote::identity_transport(&id.owner, read).ok_or(NO_BACKEND)?
        }
    };
    let request = CallRequest {
        program: cobolt_insight::player::SERVICE.to_string(),
        args: vec![ArgPayload { mode: ArgMode::Value, json: record.to_string() }],
        wants_returning: true,
        idempotency_key: None,
    };
    let reply = transport.call(&request).map_err(|e| e.to_string())?;
    reply.returning.ok_or_else(|| "the Backend's INSIGHT-SERVICE gave no answer".to_string())
}
