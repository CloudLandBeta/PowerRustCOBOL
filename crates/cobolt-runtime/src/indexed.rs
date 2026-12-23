// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Indexed (ISAM / key-sequenced) file engine.
//!
//! Self-contained, no external dependencies. Implements the COBOL indexed-file
//! model: a PRIMARY key (unique) plus any number of ALTERNATE keys (with or
//! without duplicates), ordered access for `START` / `READ NEXT` / `READ
//! PREVIOUS`, the `WRITE` / `REWRITE` / `DELETE` verbs, record-level locking,
//! and a write-ahead journal driving `COMMIT` / `ROLLBACK`.
//!
//! Records are opaque fixed-length byte buffers; a key is a `[offset, len)`
//! slice of the record. The engine is record-store-agnostic — the interpreter
//! supplies record bytes and key positions.
//!
//! Locking follows the key-sequenced-data-set sharing model: under `OPEN I-O` a
//! successful `READ` of an existing record takes an exclusive record lock,
//! `REWRITE`/`DELETE` operate on that locked current record, and `CLOSE`
//! releases all locks. The store is a single run unit, so locks are bookkeeping
//! that also enforces "REWRITE/DELETE need a prior READ" in sequential access.

use std::collections::{BTreeMap, HashMap};
use std::ops::Bound::{self, Excluded, Included, Unbounded};
use std::path::{Path, PathBuf};

pub type Bytes = Vec<u8>;

/// The runtime surface every indexed-file backend exposes, so the interpreter
/// can drive either the in-memory engine ([`IndexedFile`], `STORAGE IS
/// MEMORY`) or the on-disk B+tree engine
/// ([`crate::indexed_disk::DiskIndexedFile`], `STORAGE IS DISK`) through a
/// single `Box<dyn IndexedStore>` handle.
///
/// `Send` because an open file travels with its interpreter: a backend in
/// `per-connection` mode runs one connection's calls on whichever worker
/// thread is free (WASM-003 T1a).
pub trait IndexedStore: Send {
    fn open(&mut self, mode: OpenMode) -> &'static str;
    fn close(&mut self) -> &'static str;
    fn write(&mut self, rec: &[u8]) -> &'static str;
    fn read_key(&mut self, key: &[u8]) -> (Option<Bytes>, &'static str);
    fn read_seq(&mut self, dir: ReadDir) -> (Option<Bytes>, &'static str);
    fn start(&mut self, op: StartOp, key: &[u8]) -> &'static str;
    fn rewrite(&mut self, rec: &[u8], random_key: Option<&[u8]>) -> &'static str;
    fn delete(&mut self, random_key: Option<&[u8]>) -> &'static str;
    fn set_key_of_reference(&mut self, kor: usize);
    fn is_open(&self) -> bool;
    /// Release all record locks held on the file (`UNLOCK`). Default: no-op.
    fn unlock(&mut self) {}
    /// Record the operator/user opening the file (`OPEN … WITH REGISTERED USER`),
    /// for the observability log. Default: no-op (engines without a log ignore it).
    fn set_registered_user(&mut self, _user: Option<String>) {}
    /// The `FD` text of the file's records, as the program that opens it
    /// declares it (see [`IndexedFileInfo::definition`]). An engine that can
    /// carry it writes it into a file it creates, and into an older file the
    /// first time that file is opened for writing. Default: ignored.
    fn set_definition(&mut self, _text: Option<String>) {}
    /// `COMMIT` — make changes durable and start a new transaction. Default: no-op.
    fn commit(&mut self) {}
    /// `ROLLBACK` — undo changes since the last `COMMIT`/`OPEN`. Default: no-op.
    fn rollback(&mut self) {}
}

/// Status codes (the FILE STATUS two-character values this engine produces).
pub mod status {
    pub const OK: &str = "00";
    pub const DUP_ALT_OK: &str = "02"; // duplicate alternate key, allowed
    pub const EOF: &str = "10";
    /// Key out of sequence. In the sequential access mode records must be
    /// written in ascending RECORD KEY order, and a `REWRITE` may not change
    /// the key of the record the previous `READ` delivered.
    pub const SEQUENCE_ERROR: &str = "21";
    pub const DUP_KEY: &str = "22"; // duplicate primary/no-dup alternate on WRITE
    pub const NOT_FOUND: &str = "23"; // record not found / no current record
    pub const BOUNDARY: &str = "24"; // boundary violation
    pub const FILE_NOT_FOUND: &str = "35"; // OPEN INPUT/I-O of a non-existent file
    pub const OPEN_MODE_NOT_ALLOWED: &str = "37"; // the file does not support this OPEN mode
    pub const ATTR_MISMATCH: &str = "39"; // existing file attributes ≠ declared file
    pub const NO_NEXT: &str = "46"; // sequential READ with no current record established
    pub const NOT_OPEN_INPUT: &str = "47";
    pub const NOT_OPEN_OUTPUT: &str = "48";
    pub const NOT_OPEN_IO: &str = "49";
    pub const IO_ERROR: &str = "90";
    pub const LOGIC_ERROR: &str = "92";
    pub const UNAVAILABLE: &str = "93";
    /// A PartiQL statement that is not valid (spec 108, R27): implementor-defined
    /// class 9, beside the runtime's `90`, `92`, `93`, `99` and the grid's
    /// `95`, `96`, `98`.
    pub const VALIDATION: &str = "94";
    pub const RECORD_LOCKED: &str = "99";
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum OpenMode {
    Input,
    Output,
    Io,
    Extend,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum LockMode {
    Shared,
    Exclusive,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ReadDir {
    Next,
    Previous,
}

/// Which indexed (ISAM) file engine backs `ORGANIZATION IS INDEXED` files.
///
/// Selectable per run via `rcrun --indexed-engine <name>` or the
/// `COBOL_INDEXED_ENGINE` environment variable. All engines are required to
/// present *identical* observable COBOL behaviour (file-status codes, key
/// ordering, locking, COMMIT/ROLLBACK); they differ only in their on-disk
/// container format. Only [`IndexedEngine::Rust`] has a native container today,
/// so `RmCobol85` / `Fujitsu` currently delegate to it (behaviour-compatible)
/// until their native formats land.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum IndexedEngine {
    /// The built-in, dependency-free Rust ISAM engine (KSDS-style, journaled) —
    /// the PRCIDXD1 container.
    ///
    /// **The default again since 1.70.24** (operator ruling, 2026-09-14),
    /// reversing the 2026-08-29 ruling that promoted [`Self::Redb`]. The reason
    /// is concurrency: a redb container open for WRITING takes `flock(LOCK_EX)`,
    /// so **exactly one process may be writing one**, and no one else may open
    /// it at all while that lasts. PRCIDXD1 admits concurrent readers *and* a
    /// concurrent writer.
    ///
    /// Readers are no longer part of that argument. Since 1.70.35 `OPEN INPUT`
    /// on the redb engine takes a read-only handle whose lock is **shared**, so
    /// any number of readers may hold one container — what a reader still
    /// cannot do is join a live writer (file status 93). The ruling stands on
    /// the writer case, which is unchanged.
    ///
    /// ⚠️ It admits concurrent *writers* too, with no coordination between
    /// them, so an updating program must open `WITH LOCK` (or `SHARING WITH NO
    /// OTHER`); that is enforced across run units since 1.70.21 and reports
    /// file status 93. The trade is crash safety for concurrency, and it is the
    /// developer's to make per file — see the Indexed File editor.
    ///
    /// Crash safety is not what is traded away. Since 1.91.176 a crash returns
    /// a `STORAGE IS DISK` file on this engine to its last `COMMIT` however big
    /// the uncommitted transaction was (its recovery journal now lasts as long
    /// as the transaction), which is the same answer [`Self::Redb`] gives. What
    /// redb still has is O(1) `OPEN` and a copy-on-write ACID design; what this
    /// engine has is concurrent access.
    #[default]
    Rust,
    /// RM/COBOL-85 indexed files (delegates to the Rust engine for now).
    RmCobol85,
    /// Fujitsu COBOL-85 indexed files (delegates to the Rust engine for now).
    Fujitsu,
    /// Crash-safe redb substrate (`STORAGE IS DISK`): O(1) OPEN, working-set RAM,
    /// ACID COMMIT/ROLLBACK. See [`crate::indexed_redb`].
    ///
    /// Was the default from 1.62.73 until 1.70.24, when the operator reversed
    /// that ruling for concurrency (see [`Self::Rust`]). Still the right choice
    /// per file wherever durability outranks concurrent access: it is the only
    /// engine with real ACID `COMMIT`/`ROLLBACK` that survives power loss, and
    /// its `OPEN` is O(1) where PRCIDXD1's grows with the file.
    ///
    /// It keeps a `seq` table, so duplicate alternates are retrieved in the
    /// order their entries joined the set — which PRCIDXD1 cannot do without a
    /// container format change, since it orders duplicates by RecordId and that
    /// is permanently the original write order.
    Redb,
}

impl IndexedEngine {
    /// Parse an engine name (case-insensitive). Accepts a few common aliases.
    pub fn parse(s: &str) -> Option<Self> {
        match s
            .trim()
            .to_ascii_lowercase()
            .replace(['_', ' '], "-")
            .as_str()
        {
            // `prcidxd1` is how the IDE's project setting names this engine
            // (by its container), so the setting must parse wherever it lands:
            // `rcrun run-form --indexed-engine` and the compiled binary.
            "rust" | "rstcobol" | "rustcobol" | "native" | "prcidxd1" | "prcidx1" => Some(Self::Rust),
            // `default` names whatever the default currently is, so it moved
            // with it rather than staying pinned to the PRCIDXD1 engine.
            "default" => Some(Self::default()),
            "rm" | "rm-cobol" | "rm-cobol85" | "rmcobol" | "rmcobol85" => Some(Self::RmCobol85),
            "fujitsu" | "fujitsu-cobol" | "fujitsu-cobol85" | "fj" => Some(Self::Fujitsu),
            "redb" | "crash-safe" | "acid" => Some(Self::Redb),
            _ => None,
        }
    }

    /// Canonical lower-case name.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::RmCobol85 => "rm-cobol85",
            Self::Fujitsu => "fujitsu",
            Self::Redb => "redb",
        }
    }
}

/// Relational operator for `START`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum StartOp {
    Eq,
    Gt,
    Ge,
    Lt,
    Le,
}

impl StartOp {
    /// Which record of a duplicate set a START finds: looking for a greater key
    /// it comes to the first one, looking for a lesser key to the last one.
    pub(crate) fn dir(self) -> ReadDir {
        match self {
            StartOp::Lt | StartOp::Le => ReadDir::Previous,
            StartOp::Eq | StartOp::Gt | StartOp::Ge => ReadDir::Next,
        }
    }
}

// ── Self-describing schema metadata ─────────────────────────────────────────
//
// These types describe an indexed file richly enough that a future Fujitsu
// importer can reconstruct it faithfully. They mirror the metadata Fujitsu's
// File Access Subroutines expose via `cobfa_indexinfo()` — record format,
// record length, key count/total length, the primary key, and alternate keys
// (each as one or more byte-ranged parts, with encoding, ordering and a
// duplicates flag). They are persisted in the `PRCIDX1` container and surfaced
// by [`IndexedFile::inspect`] / [`IndexedFile::inspect_path`].
//
// Semantic model only — NOT a binary-compatible Fujitsu `cobidx`/`cobi64` file.

/// Fixed- or variable-length record format. The Rust engine currently writes
/// fixed-length records; `Variable` is representable so a converter can record
/// a Fujitsu variable-length file's bounds.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RecordFormat {
    Fixed { length: u32 },
    Variable { min_length: u32, max_length: u32 },
}

impl RecordFormat {
    /// The maximum payload length this format admits.
    pub fn max_len(&self) -> u32 {
        match self {
            RecordFormat::Fixed { length } => *length,
            RecordFormat::Variable { max_length, .. } => *max_length,
        }
    }
}

/// How a key part's bytes are interpreted for ordering. Byte offsets/lengths are
/// always byte-based (never character counts), matching Fujitsu's Unicode-mode
/// rule. The engine orders bytewise today; richer collations are future work,
/// but the encoding is preserved so a converter round-trips it losslessly.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyEncoding {
    Bytes,
    DisplayAscii,
    DisplayUtf8,
    Ucs2Le,
    Ucs2Be,
    Utf32Le,
    Utf32Be,
    PackedDecimal,
    BinaryBigEndian,
    BinaryLittleEndian,
}

impl KeyEncoding {
    #[cfg(test)] // only the legacy PRCIDX1 test encoder writes it
    fn to_u8(self) -> u8 {
        match self {
            KeyEncoding::Bytes => 0,
            KeyEncoding::DisplayAscii => 1,
            KeyEncoding::DisplayUtf8 => 2,
            KeyEncoding::Ucs2Le => 3,
            KeyEncoding::Ucs2Be => 4,
            KeyEncoding::Utf32Le => 5,
            KeyEncoding::Utf32Be => 6,
            KeyEncoding::PackedDecimal => 7,
            KeyEncoding::BinaryBigEndian => 8,
            KeyEncoding::BinaryLittleEndian => 9,
        }
    }
    fn from_u8(b: u8) -> KeyEncoding {
        match b {
            1 => KeyEncoding::DisplayAscii,
            2 => KeyEncoding::DisplayUtf8,
            3 => KeyEncoding::Ucs2Le,
            4 => KeyEncoding::Ucs2Be,
            5 => KeyEncoding::Utf32Le,
            6 => KeyEncoding::Utf32Be,
            7 => KeyEncoding::PackedDecimal,
            8 => KeyEncoding::BinaryBigEndian,
            9 => KeyEncoding::BinaryLittleEndian,
            _ => KeyEncoding::Bytes,
        }
    }
}

/// Ascending or descending key ordering.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyOrdering {
    Ascending,
    Descending,
}

/// One contiguous byte range of a (possibly composite) key.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeyPart {
    pub offset: u32,
    pub length: u32,
    pub encoding: KeyEncoding,
}

/// A key: number 1 is the primary key; 2.. are alternates in declaration order.
/// `parts` is concatenated in order to form the full key value (composite keys).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeyDescriptor {
    pub key_number: u16,
    pub name: Option<String>,
    pub parts: Vec<KeyPart>,
    pub duplicates_allowed: bool,
    pub ordering: KeyOrdering,
}

impl KeyDescriptor {
    /// Total byte length of all parts.
    pub fn total_length(&self) -> u32 {
        self.parts.iter().map(|p| p.length).sum()
    }
}

/// The full key list of an indexed file (primary + ordered alternates).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct KeyList {
    pub primary: KeyDescriptor,
    pub alternates: Vec<KeyDescriptor>,
}

/// Discoverable description of an indexed file — the `cobfa_indexinfo()` analog.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct IndexedFileInfo {
    pub record_format: RecordFormat,
    pub key_count: u16,
    pub total_key_length: u32,
    pub primary: KeyDescriptor,
    pub alternates: Vec<KeyDescriptor>,
    /// The `FD` that describes the file's records, as the COBOL text of the
    /// paragraph and its record descriptions (`cobolt_ast::fd_text`): every
    /// field's name, PICTURE and USAGE, REDEFINES, OCCURS and condition names.
    /// `Some` for a file written by container version 4 or later whose program
    /// declared one; `None` for an older file, or one whose writer gave none.
    ///
    /// Not part of the schema a program is held to on `OPEN`: the keys and the
    /// record length decide status 39, and the definition only describes.
    pub definition: Option<String>,
}

/// A key: a `[offset, offset+len)` slice of the record — or, for a SPLIT key,
/// several slices joined in order — optionally allowing duplicate values
/// (alternate keys only). The engine's runtime key type; the richer
/// [`KeyDescriptor`] is the persisted / discoverable form.
#[derive(Clone, Debug)]
pub struct KeySpec {
    /// Where the key starts: its first part's offset.
    pub offset: usize,
    /// The key's TOTAL length — every part's, for a split key. Every engine
    /// pads and bounds keys by it.
    pub len: usize,
    pub duplicates: bool,
    /// A split key's parts, `(offset, len)` each, in key order (Fujitsu's
    /// `KEY IS a, b, c`, Micro Focus's `KEY IS name = a b c`). Empty for an
    /// ordinary contiguous key.
    pub parts: Vec<(usize, usize)>,
}

impl KeySpec {
    /// A split key over `parts`, in order.
    pub fn split(parts: Vec<(usize, usize)>, duplicates: bool) -> KeySpec {
        KeySpec {
            offset: parts.first().map_or(0, |p| p.0),
            len: parts.iter().map(|p| p.1).sum(),
            duplicates,
            parts,
        }
    }

    /// The `(offset, len)` ranges the key is made of, in order.
    pub fn ranges(&self) -> Vec<(usize, usize)> {
        if self.parts.is_empty() {
            vec![(self.offset, self.len)]
        } else {
            self.parts.clone()
        }
    }

    /// The key's value in a record image: its part (or parts, joined), each
    /// padded with spaces where the image is short. Every engine extracts
    /// keys through this.
    pub fn key_of(&self, rec: &[u8]) -> Bytes {
        let mut k = Vec::with_capacity(self.len);
        for (offset, len) in self.ranges() {
            let start = offset.min(rec.len());
            let end = (offset + len).min(rec.len()).max(start);
            k.extend_from_slice(&rec[start..end]);
            k.resize(k.len() + (len - (end - start)), b' ');
        }
        k
    }

    fn extract(&self, rec: &[u8]) -> Bytes {
        self.key_of(rec)
    }
}

#[derive(Clone)]
enum Journal {
    Insert(Bytes), // primary key inserted
    // primary key, previous record bytes, its alternate join sequences
    Update(Bytes, Bytes, Vec<u64>),
    Delete(Bytes, Bytes, Vec<u64>),
}

/// A record's place in the order of one key of reference.
///
/// It says where the entry is, not only which record it belongs to, so the
/// next one is found by one lookup in the ordered map, and is still found when
/// the entry itself has gone (a `DELETE`, or a `REWRITE` of the alternate).
#[derive(Clone)]
struct Place {
    /// The key of reference the place is in: 0 = primary, 1..=N = alternates[idx-1].
    kor: usize,
    /// The alternate value and the join sequence in its duplicate set; empty
    /// and 0 for the primary key.
    value: Bytes,
    seq: u64,
    pkey: Bytes,
    /// `false` when a START found the record: the next sequential READ, in
    /// either direction, delivers it and does not step past it.
    read: bool,
}

impl Place {
    /// Where the range a sequential READ looks in begins.
    fn edge<T>(&self, at: T) -> Bound<T> {
        if self.read { Excluded(at) } else { Included(at) }
    }
}

/// One indexed file.
pub struct IndexedFile {
    path: PathBuf,
    record_len: usize,
    primary: KeySpec,
    alternates: Vec<KeySpec>,

    /// Primary key → record bytes (ordered for sequential access).
    records: BTreeMap<Bytes, Bytes>,
    /// Per alternate key: alt-key value → join sequence → primary key.
    ///
    /// COBOL-85 returns records sharing an alternate value in the order they
    /// were written, so a duplicate set is ordered by when each entry JOINED
    /// it — a WRITE, or a REWRITE that moved the record into it — not by
    /// primary key. Same rule as the DISK engine's join sequence.
    alt_index: Vec<BTreeMap<Bytes, BTreeMap<u64, Bytes>>>,
    /// Next join sequence, shared by every alternate.
    next_seq: u64,

    open: Option<OpenMode>,
    /// Key of reference: 0 = primary, 1..=N = alternates[idx-1].
    kor: usize,
    /// Current sequential position, if positioned.
    cursor: Option<Place>,
    /// Last successfully read record's primary key (for REWRITE/DELETE).
    current: Option<Bytes>,
    locks: HashMap<Bytes, LockMode>,
    journal: Vec<Journal>,

    // ── Self-describing schema metadata (persisted in PRCIDX1) ──────────────
    /// Optional key-field names for the schema (`[primary, alt1, …]`); purely
    /// descriptive, surfaced via `inspect`. The engine never keys off names.
    key_names: Vec<Option<String>>,
    /// When `true`, OPEN validates the stored schema against the declared keys
    /// and returns FILE STATUS 39 on mismatch.
    strict_metadata: bool,
    /// `WITH COMPRESSION`: compress each record in the persisted container.
    compressing: bool,
    /// `WITH PERSISTENCE`: when `true`, `CLOSE` writes the in-RAM file to its
    /// disk container. `COMMIT` never persists (it is an in-RAM transaction
    /// boundary). When `false` (default) the file is ephemeral: nothing is
    /// written back, though `OPEN OUTPUT` always (re)creates the disk file.
    persist: bool,
    /// Creation timestamp (ms) a legacy `PRCIDX1` file recorded. Read on
    /// load; only the test encoder of that format writes it any more.
    #[cfg_attr(not(test), allow(dead_code))]
    created_ms: u64,
    /// The FD text the program declares for the records (container version 4).
    definition: Option<String>,
    /// The definition the existing container carried when it was opened. A
    /// save keeps it: the container is rewritten whole, and a program that
    /// declares the records differently should not overwrite the description
    /// another program gave the same bytes.
    stored_definition: Option<String>,
}

impl IndexedFile {
    pub fn new(
        path: impl AsRef<Path>,
        record_len: usize,
        primary: KeySpec,
        alternates: Vec<KeySpec>,
    ) -> Self {
        let n_alt = alternates.len();
        IndexedFile {
            path: path.as_ref().to_path_buf(),
            record_len,
            primary,
            alternates,
            records: BTreeMap::new(),
            alt_index: vec![BTreeMap::new(); n_alt],
            next_seq: 0,
            open: None,
            kor: 0,
            cursor: None,
            current: None,
            locks: HashMap::new(),
            journal: Vec::new(),
            key_names: Vec::new(),
            strict_metadata: true,
            compressing: false,
            persist: false,
            created_ms: 0,
            definition: None,
            stored_definition: None,
        }
    }

    /// Every record, in primary-key order.
    pub(crate) fn records_in_key_order(&self) -> Vec<Bytes> {
        self.records.values().cloned().collect()
    }

    /// Attach descriptive key-field names (`[primary, alt1, alt2, …]`) for the
    /// persisted schema / `inspect`. Optional and never affects keying.
    pub fn set_key_names(&mut self, names: Vec<Option<String>>) {
        self.key_names = names;
    }

    /// Enable/disable strict schema validation on OPEN (default: enabled).
    pub fn set_strict_metadata(&mut self, strict: bool) {
        self.strict_metadata = strict;
    }

    /// Enable/disable `WITH COMPRESSION` for the persisted container.
    pub fn set_compressing(&mut self, on: bool) {
        self.compressing = on;
    }

    /// Enable `WITH PERSISTENCE`: `CLOSE` writes the file to its disk container.
    /// Default off — the MEMORY file is ephemeral.
    pub fn set_persist(&mut self, on: bool) {
        self.persist = on;
    }

    fn key_name(&self, idx: usize) -> Option<String> {
        self.key_names.get(idx).cloned().flatten()
    }

    /// Build a [`KeyDescriptor`] from a runtime [`KeySpec`] — one part per
    /// range, so a split key keeps all of them.
    fn descriptor(&self, key_number: u16, spec: &KeySpec, name_idx: usize) -> KeyDescriptor {
        KeyDescriptor {
            key_number,
            name: self.key_name(name_idx),
            // One part per range: a split key persists every field it joins.
            parts: spec
                .ranges()
                .into_iter()
                .map(|(offset, len)| KeyPart { offset: offset as u32, length: len as u32, encoding: KeyEncoding::Bytes })
                .collect(),
            duplicates_allowed: spec.duplicates,
            ordering: KeyOrdering::Ascending,
        }
    }

    /// The file's discoverable description (record format + full key list).
    pub fn inspect(&self) -> IndexedFileInfo {
        let primary = self.descriptor(1, &self.primary, 0);
        let alternates: Vec<KeyDescriptor> = self
            .alternates
            .iter()
            .enumerate()
            .map(|(i, ks)| self.descriptor((i + 2) as u16, ks, i + 1))
            .collect();
        let total_key_length =
            primary.total_length() + alternates.iter().map(|d| d.total_length()).sum::<u32>();
        IndexedFileInfo {
            record_format: RecordFormat::Fixed {
                length: self.record_len as u32,
            },
            key_count: 1 + alternates.len() as u16,
            total_key_length,
            primary,
            alternates,
            definition: self.definition.clone(),
        }
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// The FD text of the records — see [`IndexedFileInfo::definition`]. Written
    /// into the container each time this engine saves it.
    pub fn set_definition(&mut self, text: Option<String>) {
        self.definition = text.filter(|t| !t.trim().is_empty());
    }

    /// Set the key of reference for subsequent sequential access (0 = primary).
    pub fn set_key_of_reference(&mut self, kor: usize) {
        self.kor = kor.min(self.alternates.len());
    }

    /// Reset sequential-read position to before the first record.
    pub fn reset_cursor(&mut self) {
        self.cursor = None;
    }

    // ── OPEN / CLOSE ────────────────────────────────────────────────────────

    pub fn open(&mut self, mode: OpenMode) -> &'static str {
        if self.open.is_some() {
            return status::LOGIC_ERROR;
        }
        // `STORAGE IS MEMORY` without `WITH PERSISTENCE` is a read-only copy
        // held for fast queries (operator, 2026-10-01): it opens `INPUT` only.
        // Writing to it used to be allowed and silently thrown away at CLOSE,
        // and `OPEN OUTPUT` emptied the file on disk on the way in. Data that
        // looks saved and is not is the danger; refuse instead.
        if !self.persist && mode != OpenMode::Input {
            return status::OPEN_MODE_NOT_ALLOWED;
        }
        match mode {
            OpenMode::Output => {
                self.records.clear();
                self.rebuild_alt_index();
                self.stored_definition = None;
                // OPEN OUTPUT always (re)creates the on-disk container, even for
                // an ephemeral (non-persistent) MEMORY file — so the file exists
                // on disk regardless of the WITH PERSISTENCE setting.
                let _ = self.save();
            }
            OpenMode::Input | OpenMode::Io | OpenMode::Extend => {
                if crate::indexed_disk::is_disk_container(&self.path) {
                    // A `STORAGE IS DISK` file. It used to be taken for an
                    // unknown container and loaded EMPTY — and `WITH
                    // PERSISTENCE` then saved that empty image over it at
                    // `CLOSE`, destroying every record (operator, 2026-09-24).
                    match crate::indexed_disk::read_disk_container(
                        &self.path,
                        self.record_len,
                        &self.primary,
                        &self.alternates,
                        self.strict_metadata,
                    ) {
                        Ok(records) => {
                            self.records.clear();
                            self.stored_definition = crate::indexed_disk::DiskIndexedFile::inspect_path(&self.path)
                                .ok()
                                .flatten()
                                .and_then(|info| info.definition);
                            for rec in records {
                                let pkey = self.primary.extract(&rec);
                                self.records.insert(pkey, rec);
                            }
                            match crate::indexed_disk::read_disk_container_join_order(
                                &self.path,
                                self.record_len,
                                &self.primary,
                                &self.alternates,
                            ) {
                                Ok(order) => self.rebuild_alt_index_in_join_order(&order),
                                Err(st) => return st,
                            }
                        }
                        Err(st) => return st,
                    }
                } else if self.path.exists() {
                    match self.load() {
                        Ok(stored) => {
                            // Strict mode: the declared SELECT/FD keys + record
                            // format must match the existing file's schema.
                            if self.strict_metadata {
                                if let Some(s) = stored {
                                    if !self.schema_matches(&s) {
                                        return status::ATTR_MISMATCH; // 39
                                    }
                                }
                            }
                        }
                        Err(_) => return status::IO_ERROR,
                    }
                } else if mode == OpenMode::Input {
                    // Reading a non-existent file → FILE STATUS 35.
                    return status::FILE_NOT_FOUND;
                } else {
                    // I-O / EXTEND create the file if absent.
                    self.records.clear();
                    self.rebuild_alt_index();
                }
            }
        }
        self.open = Some(mode);
        self.kor = 0;
        self.cursor = None;
        self.current = None;
        self.journal.clear();
        status::OK
    }

    pub fn close(&mut self) -> &'static str {
        if self.open.is_none() {
            return status::LOGIC_ERROR;
        }
        let writable = matches!(
            self.open,
            Some(OpenMode::Output | OpenMode::Io | OpenMode::Extend)
        );
        self.open = None;
        self.locks.clear();
        self.journal.clear();
        self.cursor = None;
        self.current = None;
        // Persist on CLOSE only when WITH PERSISTENCE was declared. A plain
        // MEMORY file is ephemeral: its in-RAM contents are discarded here
        // (the disk container, if any, keeps whatever OPEN OUTPUT created).
        if writable && self.persist && self.save().is_err() {
            return status::IO_ERROR;
        }
        status::OK
    }

    // ── WRITE ───────────────────────────────────────────────────────────────

    pub fn write(&mut self, rec: &[u8]) -> &'static str {
        match self.open {
            Some(OpenMode::Output | OpenMode::Io | OpenMode::Extend) => {}
            Some(OpenMode::Input) => return status::NOT_OPEN_OUTPUT,
            None => return status::NOT_OPEN_OUTPUT,
        }
        let rec = self.fit(rec);
        let pkey = self.primary.extract(&rec);
        if self.records.contains_key(&pkey) {
            return status::DUP_KEY;
        }
        // A WITHOUT-DUPLICATES alternate must not already hold this value;
        // WITH-DUPLICATES alternates accept it (a duplicate is a normal,
        // fully successful write — status 00, not the informational 02).
        for (i, ks) in self.alternates.iter().enumerate() {
            if ks.duplicates {
                continue;
            }
            let ak = ks.extract(&rec);
            if let Some(set) = self.alt_index[i].get(&ak) {
                if !set.is_empty() {
                    return status::DUP_KEY;
                }
            }
        }
        self.records.insert(pkey.clone(), rec.clone());
        self.index_insert(&pkey, &rec);
        self.journal.push(Journal::Insert(pkey));
        status::OK
    }

    // ── READ (random by key of reference) ───────────────────────────────────

    /// Random read: find the record whose key-of-reference value equals `key`.
    /// Establishes the current record (and, under I-O, an exclusive lock).
    pub fn read_key(&mut self, key: &[u8]) -> (Option<Bytes>, &'static str) {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return (None, status::NOT_OPEN_INPUT);
        }
        let place = match self.locate(key) {
            Some(p) => p,
            None => return (None, status::NOT_FOUND),
        };
        let pkey = place.pkey.clone();
        let rec = self.records.get(&pkey).cloned();
        match rec {
            Some(r) => {
                self.cursor = Some(place);
                self.current = Some(pkey.clone());
                if self.open == Some(OpenMode::Io) {
                    self.locks.insert(pkey, LockMode::Exclusive);
                }
                (Some(r), status::OK)
            }
            None => (None, status::NOT_FOUND),
        }
    }

    // ── READ NEXT / PREVIOUS (sequential / dynamic) ─────────────────────────

    pub fn read_seq(&mut self, dir: ReadDir) -> (Option<Bytes>, &'static str) {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return (None, status::NOT_OPEN_INPUT);
        }
        // The position may be in the order of another key of reference: a keyed
        // READ that finds nothing changes the key and not the position.
        let from = match &self.cursor {
            Some(c) if c.kor != self.kor => match self.place_of(&c.pkey) {
                Some(p) => Some(Place { read: c.read, ..p }),
                None => return (None, status::NO_NEXT),
            },
            c => c.clone(),
        };
        match self.step(from.as_ref(), dir) {
            Some(place) => {
                let p = place.pkey.clone();
                let rec = self.records.get(&p).cloned();
                self.cursor = Some(place);
                self.current = Some(p.clone());
                if self.open == Some(OpenMode::Io) {
                    self.locks.insert(p, LockMode::Exclusive);
                }
                (rec, status::OK)
            }
            None => (None, status::EOF),
        }
    }

    // ── START (positioning) ─────────────────────────────────────────────────

    pub fn start(&mut self, op: StartOp, key: &[u8]) -> &'static str {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return status::NOT_OPEN_INPUT;
        }
        let key = key.to_vec();
        match self.find_start(op, &key) {
            Some(place) => {
                self.cursor = Some(Place { read: false, ..place });
                self.current = None;
                status::OK
            }
            None => status::NOT_FOUND,
        }
    }

    // ── REWRITE / DELETE ────────────────────────────────────────────────────

    pub fn rewrite(&mut self, rec: &[u8], random_key: Option<&[u8]>) -> &'static str {
        if self.open != Some(OpenMode::Io) {
            return status::NOT_OPEN_IO;
        }
        let rec = self.fit(rec);
        let pkey = self.primary.extract(&rec);
        // Sequential access requires the record be the current (read) one;
        // random access (random_key given) addresses by primary key directly.
        let target = match random_key {
            Some(_) => pkey.clone(),
            None => match &self.current {
                Some(c) => c.clone(),
                None => return status::NO_NEXT,
            },
        };
        // In the sequential access mode a REWRITE replaces the record the last
        // READ delivered, so its key must still be that record's key. A changed
        // key is the INVALID KEY condition with status **21**, not a logic
        // error — IX119A rewrites with a different key and expects 21 or 22.
        // Under RANDOM or DYNAMIC access the record is addressed by the key it
        // carries, so `target` is that key and this never fires.
        if target != pkey {
            return status::SEQUENCE_ERROR;
        }
        let old = match self.records.get(&pkey) {
            Some(r) => r.clone(),
            None => return status::NOT_FOUND,
        };
        // No-duplicate alternate uniqueness must still hold (excluding self).
        for (i, ks) in self.alternates.iter().enumerate() {
            if ks.duplicates {
                continue;
            }
            let ak = ks.extract(&rec);
            if let Some(set) = self.alt_index[i].get(&ak) {
                if set.values().any(|p| *p != pkey) {
                    return status::DUP_KEY;
                }
            }
        }
        // An entry whose alternate value is unchanged keeps its place in its
        // duplicate set; one the REWRITE moves joins its new set at the end.
        let old_seqs = self.index_remove(&pkey, &old);
        let mut seqs = old_seqs.clone();
        for i in 0..self.alternates.len() {
            let ks = &self.alternates[i];
            if ks.extract(&old) != ks.extract(&rec) {
                seqs[i] = self.alloc_seq();
            }
        }
        self.records.insert(pkey.clone(), rec.clone());
        self.index_insert_at(&pkey, &rec, &seqs);
        self.locks.remove(&pkey);
        self.journal.push(Journal::Update(pkey, old, old_seqs));
        status::OK
    }

    pub fn delete(&mut self, random_key: Option<&[u8]>) -> &'static str {
        if self.open != Some(OpenMode::Io) {
            return status::NOT_OPEN_IO;
        }
        let pkey = match random_key {
            // The RECORD KEY's value, whatever the key of reference is.
            Some(k) => pad(k, self.primary.len),
            None => match &self.current {
                Some(c) => c.clone(),
                None => return status::NO_NEXT,
            },
        };
        let old = match self.records.remove(&pkey) {
            Some(r) => r,
            None => return status::NOT_FOUND,
        };
        let seqs = self.index_remove(&pkey, &old);
        self.locks.remove(&pkey);
        if self.current.as_ref() == Some(&pkey) {
            self.current = None;
        }
        self.journal.push(Journal::Delete(pkey, old, seqs));
        status::OK
    }

    // ── COMMIT / ROLLBACK ───────────────────────────────────────────────────

    /// Make all changes since the last COMMIT/ROLLBACK permanent and release
    /// transaction-scoped locks.
    pub fn commit(&mut self) {
        // The in-RAM engine treats COMMIT as a pure transaction boundary: it
        // confirms pending changes (clears the undo journal) and releases
        // locks, but never touches disk — writing on every COMMIT would defeat
        // the whole point of an in-memory file. Durability, when requested via
        // WITH PERSISTENCE, happens on CLOSE.
        self.journal.clear();
        self.locks.clear();
    }

    /// Undo all changes since the last COMMIT/ROLLBACK and release locks.
    pub fn rollback(&mut self) {
        while let Some(entry) = self.journal.pop() {
            match entry {
                Journal::Insert(pkey) => {
                    if let Some(old) = self.records.remove(&pkey) {
                        self.index_remove(&pkey, &old);
                    }
                }
                // Restored where it was in each duplicate set, not at the end.
                Journal::Update(pkey, old, seqs) => {
                    if let Some(cur) = self.records.get(&pkey).cloned() {
                        self.index_remove(&pkey, &cur);
                    }
                    self.records.insert(pkey.clone(), old.clone());
                    self.index_insert_at(&pkey, &old, &seqs);
                }
                Journal::Delete(pkey, old, seqs) => {
                    self.records.insert(pkey.clone(), old.clone());
                    self.index_insert_at(&pkey, &old, &seqs);
                }
            }
        }
        self.locks.clear();
        self.cursor = None;
        self.current = None;
    }

    // ── Internals ───────────────────────────────────────────────────────────

    fn fit(&self, rec: &[u8]) -> Bytes {
        let mut r = rec.to_vec();
        r.resize(self.record_len, b' ');
        r
    }

    /// The first record holding a key-of-reference value.
    fn locate(&self, key: &[u8]) -> Option<Place> {
        if self.kor == 0 {
            let pkey = pad(key, self.primary.len);
            self.records.contains_key(&pkey).then(|| Place { kor: 0, value: Bytes::new(), seq: 0, pkey, read: true })
        } else {
            let value = pad(key, self.alternates[self.kor - 1].len);
            self.enter_value(value, ReadDir::Next)
        }
    }

    /// The first record of an alternate value's duplicate set, coming into it in
    /// `dir`.
    fn enter_value(&self, value: Bytes, dir: ReadDir) -> Option<Place> {
        let set = self.alt_index[self.kor - 1].get(&value)?;
        let (seq, pkey) = match dir {
            ReadDir::Next => set.first_key_value(),
            ReadDir::Previous => set.last_key_value(),
        }?;
        Some(Place { kor: self.kor, seq: *seq, pkey: pkey.clone(), value, read: true })
    }

    /// Where a record is in the current key-of-reference ordering.
    fn place_of(&self, pkey: &Bytes) -> Option<Place> {
        if self.kor == 0 {
            return Some(Place { kor: 0, value: Bytes::new(), seq: 0, pkey: pkey.clone(), read: true });
        }
        let value = self.alternates[self.kor - 1].extract(self.records.get(pkey)?);
        let (seq, _) = self.alt_index[self.kor - 1].get(&value)?.iter().find(|(_, p)| *p == pkey)?;
        Some(Place { kor: self.kor, seq: *seq, pkey: pkey.clone(), value, read: true })
    }

    /// The record after (or before) a place in the current key-of-reference
    /// ordering; with no place, the first (or the last) one.
    fn step(&self, from: Option<&Place>, dir: ReadDir) -> Option<Place> {
        if self.kor == 0 {
            let entry = match (from, dir) {
                (None, ReadDir::Next) => self.records.first_key_value(),
                (None, ReadDir::Previous) => self.records.last_key_value(),
                (Some(p), ReadDir::Next) => self.records.range::<Bytes, _>((p.edge(&p.pkey), Unbounded)).next(),
                (Some(p), ReadDir::Previous) => self.records.range::<Bytes, _>((Unbounded, p.edge(&p.pkey))).next_back(),
            };
            return entry.map(|(k, _)| Place { kor: 0, value: Bytes::new(), seq: 0, pkey: k.clone(), read: true });
        }
        let map = &self.alt_index[self.kor - 1];
        let place = |value: &Bytes, (seq, pkey): (&u64, &Bytes)| Place {
            kor: self.kor,
            value: value.clone(),
            seq: *seq,
            pkey: pkey.clone(),
            read: true,
        };
        // The next one that shares the alternate value…
        if let Some(p) = from {
            let same = map.get(&p.value).and_then(|set| match dir {
                ReadDir::Next => set.range((p.edge(p.seq), Unbounded)).next(),
                ReadDir::Previous => set.range((Unbounded, p.edge(p.seq))).next_back(),
            });
            if let Some(entry) = same {
                return Some(place(&p.value, entry));
            }
        }
        // …or the near end of the adjacent value's set.
        let (value, set) = match (from, dir) {
            (None, ReadDir::Next) => map.first_key_value(),
            (None, ReadDir::Previous) => map.last_key_value(),
            (Some(p), ReadDir::Next) => map.range::<Bytes, _>((Excluded(&p.value), Unbounded)).next(),
            (Some(p), ReadDir::Previous) => map.range::<Bytes, _>((Unbounded, Excluded(&p.value))).next_back(),
        }?;
        let entry = match dir {
            ReadDir::Next => set.first_key_value(),
            ReadDir::Previous => set.last_key_value(),
        }?;
        Some(place(value, entry))
    }

    #[doc(hidden)]
    pub fn debug_keys(&self) -> Vec<String> {
        self.records
            .keys()
            .map(|k| String::from_utf8_lossy(k).to_string())
            .collect()
    }

    fn find_start(&self, op: StartOp, key: &[u8]) -> Option<Place> {
        let ks_len = if self.kor == 0 {
            self.primary.len
        } else {
            self.alternates[self.kor - 1].len
        };
        let (lo, hi, n) = generic_key_bounds(key, ks_len);
        if self.kor == 0 {
            let pkey = select_by_prefix(&self.records, op, &lo, &hi, n)?;
            Some(Place { kor: 0, value: Bytes::new(), seq: 0, pkey: pkey.clone(), read: true })
        } else {
            let value = select_by_prefix(&self.alt_index[self.kor - 1], op, &lo, &hi, n)?;
            self.enter_value(value.clone(), op.dir())
        }
    }

    fn alloc_seq(&mut self) -> u64 {
        let s = self.next_seq;
        self.next_seq += 1;
        s
    }

    /// Index a record whose entries are joining their duplicate sets now.
    fn index_insert(&mut self, pkey: &[u8], rec: &[u8]) {
        let seqs: Vec<u64> = (0..self.alternates.len())
            .map(|_| self.alloc_seq())
            .collect();
        self.index_insert_at(pkey, rec, &seqs);
    }

    /// Index a record with the join sequence each alternate entry keeps.
    fn index_insert_at(&mut self, pkey: &[u8], rec: &[u8], seqs: &[u64]) {
        for (i, ks) in self.alternates.iter().enumerate() {
            let ak = ks.extract(rec);
            self.alt_index[i]
                .entry(ak)
                .or_default()
                .insert(seqs[i], pkey.to_vec());
        }
    }

    /// Unindex a record; returns the join sequence each entry had.
    fn index_remove(&mut self, pkey: &[u8], rec: &[u8]) -> Vec<u64> {
        let mut seqs = Vec::with_capacity(self.alternates.len());
        for (i, ks) in self.alternates.iter().enumerate() {
            let ak = ks.extract(rec);
            let mut seq = 0;
            if let Some(set) = self.alt_index[i].get_mut(&ak) {
                if let Some(s) = set
                    .iter()
                    .find(|(_, p)| p.as_slice() == pkey)
                    .map(|(s, _)| *s)
                {
                    set.remove(&s);
                    seq = s;
                }
                if set.is_empty() {
                    self.alt_index[i].remove(&ak);
                }
            }
            seqs.push(seq);
        }
        seqs
    }

    /// Every record's join sequence per alternate, in primary-key order —
    /// aligned with [`Self::records_in_key_order`], for the save.
    fn join_seqs_in_key_order(&self) -> Vec<Vec<u64>> {
        let by_pkey: Vec<HashMap<&Bytes, u64>> = self
            .alt_index
            .iter()
            .map(|m| {
                m.values()
                    .flat_map(|set| set.iter().map(|(s, p)| (p, *s)))
                    .collect()
            })
            .collect();
        self.records
            .keys()
            .map(|p| {
                by_pkey
                    .iter()
                    .map(|m| m.get(p).copied().unwrap_or(0))
                    .collect()
            })
            .collect()
    }

    /// Rebuild the alternate indexes from a container that recorded, per
    /// duplicates alternate, its primary keys in join order (see
    /// [`crate::indexed_disk::read_disk_container_join_order`]).
    fn rebuild_alt_index_in_join_order(&mut self, order: &[Vec<Bytes>]) {
        self.rebuild_alt_index();
        for (i, keys) in order.iter().enumerate() {
            if keys.is_empty() {
                continue;
            }
            let mut m: BTreeMap<Bytes, BTreeMap<u64, Bytes>> = BTreeMap::new();
            for (n, pkey) in keys.iter().enumerate() {
                if let Some(rec) = self.records.get(pkey) {
                    m.entry(self.alternates[i].extract(rec))
                        .or_default()
                        .insert(n as u64, pkey.clone());
                }
            }
            self.alt_index[i] = m;
        }
        self.next_seq = self.next_seq.max(self.records.len() as u64);
    }

    fn rebuild_alt_index(&mut self) {
        for m in &mut self.alt_index {
            m.clear();
        }
        self.next_seq = 0;
        let snapshot: Vec<(Bytes, Bytes)> = self
            .records
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        for (pkey, rec) in snapshot {
            self.index_insert(&pkey, &rec);
        }
    }

    // ── Persistence (PowerRustCOBOL's own ISAM container) ───────────────────
    //
    // The current container is the self-describing `PRCIDX1` format: an 8-byte
    // magic, a header (version, record format + lengths, key count, created/
    // updated timestamps), the full key schema (primary + alternates, each with
    // composite byte-ranged parts, encoding, ordering and a duplicates flag),
    // then the records, then a CRC-32 trailer over everything preceding it.
    //
    // The legacy `PRCISAM1` container (magic + record_len + records, no schema)
    // is still read for backward compatibility.

    /// True if the declared keys + record format match the stored schema
    /// (names are descriptive only and intentionally ignored).
    fn schema_matches(&self, stored: &IndexedFileInfo) -> bool {
        fn key_eq(a: &KeyDescriptor, b: &KeyDescriptor) -> bool {
            a.duplicates_allowed == b.duplicates_allowed
                && a.ordering == b.ordering
                && a.parts.len() == b.parts.len()
                && a.parts.iter().zip(&b.parts).all(|(x, y)| {
                    x.offset == y.offset && x.length == y.length && x.encoding == y.encoding
                })
        }
        let decl = self.inspect();
        decl.record_format == stored.record_format
            && decl.key_count == stored.key_count
            && key_eq(&decl.primary, &stored.primary)
            && decl.alternates.len() == stored.alternates.len()
            && decl
                .alternates
                .iter()
                .zip(&stored.alternates)
                .all(|(a, b)| key_eq(a, b))
    }

    /// Load the container. Returns the stored schema when the file is a
    /// self-describing `PRCIDX1` (so OPEN can validate it); `None` for the
    /// legacy / unknown containers.
    fn load(&mut self) -> std::io::Result<Option<IndexedFileInfo>> {
        let data = std::fs::read(&self.path)?;
        self.records.clear();
        if data.len() >= 8 && &data[0..8] == b"PRCIDX1\0" {
            let info = self.load_prcidx(&data)?;
            self.rebuild_alt_index();
            return Ok(Some(info));
        }
        if data.len() >= 12 && &data[0..8] == b"PRCISAM1" {
            self.load_legacy(&data);
            self.rebuild_alt_index();
            return Ok(None);
        }
        // An empty file holds no records. Anything else is a container this
        // engine cannot read, and taking it for an empty file is how a
        // `PRCIDXD1` file was destroyed: `WITH PERSISTENCE` saved the "empty"
        // image over it. Refuse instead (operator, 2026-09-24).
        if data.is_empty() {
            self.rebuild_alt_index();
            return Ok(None);
        }
        Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("{} is not an indexed-file container", self.path.display()),
        ))
    }

    /// Parse the legacy `PRCISAM1` container (records only, no schema).
    fn load_legacy(&mut self, data: &[u8]) {
        let need = |i: usize, n: usize, len: usize| i + n <= len;
        let mut i = 12usize; // skip magic(8) + record_len(4)
        while need(i, 4, data.len()) {
            let rlen =
                u32::from_le_bytes([data[i], data[i + 1], data[i + 2], data[i + 3]]) as usize;
            i += 4;
            if !need(i, rlen, data.len()) {
                break;
            }
            let rec = data[i..i + rlen].to_vec();
            i += rlen;
            let pkey = self.primary.extract(&rec);
            self.records.insert(pkey, rec);
        }
    }

    /// Parse the self-describing `PRCIDX1` container, validating its CRC-32.
    fn load_prcidx(&mut self, data: &[u8]) -> std::io::Result<IndexedFileInfo> {
        if data.len() < 4 {
            return Err(trunc());
        }
        // Validate the CRC-32 trailer first.
        let body = &data[..data.len() - 4];
        let want = u32::from_le_bytes([
            data[data.len() - 4],
            data[data.len() - 3],
            data[data.len() - 2],
            data[data.len() - 1],
        ]);
        if crc32(body) != want {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "prcidx CRC mismatch (corrupt container)",
            ));
        }

        let mut c = Cur { d: body, i: 8 }; // skip magic
        let _version = c.u16()?;
        let flags = c.u16()?;
        self.compressing = flags & 1 != 0;
        let rf = c.u8()?;
        let _reserved = c.u8()?;
        let fixed_length = c.u32()?;
        let min_length = c.u32()?;
        let max_length = c.u32()?;
        let key_count = c.u16()?;
        self.created_ms = c.u64()?;
        let _updated = c.u64()?;

        let record_format = match rf {
            2 => RecordFormat::Variable {
                min_length,
                max_length,
            },
            _ => RecordFormat::Fixed {
                length: fixed_length,
            },
        };

        // Key descriptors: primary (number 1) then alternates in order.
        let mut keys: Vec<KeyDescriptor> = Vec::with_capacity(key_count as usize);
        for _ in 0..key_count {
            let key_number = c.u16()?;
            let duplicates_allowed = c.u8()? != 0;
            let ordering = if c.u8()? == 1 {
                KeyOrdering::Descending
            } else {
                KeyOrdering::Ascending
            };
            let part_count = c.u16()?;
            let name_len = c.u16()? as usize;
            let name_bytes = c.bytes(name_len)?;
            let name = if name_bytes.is_empty() {
                None
            } else {
                Some(String::from_utf8_lossy(name_bytes).into_owned())
            };
            let mut parts = Vec::with_capacity(part_count as usize);
            for _ in 0..part_count {
                let offset = c.u32()?;
                let length = c.u32()?;
                let encoding = KeyEncoding::from_u8(c.u8()?);
                let _reserved = c.u8()?;
                parts.push(KeyPart {
                    offset,
                    length,
                    encoding,
                });
            }
            keys.push(KeyDescriptor {
                key_number,
                name,
                parts,
                duplicates_allowed,
                ordering,
            });
        }

        // Records (decompressed when the container is COMPRESSION-encoded).
        let record_count = c.u64()?;
        for _ in 0..record_count {
            let rlen = c.u32()? as usize;
            let stored = c.bytes(rlen)?;
            let rec = if self.compressing {
                crate::compress::decompress(stored)
            } else {
                stored.to_vec()
            };
            let pkey = self.primary.extract(&rec);
            self.records.insert(pkey, rec);
        }

        let primary = keys.first().cloned().unwrap_or(KeyDescriptor {
            key_number: 1,
            name: None,
            parts: vec![],
            duplicates_allowed: false,
            ordering: KeyOrdering::Ascending,
        });
        let alternates = if keys.len() > 1 {
            keys[1..].to_vec()
        } else {
            Vec::new()
        };
        let total_key_length =
            primary.total_length() + alternates.iter().map(|d| d.total_length()).sum::<u32>();
        Ok(IndexedFileInfo {
            record_format,
            key_count,
            total_key_length,
            primary,
            alternates,
            definition: None,
        })
    }

    /// Persist the records. Always as a `PRCIDXD1` container — the one
    /// at-rest format, whichever way the file is used (operator, 2026-10-01):
    /// `STORAGE IS MEMORY` is a way of working, records held in RAM and
    /// written back here, not a format of its own. A `PRCIDX1` file a MEMORY
    /// program wrote before this is still read, and becomes `PRCIDXD1` the
    /// first time it is saved — so an outside reader (a driver, a report
    /// tool, PowerChat) has a single container to understand.
    fn save(&self) -> std::io::Result<()> {
        crate::indexed_disk::write_disk_container_in_join_order(
            &self.path,
            self.record_len,
            &self.primary,
            &self.alternates,
            &self.key_names,
            self.compressing,
            self.stored_definition.as_deref().or(self.definition.as_deref()),
            &self.records_in_key_order(),
            Some(&self.join_seqs_in_key_order()),
        )
    }

    /// `CLOSE`, leaving the file as a legacy `PRCIDX1` container — for tests
    /// that prove such a file is still read.
    #[cfg(test)]
    pub(crate) fn close_as_legacy_prcidx1(&mut self) -> &'static str {
        let persist = self.persist;
        self.persist = false;
        let st = self.close();
        self.persist = persist;
        self.save_legacy_prcidx1().expect("legacy PRCIDX1 written");
        st
    }

    /// The legacy `PRCIDX1` encoding, kept for tests that must produce a file
    /// written before the formats were unified, to prove it is still read.
    #[cfg(test)]
    pub(crate) fn save_legacy_prcidx1(&self) -> std::io::Result<()> {
        let info = self.inspect();
        let mut out = Vec::new();
        out.extend_from_slice(b"PRCIDX1\0"); // 8-byte magic
        out.extend_from_slice(&1u16.to_le_bytes()); // version
                                                    // flags: bit0 = records are COMPRESSION-encoded.
        let flags: u16 = if self.compressing { 1 } else { 0 };
        out.extend_from_slice(&flags.to_le_bytes());
        let (rf, fixed, minl, maxl) = match info.record_format {
            RecordFormat::Fixed { length } => (1u8, length, length, length),
            RecordFormat::Variable {
                min_length,
                max_length,
            } => (2u8, 0, min_length, max_length),
        };
        out.push(rf);
        out.push(0u8); // reserved
        out.extend_from_slice(&fixed.to_le_bytes());
        out.extend_from_slice(&minl.to_le_bytes());
        out.extend_from_slice(&maxl.to_le_bytes());
        out.extend_from_slice(&info.key_count.to_le_bytes());
        let now = now_ms();
        let created = if self.created_ms != 0 {
            self.created_ms
        } else {
            now
        };
        out.extend_from_slice(&created.to_le_bytes());
        out.extend_from_slice(&now.to_le_bytes());

        let mut keys = vec![info.primary.clone()];
        keys.extend(info.alternates.iter().cloned());
        for k in &keys {
            out.extend_from_slice(&k.key_number.to_le_bytes());
            out.push(k.duplicates_allowed as u8);
            out.push(match k.ordering {
                KeyOrdering::Descending => 1,
                KeyOrdering::Ascending => 0,
            });
            out.extend_from_slice(&(k.parts.len() as u16).to_le_bytes());
            let name = k.name.clone().unwrap_or_default();
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(name.as_bytes());
            for p in &k.parts {
                out.extend_from_slice(&p.offset.to_le_bytes());
                out.extend_from_slice(&p.length.to_le_bytes());
                out.push(p.encoding.to_u8());
                out.push(0u8); // reserved
            }
        }

        out.extend_from_slice(&(self.records.len() as u64).to_le_bytes());
        for rec in self.records.values() {
            let stored = if self.compressing {
                crate::compress::compress(rec)
            } else {
                rec.clone()
            };
            out.extend_from_slice(&(stored.len() as u32).to_le_bytes());
            out.extend_from_slice(&stored);
        }

        let crc = crc32(&out);
        out.extend_from_slice(&crc.to_le_bytes());
        std::fs::write(&self.path, out)
    }

    /// Read just the schema of an indexed file without opening it for I/O — the
    /// `cobfa_indexinfo()` analog for tooling / a future Fujitsu importer.
    /// Returns `None` for legacy/unknown containers (no embedded schema).
    pub fn inspect_path(path: impl AsRef<Path>) -> std::io::Result<Option<IndexedFileInfo>> {
        Self::inspect_bytes(&std::fs::read(path.as_ref())?)
    }

    /// The records of a `PRCIDX1` container already in memory, in primary-key
    /// order — how a registered file fetched from a share is held (spec 075).
    /// The CRC is checked; nothing is written anywhere.
    pub(crate) fn records_from_bytes(
        data: &[u8],
        record_len: usize,
        primary: KeySpec,
    ) -> std::io::Result<Vec<Bytes>> {
        let mut f = IndexedFile::new("", record_len, primary, Vec::new());
        f.load_prcidx(data)?;
        Ok(f.records.into_values().collect())
    }

    /// [`inspect_path`](Self::inspect_path) for a container already in
    /// memory — a file fetched from a share (spec 075). The CRC is checked.
    pub fn inspect_bytes(data: &[u8]) -> std::io::Result<Option<IndexedFileInfo>> {
        if !(data.len() >= 8 && &data[0..8] == b"PRCIDX1\0") {
            return Ok(None);
        }
        // Reuse the parser with a throwaway engine (single dummy key spec).
        let mut probe = IndexedFile::new(
            "",
            0,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 0,
                duplicates: false,
            },
            Vec::new(),
        );
        probe.load_prcidx(data).map(Some)
    }
}

/// Whether a declared schema and a stored one describe the same file: record
/// format, key count, and each key's parts and duplicates. Names, encodings and
/// ordering are descriptive and ignored — the rule the DISK engine applies at
/// `OPEN`, shared so a registered file (spec 075) is checked the same way.
pub(crate) fn schema_equivalent(decl: &IndexedFileInfo, stored: &IndexedFileInfo) -> bool {
    fn key_eq(a: &KeyDescriptor, b: &KeyDescriptor) -> bool {
        a.duplicates_allowed == b.duplicates_allowed
            && a.parts.len() == b.parts.len()
            && a.parts
                .iter()
                .zip(&b.parts)
                .all(|(x, y)| x.offset == y.offset && x.length == y.length)
    }
    decl.record_format == stored.record_format
        && decl.key_count == stored.key_count
        && key_eq(&decl.primary, &stored.primary)
        && decl.alternates.len() == stored.alternates.len()
        && decl
            .alternates
            .iter()
            .zip(&stored.alternates)
            .all(|(a, b)| key_eq(a, b))
}

/// Little-endian byte cursor for parsing the `PRCIDX1` container.
struct Cur<'a> {
    d: &'a [u8],
    i: usize,
}

fn trunc() -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::UnexpectedEof,
        "truncated prcidx container",
    )
}

impl<'a> Cur<'a> {
    fn bytes(&mut self, n: usize) -> std::io::Result<&'a [u8]> {
        if self.i + n > self.d.len() {
            return Err(trunc());
        }
        let s = &self.d[self.i..self.i + n];
        self.i += n;
        Ok(s)
    }
    fn u8(&mut self) -> std::io::Result<u8> {
        Ok(self.bytes(1)?[0])
    }
    fn u16(&mut self) -> std::io::Result<u16> {
        let b = self.bytes(2)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }
    fn u32(&mut self) -> std::io::Result<u32> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn u64(&mut self) -> std::io::Result<u64> {
        let b = self.bytes(8)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }
}

/// CRC-32 (IEEE 802.3, reflected) — self-contained, no external crate.
///
/// Shared with [`crate::indexed_disk`], which has no checksum of its own: a
/// torn header or a half-written journal record is indistinguishable from a
/// good one without it.
pub(crate) fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= byte as u32;
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Current wall-clock time in milliseconds since the Unix epoch (0 on failure).
#[cfg(test)] // only the legacy PRCIDX1 test encoder writes it
fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

// Bridge the in-memory engine to the shared backend trait. Inherent methods of
// the same name take resolution priority, so each body calls the inherent one.
impl IndexedStore for IndexedFile {
    fn open(&mut self, mode: OpenMode) -> &'static str {
        self.open(mode)
    }
    fn close(&mut self) -> &'static str {
        self.close()
    }
    fn write(&mut self, rec: &[u8]) -> &'static str {
        self.write(rec)
    }
    fn read_key(&mut self, key: &[u8]) -> (Option<Bytes>, &'static str) {
        self.read_key(key)
    }
    fn read_seq(&mut self, dir: ReadDir) -> (Option<Bytes>, &'static str) {
        self.read_seq(dir)
    }
    fn start(&mut self, op: StartOp, key: &[u8]) -> &'static str {
        self.start(op, key)
    }
    fn rewrite(&mut self, rec: &[u8], random_key: Option<&[u8]>) -> &'static str {
        self.rewrite(rec, random_key)
    }
    fn delete(&mut self, random_key: Option<&[u8]>) -> &'static str {
        self.delete(random_key)
    }
    fn set_key_of_reference(&mut self, kor: usize) {
        self.set_key_of_reference(kor)
    }
    fn is_open(&self) -> bool {
        self.is_open()
    }
    fn unlock(&mut self) {
        self.locks.clear();
    }
    fn set_definition(&mut self, text: Option<String>) {
        self.set_definition(text)
    }
    fn commit(&mut self) {
        self.commit()
    }
    fn rollback(&mut self) {
        self.rollback()
    }
}

fn pad(key: &[u8], len: usize) -> Bytes {
    let mut k = key.to_vec();
    k.resize(len, b' ');
    k
}

/// The comparison bounds for a `START` key, which may be **generic**.
///
/// COBOL-85 lets `START … KEY IS <op> data-name` name a *subordinate item* of
/// the record key — its leftmost part — and the comparison then uses only that
/// item's length. Such a key is shorter than the full key, and the file is
/// searched on that **prefix**.
///
/// Returns the lowest and highest full-width keys sharing the prefix, plus the
/// prefix length. Padding low with `0x00` and high with `0xFF` makes
/// `[lo, hi]` exactly the set of keys beginning with it, so every relation
/// reduces to an ordinary range query.
///
/// **Space-padding was the bug.** `START … KEY IS EQUAL TO` on a five-character
/// item searched for a thirteen-byte key ending in eight blanks, which no
/// record has, and returned 23 every time; `GREATER THAN` compared against
/// those blanks and stopped on the first record *sharing* the prefix instead of
/// passing them all. When the named item is the whole key the two bounds
/// collapse onto it and behaviour is exactly as before.
pub(crate) fn generic_key_bounds(key: &[u8], ks_len: usize) -> (Bytes, Bytes, usize) {
    let n = key.len().min(ks_len);
    let prefix = &key[..n];
    let mut lo = prefix.to_vec();
    lo.resize(ks_len, 0x00);
    let mut hi = prefix.to_vec();
    hi.resize(ks_len, 0xFF);
    (lo, hi, n)
}

/// Pick the key a `START` positions on, comparing on the first `n` bytes.
///
/// `lo`/`hi` bound the keys sharing the prefix (see [`generic_key_bounds`]), so
/// `EQUAL` is the first key inside the band, `GREATER` the first one past it,
/// and `LESS` the last one before it — the same answers a full-width key gives,
/// since its band is a single value.
fn select_by_prefix<'a, V>(
    map: &'a std::collections::BTreeMap<Bytes, V>,
    op: StartOp,
    lo: &Bytes,
    hi: &Bytes,
    n: usize,
) -> Option<&'a Bytes> {
    match op {
        StartOp::Eq => map.range(lo.clone()..=hi.clone()).next().map(|(k, _)| k),
        StartOp::Ge => map.range(lo.clone()..).next().map(|(k, _)| k),
        // Past every key sharing the prefix, not merely past the padded value.
        StartOp::Gt => map
            .range(lo.clone()..)
            .find(|(k, _)| k.len() < n || k[..n] > lo[..n])
            .map(|(k, _)| k),
        StartOp::Le => map.range(..=hi.clone()).next_back().map(|(k, _)| k),
        StartOp::Lt => map.range(..lo.clone()).next_back().map(|(k, _)| k),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("isam-{}-{}.dat", std::process::id(), name))
    }

    /// Record: 5-byte ID (primary) + 10-byte NAME (alt, no dup) = 15 bytes.
    fn rec(id: &str, name: &str) -> Bytes {
        let mut r = format!("{id:0>5}{name:<10}").into_bytes();
        r.truncate(15);
        r.resize(15, b' ');
        r
    }
    fn newfile(p: PathBuf, dup: bool) -> IndexedFile {
        let mut f = IndexedFile::new(
            p,
            15,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 5,
                duplicates: false,
            },
            vec![KeySpec {
                parts: Vec::new(),
                offset: 5,
                len: 10,
                duplicates: dup,
            }],
        );
        // These round-trip tests verify write → CLOSE → reopen persistence, so
        // they opt into WITH PERSISTENCE (the engine default is now ephemeral).
        f.set_persist(true);
        f
    }

    #[test]
    fn write_read_random_and_duplicate() {
        let p = tmp("wr");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "ALICE")), status::OK);
        assert_eq!(f.write(&rec("2", "BOB")), status::OK);
        assert_eq!(f.write(&rec("1", "EVE")), status::DUP_KEY); // dup primary
        assert_eq!(f.close(), status::OK);

        let mut f = newfile(f.path.clone(), false);
        assert_eq!(f.open(OpenMode::Input), status::OK);
        let (r, s) = f.read_key(b"00002");
        assert_eq!(s, status::OK);
        assert_eq!(&r.unwrap()[5..8], b"BOB");
        let (_, s) = f.read_key(b"00009");
        assert_eq!(s, status::NOT_FOUND);
    }

    #[test]
    fn sequential_next_previous_and_start() {
        let p = tmp("seq");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        f.open(OpenMode::Output);
        for (id, nm) in [("3", "C"), ("1", "A"), ("2", "B")] {
            f.write(&rec(id, nm));
        }
        f.close();

        let mut f = newfile(f.path.clone(), false);
        f.open(OpenMode::Input);
        // READ NEXT returns ascending primary order.
        let ids: Vec<String> = (0..3)
            .map(|_| {
                let (r, _) = f.read_seq(ReadDir::Next);
                String::from_utf8_lossy(&r.unwrap()[0..5]).into_owned()
            })
            .collect();
        assert_eq!(ids, ["00001", "00002", "00003"]);
        let (_, s) = f.read_seq(ReadDir::Next);
        assert_eq!(s, status::EOF);

        // START ≥ "00002" then READ NEXT yields 00002.
        assert_eq!(f.start(StartOp::Ge, b"00002"), status::OK);
        let (r, _) = f.read_seq(ReadDir::Next);
        assert_eq!(&r.unwrap()[0..5], b"00002");
        // READ PREVIOUS from 00002 yields 00001.
        let (r, _) = f.read_seq(ReadDir::Previous);
        assert_eq!(&r.unwrap()[0..5], b"00001");
    }

    #[test]
    fn rewrite_delete_under_io() {
        let p = tmp("io");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.write(&rec("2", "BOB"));
        f.close();

        let mut f = newfile(f.path.clone(), false);
        assert_eq!(f.open(OpenMode::Io), status::OK);
        // REWRITE without a prior READ (sequential) → no current record.
        assert_eq!(f.rewrite(&rec("1", "ZZZ"), None), status::NO_NEXT);
        // READ establishes current + exclusive lock, then REWRITE.
        let (_, s) = f.read_key(b"00001");
        assert_eq!(s, status::OK);
        assert_eq!(f.rewrite(&rec("1", "ALICE2"), None), status::OK);
        // DELETE by random key.
        assert_eq!(f.delete(Some(b"00002")), status::OK);
        f.close();

        let mut f = newfile(f.path.clone(), false);
        f.open(OpenMode::Input);
        let (r, s) = f.read_key(b"00001");
        assert_eq!(s, status::OK);
        assert_eq!(&r.unwrap()[5..11], b"ALICE2");
        assert_eq!(f.read_key(b"00002").1, status::NOT_FOUND); // deleted
    }

    #[test]
    fn alternate_key_no_duplicates_and_with_duplicates() {
        // no-dup alt rejects a second record with the same NAME.
        let p = tmp("altnodup");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        f.open(OpenMode::Output);
        assert_eq!(f.write(&rec("1", "ACME")), status::OK);
        assert_eq!(f.write(&rec("2", "ACME")), status::DUP_KEY);
        f.close();

        // with-dup alt allows it (a duplicate is a successful 00 write), and
        // read by alt finds one.
        let p = tmp("altdup");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, true);
        f.open(OpenMode::Output);
        assert_eq!(f.write(&rec("1", "ACME")), status::OK);
        assert_eq!(f.write(&rec("2", "ACME")), status::OK);
        f.close();

        // Reopen for input and read by the alternate (NAME) key of reference.
        let mut f = newfile(f.path.clone(), true);
        f.open(OpenMode::Input);
        f.set_key_of_reference(1); // read by NAME
        let (r, s) = f.read_key(b"ACME");
        assert_eq!(s, status::OK);
        assert!(r.is_some());
        f.close();
    }

    /// The primary keys READ NEXT / PREVIOUS delivers from the current position.
    fn ids(f: &mut IndexedFile, dir: ReadDir) -> Vec<String> {
        let mut out = Vec::new();
        while let (Some(r), status::OK) = f.read_seq(dir) {
            out.push(
                String::from_utf8_lossy(&r[..5])
                    .trim_start_matches('0')
                    .to_string(),
            );
        }
        out
    }

    /// COBOL-85: records sharing an alternate value come back in the order
    /// they were WRITTEN, not in primary-key order — the order the DISK and
    /// redb engines already kept. Found by tests/cobol/fileio/split-keys.cbl.
    #[test]
    fn duplicates_of_an_alternate_come_back_in_write_order() {
        let p = tmp("duporder");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true);
        f.open(OpenMode::Output);
        for (id, name) in [("5", "ANA"), ("1", "BEA"), ("9", "ANA"), ("3", "ANA")] {
            assert_eq!(f.write(&rec(id, name)), status::OK);
        }
        f.close();

        let mut f = newfile(p.clone(), true);
        f.open(OpenMode::Io);
        f.set_key_of_reference(1);
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "9", "3", "1"]);
        f.reset_cursor();
        assert_eq!(ids(&mut f, ReadDir::Previous), ["1", "3", "9", "5"]);
        // A random READ and a START on the value find the FIRST one written.
        assert_eq!(&f.read_key(b"ANA").0.unwrap()[..5], b"00005");
        assert_eq!(f.start(StartOp::Eq, b"ANA"), status::OK);
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "9", "3", "1"]);

        // A REWRITE that keeps the value keeps the record's place…
        f.set_key_of_reference(0);
        f.read_key(b"00005");
        assert_eq!(f.rewrite(&rec("5", "ANA"), Some(b"00005")), status::OK);
        // …one that moves it into a set joins that set at the end.
        f.read_key(b"00001");
        assert_eq!(f.rewrite(&rec("1", "ANA"), Some(b"00001")), status::OK);
        f.set_key_of_reference(1);
        f.reset_cursor();
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "9", "3", "1"]);
        // DELETE closes the gap; ROLLBACK puts the record back where it was.
        f.commit();
        f.set_key_of_reference(0);
        assert_eq!(f.delete(Some(b"00009")), status::OK);
        f.set_key_of_reference(1);
        f.reset_cursor();
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "3", "1"]);
        f.rollback();
        f.set_key_of_reference(1);
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "9", "3", "1"]);
        // An undone REWRITE that moved a record restores its old place too.
        f.set_key_of_reference(0);
        f.read_key(b"00005");
        assert_eq!(f.rewrite(&rec("5", "ZED"), Some(b"00005")), status::OK);
        assert_eq!(f.rewrite(&rec("5", "ANA"), Some(b"00005")), status::OK);
        f.rollback();
        f.set_key_of_reference(1);
        assert_eq!(ids(&mut f, ReadDir::Next), ["5", "9", "3", "1"]);

        // Move 5 to the end of the set, then save: the order survives CLOSE.
        f.set_key_of_reference(0);
        f.read_key(b"00005");
        assert_eq!(f.rewrite(&rec("5", "ZED"), Some(b"00005")), status::OK);
        assert_eq!(f.rewrite(&rec("5", "ANA"), Some(b"00005")), status::OK);
        assert_eq!(f.close(), status::OK);

        let mut f = newfile(p.clone(), true);
        assert_eq!(f.open(OpenMode::Io), status::OK);
        f.set_key_of_reference(1);
        assert_eq!(ids(&mut f, ReadDir::Next), ["9", "3", "1", "5"]);
        // A record written after the reload still joins at the end.
        assert_eq!(f.write(&rec("2", "ANA")), status::OK);
        f.reset_cursor();
        assert_eq!(ids(&mut f, ReadDir::Next), ["9", "3", "1", "5", "2"]);
        f.close();

        // The saved container is the DISK engine's, and it reads the same order.
        let mut d = crate::indexed_disk::DiskIndexedFile::new(
            &p,
            15,
            f.primary.clone(),
            f.alternates.clone(),
        );
        assert_eq!(d.open(OpenMode::Input), status::OK);
        d.set_key_of_reference(1);
        let mut got = Vec::new();
        while let (Some(r), status::OK) = d.read_seq(ReadDir::Next) {
            got.push(
                String::from_utf8_lossy(&r[..5])
                    .trim_start_matches('0')
                    .to_string(),
            );
        }
        assert_eq!(got, ["9", "3", "1", "5", "2"]);
        d.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A sequential read costs the same wherever it is in the file. Each one
    /// used to copy the whole key list and search it, so reading a file of a
    /// million records never finished. The records share four alternate values,
    /// so the walk through a large duplicate set is measured too.
    #[test]
    fn a_long_sequential_read_does_not_slow_down_with_the_file() {
        const RECORDS: usize = 60_000;
        let mut f = newfile(tmp("longscan"), true);
        for n in 0..RECORDS {
            let r = rec(&n.to_string(), ["ANA", "BEA", "CID", "DORA"][n % 4]);
            f.records.insert(r[..5].to_vec(), r);
        }
        f.rebuild_alt_index();
        f.open = Some(OpenMode::Input);
        for (kor, dir) in [(0, ReadDir::Next), (0, ReadDir::Previous), (1, ReadDir::Next), (1, ReadDir::Previous)] {
            f.set_key_of_reference(kor);
            f.reset_cursor();
            let started = std::time::Instant::now();
            let mut read = 0;
            while let (Some(_), status::OK) = f.read_seq(dir) {
                read += 1;
                assert!(started.elapsed().as_secs() < 20, "key {kor}, {dir:?}: only {read} of {RECORDS} records read in 20 s");
            }
            assert_eq!(read, RECORDS, "key {kor}, {dir:?}");
        }
    }

    /// A scan by an alternate key goes on from the place it had reached when
    /// the record it is on is deleted, or rewritten with another value — as it
    /// does on the DISK engine. The place used to be remembered as a
    /// primary key alone, so the scan jumped to wherever that key led.
    #[test]
    fn an_alternate_scan_keeps_its_place_when_its_record_goes() {
        let scan = || {
            let p = tmp("altplace");
            let _ = std::fs::remove_file(&p);
            let mut f = newfile(p.clone(), true);
            f.open(OpenMode::Output);
            for (id, name) in [("9", "ANA"), ("2", "ANA"), ("7", "BEA"), ("1", "CID"), ("8", "DORA")] {
                assert_eq!(f.write(&rec(id, name)), status::OK);
            }
            f.close();
            f.open(OpenMode::Io);
            let _ = std::fs::remove_file(&p);
            f.set_key_of_reference(1);
            for id in [b"00009", b"00002", b"00007"] {
                assert_eq!(&f.read_seq(ReadDir::Next).0.unwrap()[..5], id);
            }
            f
        };
        let mut f = scan();
        assert_eq!(f.delete(None), status::OK);
        assert_eq!(ids(&mut f, ReadDir::Next), ["1", "8"]);
        let mut f = scan();
        assert_eq!(f.delete(None), status::OK);
        assert_eq!(ids(&mut f, ReadDir::Previous), ["2", "9"]);
        // The record moves to the end of the order: the scan meets it there again.
        let mut f = scan();
        assert_eq!(f.rewrite(&rec("7", "EVA"), None), status::OK);
        assert_eq!(ids(&mut f, ReadDir::Next), ["1", "8", "7"]);
    }

    #[test]
    fn commit_and_rollback() {
        let p = tmp("tx");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.close();

        // Transaction under I-O: changes since last commit are undone by ROLLBACK.
        let mut f = newfile(f.path.clone(), false);
        assert_eq!(f.open(OpenMode::Io), status::OK);
        f.write(&rec("2", "BOB"));
        f.read_key(b"00001");
        f.rewrite(&rec("1", "CHANGED"), None);
        f.rollback();
        // 00002 gone, 00001 restored to ALICE.
        assert_eq!(f.read_key(b"00002").1, status::NOT_FOUND);
        let (r, _) = f.read_key(b"00001");
        assert_eq!(&r.unwrap()[5..10], b"ALICE");
    }

    /// 1.80.37 — one at-rest format. A MEMORY file `WITH PERSISTENCE` is saved
    /// as `PRCIDXD1`, which the DISK engine opens in place. A legacy `PRCIDX1`
    /// file is still read, is left alone by an `INPUT` session, and becomes
    /// `PRCIDXD1` with every record the first time a writable session saves it.
    /// The cost of a `CLOSE` is measured for both encodings at 100 000 records.
    #[test]
    fn a_memory_file_is_saved_in_the_one_at_rest_format() {
        use crate::indexed_disk::{is_disk_container, DiskIndexedFile};
        use std::time::Instant;

        // A new MEMORY file → PRCIDXD1, readable by the DISK engine.
        let p = tmp("unified-new");
        let _ = std::fs::remove_file(&p);
        let mut m = newfile(p.clone(), false);
        assert_eq!(m.open(OpenMode::Output), status::OK);
        m.write(&rec("1", "ALICE"));
        m.write(&rec("2", "BOB"));
        assert_eq!(m.close(), status::OK);
        assert!(is_disk_container(&p), "saved as PRCIDXD1");
        let mut d = DiskIndexedFile::new(&p, 15, KeySpec { parts: Vec::new(), offset: 0, len: 5, duplicates: false }, vec![KeySpec { parts: Vec::new(), offset: 5, len: 10, duplicates: false }]);
        assert_eq!(d.open(OpenMode::Input), status::OK, "the DISK engine opens it in place");
        assert_eq!(&d.read_key(b"00002").0.unwrap()[5..8], b"BOB");
        d.close();

        // A legacy PRCIDX1 file: an INPUT session reads it and leaves it alone…
        let q = tmp("unified-legacy");
        let _ = std::fs::remove_file(&q);
        let mut old = newfile(q.clone(), false);
        old.open(OpenMode::Output);
        old.write(&rec("7", "SEVEN"));
        old.write(&rec("8", "EIGHT"));
        old.close_as_legacy_prcidx1();
        let before = std::fs::read(&q).unwrap();
        let mut r = newfile(q.clone(), false);
        assert_eq!(r.open(OpenMode::Input), status::OK);
        assert_eq!(&r.read_key(b"00008").0.unwrap()[5..10], b"EIGHT");
        r.close();
        assert_eq!(std::fs::read(&q).unwrap(), before, "INPUT never rewrites it");
        // …and the first writable session saves it as PRCIDXD1, records kept.
        let mut w = newfile(q.clone(), false);
        assert_eq!(w.open(OpenMode::Io), status::OK);
        w.write(&rec("9", "NINE"));
        assert_eq!(w.close(), status::OK);
        assert!(is_disk_container(&q), "converted on save");
        let mut back = newfile(q.clone(), false);
        assert_eq!(back.open(OpenMode::Input), status::OK);
        for (k, v) in [(b"00007", &b"SEVEN"[..]), (b"00008", &b"EIGHT"[..]), (b"00009", &b"NINE"[..])] {
            assert_eq!(&back.read_key(k).0.unwrap()[5..5 + v.len()], v);
        }
        back.close();

        // What a CLOSE costs, legacy encoding against the unified one.
        const N: u32 = 100_000;
        let big = tmp("unified-timing");
        let mut t = newfile(big.clone(), false);
        t.open(OpenMode::Output);
        for i in 0..N {
            t.write(&rec(&format!("{i:05}"), &format!("N{i}")));
        }
        let t0 = Instant::now();
        t.save_legacy_prcidx1().unwrap();
        let legacy = t0.elapsed();
        let legacy_bytes = std::fs::metadata(&big).unwrap().len();
        let t0 = Instant::now();
        assert_eq!(t.close(), status::OK);
        let unified = t0.elapsed();
        let unified_bytes = std::fs::metadata(&big).unwrap().len();
        let rate = |d: std::time::Duration| N as f64 / d.as_secs_f64().max(1e-9);
        println!(
            "Unified at-rest format (1.80.37):\n  \
             new MEMORY file → PRCIDXD1, opened in place by the DISK engine: yes\n  \
             legacy PRCIDX1: INPUT leaves it byte-identical; I-O save → PRCIDXD1, 3/3 records kept\n  \
             CLOSE of {N} records (15 bytes, primary + 1 alternate):\n    \
             PRCIDX1  (legacy)  {:>8.1} ms  {:>10.0} rec/s  {legacy_bytes} bytes\n    \
             PRCIDXD1 (unified) {:>8.1} ms  {:>10.0} rec/s  {unified_bytes} bytes",
            legacy.as_secs_f64() * 1000.0,
            rate(legacy),
            unified.as_secs_f64() * 1000.0,
            rate(unified),
        );
        for f in [&p, &q, &big] {
            let _ = std::fs::remove_file(f);
        }
    }

    #[test]
    fn prcidx_schema_round_trips_and_inspect_discovers_it() {
        // Write a file with a named primary + a WITH DUPLICATES alternate, then
        // discover its schema from disk (the cobfa_indexinfo analog).
        let p = tmp("schema");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true);
        f.set_key_names(vec![Some("CUST-ID".into()), Some("CUST-NAME".into())]);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.write(&rec("2", "BOB"));
        f.close_as_legacy_prcidx1();

        let info = IndexedFile::inspect_path(&p)
            .unwrap()
            .expect("PRCIDX1 schema");
        // Spec 075: the same schema from bytes already in memory, and a
        // damaged container is an error, not a schema.
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(IndexedFile::inspect_bytes(&bytes).unwrap().as_ref(), Some(&info));
        let mut bad = bytes.clone();
        let mid = bad.len() / 2;
        bad[mid] ^= 0xFF;
        assert!(IndexedFile::inspect_bytes(&bad).is_err(), "CRC mismatch is refused");
        assert!(IndexedFile::inspect_bytes(b"not a container").unwrap().is_none());
        assert_eq!(info.record_format, RecordFormat::Fixed { length: 15 });
        assert_eq!(info.key_count, 2);
        assert_eq!(info.total_key_length, 15); // 5 + 10
                                               // Primary: number 1, offset 0 len 5, unique, ascending, named.
        assert_eq!(info.primary.key_number, 1);
        assert_eq!(info.primary.name.as_deref(), Some("CUST-ID"));
        assert_eq!(info.primary.parts.len(), 1);
        assert_eq!(
            (info.primary.parts[0].offset, info.primary.parts[0].length),
            (0, 5)
        );
        assert!(!info.primary.duplicates_allowed);
        assert_eq!(info.primary.ordering, KeyOrdering::Ascending);
        // Alternate: number 2, offset 5 len 10, duplicates allowed, named.
        assert_eq!(info.alternates.len(), 1);
        assert_eq!(info.alternates[0].key_number, 2);
        assert_eq!(info.alternates[0].name.as_deref(), Some("CUST-NAME"));
        assert_eq!(
            (
                info.alternates[0].parts[0].offset,
                info.alternates[0].parts[0].length
            ),
            (5, 10)
        );
        assert!(info.alternates[0].duplicates_allowed);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn open_input_missing_file_is_status_35() {
        let p = tmp("missing");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false);
        assert_eq!(f.open(OpenMode::Input), status::FILE_NOT_FOUND);
    }

    #[test]
    fn strict_metadata_mismatch_is_status_39() {
        // Create with a 10-byte unique alternate; reopen declaring that same
        // alternate WITH DUPLICATES → attribute mismatch (39).
        let p = tmp("mismatch");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.close();

        // Declared alt now allows duplicates → schema differs.
        let mut g = newfile(p.clone(), true);
        assert_eq!(g.open(OpenMode::Input), status::ATTR_MISMATCH);

        // Same declaration as on disk → opens fine.
        let mut h = newfile(p.clone(), false);
        assert_eq!(h.open(OpenMode::Input), status::OK);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn legacy_prcisam1_container_still_loads() {
        // Hand-build a legacy container (magic + record_len + records) and prove
        // it loads (no schema → strict validation is skipped).
        let p = tmp("legacy");
        let _ = std::fs::remove_file(&p);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"PRCISAM1");
        bytes.extend_from_slice(&15u32.to_le_bytes());
        for r in [rec("1", "ALICE"), rec("2", "BOB")] {
            bytes.extend_from_slice(&(r.len() as u32).to_le_bytes());
            bytes.extend_from_slice(&r);
        }
        std::fs::write(&p, &bytes).unwrap();

        let mut f = newfile(p.clone(), false);
        assert_eq!(f.open(OpenMode::Input), status::OK);
        let (r, s) = f.read_key(b"00002");
        assert_eq!(s, status::OK);
        assert_eq!(&r.unwrap()[5..10], b"BOB  ");
        // inspect_path reports None for legacy (no embedded schema).
        assert!(IndexedFile::inspect_path(&p).unwrap().is_none());
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn corrupt_prcidx_crc_is_io_error() {
        let p = tmp("corrupt");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.close_as_legacy_prcidx1();
        // Flip a byte in the middle of the records region.
        let mut bytes = std::fs::read(&p).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&p, &bytes).unwrap();

        let mut g = newfile(p.clone(), false);
        assert_eq!(g.open(OpenMode::Input), status::IO_ERROR);
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn engine_name_parsing_and_aliases() {
        use IndexedEngine as E;
        // The default moved to redb at 1.62.73 (operator ruling): it keeps a
        // `seq` table, so duplicate alternates are retrieved in the order
        // their entries joined the set.
        // Reversed at 1.70.24 (operator ruling 2026-09-14): PRCIDXD1 admits
        // concurrent readers, redb permits exactly one process per container.
        assert_eq!(IndexedEngine::default(), E::Rust);
        assert_eq!(E::parse("rust"), Some(E::Rust));
        assert_eq!(E::parse("RUST"), Some(E::Rust));
        assert_eq!(E::parse("default"), Some(IndexedEngine::default()));
        assert_eq!(E::parse("rm-cobol85"), Some(E::RmCobol85));
        assert_eq!(E::parse("RM_COBOL85"), Some(E::RmCobol85));
        assert_eq!(E::parse("rmcobol"), Some(E::RmCobol85));
        assert_eq!(E::parse("fujitsu"), Some(E::Fujitsu));
        assert_eq!(E::parse("Fujitsu COBOL85"), Some(E::Fujitsu));
        assert_eq!(E::parse("bogus"), None);
        assert_eq!(E::Rust.name(), "rust");
    }

    /// The IDE's project setting (`[ide] indexed_engine`) names the engines
    /// `prcidxd1` and `redb`. Both must parse, because that string is what
    /// `rcrun run-form --indexed-engine` receives and what a compiled binary
    /// carries baked in.
    #[test]
    fn the_ides_engine_names_parse() {
        use IndexedEngine as E;
        assert_eq!(E::parse("prcidxd1"), Some(E::Rust));
        assert_eq!(E::parse("PRCIDXD1"), Some(E::Rust));
        assert_eq!(E::parse("redb"), Some(E::Redb));
        assert_eq!(E::RmCobol85.name(), "rm-cobol85");
        assert_eq!(E::Fujitsu.name(), "fujitsu");
    }
}
