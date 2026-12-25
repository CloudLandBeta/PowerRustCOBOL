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

use crate::deskio::{answer_area, arg_text, put_number, put_text, whole_number};
use crate::host;
use crate::mem;
use crate::opd::{locate, parse as operand};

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

// ── A63: the rest of the call (spec 117 T16c) ────────────────────────────────────────────────────

/// Where `INSIGHT-ANSWER`'s message goes in the answer area, and how long it may be.
const MESSAGE_ROOM: u32 = 1024;

/// `COBOL::"INSIGHT-NEXT-REQUEST" ( request handle )`: the next data program's `INSIGHT-REQUEST`, put into `request` as
/// `set_str` puts it, and its handle into `handle` (0, the request blank, when every source has been asked).
pub fn next_request(base: u32, request: u32, handle: u32) {
    let (buf, cap) = answer_area();
    // SAFETY: the runner writes at most `cap` bytes at `buf`.
    let got = unsafe { host::ins_next(buf, cap) };
    let (h, n) = (((got as u64) >> 32) as u32 & 0x7FFF_FFFF, (got as u64 & 0xFFFF_FFFF) as u32);
    put_text(base, request, mem::bytes(buf, n.min(cap)));
    put_number(base, handle, u64::from(h));
}

/// `COBOL::"INSIGHT-ROW" ( handle row status )`: one row for the batch `handle`; `status` gets `00`, or `90` when the
/// runner refused it.
pub fn row(base: u32, handle: u32, row: u32, status: u32) {
    let h = whole_number(base, handle).max(0);
    let (ra, rl) = arg_text(base, row, 0);
    // SAFETY: the runner reads the row's bytes.
    let refused = unsafe { host::ins_row(h, ra, rl) } != 0;
    put_text(base, status, if refused { b"90" } else { b"00" });
}

/// `COBOL::"INSIGHT-FILE-ROWS" ( handle path format table header columns status message )` (A64): a table of a file read
/// into the batch `handle`; `status` gets `00` and `message` spaces, or `90` and the reason.
#[allow(clippy::too_many_arguments)]
pub fn file_rows(base: u32, handle: u32, path: u32, format: u32, table: u32, header: u32, columns: u32, status: u32, message: u32) {
    let h = whole_number(base, handle).max(0);
    // A number among the texts is written in its own place. Places 2 and up are the answer area's, which the runner
    // writes only once it has read the texts.
    let (pa, pl) = arg_text(base, path, 0);
    let (fa, fl) = arg_text(base, format, 1);
    let (ta, tl) = arg_text(base, table, 2);
    let (ha, hl) = arg_text(base, header, 3);
    let (ca, cl) = arg_text(base, columns, 4);
    let (buf, cap) = answer_area();
    // SAFETY: the runner reads the five texts, then writes at most `cap` bytes at `buf`.
    let n = unsafe { host::ins_file(h, pa, pl, fa, fl, ta, tl, ha, hl, ca, cl, buf, cap) };
    let n = (n.max(0) as u32).min(cap);
    put_text(base, status, if n == 0 { b"00" } else { b"90" });
    put_text(base, message, mem::bytes(buf, n));
}

/// `COBOL::"INSIGHT-FETCH" ( request file status message )` (A65): what a service answers, kept in `file`; `status` gets
/// `00` and `message` spaces, or `90` and the reason.
pub fn fetch(base: u32, request: u32, file: u32, status: u32, message: u32) {
    let (ra, rl) = arg_text(base, request, 0);
    let (fa, fl) = arg_text(base, file, 1);
    let (buf, cap) = answer_area();
    // SAFETY: the runner reads both texts, then writes at most `cap` bytes at `buf`.
    let n = unsafe { host::ins_fetch(ra, rl, fa, fl, buf, cap) };
    let n = (n.max(0) as u32).min(cap);
    put_text(base, status, if n == 0 { b"00" } else { b"90" });
    put_text(base, message, mem::bytes(buf, n));
}

/// An INSIGHT-PRINT import's answer (A66): its text and its message, in the answer area after the two bytes of the status;
/// `None` when the runner could not write one, and the receivers stay as they were.
fn print_answer(got: i64, buf: u32, cap: u32) -> Option<((u32, u32), (u32, u32))> {
    if got < 0 {
        return None;
    }
    let text = (((got as u64) & 0xFFFF_FFFF) as u32).min(cap.saturating_sub(2));
    let msg = ((((got as u64) >> 32) & 0x7FFF_FFFF) as u32).min(cap.saturating_sub(2 + text));
    Some(((buf + 2, text), (buf + 2 + text, msg)))
}

/// Puts a step of INSIGHT-PRINT into its receivers: the next `INSIGHT-QUERY`, the status and the message.
fn print_step(base: u32, got: i64, buf: u32, cap: u32, query: u32, status: u32, message: u32) {
    if let Some(((ta, tl), (ma, ml))) = print_answer(got, buf, cap) {
        put_text(base, query, mem::bytes(ta, tl));
        put_text(base, status, mem::bytes(buf, 2));
        put_text(base, message, mem::bytes(ma, ml));
    }
}

/// `COBOL::"INSIGHT-PRINT-OPEN" ( insight page format request root query status message )` (A66).
#[allow(clippy::too_many_arguments)]
pub fn print_open(base: u32, insight: u32, page: u32, format: u32, request: u32, root: u32, query: u32, status: u32, message: u32) {
    let (ia, il) = arg_text(base, insight, 0);
    let (pa, pl) = arg_text(base, page, 1);
    let (fa, fl) = arg_text(base, format, 2);
    let (qa, ql) = arg_text(base, request, 3);
    let (ra, rl) = arg_text(base, root, 4);
    let (buf, cap) = answer_area();
    // SAFETY: the runner reads the five texts, then writes at most `cap` bytes at `buf`.
    let got = unsafe { host::ins_print_open(ia, il, pa, pl, fa, fl, qa, ql, ra, rl, buf, cap) };
    print_step(base, got, buf, cap, query, status, message);
}

/// `COBOL::"INSIGHT-PRINT-ROWS" ( ia-status ia-message ia-json query status message )` (A66).
#[allow(clippy::too_many_arguments)]
pub fn print_rows(base: u32, ia_status: u32, ia_message: u32, ia_json: u32, query: u32, status: u32, message: u32) {
    let (sa, sl) = arg_text(base, ia_status, 0);
    let (ma, ml) = arg_text(base, ia_message, 1);
    let (ja, jl) = arg_text(base, ia_json, 2);
    let (buf, cap) = answer_area();
    // SAFETY: the runner reads the three texts, then writes at most `cap` bytes at `buf`.
    let got = unsafe { host::ins_print_rows(sa, sl, ma, ml, ja, jl, buf, cap) };
    print_step(base, got, buf, cap, query, status, message);
}

/// `COBOL::"INSIGHT-PRINT-WRITE" ( status message sheets files path )` (A66).
pub fn print_write(base: u32, status: u32, message: u32, sheets: u32, files: u32, path: u32) {
    /// The digits of each of the two numbers before the path (`cobolt_wasm_abi::insight::COUNT`).
    const COUNT: u32 = 9;
    let (buf, cap) = answer_area();
    // SAFETY: the runner writes at most `cap` bytes at `buf`.
    let got = unsafe { host::ins_print_write(buf, cap) };
    let Some(((ta, tl), (ma, ml))) = print_answer(got, buf, cap) else { return };
    if tl < 2 * COUNT {
        return;
    }
    let number = |at: u32| mem::bytes(at, COUNT).iter().fold(0u64, |n, d| n * 10 + u64::from(d.wrapping_sub(b'0') % 10));
    put_text(base, status, mem::bytes(buf, 2));
    put_text(base, message, mem::bytes(ma, ml));
    put_number(base, sheets, number(ta));
    put_number(base, files, number(ta + COUNT));
    put_text(base, path, mem::bytes(ta + 2 * COUNT, tl - 2 * COUNT));
}

/// `COBOL::"INSIGHT-ANSWER" ( status message json length )`: the answer as JSON in at most the width of `json`, as the
/// interpreter fits it (`stored_width`), and its length; the status and the message as `set_str` puts them. A JSON
/// receiver wider than the answer area takes the bytes where it is, then spaces to its end, as a `MOVE` of characters
/// leaves it.
pub fn answer(base: u32, status: u32, message: u32, json: u32, length: u32) {
    let target = locate(base, &operand(json));
    let (buf, cap) = answer_area();
    let room = cap.saturating_sub(MESSAGE_ROOM);
    let in_area = target.len <= room;
    let at = if in_area { buf + MESSAGE_ROOM } else { target.addr };
    // SAFETY: the runner writes at most `target.len` bytes at `at` and `MESSAGE_ROOM` at `buf`.
    let got = unsafe { host::ins_answer(at, target.len, buf, MESSAGE_ROOM) };
    let a = got as u64;
    let code = ((a >> 56) & 0x7F) as u8;
    let (jl, ml) = ((a & 0xFFFF_FFFF) as u32, ((a >> 32) & 0xFF_FFFF) as u32);
    let (jl, ml) = (jl.min(target.len), ml.min(MESSAGE_ROOM));
    put_text(base, status, &[b'0' + code / 10 % 10, b'0' + code % 10]);
    put_text(base, message, mem::bytes(buf, ml));
    if in_area {
        put_text(base, json, mem::bytes(at, jl));
    } else {
        mem::bytes_mut(target.addr + jl, target.len - jl).fill(b' ');
    }
    put_number(base, length, u64::from(jl));
}
