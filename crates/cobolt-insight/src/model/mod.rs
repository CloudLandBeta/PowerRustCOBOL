// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The files of an insight as types (spec 117 §3.2):
//!
//! * [`insight`]: `insight.cins`, the definition the Studio edits and a version freezes (T4);
//! * [`datasource`]: a data source `.cdsrc`, and [`semantic`]: a semantic model `.csem`, both
//!   TOML and both refused when they hold a credential ([`toml_file`], T5);
//! * `state.toml`, the IDE's record of state, live pointer and history (T7).
//!
//! Every file is read strictly: a field this version does not know is an error that names
//! its path, never ignored, because a published version must mean exactly what its bytes say.
//! [`json`] holds the JSON half of that: the canonical writer (sorted keys, two-space
//! indent), so the same definition always gives the same bytes and the same hash, and the
//! reader whose errors name the path of the field.

pub mod datasource;
pub mod insight;
pub mod json;
pub mod look;
pub mod paper;
pub mod picture;
pub mod semantic;
pub mod toml_file;

pub use datasource::*;
pub use insight::*;
pub use json::ModelError;
pub use paper::*;
pub use picture::{picture_file, Pictures, MAX_PICTURE};

pub use semantic::*;
