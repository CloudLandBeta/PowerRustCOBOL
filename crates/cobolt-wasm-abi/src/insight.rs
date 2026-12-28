// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **`COBOL::"INSIGHT-SQL-PARSE"` in a Backend module** (ABI A62, spec 117 T13b), through the one `prn` import of the
//! capability `insights`:
//!
//! `ins_parse(query, query_len, root, root_len, groups, groups_len, max_rows: i64, buf, cap) -> i64`
//!
//! - `query` is the `INSIGHT-QUERY` group, every byte; `root` the project folder and `groups` the names of the claims
//!   that hold the caller's groups, each read as the interpreter reads a value; `max_rows` the row cap as a whole
//!   number (0 or less: none).
//! - The runner answers with `cobolt_insight::service::answer`, the function the interpreter's built-in calls, reading
//!   the claims of the call it is serving (as `ws_claim` does).
//! - The answer at `buf` is the **status** (two bytes: `00`, `20` or `90`), then the **statement**, then the
//!   **message**, at most `cap` bytes in all: the message is cut first, then the statement. The import returns the
//!   message's bytes written in bits 32 to 62 and the statement's in bits 0 to 31, or [`FAILED`].

/// The import's name in `prn`.
pub const IMPORT: &str = "ins_parse";

// ── A63: the rest of the call (spec 117 T16c) ────────────────────────────────────────────────────
//
// The runner keeps the call's run (`cobolt_insight::exec::Run`) from a parse that answered `00`, as the interpreter
// does, and these three imports drive it. Used before such a parse, each traps with the interpreter's run-time error.
//
// - `ins_next(buf, cap) -> i64`: the next data program's `INSIGHT-REQUEST` at `buf` (at most `cap` bytes; `IR-USER` is
//   the caller's `sub` claim) and its handle: [`pack_next`]. Handle 0 and no bytes when every source has been asked.
// - `ins_row(handle: i64, row, row_len) -> i32`: one row for the batch `handle`; 0 taken, 1 refused (the built-in's
//   status 90, whose reason `ins_answer` then answers).
// - `ins_answer(json, json_cap, msg, msg_cap) -> i64`: the answer as JSON in at most `json_cap` bytes at `json` (the
//   receiver's own width, as the interpreter's), the message at `msg`: [`pack_answer`].

/// `INSIGHT-NEXT-REQUEST`'s import.
pub const IMPORT_NEXT: &str = "ins_next";
/// `INSIGHT-ROW`'s import.
pub const IMPORT_ROW: &str = "ins_row";
/// `INSIGHT-FILE-ROWS`'s import (A64).
///
/// `ins_file(handle: i64, path, path_len, format, format_len, table, table_len, header, header_len, columns, columns_len,
/// buf, cap) -> i32`: a table of a JSON file, an Excel workbook or a Parquet file read into the batch `handle`. 0 when it was read, else
/// the bytes of the reason, written at `buf` (at most `cap`): the built-in's status 90. The five texts are read before
/// anything is written, so they may lie in the answer area.
pub const IMPORT_FILE: &str = "ins_file";

/// `INSIGHT-FETCH`'s import (A65).
///
/// `ins_fetch(request, request_len, file, file_len, buf, cap) -> i32`: what a service answers, kept in a file of the
/// Backend's folder. 0 when it is there, else the bytes of the reason, written at `buf` (at most `cap`): the built-in's
/// status 90. Both texts are read before anything is written, so they may lie in the answer area.
pub const IMPORT_FETCH: &str = "ins_fetch";

/// `INSIGHT-PRINT-OPEN`'s import (A66).
///
/// `ins_print_open(insight, insight_len, page, page_len, format, format_len, request, request_len, root, root_len, buf, cap)
/// -> i64`: the report INSIGHT-PRINT is to print. `request` is the `INSIGHT-PRINT-REQUEST` group, every byte. The answer is
/// [`encode`]'s, the `INSIGHT-QUERY` record in the statement's place. The texts are read before anything is written.
pub const IMPORT_PRINT_OPEN: &str = "ins_print_open";
/// `INSIGHT-PRINT-ROWS`'s import (A66).
///
/// `ins_print_rows(status, status_len, message, message_len, json, json_len, buf, cap) -> i64`: the three texts of an
/// `INSIGHT-ANSWER` taken into the report; the answer is as `ins_print_open`'s.
pub const IMPORT_PRINT_ROWS: &str = "ins_print_rows";
/// `INSIGHT-PRINT-WRITE`'s import (A66).
///
/// `ins_print_write(buf, cap) -> i64`: the report's files, written. The answer is [`encode`]'s, with the sheets and the
/// files as [`COUNT`] digits each and then the path in the statement's place.
pub const IMPORT_PRINT_WRITE: &str = "ins_print_write";
/// The digits of each number `ins_print_write` answers.
pub const COUNT: usize = 9;
/// `INSIGHT-ANSWER`'s import.
pub const IMPORT_ANSWER: &str = "ins_answer";
/// Every import of the capability `insights`, in ABI order.
pub const IMPORTS: [&str; 9] =
    [IMPORT, IMPORT_NEXT, IMPORT_ROW, IMPORT_ANSWER, IMPORT_FILE, IMPORT_FETCH, IMPORT_PRINT_OPEN, IMPORT_PRINT_ROWS, IMPORT_PRINT_WRITE];

/// `ins_next`'s answer: the handle in bits 32 to 62, the record's bytes in bits 0 to 31.
pub fn pack_next(handle: u32, len: u32) -> i64 {
    ((u64::from(handle) & 0x7FFF_FFFF) << 32 | u64::from(len)) as i64
}

/// `(handle, record bytes)` of an `ins_next` answer.
pub fn unpack_next(answer: i64) -> (u32, u32) {
    (((answer as u64) >> 32) as u32 & 0x7FFF_FFFF, (answer as u64 & 0xFFFF_FFFF) as u32)
}

/// `ins_answer`'s answer: the status as a number (0, 10 or 90) in bits 56 to 62, the message's bytes in bits 32 to
/// 55, the JSON's in bits 0 to 31.
pub fn pack_answer(status: &str, json_len: u32, msg_len: u32) -> i64 {
    let code: u64 = status.trim().parse().unwrap_or(90);
    ((code & 0x7F) << 56 | (u64::from(msg_len) & 0xFF_FFFF) << 32 | u64::from(json_len)) as i64
}

/// `(status, JSON bytes, message bytes)` of an `ins_answer` answer; the status as its two digits.
pub fn unpack_answer(answer: i64) -> ([u8; 2], u32, u32) {
    let a = answer as u64;
    let code = ((a >> 56) & 0x7F) as u8;
    ([b'0' + code / 10 % 10, b'0' + code % 10], (a & 0xFFFF_FFFF) as u32, ((a >> 32) & 0xFF_FFFF) as u32)
}

/// The first `n` bytes of `text`, never half a character: how the runner fits a message in its place.
pub fn fit(text: &str, n: usize) -> &[u8] {
    cut(text.as_bytes(), n)
}

/// The runner could not answer (memory it cannot write): the module leaves the receivers as they were.
pub const FAILED: i64 = -1;

/// The bytes the runner writes for `status`, `statement` and `message` within `cap`, and the answer it returns.
pub fn encode(status: &str, statement: &str, message: &str, cap: usize) -> (Vec<u8>, i64) {
    let mut out: Vec<u8> = status.as_bytes().iter().copied().chain(std::iter::repeat(b' ')).take(2).collect();
    let room = cap.saturating_sub(2);
    let stmt = cut(statement.as_bytes(), room);
    let msg = cut(message.as_bytes(), room - stmt.len());
    out.extend_from_slice(stmt);
    out.extend_from_slice(msg);
    out.truncate(cap);
    (out, ((msg.len() as u64) << 32 | stmt.len() as u64) as i64)
}

/// The first `n` bytes of `b`, ending on a character's boundary when `b` is UTF-8.
fn cut(b: &[u8], n: usize) -> &[u8] {
    if b.len() <= n {
        return b;
    }
    let mut end = n;
    while end > 0 && (b[end] & 0xC0) == 0x80 {
        end -= 1;
    }
    &b[..end]
}

/// The three texts of an answer: `(status, statement, message)`.
pub fn decode(bytes: &[u8], answer: i64) -> Option<(&[u8], &[u8], &[u8])> {
    if answer < 0 {
        return None;
    }
    let stmt = (answer as u64 & 0xFFFF_FFFF) as usize;
    let msg = ((answer as u64 >> 32) & 0x7FFF_FFFF) as usize;
    let status = bytes.get(..2)?;
    let statement = bytes.get(2..2 + stmt)?;
    let message = bytes.get(2 + stmt..2 + stmt + msg)?;
    Some((status, statement, message))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_reads_back_and_the_message_is_cut_first() {
        let (b, a) = encode("00", "SELECT 1", "added: LIMIT 9", 64);
        assert_eq!(decode(&b, a), Some((&b"00"[..], &b"SELECT 1"[..], &b"added: LIMIT 9"[..])));
        let (b, a) = encode("00", "SELECT 1", "added: LIMIT 9", 14);
        assert_eq!(decode(&b, a), Some((&b"00"[..], &b"SELECT 1"[..], &b"adde"[..])), "the statement is kept whole");
        let (b, a) = encode("90", "", "São", 4);
        assert_eq!(decode(&b, a), Some((&b"90"[..], &b""[..], &b"S"[..])), "never half a character");
        assert_eq!(decode(&b, FAILED), None);
    }

    #[test]
    fn the_a63_answers_read_back() {
        assert_eq!(unpack_next(pack_next(2, 11_859)), (2, 11_859));
        assert_eq!(unpack_next(pack_next(0, 0)), (0, 0));
        for status in ["00", "10", "90"] {
            assert_eq!(unpack_answer(pack_answer(status, 70, 12)), ([status.as_bytes()[0], status.as_bytes()[1]], 70, 12));
        }
        assert_eq!(unpack_answer(pack_answer("00", u32::MAX, 0xFF_FFFF)).1, u32::MAX);
        assert!(pack_answer("90", u32::MAX, 0xFF_FFFF) >= 0, "never negative");
        assert_eq!(fit("São", 2), b"S");
    }
}
