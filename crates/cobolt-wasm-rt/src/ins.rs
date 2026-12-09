// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! `COBOL::"INSIGHT-SQL-PARSE"` in a Backend module (ABI A62, spec 117 T13b).
//!
//! The check, the policies and the version's files are the runner's: it answers with the function the interpreter's
//! built-in calls (`cobolt_insight::service::answer`), so nothing here decides a rule. This routine reads the operands as
//! the interpreter's `eval_call_arg` reads them, hands them to the import, and puts the status, the message and the
//! statement into the receivers the way `set_str` does.
//!
//! As `ws.rs`, this file has no text of its own and nothing that can panic (no indexing, no slice copy).

use crate::deskio::{answer_area, arg_text, put_text, whole_number};
use crate::host;
use crate::mem;

/// `COBOL::"INSIGHT-SQL-PARSE" ( query root max-rows groups-claims status message statement )`.
#[allow(clippy::too_many_arguments)]
pub fn parse(base: u32, query: u32, root: u32, max_rows: u32, groups: u32, status: u32, message: u32, statement: u32) {
    // The number first: a text's characters are read where they are, a number's are made in a scratch place.
    let rows = whole_number(base, max_rows).max(0);
    let (qa, ql) = arg_text(base, query, 0);
    let (ra, rl) = arg_text(base, root, 0);
    let (ga, gl) = arg_text(base, groups, 1);
    let (buf, cap) = answer_area();
    // SAFETY: the runner reads the three texts and writes at most `cap` bytes at `buf`.
    let got = unsafe { host::ins_parse(qa, ql, ra, rl, ga, gl, rows, buf, cap) };
    if got < 0 {
        return;
    }
    let stmt = ((got as u64) & 0xFFFF_FFFF) as u32;
    let msg = (((got as u64) >> 32) & 0x7FFF_FFFF) as u32;
    let stmt = stmt.min(cap.saturating_sub(2));
    let msg = msg.min(cap.saturating_sub(2 + stmt));
    put_text(base, status, mem::bytes(buf, 2));
    put_text(base, statement, mem::bytes(buf + 2, stmt));
    put_text(base, message, mem::bytes(buf + 2 + stmt, msg));
}
