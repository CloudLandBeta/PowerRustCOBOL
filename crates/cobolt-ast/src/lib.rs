// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Cobolt AST — Abstract Syntax Tree node types shared across all compiler
//! phases (parser, semantic analyzer, runtime).
//!
//! This crate is **pure data** — no parsing logic, no evaluation.  Every
//! type derives `Debug`, `Clone`, and `PartialEq`.
//!
//! # Module layout
//!
//! | Module    | Contents |
//! |-----------|----------|
//! | `program` | Top-level program structure and all divisions |
//! | `data`    | DATA DIVISION: `DataDecl`, `PicClause`, `Usage`, `OccursClause` |
//! | `fd_text` | the canonical COBOL text of a record description (what an indexed file carries) |
//! | `expr`    | `Expr`, `Literal`, `FigurativeConstant`, `Condition`, operators |
//! | `intrinsics` | the set of intrinsic functions RustCOBOL implements |
//! | `stmt`    | `Stmt` and all supporting clause types |
//! | `sql`     | embedded SQL (`EXEC SQL`, spec 087) |
//! | `methods` | the closed vocabularies of data-item and control methods |
//! | `value_methods` | rewriting the older spellings of a value method to the canonical one |
//!
//! # Span
//!
//! All node types that carry source location information embed a
//! [`Span`] from [`cobolt_lexer`].  This keeps diagnostics self-contained
//! inside the AST without requiring callers to carry a separate source map.

pub mod data;
pub mod fd_text;
pub mod intrinsics;
pub mod methods;
pub mod expr;
pub mod program;
pub mod rust_types;
pub mod sql;
pub mod storage;
pub mod stmt;
pub mod value_methods;

// Re-export the span types so downstream crates only need one import.
pub use cobolt_lexer::{Span, SpannedToken};
