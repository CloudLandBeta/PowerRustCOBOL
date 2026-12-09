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
}
