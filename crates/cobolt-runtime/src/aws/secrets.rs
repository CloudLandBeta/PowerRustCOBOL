// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What an AWS control holds but must never show (spec 078 Q6): a Cognito
//! sign-in's tokens. Kept in this process's memory only, per control, put
//! into a later request by `{secret:Name}`, and never written to a property,
//! a row, `ResultJson`, a `Verbose` line or a file.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

fn store() -> &'static Mutex<HashMap<String, HashMap<String, String>>> {
    static S: OnceLock<Mutex<HashMap<String, HashMap<String, String>>>> = OnceLock::new();
    S.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Keep `values` for `owner` (a connection and a control), replacing what it
/// held.
pub fn keep(owner: &str, values: Vec<(String, String)>) {
    let mut s = store().lock().unwrap_or_else(|e| e.into_inner());
    s.insert(owner.to_owned(), values.into_iter().filter(|(_, v)| !v.is_empty()).collect());
}

pub fn get(owner: &str, name: &str) -> Option<String> {
    store().lock().unwrap_or_else(|e| e.into_inner()).get(owner)?.get(name).cloned()
}

pub fn forget(owner: &str) {
    store().lock().unwrap_or_else(|e| e.into_inner()).remove(owner);
}

/// The key under which the control `control`, on the connection its `Connection` property names,
/// keeps its sign-in's tokens (the key [`super::ops`] keeps them under). An error names a
/// connection the project does not have.
pub fn owner_of(connection: &str, control: &str) -> Result<String, String> {
    let conn = super::connections::find(connection).ok_or_else(|| {
        let name = if connection.trim().is_empty() { "(none)" } else { connection.trim() };
        format!("{} names the AWS connection {name}, which this application does not have", control.trim())
    })?;
    Ok(format!("{}/{}", conn.id, control.trim().to_ascii_uppercase()))
}

/// The access token of the user signed in through the control kept under `owner`, if one is (spec
/// 117 T66). It is lent for one call and never shown.
pub fn access_token(owner: &str) -> Option<String> {
    get(owner, "AccessToken").filter(|t| !t.trim().is_empty())
}
