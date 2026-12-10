// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! COPY / REPLACE source-text manipulation (the COBOL preprocessor).
//!
//! Runs before tokenization. `COPY name [OF lib] [REPLACING a BY b …].` splices
//! a copybook file in at the COPY point, applying any REPLACING substitutions.
//! `REPLACE a BY b … .` / `REPLACE OFF.` rewrite the following source text.
//!
//! Copybook text and the main source are flattened to free form first, so the
//! result is always free-form text that the lexer consumes with
//! [`SourceFormat::Free`](crate::SourceFormat).

use std::path::{Path, PathBuf};

use crate::source::{flatten_fixed, flatten_fixed_strict, SourceFormat};

/// Result of preprocessing: the expanded free-form source plus any errors
/// (missing copybook, cyclic COPY, malformed directive).
#[derive(Debug, Clone, Default)]
pub struct CopyExpansion {
    pub text: String,
    pub errors: Vec<String>,
    /// For each line of `text` (index 0 = line 1), the line of the ORIGINAL
    /// program it came from. A copybook's lines all map to the line of the
    /// `COPY` that brought them in, so every line after it keeps the number
    /// the developer wrote. Empty = identity. Applied by [`tokenize_expansion`].
    pub line_map: Vec<u32>,
    /// For each entry of `errors`, the line of the ORIGINAL program it is
    /// about — the `COPY` or `EXEC SQL INCLUDE` that failed, however deep the
    /// failure was — or 0 when no line applies. Same length as `errors`.
    pub error_lines: Vec<u32>,
}

/// Tokenize an expansion, each token's line put back where the developer
/// wrote it ([`CopyExpansion::line_map`]). An expanded program used to report
/// every line after a `COPY` further down by the copybook's length — errors,
/// the debugger's current line, breakpoints (operator, 2026-09-27).
pub fn tokenize_expansion(exp: &CopyExpansion) -> Vec<crate::SpannedToken> {
    let mut toks = crate::tokenize(&exp.text, SourceFormat::Free);
    if !exp.line_map.is_empty() {
        let map = |l: u32| exp.line_map.get(l.saturating_sub(1) as usize).copied().unwrap_or(l);
        for t in &mut toks {
            t.span.line = map(t.span.line);
            // An SQL block carries the line of each of its lines (spec 087).
            if let crate::Token::ExecSqlBlock(b) = &mut t.token {
                for l in &mut b.lines {
                    *l = map(*l);
                }
                b.end_line = map(b.end_line);
            }
        }
    }
    toks
}

/// The expanded text being written, and where each of its lines came from.
struct Out {
    text: String,
    /// Origin line of each output line; the last entry is the current line's.
    map: Vec<u32>,
}

impl Out {
    fn new() -> Self {
        Self { text: String::new(), map: vec![1] }
    }

    /// Text from the original lines `first..=last`: each newline starts the
    /// next original line (clamped, should a REPLACE have changed the count).
    fn from_lines(&mut self, s: &str, first: u32, last: u32) {
        let mut line = first;
        for part in s.split_inclusive('\n') {
            self.text.push_str(part);
            if part.ends_with('\n') {
                line = (line + 1).min(last.max(first));
                self.map.push(line);
            }
        }
    }

    /// Text that all belongs to one original line — a copybook, at its `COPY`.
    fn at_line(&mut self, s: &str, line: u32) {
        for part in s.split_inclusive('\n') {
            self.text.push_str(part);
            if part.ends_with('\n') {
                self.map.push(line);
            }
        }
    }
}

/// Expand all `COPY` / `REPLACE` directives in `source`, resolving copybooks
/// relative to `base_dir`. `format` is the source format of the program (and of
/// the copybooks); fixed-form text is flattened to free form.
pub fn expand_copybooks(source: &str, base_dir: &Path, format: SourceFormat) -> CopyExpansion {
    expand_copybooks_in(source, &[base_dir.to_path_buf()], format)
}

/// [`expand_copybooks`] with several base folders, tried in order: a copybook
/// is the first match under any of them.
pub fn expand_copybooks_in(source: &str, bases: &[PathBuf], format: SourceFormat) -> CopyExpansion {
    let mut errors = Vec::new();
    let mut stack: Vec<PathBuf> = Vec::new();
    let flat = flatten(source, format);
    let (text, mut line_map, mut error_lines) =
        expand_text_mapped(&flat, bases, format, &mut errors, &mut stack, 0);
    error_lines.resize(errors.len(), 0);
    // An expansion that moved nothing needs no map.
    if line_map.iter().enumerate().all(|(i, &l)| l as usize == i + 1) {
        line_map.clear();
    }
    CopyExpansion { text, errors, line_map, error_lines }
}

/// [`expand_copybooks`] for the program in the file at `program`: copybooks
/// are looked for beside the program first, then from its project's folder
/// ([`copybook_bases`]).
pub fn expand_copybooks_for(source: &str, program: &Path, format: SourceFormat) -> CopyExpansion {
    expand_copybooks_in(source, &copybook_bases(program), format)
}

/// Does `source` hold a `COPY` or `REPLACE` directive? The preprocessor's own
/// scan decides, so a comment or a `::Copy` method call is not one.
pub fn has_directives(source: &str, format: SourceFormat) -> bool {
    let flat = flatten(source, format);
    let toks = scan(&flat);
    toks.iter().enumerate().any(|(i, t)| {
        t.kind == PKind::Word
            && (eqi(&t.text, "REPLACE")
                || (eqi(&t.text, "COPY") && !(i > 0 && toks[i - 1].kind == PKind::ColonColon))
                || (eqi(&t.text, "EXEC")
                    && is_exec_sql(&toks, i)
                    && matches!(toks.get(i + 2), Some(n) if n.kind == PKind::Word && eqi(&n.text, "INCLUDE"))))
    })
}

/// The program in the file at `program`, ready to tokenize: expanded when it
/// holds a directive (then it is free form, and `Some`), untouched otherwise
/// (`None` — tokenize the original in its own format, so a program without a
/// COPY keeps every line where it was).
pub fn preprocess_program(source: &str, program: &Path, format: SourceFormat) -> Option<CopyExpansion> {
    has_directives(source, format).then(|| expand_copybooks_for(source, program, format))
}

/// Where the program in the file at `program` looks for its copybooks: the
/// folder it is in, then the project's own folder — the nearest one above it
/// holding a `*.project.toml` or a `cobolt.toml`.
///
/// A form's program is GENERATED into `<project>/generated/`, a folder the
/// developer never writes in, so `COPY "txt/Padrao.ws"` in a form's
/// Working-Storage has to find `<project>/txt/` (operator, 2026-09-27). Before
/// this a form's program was not expanded at all when it ran, and a plain
/// program found only what sat beside it.
pub fn copybook_bases(program: &Path) -> Vec<PathBuf> {
    let mut bases = Vec::new();
    let dir = program.parent().map(Path::to_path_buf).unwrap_or_else(|| PathBuf::from("."));
    bases.push(dir.clone());
    let is_project = |d: &Path| {
        std::fs::read_dir(d).is_ok_and(|mut it| {
            it.any(|e| {
                e.ok().is_some_and(|e| {
                    let n = e.file_name();
                    let n = n.to_string_lossy();
                    n.ends_with(".project.toml") || n == "cobolt.toml"
                })
            })
        })
    };
    // A relative program path (`rcrun run src/main.cbl` in the project folder) has no ancestor above `src`; its folder
    // made absolute does, so the project is found however the program was named.
    let from = if dir.is_absolute() { dir.clone() } else { std::env::current_dir().map(|cwd| cwd.join(&dir)).unwrap_or_else(|_| dir.clone()) };
    if let Some(root) = from.ancestors().find(|d| !d.as_os_str().is_empty() && is_project(d)) {
        if root != from.as_path() {
            bases.push(root.to_path_buf());
        }
    }
    bases
}

fn flatten(source: &str, format: SourceFormat) -> String {
    match format {
        SourceFormat::Fixed => flatten_fixed(source),
        // Classic reference format: apply the column rules and join
        // continuation lines *before* looking for COPY/REPLACE, so a directive
        // or a copied literal split across lines is seen whole.
        SourceFormat::FixedStrict => flatten_fixed_strict(source),
        _ => source.to_string(),
    }
}

const MAX_DEPTH: usize = 50;

// ── Preprocessor token scan ─────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
enum PKind {
    Word,
    Str,
    Pseudo,
    Dot,
    ColonColon,
}

#[derive(Debug, Clone)]
struct PTok {
    kind: PKind,
    /// Significant content: word text, string contents, or pseudo-text inner.
    text: String,
    start: usize,
    end: usize,
}

/// Scan only the lexemes the preprocessor cares about (words, string literals,
/// `== … ==` pseudo-text, and `.`); everything else is left in the gaps between
/// tokens and copied verbatim.
fn scan(s: &str) -> Vec<PTok> {
    let b = s.as_bytes();
    let mut toks = Vec::new();
    let mut i = 0usize;
    let is_word = |c: u8| c.is_ascii_alphanumeric() || c == b'-' || c == b'_';
    while i < b.len() {
        let c = b[i];
        if c == b'*' && i + 1 < b.len() && b[i + 1] == b'>' {
            // Free-form comment `*>` (fixed-form column-7 comments are flattened
            // to this): skip to end of line so words inside comments — e.g. the
            // word COPY — are never mistaken for directives.
            while i < b.len() && b[i] != b'\n' {
                i += 1;
            }
        } else if c == b':' && i + 1 < b.len() && b[i + 1] == b':' {
            toks.push(PTok {
                kind: PKind::ColonColon,
                text: "::".to_string(),
                start: i,
                end: i + 2,
            });
            i += 2;
        } else if c == b'=' && i + 1 < b.len() && b[i + 1] == b'=' {
            // pseudo-text  == ... ==
            let start = i;
            i += 2;
            let inner_start = i;
            while i + 1 < b.len() && !(b[i] == b'=' && b[i + 1] == b'=') {
                i += 1;
            }
            let inner = s[inner_start..i].trim().to_string();
            if i + 1 < b.len() {
                i += 2;
            } else {
                i = b.len();
            }
            toks.push(PTok {
                kind: PKind::Pseudo,
                text: inner,
                start,
                end: i,
            });
        } else if c == b'"' || c == b'\'' {
            let quote = c;
            let start = i;
            i += 1;
            // **A literal ends at its line, and a doubled delimiter is content.**
            // Both are the same rules the lexer applies (see token.rs); the
            // preprocessor had neither, and it only has to know *where the
            // literals are* so it does not read their contents as directives.
            //
            // Without the line limit, one unpaired quotation mark pairs with
            // the next quote several lines away and shifts the parity of every
            // literal after it. In CCVS85 that exposed the word `COPY` inside
            // the copyright banner —
            //   "CCVS74 NCC  COPY, NOT FOR DISTRIBUTION."
            // — as a directive, and the resulting expansion corrupted four
            // programs (NC215A, SG104A, SG105A, SG106A) that are otherwise
            // clean. Exactly the defect 1.62.12 fixed in the lexer, still here.
            while i < b.len() && b[i] != b'\n' {
                if b[i] == quote {
                    if i + 1 < b.len() && b[i + 1] == quote {
                        i += 2; // doubled delimiter — one character of content
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            let inner = s[start + 1..i.min(b.len())].to_string();
            if i < b.len() && b[i] == quote {
                i += 1;
            }
            toks.push(PTok {
                kind: PKind::Str,
                text: inner,
                start,
                end: i,
            });
        } else if c == b'.' {
            toks.push(PTok {
                kind: PKind::Dot,
                text: ".".into(),
                start: i,
                end: i + 1,
            });
            i += 1;
        } else if is_word(c) {
            let start = i;
            while i < b.len() && is_word(b[i]) {
                i += 1;
            }
            toks.push(PTok {
                kind: PKind::Word,
                text: s[start..i].to_string(),
                start,
                end: i,
            });
        } else {
            i += 1;
        }
    }
    toks
}

fn eqi(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

// ── Expansion ─────────────────────────────────────────────────────────────

fn expand_text(
    text: &str,
    bases: &[PathBuf],
    format: SourceFormat,
    errors: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    depth: usize,
) -> String {
    expand_text_mapped(text, bases, format, errors, stack, depth).0
}

/// Is the `EXEC` at token `i` the start of an `EXEC SQL` block? A `::` before
/// it makes it a method name.
fn is_exec_sql(toks: &[PTok], i: usize) -> bool {
    !(i > 0 && toks[i - 1].kind == PKind::ColonColon)
        && matches!(toks.get(i + 1), Some(n) if n.kind == PKind::Word && eqi(&n.text, "SQL"))
}

/// [`expand_text`], with the origin line of every output line, and the line
/// of each error this call added (an error inside a copybook belongs to the
/// directive that brought the copybook in).
#[allow(clippy::too_many_arguments)]
fn expand_text_mapped(
    text: &str,
    bases: &[PathBuf],
    format: SourceFormat,
    errors: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    depth: usize,
) -> (String, Vec<u32>, Vec<u32>) {
    let first_error = errors.len();
    let mut error_lines: Vec<u32> = Vec::new();
    // Give every error added since the last call the line `line`.
    let mut tag = |errors: &Vec<String>, line: u32| {
        while first_error + error_lines.len() < errors.len() {
            error_lines.push(line);
        }
    };
    let toks = scan(text);
    let newlines: Vec<usize> = text.bytes().enumerate().filter(|(_, b)| *b == b'\n').map(|(i, _)| i).collect();
    // 1-based line of byte offset `b` in `text`.
    let line_of = |b: usize| newlines.partition_point(|&n| n < b) as u32 + 1;
    let mut out = Out::new();
    let mut prev_end = 0usize; // byte offset in `text` up to which we've emitted
    let mut active: Vec<(String, String)> = Vec::new(); // REPLACE pairs
    let mut i = 0usize;

    while i < toks.len() {
        let t = &toks[i];
        // An `EXEC RUST … END-EXEC` body is Rust, not COBOL source text, and the
        // preprocessor has no business inside it. `replace` is an ordinary Rust
        // identifier — `str::replace`, a local binding, a word in a `//` comment
        // — and every one of them was being read as a `REPLACE` directive, which
        // mangled the block and then reported the failure at whatever line the
        // parser gave up on, never the offending one (found 2026-09-15 building
        // a real integration against `oracle-rs`). The `::` guard below caught
        // `str::replace` alone and nothing else.
        //
        // The gap BEFORE the block is ordinary COBOL and is still rewritten; the
        // block itself is emitted byte for byte, so what `try_capture_exec_rust`
        // later slices out of the preprocessed text is exactly what the
        // developer wrote.
        // An `EXEC SQL … END-EXEC` body is SQL (spec 087 R4, R5). REPLACE and
        // a `COPY` word inside it never touch it; it is emitted byte for byte,
        // and its end is found by the SQL scanner, which knows SQL's quoting.
        // `EXEC SQL INCLUDE name END-EXEC` is the one form that is a directive
        // (R31): SQLCA and SQLDA insert this project's own layouts, any other
        // name is a copybook found exactly as `COPY name` finds it.
        if t.kind == PKind::Word && eqi(&t.text, "EXEC") && is_exec_sql(&toks, i) {
            let body_start = toks[i + 1].end;
            let Some((rs, re)) = crate::sql::block_end(&text[body_start..]) else {
                // Unterminated: the lexer reports it on the EXEC line.
                i += 1;
                continue;
            };
            let block_end = body_start + re;
            let body = &text[body_start..body_start + rs];
            let words: Vec<&str> = body.split_whitespace().collect();
            out.from_lines(&apply_pairs(&text[prev_end..t.start], &active), line_of(prev_end), line_of(t.start));
            let mut end = block_end;
            if words.len() == 2 && eqi(words[0], "INCLUDE") {
                // The period that ends the INCLUDE goes with it: the inserted
                // entries end with their own.
                let rest = &text[end..];
                let lead = rest.len() - rest.trim_start_matches([' ', '\t']).len();
                if rest[lead..].starts_with('.') {
                    end += lead + 1;
                }
                let name = words[1].trim_matches(|c| c == '"' || c == '\'' || c == '.');
                let inserted = if eqi(name, "SQLCA") {
                    crate::sql::SQLCA_TEXT.to_string()
                } else if eqi(name, "SQLDA") {
                    crate::sql::SQLDA_TEXT.to_string()
                } else {
                    load_and_expand(name, &[], bases, format, errors, stack, depth)
                };
                tag(errors, line_of(t.start));
                out.at_line(&apply_pairs(&inserted, &active), line_of(t.start));
                out.at_line("\n", line_of(end));
            } else {
                out.from_lines(&text[t.start..end], line_of(t.start), line_of(end));
            }
            prev_end = end;
            while i < toks.len() && toks[i].start < end {
                i += 1;
            }
            continue;
        }
        if t.kind == PKind::Word && eqi(&t.text, "EXEC") && is_exec_rust(&toks, i) {
            match exec_rust_end(&toks, i) {
                Some((end_idx, end_byte)) => {
                    out.from_lines(&apply_pairs(&text[prev_end..t.start], &active), line_of(prev_end), line_of(t.start));
                    out.from_lines(&text[t.start..end_byte], line_of(t.start), line_of(end_byte));
                    prev_end = end_byte;
                    i = end_idx + 1;
                }
                None => {
                    // Unterminated: leave it alone rather than guess where it
                    // ends. The lexer reports the missing END-EXEC with a far
                    // better message than anything available here.
                    i += 1;
                }
            }
        } else if t.kind == PKind::Word && eqi(&t.text, "COPY") {
            let is_method = i > 0 && toks[i - 1].kind == PKind::ColonColon;
            if is_method {
                i += 1;
                continue;
            }
            // Emit the gap before COPY (REPLACE-rewritten).
            out.from_lines(&apply_pairs(&text[prev_end..t.start], &active), line_of(prev_end), line_of(t.start));
            match parse_copy(&toks, i, text) {
                Some((name, library, replacing, end_idx, end_byte)) => {
                    // A qualified COPY looks in `<base>/<library>/` first,
                    // falling back to the flat directory — for each base.
                    let dirs: Vec<PathBuf> = bases
                        .iter()
                        .flat_map(|b| {
                            let lib = library.as_deref().map(|l| b.join(l)).filter(|d| d.is_dir());
                            lib.into_iter().chain(std::iter::once(b.clone()))
                        })
                        .collect();
                    let copy =
                        load_and_expand(&name, &replacing, &dirs, format, errors, stack, depth);
                    tag(errors, line_of(t.start));
                    // The whole copybook sits on the COPY's line; what follows
                    // the directive resumes on the line it ends on.
                    out.at_line(&apply_pairs(&copy, &active), line_of(t.start));
                    out.at_line("\n", line_of(end_byte));
                    prev_end = end_byte;
                    i = end_idx + 1;
                }
                None => {
                    errors.push(format!("malformed COPY directive near byte {}", t.start));
                    tag(errors, line_of(t.start));
                    i += 1;
                }
            }
        } else if t.kind == PKind::Word && eqi(&t.text, "REPLACE") {
            let is_method = i > 0 && toks[i - 1].kind == PKind::ColonColon;
            if is_method {
                i += 1;
                continue;
            }
            out.from_lines(&apply_pairs(&text[prev_end..t.start], &active), line_of(prev_end), line_of(t.start));
            match parse_replace(&toks, i, text) {
                Some((pairs, end_idx, end_byte)) => {
                    active = pairs; // REPLACE … replaces the active set; OFF clears it
                    prev_end = end_byte;
                    i = end_idx + 1;
                }
                None => {
                    errors.push(format!("malformed REPLACE directive near byte {}", t.start));
                    tag(errors, line_of(t.start));
                    i += 1;
                }
            }
        } else {
            i += 1;
        }
    }
    out.from_lines(&apply_pairs(&text[prev_end..], &active), line_of(prev_end), line_of(text.len()));
    tag(errors, 0);
    (out.text, out.map, error_lines)
}

/// Is the `EXEC` at token `i` the start of an `EXEC RUST` block?
///
/// Only `RUST` is skipped, not every `EXEC`: this is the one block whose body is
/// a foreign language, and narrowing it keeps the change to the defect.
fn is_exec_rust(toks: &[PTok], i: usize) -> bool {
    matches!(toks.get(i + 1), Some(n) if n.kind == PKind::Word && eqi(&n.text, "RUST"))
}

/// The `END-EXEC` closing the block opened at token `i`.
///
/// Returns its token index and the byte offset just past it. `END-EXEC` scans as
/// one word because the scanner treats `-` as a word character. Nested
/// `EXEC RUST` is not a thing, so the first `END-EXEC` wins.
fn exec_rust_end(toks: &[PTok], i: usize) -> Option<(usize, usize)> {
    toks.iter()
        .enumerate()
        .skip(i + 2)
        .find(|(_, t)| t.kind == PKind::Word && eqi(&t.text, "END-EXEC"))
        .map(|(idx, t)| (idx, t.end))
}

/// Parse a `COPY name [OF/IN lib] [REPLACING op BY op …] .` directive.
/// `i` indexes the `COPY` word. Returns (name, replacing-pairs, last-tok-index,
/// byte offset just past the terminating `.`).
/// One REPLACING/REPLACE operand starting at token `j`: pseudo-text keeps its
/// inner text; a **string literal keeps its quotes** (the pair text is spliced
/// into source, and `FALSE-DATA-2 BY " TWO$"` must land quoted or the `$`
/// reaches the parser bare — SM202A COPY-TEST-16); an identifier extends
/// through its `IN`/`OF` qualification chain and a parenthesized subscript
/// (SM206A's `BY WRK-DS-05V00-O005-001 IN … IN GRP-001 (1)`), all as one
/// source slice. Returns the operand text and the index just past it.
fn take_operand(toks: &[PTok], j: usize, src: &str) -> (String, usize) {
    let t = &toks[j];
    match t.kind {
        PKind::Pseudo => (t.text.clone(), j + 1),
        PKind::Str => (src[t.start..t.end].to_string(), j + 1),
        _ => {
            let mut end = t.end;
            let mut jj = j + 1;
            loop {
                // IN/OF qualification chain.
                if let (Some(a), Some(b)) = (toks.get(jj), toks.get(jj + 1)) {
                    if a.kind == PKind::Word
                        && (eqi(&a.text, "IN") || eqi(&a.text, "OF"))
                        && b.kind == PKind::Word
                    {
                        end = b.end;
                        jj += 2;
                        continue;
                    }
                }
                // Parenthesized subscript — the parens live in the gaps
                // between tokens, so they are read from the source.
                if let Some(n) = toks.get(jj) {
                    if src[end..n.start].contains('(') {
                        let mut k = jj;
                        while let Some(tk2) = toks.get(k) {
                            let gap_end = toks.get(k + 1).map(|t| t.start).unwrap_or(src.len());
                            if let Some(p) = src[tk2.end..gap_end].find(')') {
                                end = tk2.end + p + 1;
                                jj = k + 1;
                                break;
                            }
                            k += 1;
                        }
                        continue;
                    }
                }
                break;
            }
            (src[t.start..end].to_string(), jj)
        }
    }
}

#[allow(clippy::type_complexity)]
fn parse_copy(
    toks: &[PTok],
    i: usize,
    src: &str,
) -> Option<(String, Option<String>, Vec<(String, String)>, usize, usize)> {
    let mut j = i + 1;
    let name_tok = toks.get(j)?;
    if !matches!(name_tok.kind, PKind::Word | PKind::Str) {
        return None;
    }
    let name = name_tok.text.clone();
    j += 1;
    // Optional OF/IN library — the qualifier selects WHICH library the text
    // comes from. CCVS85 SM207A keeps a member named ALTLB in two libraries
    // with different contents; skipping the qualifier fetched the same text
    // for both and QUAL-TEST-02 reported TEXT COPIED FROM WRONG LIBRARY.
    let mut library = None;
    if let Some(t) = toks.get(j) {
        if t.kind == PKind::Word && (eqi(&t.text, "OF") || eqi(&t.text, "IN")) {
            library = toks.get(j + 1).map(|l| l.text.clone());
            j += 2; // skip OF + library word
        }
    }
    let mut replacing = Vec::new();
    if let Some(t) = toks.get(j) {
        if t.kind == PKind::Word && eqi(&t.text, "REPLACING") {
            j += 1;
            while let Some(tk) = toks.get(j) {
                if tk.kind == PKind::Dot {
                    break;
                }
                let (from, nj) = take_operand(toks, j, src);
                j = nj;
                if let Some(by) = toks.get(j) {
                    if by.kind == PKind::Word && eqi(&by.text, "BY") {
                        j += 1;
                    }
                }
                let (to, nj) = match toks.get(j) {
                    Some(_) => take_operand(toks, j, src),
                    None => (String::new(), j),
                };
                j = nj;
                replacing.push((from, to));
            }
        }
    }
    // terminating dot
    let dot = toks.get(j)?;
    if dot.kind != PKind::Dot {
        return None;
    }
    Some((name, library, replacing, j, dot.end))
}

/// Parse `REPLACE op BY op … .` or `REPLACE OFF.`.
fn parse_replace(
    toks: &[PTok],
    i: usize,
    src: &str,
) -> Option<(Vec<(String, String)>, usize, usize)> {
    let mut j = i + 1;
    // REPLACE OFF.
    if let Some(t) = toks.get(j) {
        if t.kind == PKind::Word && eqi(&t.text, "OFF") {
            j += 1;
            let dot = toks.get(j)?;
            if dot.kind != PKind::Dot {
                return None;
            }
            return Some((Vec::new(), j, dot.end));
        }
    }
    let mut pairs = Vec::new();
    while let Some(tk) = toks.get(j) {
        if tk.kind == PKind::Dot {
            break;
        }
        let (from, nj) = take_operand(toks, j, src);
        j = nj;
        if let Some(by) = toks.get(j) {
            if by.kind == PKind::Word && eqi(&by.text, "BY") {
                j += 1;
            }
        }
        let (to, nj) = match toks.get(j) {
            Some(_) => take_operand(toks, j, src),
            None => (String::new(), j),
        };
        j = nj;
        pairs.push((from, to));
    }
    let dot = toks.get(j)?;
    if dot.kind != PKind::Dot {
        return None;
    }
    Some((pairs, j, dot.end))
}

#[allow(clippy::too_many_arguments)]
fn load_and_expand(
    name: &str,
    replacing: &[(String, String)],
    dirs: &[PathBuf],
    format: SourceFormat,
    errors: &mut Vec<String>,
    stack: &mut Vec<PathBuf>,
    depth: usize,
) -> String {
    if depth >= MAX_DEPTH {
        errors.push(format!("COPY nesting too deep at '{name}'"));
        return String::new();
    }
    let path = match dirs.iter().find_map(|d| resolve(name, d)) {
        Some(p) => p,
        None => {
            errors.push(format!("copybook not found: '{name}'"));
            return String::new();
        }
    };
    let canon = path.canonicalize().unwrap_or_else(|_| path.clone());
    if stack.contains(&canon) {
        errors.push(format!("cyclic COPY of '{name}'"));
        return String::new();
    }
    let raw = match std::fs::read(&path).map(decode_source_bytes) {
        Ok(s) => s,
        Err(e) => {
            errors.push(format!("cannot read copybook '{name}': {e}"));
            return String::new();
        }
    };
    // A debugging line in LIBRARY TEXT participates in COPY/REPLACING
    // matching as ordinary text — the comment-or-source decision belongs to a
    // later phase, and the REPLACING is frequently what removes it: CCVS85
    // SM206A PST-TEST-009's KP008 is `PERFORM FAIL. / D THIS IS GARBAGE. /
    // SUBTRACT 1 FROM ERROR-COUNTER.` with the whole tail replaced by
    // `PASS. `. Flattened as a comment, the operand could never match. The
    // indicator is blanked here, in the copybook path only.
    let raw = if matches!(format, SourceFormat::Fixed | SourceFormat::FixedStrict) {
        raw.lines()
            .map(|l| {
                let mut cs: Vec<char> = l.chars().collect();
                if matches!(cs.get(6), Some('D') | Some('d')) {
                    cs[6] = ' ';
                }
                cs.into_iter().collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        raw
    };
    let flat = flatten(&raw, format);
    let replaced = apply_pairs(&flat, replacing);
    // Recursively expand nested COPY/REPLACE inside this copybook.
    stack.push(canon);
    // A nested COPY looks beside the copybook first, then where its parent
    // looked.
    let mut child_dirs: Vec<PathBuf> = path.parent().map(Path::to_path_buf).into_iter().collect();
    child_dirs.extend(dirs.iter().filter(|d| Some(d.as_path()) != path.parent()).cloned());
    let expanded = expand_text(&replaced, &child_dirs, format, errors, stack, depth + 1);
    stack.pop();
    expanded
}

/// A copybook's bytes as text: UTF-8 when they are, and otherwise
/// **Windows-1252** — what PowerCOBOL and other Windows editors save, where an
/// accented letter is one byte that is not valid UTF-8. Refusing such a file
/// stopped a form with "stream did not contain valid UTF-8" (operator,
/// 2026-09-28). Windows-1252 is Latin-1 plus printable characters in
/// 0x80–0x9F, so a Latin-1 file reads the same; its five unassigned bytes
/// keep their Latin-1 meaning.
pub fn decode_source_bytes(bytes: Vec<u8>) -> String {
    decode_source(bytes).0
}

/// [`decode_source_bytes`], and whether the bytes were Windows-1252 — what an
/// editor needs to write the file back the way it came.
pub fn decode_source(bytes: Vec<u8>) -> (String, bool) {
    match String::from_utf8(bytes) {
        Ok(s) => (s, false),
        Err(e) => (e.into_bytes().iter().map(|&b| windows_1252_char(b)).collect(), true),
    }
}

/// Read a COBOL source file as text: UTF-8, or Windows-1252 when it is not.
pub fn read_source_file(path: &Path) -> std::io::Result<String> {
    std::fs::read(path).map(decode_source_bytes)
}

/// `text` as Windows-1252 bytes, or `None` when a character has no place in
/// it — the caller then keeps UTF-8 rather than lose that character.
pub fn encode_windows_1252(text: &str) -> Option<Vec<u8>> {
    text.chars()
        .map(|c| match c as u32 {
            0..=0x7F | 0xA0..=0xFF => Some(c as u32 as u8),
            _ => (0x80u8..=0x9F).find(|&b| windows_1252_char(b) == c),
        })
        .collect()
}

fn windows_1252_char(b: u8) -> char {
    const HIGH: [char; 32] = [
        '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8D}', 'Ž', '\u{8F}',
        '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9D}', 'ž', 'Ÿ',
    ];
    match b {
        0x80..=0x9F => HIGH[(b - 0x80) as usize],
        _ => b as char,
    }
}

/// Resolve a copybook name to a file path under `base_dir`, trying common
/// extensions. Quotes around a literal name are stripped.
///
/// A `\` in the name is a folder separator on every platform: sources written
/// on Windows (`COPY "txt\Padrao.ws"`, the PowerCOBOL habit) otherwise found
/// nothing on macOS and Linux, where `\` is an ordinary file-name character
/// (operator, 2026-09-26). `/` is a separator on Windows too, so one spelling
/// serves all three.
fn resolve(name: &str, base_dir: &Path) -> Option<PathBuf> {
    let name = name.trim_matches(|c| c == '"' || c == '\'');
    let name = name.replace('\\', "/");
    let name = name.as_str();
    let exts = [
        "", ".cpy", ".CPY", ".cbl", ".CBL", ".cob", ".COB", ".cpb", ".cobol",
    ];
    for ext in exts {
        let cand = base_dir.join(format!("{name}{ext}"));
        if cand.is_file() {
            return Some(cand);
        }
    }
    // Case-insensitive fallback: scan the directory.
    if let Ok(entries) = std::fs::read_dir(base_dir) {
        for entry in entries.flatten() {
            let fname = entry.file_name();
            let fstr = fname.to_string_lossy();
            let stem = fstr.rsplit_once('.').map(|(s, _)| s).unwrap_or(&fstr);
            if stem.eq_ignore_ascii_case(name) {
                return Some(entry.path());
            }
        }
    }
    None
}

/// Apply REPLACING / REPLACE substitutions to `text`. A single COBOL word is
/// replaced on word boundaries; multi-token pseudo-text is replaced literally.
/// Apply every pair in ONE pass over the text, matching by TEXT WORDS.
///
/// * By text words, not bytes: the operand and the copybook wrap their lines
///   differently, so a verbatim compare never matched a multi-word operand
///   (SM201A COPY-TEST-11); and a whole word `001` must NOT match inside
///   `1005` (SM206A PST-TEST-006).
/// * One pass, all pairs together, first match wins, and the replacement is
///   never rescanned: `==1== BY ==5== ==5== BY ==7==` turns `1` into `5` and
///   STOPS — applying the pairs sequentially over the whole text cascaded it
///   to `7` (SM206A PST-TEST-005, XII-6 3.3 GR12).
/// * A standalone `,`/`;` is a separator, interchangeable with space
///   (SM208A REP-TEST-8); the period stays a text word of its own.
fn apply_pairs(text: &str, pairs: &[(String, String)]) -> String {
    if pairs.is_empty() {
        return text.to_string();
    }
    // The `:TAG:` idiom replaces INSIDE words — `==:PFX:== BY ==WS==` turns
    // `:PFX:-NAME` into `WS-NAME` — so those pairs are substring passes, run
    // before the word walk (they cannot cascade with it: a tag never equals a
    // text word).
    let mut text_owned;
    let mut text = text;
    for (f, t) in pairs {
        let f = f.trim();
        if f.len() > 2 && f.starts_with(':') && f.ends_with(':') && text.contains(f) {
            text_owned = text.replace(f, t.trim());
            text = &text_owned;
        }
    }
    let separator = |w: &str| w == "," || w == ";";
    let fw: Vec<(Vec<&str>, &str)> = pairs
        .iter()
        .map(|(f, t)| {
            (
                seq_words(f)
                    .into_iter()
                    .map(|(s, e)| &f[s..e])
                    .filter(|w| !separator(w))
                    .collect(),
                t.as_str(),
            )
        })
        .collect();
    let words: Vec<(usize, usize)> = seq_words(text)
        .into_iter()
        .filter(|&(s, e)| !separator(&text[s..e]))
        .collect();
    let mut out = String::with_capacity(text.len());
    let mut copied = 0usize;
    let mut w = 0usize;
    'outer: while w < words.len() {
        for (fwords, to) in &fw {
            if fwords.is_empty() || w + fwords.len() > words.len() {
                continue;
            }
            let matched = fwords.iter().enumerate().all(|(k, f)| {
                let (s, e) = words[w + k];
                text[s..e].eq_ignore_ascii_case(f)
            });
            if matched {
                let (s, _) = words[w];
                let (_, e) = words[w + fwords.len() - 1];
                out.push_str(&text[copied..s]);
                out.push_str(to);
                copied = e;
                w += fwords.len();
                continue 'outer;
            }
        }
        w += 1;
    }
    out.push_str(&text[copied..]);
    out
}

/// The text-word positions of `s`: whitespace-split, with a trailing
/// separator (`.`, `,`, `;`) detached as a word of its own — a separator
/// period is its own text word, so the operand `…X(115)` must match the
/// copybook's `…X(115).` up to but not including the period.
fn seq_words(s: &str) -> Vec<(usize, usize)> {
    let b = s.as_bytes();
    let mut words = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && !b[i].is_ascii_whitespace() {
            i += 1;
        }
        let end = i;
        // Detach trailing separators, innermost last: `9(5).` → `9(5)` `.`
        let mut cut = end;
        while cut > start + 1 && matches!(b[cut - 1], b'.' | b',' | b';') {
            cut -= 1;
        }
        if cut < end {
            words.push((start, cut));
            for k in cut..end {
                words.push((k, k + 1));
            }
        } else {
            words.push((start, end));
        }
    }
    words
}




#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn tmp() -> PathBuf {
        let d = std::env::temp_dir().join(format!("copytest-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }
    fn write(dir: &Path, name: &str, body: &str) {
        let mut f = std::fs::File::create(dir.join(name)).unwrap();
        f.write_all(body.as_bytes()).unwrap();
    }

    #[test]
    fn plain_copy_splices_file() {
        let d = tmp();
        write(&d, "REC.cpy", "01 WS-NAME PIC X(10).\n");
        let r = expand_copybooks("       COPY REC.\n", &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 WS-NAME PIC X(10)."));
        assert!(!r.text.to_uppercase().contains("COPY REC"));
    }

    /// Windows-1252 decodes and encodes back to the same bytes; a character
    /// it has no place for is refused, not replaced.
    #[test]
    fn windows_1252_round_trips() {
        let bytes: Vec<u8> = (0x20u8..=0xFF).filter(|b| !(0x7F..=0xA0).contains(b)).chain([0x80, 0x96]).collect();
        let (text, legacy) = decode_source(bytes.clone());
        assert!(legacy);
        assert_eq!(encode_windows_1252(&text).as_deref(), Some(bytes.as_slice()));
        assert_eq!(encode_windows_1252("Ação € – ok").map(|b| decode_source(b).0).as_deref(), Some("Ação € – ok"));
        assert_eq!(encode_windows_1252("日本"), None);
        assert_eq!(decode_source("Ação".as_bytes().to_vec()), ("Ação".to_string(), false));
    }

    /// A copybook saved in Windows-1252 — accents one byte each, as
    /// PowerCOBOL writes them — is read, not refused as invalid UTF-8; a UTF-8
    /// one reads as it always did.
    #[test]
    fn a_windows_1252_copybook_is_read() {
        let d = tmp().join("cp1252");
        std::fs::create_dir_all(d.join("TXT")).unwrap();
        // "01 WS-TITULO PIC X(20) VALUE \"Função – Açúcar\"." in Windows-1252.
        let mut bytes = b"01 WS-TITULO PIC X(20) VALUE \"Fun".to_vec();
        bytes.extend_from_slice(&[0xE7, 0xE3]); // ç ã
        bytes.extend_from_slice(b"o ");
        bytes.push(0x96); // – (en dash, 0x96 in Windows-1252 only)
        bytes.extend_from_slice(b" A");
        bytes.push(0xE7); // ç
        bytes.push(0xFA); // ú
        bytes.extend_from_slice(b"car\".\n");
        std::fs::write(d.join("TXT").join("PADRAO.WS"), &bytes).unwrap();
        write(&d.join("TXT"), "UTF8.WS", "01 WS-OUTRO PIC X(10) VALUE \"Ação\".\n");
        for src in ["       COPY 'TXT/PADRAO.WS'.\n", "       COPY \"TXT/UTF8.WS\".\n"] {
            let r = expand_copybooks(src, &d, SourceFormat::Free);
            assert!(r.errors.is_empty(), "{src}: {:?}", r.errors);
        }
        let r = expand_copybooks("       COPY 'TXT/PADRAO.WS'.\n", &d, SourceFormat::Free);
        assert!(r.text.contains("\"Função – Açúcar\""), "{}", r.text);
        let r = expand_copybooks("       COPY \"TXT/UTF8.WS\".\n", &d, SourceFormat::Free);
        assert!(r.text.contains("\"Ação\""), "UTF-8 unchanged: {}", r.text);
    }

    /// A Windows path in the literal (`\`) finds the copybook in a subfolder
    /// on every platform, exactly as `/` does.
    #[test]
    fn a_backslash_path_finds_the_copybook() {
        let d = tmp().join("backslash");
        std::fs::create_dir_all(d.join("txt")).unwrap();
        write(&d.join("txt"), "Padrao.ws", "01 WS-PADRAO PIC X(20).\n");
        for src in ["       COPY \"txt\\Padrao.ws\".\n", "       COPY \"txt/Padrao.ws\".\n"] {
            let r = expand_copybooks(src, &d, SourceFormat::Free);
            assert!(r.errors.is_empty(), "{src}: {:?}", r.errors);
            assert!(r.text.contains("01 WS-PADRAO PIC X(20)."), "{src}: {}", r.text);
        }
    }

    /// A program generated into `<project>/generated/` finds a copybook in
    /// `<project>/txt/`: it looks beside itself, then from the project's
    /// folder (the nearest one with a `*.project.toml`).
    #[test]
    fn a_generated_program_finds_the_projects_copybooks() {
        let root = tmp().join("project-bases");
        std::fs::create_dir_all(root.join("txt")).unwrap();
        std::fs::create_dir_all(root.join("generated")).unwrap();
        std::fs::write(root.join("Demo.project.toml"), "").unwrap();
        write(&root.join("txt"), "Padrao.ws", "01 WS-PADRAO PIC X(20).\n");
        let program = root.join("generated").join("form.cbl");
        assert_eq!(copybook_bases(&program), vec![root.join("generated"), root.clone()]);
        let r = preprocess_program("       COPY \"txt\\Padrao.ws\".\n", &program, SourceFormat::Free)
            .expect("a COPY is a directive");
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 WS-PADRAO PIC X(20)."), "{}", r.text);
    }

    /// Only a real directive triggers expansion — so a program without one
    /// is tokenized as it is, every line where it was.
    #[test]
    fn only_a_real_directive_is_one() {
        assert!(has_directives("       COPY X.\n", SourceFormat::Free));
        assert!(has_directives("       REPLACE ==A== BY ==B==.\n", SourceFormat::Free));
        assert!(!has_directives("      *> COPY X.\n           DISPLAY \"COPY\".\n", SourceFormat::Free));
        assert!(!has_directives("           MOVE Grid::Copy() TO X.\n", SourceFormat::Free));
        assert!(preprocess_program("           DISPLAY \"A\".\n", Path::new("x.cbl"), SourceFormat::Free).is_none());
    }

    /// After a COPY, every token keeps the line the developer wrote; the
    /// copybook's own tokens report the line of the COPY that brought them
    /// in. A multi-line COPY … REPLACING and a REPLACE directive, which leave
    /// the output, move nothing either.
    #[test]
    fn line_numbers_after_a_copy_are_the_ones_written() {
        let d = tmp().join("line-map");
        std::fs::create_dir_all(&d).unwrap();
        write(&d, "THREE.cpy", "01 A PIC X.\n01 B PIC X.\n01 C PIC X.\n");
        write(&d, "TAG.cpy", "01 :P:-X PIC X.\n01 :P:-Y PIC X.\n");
        let src = [
            "WORKING-STORAGE SECTION.",    // 1
            "COPY THREE.",                 // 2
            "01 AFTER-ONE PIC X.",         // 3
            "COPY TAG REPLACING",          // 4
            "    ==:P:== BY ==WS==.",      // 5
            "01 AFTER-TWO PIC X.",         // 6
            "REPLACE ==OLD== BY ==NEW==.", // 7
            "01 OLD PIC X.",               // 8
            "01 LAST-ONE PIC X.",          // 9
        ]
        .join("\n");
        let r = expand_copybooks(&src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let toks = tokenize_expansion(&r);
        let line_of = |word: &str| {
            toks.iter()
                .find(|t| format!("{:?}", t.token).contains(word))
                .map(|t| t.span.line)
                .unwrap_or_else(|| panic!("no {word} in {}", r.text))
        };
        assert_eq!(line_of("\"B\""), 2, "a copybook's token: the COPY's line");
        assert_eq!(line_of("AFTER-ONE"), 3);
        assert_eq!(line_of("WS-Y"), 4, "REPLACING applied; the COPY's first line");
        assert_eq!(line_of("AFTER-TWO"), 6);
        assert_eq!(line_of("\"NEW\""), 8, "REPLACE applied, line kept");
        assert_eq!(line_of("LAST-ONE"), 9);
        // No directive at all: no map, lines untouched.
        assert!(expand_copybooks("01 X PIC X.\n01 Y PIC X.\n", &d, SourceFormat::Free).line_map.is_empty());
    }

    #[test]
    fn copy_replacing_pseudo_text() {
        let d = tmp();
        write(&d, "TAGREC.cpy", "01 :PFX:-NAME PIC X(10).\n");
        let r = expand_copybooks(
            "       COPY TAGREC REPLACING ==:PFX:== BY ==WS==.\n",
            &d,
            SourceFormat::Free,
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 WS-NAME PIC X(10)."), "got: {}", r.text);
    }

    #[test]
    fn copy_replacing_word() {
        let d = tmp();
        write(&d, "W.cpy", "01 AAA PIC 9(4).\n");
        let r = expand_copybooks("COPY W REPLACING AAA BY BBB.\n", &d, SourceFormat::Free);
        assert!(r.text.contains("01 BBB PIC 9(4)."), "got: {}", r.text);
    }

    #[test]
    fn nested_copy() {
        let d = tmp();
        write(&d, "INNER.cpy", "05 INNER-FLD PIC 9.\n");
        write(&d, "OUTER.cpy", "01 OUTER.\n   COPY INNER.\n");
        let r = expand_copybooks("COPY OUTER.\n", &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 OUTER."));
        assert!(r.text.contains("05 INNER-FLD PIC 9."), "got: {}", r.text);
    }

    #[test]
    fn missing_copybook_reports_error() {
        let d = tmp();
        let r = expand_copybooks("COPY NOPE.\n", &d, SourceFormat::Free);
        assert!(r.errors.iter().any(|e| e.contains("not found")));
    }

    #[test]
    /// `replace` is an ordinary Rust word, and the preprocessor must not touch
    /// it — nor anything else — inside an `EXEC RUST` block.
    ///
    /// Every one of these forms mangled the block before: a local binding, a
    /// method call, and the word sitting in a `//` comment (which the scanner
    /// does not recognise as a comment, because `*>` is COBOL's). The failure
    /// then surfaced as `expected PROCEDURE DIVISION` at an unrelated line.
    #[test]
    fn the_preprocessor_keeps_its_hands_off_an_exec_rust_block() {
        let d = tmp();
        let src = "\
PROCEDURE DIVISION.
EXEC RUST
    pub fn f(cell: String) -> String {
        let replace = 1;              // replace it
        cell.replace(char::from(9), \" \")
    }
END-EXEC.
DISPLAY \"done\".
";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        for needle in [
            "let replace = 1;",
            "// replace it",
            "cell.replace(char::from(9)",
            "END-EXEC.",
        ] {
            assert!(
                r.text.contains(needle),
                "the block lost {needle:?}; got:\n{}",
                r.text
            );
        }
    }

    /// …and an active REPLACE stops at the block's edge: it still rewrites the
    /// COBOL around it, and rewrites nothing inside.
    #[test]
    fn an_active_replace_does_not_reach_into_an_exec_rust_block() {
        let d = tmp();
        let src = "\
REPLACE ==FOO== BY ==BAR==.
01 FOO PIC X.
EXEC RUST
    pub fn f() -> i32 { let FOO = 1; FOO }
END-EXEC.
01 FOO PIC 9.
";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 BAR PIC X."), "got: {}", r.text);
        assert!(r.text.contains("01 BAR PIC 9."), "got: {}", r.text);
        assert!(
            r.text.contains("let FOO = 1; FOO"),
            "REPLACE reached inside the Rust block: {}",
            r.text
        );
    }

    #[test]
    fn replace_directive_rewrites_following_text() {
        let d = tmp();
        let r = expand_copybooks(
            "REPLACE ==FOO== BY ==BAR==.\n01 FOO PIC X.\nREPLACE OFF.\n01 FOO PIC 9.\n",
            &d,
            SourceFormat::Free,
        );
        assert!(r.text.contains("01 BAR PIC X."), "got: {}", r.text);
        assert!(
            r.text.contains("01 FOO PIC 9."),
            "REPLACE OFF should stop rewriting: {}",
            r.text
        );
    }

    // ── The word COPY inside a literal is not a directive ────────────────────

    /// A literal ends at its line, so an unpaired quotation mark cannot pair
    /// with one several lines away and shift the parity of everything after it.
    ///
    /// This is what exposed `COPY` inside the CCVS85 copyright banner as a
    /// directive and corrupted four otherwise-clean programs (NC215A, SG104A,
    /// SG105A, SG106A). It is the same rule the lexer got in 1.62.12.
    #[test]
    fn the_word_copy_inside_a_literal_is_not_a_directive() {
        let d = tmp();
        write(&d, "K1PRA", "01 SHOULD-NOT-APPEAR PIC X.\n");
        let src = "       IDENTIFICATION DIVISION.\n\
                          PROGRAM-ID. BANNER.\n\
                          DATA DIVISION.\n\
                          WORKING-STORAGE SECTION.\n\
                          01  CCVS-BANNER.\n\
                   \x20          02 FILLER PIC X(40) VALUE\n\
                   \x20          \"CCVS74 NCC  COPY, NOT FOR DISTRIBUTION.\".\n\
                   \x20          02 FILLER PIC X(15) VALUE \" COPYRIGHT 1974\".\n\
                          PROCEDURE DIVISION.\n\
                          MAIN.\n\
                   \x20          STOP RUN.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            !r.text.contains("SHOULD-NOT-APPEAR"),
            "the word COPY inside a literal was expanded as a directive:\n{}",
            r.text
        );
        assert!(
            r.text.contains("NOT FOR DISTRIBUTION"),
            "the banner literal must survive intact:\n{}",
            r.text
        );
    }

    /// An unpaired quotation mark must not swallow a REAL directive on a
    /// later line — the containment has to cut both ways.
    #[test]
    fn an_unpaired_quote_does_not_hide_a_later_copy() {
        let d = tmp();
        write(&d, "REAL", "01 REALLY-COPIED PIC X.\n");
        let src = "01 A PIC X(20) VALUE \"unpaired.\n\
                   COPY REAL.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            r.text.contains("REALLY-COPIED"),
            "a stray quote hid the COPY on the next line:\n{}",
            r.text
        );
    }

    /// CCVS85 **SM201A** COPY-TEST-11: pseudo-text matches by TEXT WORDS —
    /// whitespace- and line-break-insensitive, with a separator period as a
    /// word of its own. The operand wraps its lines differently from the
    /// copybook and stops before the copybook's final glued period, so a
    /// verbatim string replace never matched and the substitution silently
    /// did not happen.
    #[test]
    fn pseudo_text_matches_by_text_words_across_line_breaks() {
        let d = tmp();
        write(
            &d,
            "K101A",
            "            .
    02 TST-FLD-1 PICTURE 9(5).
    02 FILLER    PICTURE X(115).
",
        );
        let src = "01 TEXT-TEST-1 COPY K101A
            REPLACING ==02 TST-FLD-1  PICTURE 9(5). 02 FILLER
                      PICTURE X(115)==
            BY        ==02 FILLER PICTURE X(115).  02 TXT-FLD-1
                      PIC 9(5)==.
";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            r.text.contains("TXT-FLD-1"),
            "the pseudo-text replacement did not apply:
{}",
            r.text
        );
        assert!(
            !r.text.contains("TST-FLD-1"),
            "the matched text words were left behind:
{}",
            r.text
        );
    }

    /// CCVS85 **SM207A**: `COPY ALTLB OF <library>` — the same member name
    /// in two libraries with different contents. The qualifier selects the
    /// subdirectory; ignoring it fetched the same text for both.
    #[test]
    fn a_qualified_copy_reads_from_that_library() {
        let d = tmp();
        write(&d, "ALTLB", "FLAT-TEXT.
");
        std::fs::create_dir_all(d.join("LIB2")).unwrap();
        write(&d.join("LIB2"), "ALTLB", "LIB2-TEXT.
");
        let src = "COPY ALTLB IN LIB2.
COPY ALTLB.
";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            r.text.contains("LIB2-TEXT"),
            "the qualified COPY did not read its library:
{}",
            r.text
        );
        assert!(
            r.text.contains("FLAT-TEXT"),
            "the unqualified COPY lost the flat lookup:
{}",
            r.text
        );
    }

    /// CCVS85 **SM208A** REP-TEST-8 (XII-7 3.4 GR6(b)): a standalone comma
    /// or semicolon is a separator, interchangeable with space for matching —
    /// `REPLACE ==MOVE;  "FAIL"  , TO== BY ==MOVE "PASS" TO==.` must rewrite
    /// `MOVE  , "FAIL";      TO  P-OR-F.`
    #[test]
    fn separators_are_interchangeable_in_pseudo_text_matching() {
        let d = tmp();
        let src = "REPLACE ==MOVE;  \"FAIL\"  , TO== BY ==MOVE \"PASS\" TO==.\nMOVE  , \"FAIL\";      TO  P-OR-F.\nREPLACE OFF.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            r.text.contains("\"PASS\""),
            "the separator-styled text was not matched:\n{}",
            r.text
        );
        assert!(
            !r.text.contains("\"FAIL\""),
            "the original text words were left behind:\n{}",
            r.text
        );
    }

    /// CCVS85 **SM206A** PST-TEST-005 (XII-6 3.3 GR12): pairs apply in ONE
    /// pass and a replacement is never rescanned — `==1== BY ==5== ==5== BY
    /// ==7==` turns `1` into `5` and stops; sequential application cascaded
    /// it to `7`.
    #[test]
    fn replacement_output_is_never_rescanned() {
        let d = tmp();
        write(&d, "KP005", "ADD 1 TO W.\n");
        let r = expand_copybooks(
            "COPY KP005 REPLACING == 1 == BY == 5 == == 5 == BY == 7 ==.\n",
            &d,
            SourceFormat::Free,
        );
        assert!(r.text.contains("ADD 5 TO W"), "cascaded: {}", r.text);
    }

    /// CCVS85 **SM202A** COPY-TEST-16: a string-literal operand keeps its
    /// quotes — `FALSE-DATA-2 BY " TWO$"` splices the QUOTED literal, or the
    /// `$` reaches the parser bare.
    #[test]
    fn a_literal_operand_keeps_its_quotes() {
        let d = tmp();
        write(&d, "K2PRA", "MOVE FALSE-DATA-2 TO OUT-1.\n");
        let r = expand_copybooks(
            "COPY K2PRA REPLACING FALSE-DATA-2 BY \" TWO$\".\n",
            &d,
            SourceFormat::Free,
        );
        assert!(
            r.text.contains("MOVE \" TWO$\" TO OUT-1"),
            "unquoted splice: {}",
            r.text
        );
    }

    /// CCVS85 **SM206A** PST-TEST-002: a replacement operand that is an
    /// identifier extends through its IN/OF chain and subscript.
    #[test]
    fn an_identifier_operand_spans_its_qualification() {
        let d = tmp();
        write(&d, "KP002", "ADD 1 TO OLD-NAME.\n");
        let r = expand_copybooks(
            "COPY KP002 REPLACING ==OLD-NAME== BY NEW-NAME IN GRP-A OF GRP-B (1).\n",
            &d,
            SourceFormat::Free,
        );
        assert!(
            r.text.contains("ADD 1 TO NEW-NAME IN GRP-A OF GRP-B (1)"),
            "chain cut short: {}",
            r.text
        );
    }

    /// CCVS85 **SM206A** PST-TEST-009: a debugging line in library text
    /// participates in matching as ordinary text — the REPLACING is what
    /// removes it.
    #[test]
    fn a_copybook_debugging_line_participates_in_matching() {
        let d = tmp();
        // Column-true fixed format: 6-char sequence area, then the indicator.
        write(
            &d,
            "KP008",
            "000100     PERFORM FAIL.\n000200D    GARBAGE.\n000300     ADD 1 TO C1.\n",
        );
        let src = "000400     COPY KP008 REPLACING\n\
                   000500     ==FAIL. GARBAGE. ADD 1 TO C1. == BY ==PASS. ==.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Fixed);
        assert!(
            r.text.contains("PERFORM PASS"),
            "the debug line did not participate: {}",
            r.text
        );
    }

    /// A doubled delimiter is content, so a literal containing `""` does not
    /// end early and expose what follows it.
    #[test]
    fn a_doubled_delimiter_does_not_end_the_literal_early() {
        let d = tmp();
        write(&d, "K9", "01 NOPE PIC X.\n");
        let src = "01 A PIC X(40) VALUE \"say \"\"COPY K9.\"\" please\".\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(
            !r.text.contains("NOPE"),
            "COPY inside a doubled-quote literal was expanded:\n{}",
            r.text
        );
    }

    // ── Spec 087 T3: SQL bodies are protected, INCLUDE is a directive ──────

    fn sql_dir(tag: &str) -> PathBuf {
        let d = tmp().join(format!("esql-{tag}"));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// REPLACE rewrites the COBOL around a block, never the SQL inside it,
    /// and a COPY word inside SQL is not a directive.
    #[test]
    fn replace_and_copy_leave_an_sql_body_alone() {
        let d = sql_dir("replace");
        let src = "REPLACE ==NAME== BY ==XNAME==.\nMOVE NAME TO A.\nEXEC SQL SELECT NAME, COPY FROM T END-EXEC.\nMOVE NAME TO B.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("MOVE XNAME TO A"), "{}", r.text);
        assert!(r.text.contains("EXEC SQL SELECT NAME, COPY FROM T END-EXEC"), "{}", r.text);
        assert!(r.text.contains("MOVE XNAME TO B"), "{}", r.text);
    }

    /// INCLUDE SQLCA inserts the project's layout, and a token after it keeps
    /// the line the developer wrote.
    #[test]
    fn include_sqlca_expands_and_lines_stay_put() {
        let d = sql_dir("sqlca");
        let src = "WORKING-STORAGE SECTION.\nEXEC SQL INCLUDE SQLCA END-EXEC.\n01 A PIC X.\n";
        assert!(has_directives(src, SourceFormat::Free));
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("SQLCA-TAG"), "{}", r.text);
        let toks = tokenize_expansion(&r);
        let a = toks.iter().find(|t| t.token == crate::Token::Identifier("A".into())).unwrap();
        assert_eq!(a.span.line, 3, "the item after the INCLUDE stays on line 3");
        let code = toks.iter().find(|t| t.token == crate::Token::Identifier("SQLCODE".into())).unwrap();
        assert_eq!(code.span.line, 2, "the inserted layout sits on the INCLUDE's line");
        assert!(!r.text.contains("INCLUDE"), "{}", r.text);
    }

    /// INCLUDE of a project copybook is found as COPY finds it.
    #[test]
    fn include_of_a_copybook_expands_it() {
        let d = sql_dir("cpy");
        write(&d, "CUSTREC.cpy", "01 CUST-NAME PIC X(10).\n");
        let src = "WORKING-STORAGE SECTION.\nEXEC SQL INCLUDE CUSTREC END-EXEC.\n01 B PIC X.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(r.text.contains("01 CUST-NAME PIC X(10)."), "{}", r.text);
    }

    /// A missing INCLUDE is an error carrying its line, and leaves the lines
    /// after it where they were.
    #[test]
    fn a_missing_include_reports_its_line() {
        let d = sql_dir("missing");
        let src = "WORKING-STORAGE SECTION.\n01 X PIC X.\nEXEC SQL INCLUDE NOSUCHBOOK END-EXEC.\n01 C PIC X.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert_eq!(r.errors.len(), 1, "{:?}", r.errors);
        assert!(r.errors[0].contains("NOSUCHBOOK"), "{:?}", r.errors);
        assert_eq!(r.error_lines, [3]);
        let toks = tokenize_expansion(&r);
        let c = toks.iter().find(|t| t.token == crate::Token::Identifier("C".into())).unwrap();
        assert_eq!(c.span.line, 4);
    }

    /// A missing COPY now carries its line too.
    #[test]
    fn a_missing_copy_reports_its_line() {
        let d = sql_dir("copyline");
        let src = "WORKING-STORAGE SECTION.\n\nCOPY NOSUCHCOPY.\n";
        let r = expand_copybooks(src, &d, SourceFormat::Free);
        assert_eq!((r.errors.len(), r.error_lines.clone()), (1, vec![3]), "{:?}", r.errors);
    }
}
