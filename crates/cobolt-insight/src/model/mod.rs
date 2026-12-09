// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The files of an insight as types (spec 117 §3.2):
//!
//! * [`insight`]: `insight.cins`, the definition the Studio edits and a version freezes (T4);
//! * a data source `.cdsrc` and a semantic model `.csem` (T5);
//! * `state.toml`, the IDE's record of state, live pointer and history (T7).
//!
//! Every file is read strictly: a field this version does not know is an error that names
//! its path, never ignored, because a published version must mean exactly what its bytes say.
//! [`json`] holds the JSON half of that: the canonical writer (sorted keys, two-space
//! indent), so the same definition always gives the same bytes and the same hash, and the
//! reader whose errors name the path of the field.

pub mod insight;
pub mod json;

pub use insight::*;
pub use json::ModelError;
