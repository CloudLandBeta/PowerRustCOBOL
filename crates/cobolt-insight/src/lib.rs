// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Visual Insights (spec 117): what an insight is, how it moves through its
//! states and versions, and how its queries are read, filtered and checked.
//!
//! Pure Rust for the desktop and `wasm32-unknown-unknown`. The IDE, the
//! generated Backend's built-in (`INSIGHT-SQL-PARSE`) and the insight part of
//! the web player share it, so all three read an insight the same way.
//!
//! | Module | Holds | Task |
//! |---|---|---|
//! | [`model`] | `.cins`, `.cdsrc` and `.csem` as types, read strictly | T4, T5 |
//! | [`state`] | `state.toml` and the lifecycle of §8.2: every transition, allowed or refused with its rule | T6 |
//! | [`version`] | version folders, `version.toml`, `SHA256SUMS` and their verification | T7 |
//! | [`sql`] | the query grammar of §7.4, in SQL and PartiQL | T2, T9, T10 |
//! | [`fields`] | a query's fields over the logical tables, the default query, rebinding | T11 |
//! | [`cross`] | the statement a visual sends, with its cross-filters, slicers and `where` filters | T12 |
//! | [`service`] | what INSIGHT-SERVICE runs: the check against the frozen query, then the row and column policies | T12 |
//! | [`validate`] | the checks of Open, Check and Publish, with the path of each problem | T11 |
//! | [`paper`] | paper report pages: bands and rows laid out as sheets | T74, T75 |
//! | [`barcode`] | the nine barcode types of a paper page, as modules, and their place in a frame | T73 |
//! | [`contrast`] | theme colors and automatic contrast | T23 |
//! | [`shapes`], [`textmetrics`] | the bars, curves and text widths every chart drawn as SVG shares | T22 |
//! | [`bundle`] | a published version's bundle, verified and read into memory for a host that runs it | T40 |
//! | [`sign_in`] | whether an insight's own page must ask who is reading it | T62 |

pub mod ask;
pub mod barcode;
pub mod bundle;
pub mod calc;
pub mod calendar;
pub mod classify;
pub mod contrast;
pub mod cross;
pub mod dataset;
pub mod drill;
pub mod decimal;
pub mod enrich;
pub mod exec;
pub mod export;
pub mod extract;
pub mod fields;
pub mod files;
pub mod filters;
pub mod flow;
pub mod formula;
pub mod grouped;
pub mod layout;
pub mod look;
pub mod maps;
pub mod model;
pub mod narrative;
pub mod notes;
pub mod operate;
pub mod paper;
pub mod parameters;
pub mod pivot;
pub mod player;
pub mod print;
pub mod service;
pub mod shapes;
pub mod sharing;
pub mod sql;
pub mod state;
pub mod subscribe;
pub mod target;
pub mod textmetrics;
pub mod validate;
pub mod version;
