// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Persistent, paged on-disk INDEXED (ISAM) engine — the `STORAGE IS DISK`
//! backend.
//!
//! Unlike the in-memory engine (`indexed.rs`), records and indexes live in a
//! single paged file (the `SELECT … ASSIGN TO` path) and are read on demand, so
//! RAM use is bounded by the page cache rather than the whole data set. The file
//! is built from fixed-size 4 KiB pages managed by a **free list** (freed pages
//! are reused), with:
//!
//! * **B+tree indexes** — one per key (primary + alternates). Variable
//!   byte-packed leaf / internal pages, split on insert, doubly-linked leaves
//!   for `START` + `READ NEXT/PREVIOUS`. Deletes are *lazy* (the key is removed
//!   from its leaf; index pages are not merged/rebalanced — an offline rebuild
//!   would compact them; data pages ARE reclaimed).
//! * a **RecordId directory** mapping a stable `RecordId` → physical record
//!   location, so a record that moves on `REWRITE` only updates the directory,
//!   not every index (the indexes store `RecordId`s).
//! * **slotted data pages** packing multiple records per page, with an overflow
//!   page chain for records larger than a page.
//!
//! Optional `WITH COMPRESSION` compresses each stored record via
//! [`crate::compress`]. Self-contained: no external dependencies.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::compress;
use crate::indexed::{
    status, Bytes, IndexedFileInfo, KeyDescriptor, KeyEncoding, KeyOrdering, KeyPart, KeySpec,
    OpenMode, ReadDir, RecordFormat, StartOp,
};

const PAGE_SIZE: usize = 4096;
const MAGIC: &[u8; 8] = b"PRCIDXD1";

// Page type tags (byte 0 of every non-header page).
const PT_INTERNAL: u8 = 1;
const PT_LEAF: u8 = 2;
const PT_DATA: u8 = 3;
const PT_OVERFLOW: u8 = 4;
const PT_DIR: u8 = 5; // RecordId directory — a radix leaf from version 3
const PT_DIRIDX: u8 = 6; // RecordId directory — a radix index page (version 3)
const PT_META: u8 = 7; // a page of the record definition (version 4)

// ── The record definition (container version 4) ──────────────────────────────
//
// Version 4 lets the container carry the **FD** that describes its records —
// the text a COBOL reader would take for the file's `FD` paragraph (see
// `cobolt_ast::fd_text`) — so that any program can open the file and understand
// the layout of a record, with no `.cidx` and no source beside it.
//
// The text lives in a run of consecutive `PT_META` pages. The header (page 0)
// names the first page, the length and a checksum; for a file this engine
// creates the run follows page 0 directly, so the definition sits at the start
// of the file. A file converted from an older version has nowhere to put it but
// the end, and is found through the same three header fields.
//
// Each page: tag(1) kind(1) pad(2) seq(4) len(4) crc32(4), then `len` bytes of
// UTF-8. The fields go in the header **after** version 3's checksum, with a
// checksum of their own, so a version 3 reader — which stops at its own
// checksum — opens a version 4 file and simply does not see the definition.
const META_HDR: usize = 16;
const META_PAYLOAD: usize = PAGE_SIZE - META_HDR;
/// What a definition is: UTF-8 text of an `FD` paragraph and its records.
const META_KIND_FD_TEXT: u8 = 1;

// ── The RecordId directory, as a radix page table (container version 3) ──────
//
// RecordIds are dense from 0, allocated monotonically and never reused, so the
// directory is a *page table*, not a search tree: a RecordId addresses itself.
//
// Until version 2 it was a singly-linked chain of pages rewritten in full at
// `CLOSE`/`COMMIT`, which is why nothing could be committed per operation —
// persisting it freed and relocated every page in the chain, about 180,000 page
// I/Os at 10M records. A radix table is **strictly additive**: a page, once
// written, is never freed, never relocated, and never changes its meaning. That
// is what lets one process append while another descends, and what makes a
// commit after every operation affordable — an append touches one leaf.
//
// Both fanouts divide the 4080 bytes after the page header exactly:
//
// * leaf  — 255 entries × 16 bytes, so 3 seeks reach any of 66M RecordIds;
// * index — 510 child ids × 8 bytes, so height 8 covers the whole `u64` space.
//
// Every page records its own `level` and the first RecordId it covers, and both
// are checked on the way down. That is the cheapest possible detection of a
// wrong child pointer or a page that has been recycled underneath a reader —
// and "never break an indexed file" is the constraint this engine is held to.
const DIR_HDR: usize = 16; // tag(1) level(1) pad(2) first_recid(8) pad(4)
const DIR_ENTRY: usize = 16; // kind(1) pad(1) slot(2) len(4) page(8)
const DIR_LEAF_FAN: u64 = 255; // 16 + 255 × 16 = 4096
const DIR_IDX_FAN: u64 = 510; // 16 + 510 ×  8 = 4096
/// Directory pages kept from the most recent descent — at most the height of
/// the table, so 8 pages / 32 KiB at the very top of the `u64` RecordId space.
const DIR_CACHE_MAX: usize = 8;

/// How many changed pages may accumulate before the write set is **spilled** to the container.
///
/// This bounds the memory a transaction holds, and it is set by measurement. A
/// checkpoint costs `fsync`s, and an `fsync` on the machine this was tuned on
/// costs about 3.4 ms — so checkpointing after every `WRITE` turned 2000 records
/// from 0.53 s into 20.63 s. Spilling every 256 changed pages (1 MiB) puts it
/// back and bounds the write set.
///
/// A spill is *not* a commit point of the program's: the journal that can undo
/// it stays until the program's `COMMIT` or `CLOSE`, so this number decides how
/// much memory a long transaction uses and never how much of it a crash keeps.
const CHECKPOINT_PAGES: usize = 256;

/// What the write set of a long transaction grows to: each spill doubles it, from
/// [`CHECKPOINT_PAGES`], and the program's `COMMIT` or `CLOSE` puts it back.
///
/// A key that arrives in no order changes a different index page at almost every `WRITE`, and a
/// small write set sends each of those pages to disk and reads it back many times. 4096 pages are
/// 16 MiB, and as much again at most for the images that undo them; only a transaction that has
/// already changed some 30 MiB holds that much.
const CHECKPOINT_PAGES_MAX: usize = 4096;

/// The most neighbouring pages one write puts into the container, in bytes.
const WRITE_RUN: usize = 64 * PAGE_SIZE;

/// How full [`DiskIndexedFile::bulk_load`] leaves an index page: room for the
/// next few insertions, so that they do not split every page they touch.
const BULK_FILL: usize = PAGE_SIZE - PAGE_SIZE / 10;

/// Magic of the sidecar undo journal as it was written until 1.91.176, `<container>.jrn`: a count and
/// that many page images, written whole before a commit point and removed after it. Still read, so a
/// crash that left one is recovered by the release that replaces it; never written.
const JRN_MAGIC: &[u8; 8] = b"PRCJRN01";

/// Magic of the **transaction journal**, `<container>.jrn`, which records what the container held
/// when the COBOL transaction began, for as long as the transaction lasts. See
/// [`DiskIndexedFile::tx_spill`].
///
/// ```text
/// magic    8   "PRCJRN02"
/// slot A  32   seq u64 · pages u64 · certified u64 · crc32 u32 · pad u32
/// slot B  32   (the same; the newer valid slot counts)
/// records      id u64 · crc32 u32 · page image 4096          — as many as were appended
/// ```
///
/// `pages` is the container's length, in pages, when the transaction began: recovery cuts the file
/// back to it, so a transaction that spilled new pages leaves none behind. `certified` is how many
/// records are known durable — it is advanced, in the slot the newer one is *not*, only after the
/// records it counts have been `fsync`ed and before the container is touched for them.
const JRN2_MAGIC: &[u8; 8] = b"PRCJRN02";
const JRN2_SLOT: usize = 32;
const JRN2_HEAD: usize = 8 + 2 * JRN2_SLOT;
/// One journal record: page id, checksum of the image, the image.
const JRN_REC: usize = 8 + 4 + PAGE_SIZE;

/// The container version this engine writes. See [`DiskIndexedFile::migrate`]
/// for what separates 3 from 2; version 4 adds the record definition.
const VERSION: u16 = 4;

/// A physical record location recorded in the RecordId directory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct RecLoc {
    /// 0 = free/tombstone, 1 = inline (slotted page), 2 = overflow chain head.
    kind: u8,
    page: u64,
    slot: u16,
    len: u32, // stored (possibly compressed) byte length
}

impl RecLoc {
    const FREE: RecLoc = RecLoc {
        kind: 0,
        page: 0,
        slot: 0,
        len: 0,
    };
    fn is_live(&self) -> bool {
        self.kind != 0
    }
}

// ── On-disk B+tree node (loaded into memory for an operation) ────────────────

enum Node {
    Leaf {
        next: u64,
        prev: u64,
        entries: Vec<(Bytes, u64)>,
    },
    Internal {
        child0: u64,
        entries: Vec<(Bytes, u64)>,
    },
}

impl Node {
    fn serialized_len(&self) -> usize {
        match self {
            Node::Leaf { entries, .. } => {
                19 + entries.iter().map(|(k, _)| 2 + k.len() + 8).sum::<usize>()
            }
            Node::Internal { entries, .. } => {
                11 + entries.iter().map(|(k, _)| 2 + k.len() + 8).sum::<usize>()
            }
        }
    }
    fn fits(&self) -> bool {
        self.serialized_len() <= PAGE_SIZE
    }
}

/// The bytes of an index page before its entries.
const LEAF_HDR: usize = 19; // tag(1) count(2) next(8) prev(8)
const INTERNAL_HDR: usize = 11; // tag(1) count(2) child0(8)

/// One entry of an index page, where it lies in the page.
struct PageEntry<'a> {
    start: usize,
    end: usize,
    key: &'a [u8],
    /// The RecordId in a leaf, the child page in an internal node.
    val: u64,
}

/// The entries of an index page (`PT_LEAF`, `PT_INTERNAL`) in key order, read
/// in place. An entry that runs past the page is an error: the page is damaged.
struct PageEntries<'a> {
    page: &'a [u8],
    at: usize,
    left: usize,
}

impl<'a> PageEntries<'a> {
    fn of(page: &'a [u8]) -> PageEntries<'a> {
        let at = if page[0] == PT_LEAF { LEAF_HDR } else { INTERNAL_HDR };
        PageEntries { page, at, left: u16::from_le_bytes([page[1], page[2]]) as usize }
    }
}

impl<'a> Iterator for PageEntries<'a> {
    type Item = R<PageEntry<'a>>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.left == 0 {
            return None;
        }
        self.left -= 1;
        let start = self.at;
        let entry = self.page.get(start..start + 2).and_then(|l| {
            let key_end = start + 2 + u16::from_le_bytes([l[0], l[1]]) as usize;
            let val = self.page.get(key_end..key_end + 8)?;
            Some(PageEntry { start, end: key_end + 8, key: &self.page[start + 2..key_end], val: u64::from_le_bytes(val.try_into().unwrap()) })
        });
        match entry {
            Some(e) => {
                self.at = e.end;
                Some(Ok(e))
            }
            None => {
                self.left = 0;
                Some(Err(corrupt("an index page's entries run past its end")))
            }
        }
    }
}

/// Every header field an operation can move, captured so a failed operation
/// can be undone in memory as completely as the journal undoes it on disk.
#[derive(Clone)]
struct HeaderState {
    next_page_id: u64,
    free_list_head: u64,
    record_count: u64,
    data_tail: u64,
    primary_root: u64,
    alt_roots: Vec<u64>,
    dir_root: u64,
    dir_height: u8,
    dir_count: u64,
    next_alt_seq: u64,
}

/// The entry a sequential scan is on.
///
/// The **key** is the position. The slot says where the entry was when it was
/// read, and is only believed while it still holds that key: an insertion or a
/// removal in the page moves the entries after it, and a split moves them to
/// another page. A scan that trusted the slot alone skipped records, read some
/// twice, or ended early (BUG-010).
struct Place {
    /// The key of reference whose tree the entry is in.
    kor: usize,
    leaf: u64,
    idx: usize,
    /// The **whole** stored key: an alternate WITH DUPLICATES carries its join
    /// sequence, and comparing without it would step past every record sharing
    /// the value instead of past this one entry.
    key: Bytes,
    /// `false` when a START found the entry: the next sequential READ, in
    /// either direction, delivers it and does not step past it.
    read: bool,
}

/// Where a scan goes next: the leaf, the slot, and the entry in it when the
/// page was already loaded.
type Step = (u64, usize, Option<(Bytes, u64)>);

/// The persistent disk-backed indexed file.
pub struct DiskIndexedFile {
    path: PathBuf,
    file: Option<File>,

    record_len: usize,
    primary: KeySpec,
    alternates: Vec<KeySpec>,
    key_names: Vec<Option<String>>,
    strict_metadata: bool,
    compressing: bool,
    /// The FD text the program that opened this file declares. Written into a
    /// file this engine creates, and into an older file the first time a
    /// program opens it for writing — see [`Self::publish_definition`].
    definition: Option<String>,
    /// First page of the definition stored in the container (0 = none), its
    /// length in bytes and its checksum — the three header fields.
    meta_page: u64,
    meta_len: u32,
    meta_crc: u32,

    open: Option<OpenMode>,
    kor: usize,
    cursor: Option<Place>,
    current: Option<u64>, // last-read RecordId, for REWRITE/DELETE current

    // Header state (persisted in page 0).
    next_page_id: u64,
    free_list_head: u64,
    record_count: u64,
    data_tail: u64, // current slotted page accepting inline records (0 = none)
    primary_root: u64,
    alt_roots: Vec<u64>,
    /// First page of the **version ≤ 2** directory chain (0 = none). Read only
    /// to migrate such a container; a version 3 container leaves it 0.
    dir_head: u64,
    /// Root page of the radix directory (0 = no RecordId has been allocated).
    dir_root: u64,
    /// Number of levels in the radix directory; 1 means the root is a leaf.
    dir_height: u8,
    /// RecordIds allocated so far — the directory's length, and the next
    /// RecordId to hand out. Never decreases: a `DELETE` tombstones its slot.
    dir_count: u64,
    /// The directory pages on the most recent descent, each with its page id.
    ///
    /// Bounded by the directory's height — 8 pages, 32 KiB, at the very top of
    /// the RecordId space — and holding **only** directory pages, never data or
    /// index pages. It is not a page cache: it exists because consecutive
    /// RecordIds share a descent path, so a scan would otherwise re-read the
    /// same root, the same index page and the same leaf once per record.
    ///
    /// **Every write empties it**, through either `write_page` or
    /// `write_page_raw`, so this engine can never read a directory page it has
    /// itself changed. What it does assume is that no *other* process changes
    /// the container underneath an open handle — which the shared-lock protocol
    /// will guarantee, and until then is assumed by the rest of the read path
    /// anyway. [`Self::dir_cache_clear`] is the single place to call when that
    /// lock is acquired or released.
    dir_cache: Vec<(u64, Vec<u8>)>,

    /// `Some(len)` when the container opened is **version ≤ 2** and still
    /// carries the old directory chain, which [`Self::migrate`] must convert.
    pending_migration: Option<usize>,
    /// The user's own path, while an `OPEN INPUT` reads a temporary copy of
    /// it instead (`path` then names the copy). See [`Self::read_from_copy`].
    input_copy: Option<PathBuf>,
    /// Next **join sequence** for a duplicates-alternate index entry.
    ///
    /// A duplicates alt key is `altvalue || suffix`. The suffix used to be the
    /// RecordId, which made a duplicate set iterate in the order its records
    /// were *written to the file* — so a record REWRITTEN into a set took a
    /// position it had never earned, ahead of entries that joined before it.
    /// The suffix is now this counter, allocated when the entry **joins**, so a
    /// set iterates in join order (container version 2).
    next_alt_seq: u64,


    // Transaction undo log (since the last COMMIT/OPEN) for ROLLBACK, plus a
    // guard so the inverse operations applied during a rollback don't re-log.
    undo: Vec<DiskUndo>,
    tx_replay: bool,

    /// Pages changed since the last commit point, by page id.
    ///
    /// **A write set, not a page cache.** It exists for one reason: these pages
    /// must not reach the container until the journal that can undo them is
    /// durable, and that ordering is impossible if every page write goes
    /// straight through. It is emptied at every commit point and at every spill,
    /// and a spill is forced once it reaches [`Self::spill_at`], so it is
    /// bounded by that number and never by the size of the container.
    dirty: std::collections::BTreeMap<u64, Vec<u8>>,
    /// The image each page in `dirty` had on disk before it was first touched,
    /// in that order. This is the undo journal's payload.
    undo_pages: Vec<(u64, Vec<u8>)>,
    /// Pages changed by the **operation in flight**, layered over `dirty` so a
    /// verb that fails part-way through leaves nothing behind.
    op_dirty: std::collections::BTreeMap<u64, Vec<u8>>,
    /// Undo images first recorded by the operation in flight.
    op_undo: Vec<(u64, Vec<u8>)>,
    /// True between the first change since a commit point and the next one.
    in_tx: bool,
    /// True while a single `WRITE`/`REWRITE`/`DELETE` is running.
    in_op: bool,
    /// The header fields as they stood when the operation started, so an
    /// operation that fails part-way can put memory back the way the rest of
    /// the transaction still has it.
    op_snapshot: Option<HeaderState>,

    /// The transaction journal has been created and outlives one commit point: a spill has
    /// happened since the last `COMMIT`/`OPEN`, and the container holds changes the program has not
    /// committed. Cleared only when the journal is removed.
    jrn_live: bool,
    /// How many changed pages force the next spill. See [`CHECKPOINT_PAGES_MAX`].
    spill_at: usize,
    /// The journal, while it is live.
    jrn_file: Option<File>,
    /// The container's length in pages when the transaction began (journal slot `pages`).
    jrn_orig_pages: u64,
    /// Pages whose original image is already in the journal.
    jrn_ids: std::collections::HashSet<u64>,
    /// Records appended to the journal so far.
    jrn_records: u64,
    /// Sequence number of the newest slot written.
    jrn_seq: u64,

    /// A durability step — `fsync`, or the header/directory write that precedes
    /// it — has failed since this file was opened.
    ///
    /// `COMMIT` and `ROLLBACK` are file-less verbs: they name no `SELECT`, so
    /// there is no FILE STATUS for them to set and nowhere for a failure to be
    /// reported at the moment it happens. Swallowing it (`let _ = f.sync_all()`)
    /// is what made a full disk, a revoked mount or an I/O error look exactly
    /// like a successful commit. The failure is therefore remembered here and
    /// reported by the next verb that *does* carry a status — every write-path
    /// verb, and `CLOSE` — as `30`. It is never cleared: once the container's
    /// durability is in doubt, nothing later restores that confidence.
    io_failed: bool,
}

/// An undoable mutation recorded since the last `COMMIT`/`OPEN`.
enum DiskUndo {
    /// A `WRITE` — undone by deleting the record (carries its primary key).
    Insert(Bytes),
    /// A `REWRITE` — undone by rewriting the prior record image.
    Update(Bytes),
    /// A `DELETE` — undone by writing the prior record image back.
    Delete(Bytes),
}

type R<T> = std::io::Result<T>;

/// The first eight bytes of the file at `path` — its container magic — or
/// `None` when it cannot be read or is shorter than that.
pub(crate) fn container_magic(path: &Path) -> Option<[u8; 8]> {
    let mut m = [0u8; 8];
    File::open(path).ok()?.read_exact(&mut m).ok()?;
    Some(m)
}

/// Whether the file at `path` is a `PRCIDXD1` container — a `STORAGE IS DISK`
/// file.
pub(crate) fn is_disk_container(path: &Path) -> bool {
    container_magic(path).is_some_and(|m| &m == MAGIC)
}

/// Every record of the `PRCIDXD1` container at `path`, in primary-key order —
/// how a `STORAGE IS MEMORY` open reads a file a `STORAGE IS DISK` program
/// wrote. `Err` carries the FILE STATUS the open failed with (39 when the
/// declared keys do not match the file's).
pub(crate) fn read_disk_container(
    path: &Path,
    record_len: usize,
    primary: &KeySpec,
    alternates: &[KeySpec],
    strict_metadata: bool,
) -> Result<Vec<Bytes>, &'static str> {
    let mut f = DiskIndexedFile::new(path, record_len, primary.clone(), alternates.to_vec());
    f.set_strict_metadata(strict_metadata);
    let st = f.open(OpenMode::Input);
    if st != status::OK {
        return Err(st);
    }
    let mut records = Vec::new();
    while let (Some(rec), _) = f.read_seq(ReadDir::Next) {
        records.push(rec);
    }
    f.close();
    Ok(records)
}

/// For each alternate key WITH DUPLICATES, the primary keys of the
/// `PRCIDXD1` container at `path` in that alternate's order — duplicates in
/// the order they joined their set. Empty for an alternate without
/// duplicates, whose order the value alone decides. How a `STORAGE IS MEMORY`
/// open recovers the join order [`read_disk_container`] cannot carry.
pub(crate) fn read_disk_container_join_order(
    path: &Path,
    record_len: usize,
    primary: &KeySpec,
    alternates: &[KeySpec],
) -> Result<Vec<Vec<Bytes>>, &'static str> {
    let mut out = vec![Vec::new(); alternates.len()];
    if alternates.iter().all(|ks| !ks.duplicates) {
        return Ok(out);
    }
    let mut f = DiskIndexedFile::new(path, record_len, primary.clone(), alternates.to_vec());
    f.set_strict_metadata(false);
    let st = f.open(OpenMode::Input);
    if st != status::OK {
        return Err(st);
    }
    for (i, ks) in alternates.iter().enumerate() {
        if !ks.duplicates {
            continue;
        }
        f.set_key_of_reference(i + 1);
        f.cursor = None;
        while let (Some(rec), _) = f.read_seq(ReadDir::Next) {
            out[i].push(primary.key_of(&rec));
        }
    }
    f.close();
    Ok(out)
}

/// Write `records` as a complete `PRCIDXD1` container at `path`, replacing
/// whatever is there — how a file changes storage mode without losing a record.
///
/// Written to a sibling file first and renamed over `path`, so a failure part
/// way never leaves a half-written file where the old one was. The replaced
/// container's undo journal goes with it: it describes pages that no longer
/// exist, and applying it would turn the new file back into the old one's shape.
pub(crate) fn write_disk_container(
    path: &Path,
    record_len: usize,
    primary: &KeySpec,
    alternates: &[KeySpec],
    key_names: &[Option<String>],
    compressing: bool,
    definition: Option<&str>,
    records: &[Bytes],
) -> std::io::Result<()> {
    write_disk_container_in_join_order(
        path,
        record_len,
        primary,
        alternates,
        key_names,
        compressing,
        definition,
        records,
        None,
    )
}

/// [`write_disk_container`], with `alt_seqs[n][i]` the join sequence record
/// `n`'s entry in alternate `i` takes. Duplicates of an alternate value come
/// back in ascending sequence, so a caller that kept the order its entries
/// joined their sets keeps it across the save — written in primary-key order,
/// a record's write position says nothing about when it joined a set.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_disk_container_in_join_order(
    path: &Path,
    record_len: usize,
    primary: &KeySpec,
    alternates: &[KeySpec],
    key_names: &[Option<String>],
    compressing: bool,
    definition: Option<&str>,
    records: &[Bytes],
    alt_seqs: Option<&[Vec<u64>]>,
) -> std::io::Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".convert");
    let tmp = PathBuf::from(tmp);
    let fail = |what: &str, st: &str| {
        std::io::Error::other(format!("{what} {} failed with status {st}", tmp.display()))
    };
    let mut f = DiskIndexedFile::new(&tmp, record_len, primary.clone(), alternates.to_vec());
    f.set_key_names(key_names.to_vec());
    f.set_compressing(compressing);
    f.set_definition(definition.map(str::to_owned));
    let st = f.open(OpenMode::Output);
    if st != status::OK {
        return Err(fail("OPEN OUTPUT", st));
    }
    let st = f.bulk_load(records, alt_seqs);
    if st != status::OK {
        f.close();
        let _ = std::fs::remove_file(&tmp);
        return Err(fail("WRITE", st));
    }
    let st = f.close();
    if st != status::OK {
        return Err(fail("CLOSE", st));
    }
    std::fs::rename(&tmp, path)?;
    let mut journal = path.as_os_str().to_owned();
    journal.push(".jrn");
    match std::fs::remove_file(journal) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

impl DiskIndexedFile {
    pub fn new(
        path: impl AsRef<Path>,
        record_len: usize,
        primary: KeySpec,
        alternates: Vec<KeySpec>,
    ) -> Self {
        let n = alternates.len();
        DiskIndexedFile {
            path: path.as_ref().to_path_buf(),
            file: None,
            record_len,
            primary,
            alternates,
            key_names: Vec::new(),
            strict_metadata: true,
            compressing: false,
            definition: None,
            meta_page: 0,
            meta_len: 0,
            meta_crc: 0,
            open: None,
            kor: 0,
            cursor: None,
            current: None,
            next_page_id: 1,
            free_list_head: 0,
            record_count: 0,
            next_alt_seq: 0,
            data_tail: 0,
            primary_root: 0,
            alt_roots: vec![0; n],
            dir_head: 0,
            undo: Vec::new(),
            dirty: std::collections::BTreeMap::new(),
            undo_pages: Vec::new(),
            op_dirty: std::collections::BTreeMap::new(),
            op_undo: Vec::new(),
            dir_cache: Vec::new(),
            in_tx: false,
            in_op: false,
            op_snapshot: None,
            jrn_live: false,
            spill_at: CHECKPOINT_PAGES,
            jrn_file: None,
            jrn_orig_pages: 0,
            jrn_ids: std::collections::HashSet::new(),
            jrn_records: 0,
            jrn_seq: 0,
            dir_root: 0,
            dir_height: 0,
            dir_count: 0,
            pending_migration: None,
            input_copy: None,
            tx_replay: false,
            io_failed: false,
        }
    }

    pub fn set_key_names(&mut self, names: Vec<Option<String>>) {
        self.key_names = names;
    }
    pub fn set_strict_metadata(&mut self, strict: bool) {
        self.strict_metadata = strict;
    }
    pub fn set_compressing(&mut self, on: bool) {
        self.compressing = on;
    }
    /// The FD text of the records, as the program that opens the file declares
    /// it. Empty text is no definition.
    pub fn set_definition(&mut self, text: Option<String>) {
        self.definition = text.filter(|t| !t.trim().is_empty());
    }
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }
    pub fn set_key_of_reference(&mut self, kor: usize) {
        self.kor = kor.min(self.alternates.len());
    }

    // ── Pager ───────────────────────────────────────────────────────────────

    fn file_mut(&mut self) -> &mut File {
        self.file.as_mut().expect("file open")
    }

    /// Read a page as the caller must see it: this operation's own
    /// uncommitted write, else the transaction's, else what is on disk.
    fn read_page(&mut self, id: u64) -> R<Vec<u8>> {
        if let Some(p) = self.op_dirty.get(&id) {
            return Ok(p.clone());
        }
        if let Some(p) = self.dirty.get(&id) {
            return Ok(p.clone());
        }
        self.read_page_raw(id)
    }

    /// Read a page straight from the container, ignoring the write set. Used
    /// by journalling and recovery, which must see what is actually on disk.
    fn read_page_raw(&mut self, id: u64) -> R<Vec<u8>> {
        let f = self.file_mut();
        f.seek(SeekFrom::Start(id * PAGE_SIZE as u64))?;
        let mut buf = vec![0u8; PAGE_SIZE];
        // A page allocated past EOF reads as zeros.
        let mut filled = 0;
        while filled < PAGE_SIZE {
            match f.read(&mut buf[filled..]) {
                Ok(0) => break,
                Ok(n) => filled += n,
                Err(e) => return Err(e),
            }
        }
        Ok(buf)
    }

    /// Write a page.
    ///
    /// Inside an operation the page is held in the write set and its previous
    /// image recorded, so nothing reaches the container before the journal
    /// that can undo it. Outside one — `OPEN OUTPUT`, conversion — the write
    /// goes straight through, as it always did.
    fn write_page(&mut self, id: u64, buf: &[u8]) -> R<()> {
        debug_assert!(buf.len() <= PAGE_SIZE);
        let mut page = vec![0u8; PAGE_SIZE];
        page[..buf.len()].copy_from_slice(buf);
        // No directory page this engine changes may survive in the memo.
        self.dir_cache_clear();
        if self.in_op {
            // The undo image is what the *container* holds, so it is taken
            // once, the first time a page is touched after a commit point —
            // not again by a later operation in the same transaction.
            if !self.op_dirty.contains_key(&id) && !self.dirty.contains_key(&id) && self.needs_undo_image(id) {
                let old = self.read_page_raw(id)?;
                self.op_undo.push((id, old));
            }
            self.op_dirty.insert(id, page);
            return Ok(());
        }
        if self.in_tx {
            if !self.dirty.contains_key(&id) && self.needs_undo_image(id) {
                let old = self.read_page_raw(id)?;
                self.undo_pages.push((id, old));
            }
            self.dirty.insert(id, page);
            return Ok(());
        }
        self.write_page_raw(id, &page)
    }

    fn write_page_raw(&mut self, id: u64, page: &[u8]) -> R<()> {
        self.dir_cache_clear();
        let f = self.file_mut();
        f.seek(SeekFrom::Start(id * PAGE_SIZE as u64))?;
        f.write_all(page)
    }

    /// Write every page of `pages` but the header, neighbours together.
    fn write_pages_raw(&mut self, pages: &std::collections::BTreeMap<u64, Vec<u8>>) -> R<()> {
        self.dir_cache_clear();
        let f = self.file_mut();
        let mut run: Vec<u8> = Vec::new();
        let mut first = 0;
        for (id, page) in pages.range(1..) {
            let next = first + (run.len() / PAGE_SIZE) as u64;
            if !run.is_empty() && (*id != next || run.len() >= WRITE_RUN) {
                f.seek(SeekFrom::Start(first * PAGE_SIZE as u64))?;
                f.write_all(&run)?;
                run.clear();
            }
            if run.is_empty() {
                first = *id;
            }
            run.extend_from_slice(page);
        }
        if !run.is_empty() {
            f.seek(SeekFrom::Start(first * PAGE_SIZE as u64))?;
            f.write_all(&run)?;
        }
        Ok(())
    }

    fn sync(&mut self) -> R<()> {
        match self.file.as_mut() {
            Some(f) => f.sync_all(),
            None => Ok(()),
        }
    }

    fn alloc_page(&mut self) -> R<u64> {
        if self.free_list_head != 0 {
            let id = self.free_list_head;
            let p = self.read_page(id)?;
            self.free_list_head = u64::from_le_bytes(p[1..9].try_into().unwrap());
            self.write_page(id, &[0u8; 16])?; // wipe
            Ok(id)
        } else {
            let id = self.next_page_id;
            self.next_page_id += 1;
            self.write_page(id, &[0u8; 16])?; // extend file
            Ok(id)
        }
    }

    fn free_page(&mut self, id: u64) -> R<()> {
        let mut p = vec![0u8; 16];
        p[0] = 0; // type unused
        p[1..9].copy_from_slice(&self.free_list_head.to_le_bytes());
        self.write_page(id, &p)?;
        self.free_list_head = id;
        Ok(())
    }

    // ── The transaction journal ──────────────────────────────────────────────
    //
    // One `WRITE`, `REWRITE` or `DELETE` touches several pages — a data page,
    // one B+tree leaf per key, sometimes a split, a directory leaf, the header.
    // Interrupted between any two of those writes the container was left
    // structurally wrong, with no way to tell: pages restructured on disk while
    // the roots, the free list and the record count still described the file as
    // it had been.
    //
    // So a transaction's pages are held back until the **previous** image of
    // every one of them is on disk in `<container>.jrn`, and only then written.
    // The journal is made durable first; the pages, then the header, follow; and
    // **removing the journal is the commit point**, not the header write. A
    // crash anywhere before that removal is undone in full — header included —
    // which is the only placement that never leaves the container in a state no
    // header describes.
    //
    // For a transaction that fits the write set that is the whole story: one
    // journal, written, used and removed inside one commit. A transaction that
    // does *not* fit — a batch that writes thousands of records before the
    // program's `COMMIT` — used to be committed in slices of
    // [`CHECKPOINT_PAGES`], so a crash found every slice but the last durable
    // though the program had never committed them. Now a slice is a **spill**
    // ([`Self::tx_spill`]): the pages reach the container, still behind their
    // journal, and the journal stays until the program commits. Whatever a
    // crash finds in the container, recovery puts it back to what it held when
    // the transaction began — which is the last `COMMIT`, or the `OPEN`.
    //
    // What the journal holds is the image each page had *when the transaction
    // began*, once. A page the transaction added (past the end of the container
    // as it was) needs none — recovery cuts the file back to its original
    // length — so a bulk load, which mostly appends, keeps a small journal.

    fn journal_path(&self) -> PathBuf {
        let mut s = self.path.clone().into_os_string();
        s.push(".jrn");
        PathBuf::from(s)
    }

    /// Whether the first change to page `id` in this transaction needs its
    /// original image kept.
    ///
    /// Before the journal is live every page does (those past the end of the
    /// container are dropped when it is created). Once it is, only a page that
    /// was in the container when the transaction began and is not in the
    /// journal yet: a page this transaction added needs none, and one it
    /// already journaled must not be journaled again from the intermediate
    /// state a spill left on disk.
    fn needs_undo_image(&self, id: u64) -> bool {
        !self.jrn_live || (id < self.jrn_orig_pages && !self.jrn_ids.contains(&id))
    }

    /// The container's length now, in pages.
    fn disk_pages(&mut self) -> R<u64> {
        Ok(self.file_mut().metadata()?.len().div_ceil(PAGE_SIZE as u64))
    }

    fn journal_slot(seq: u64, pages: u64, certified: u64) -> [u8; JRN2_SLOT] {
        let mut b = [0u8; JRN2_SLOT];
        b[0..8].copy_from_slice(&seq.to_le_bytes());
        b[8..16].copy_from_slice(&pages.to_le_bytes());
        b[16..24].copy_from_slice(&certified.to_le_bytes());
        let sum = crate::indexed::crc32(&b[..24]);
        b[24..28].copy_from_slice(&sum.to_le_bytes());
        b
    }

    fn journal_record(buf: &mut Vec<u8>, id: u64, img: &[u8]) {
        buf.extend_from_slice(&id.to_le_bytes());
        buf.extend_from_slice(&crate::indexed::crc32(img).to_le_bytes());
        buf.extend_from_slice(img);
    }

    /// Create the journal and make it durable: the images the container holds
    /// now of the pages about to change, before any of them is written.
    ///
    /// With `long_lived` the journal is kept open and stays after this commit
    /// point (a spill); otherwise it is the one-shot journal of a commit that
    /// fits, removed by [`Self::journal_finish`].
    fn journal_create(&mut self, undo: &[(u64, Vec<u8>)], long_lived: bool) -> R<()> {
        let pages = self.disk_pages()?;
        let kept: Vec<&(u64, Vec<u8>)> = undo.iter().filter(|(id, _)| *id < pages).collect();
        let mut b = Vec::with_capacity(JRN2_HEAD + kept.len() * JRN_REC);
        b.extend_from_slice(JRN2_MAGIC);
        b.extend_from_slice(&Self::journal_slot(2, pages, 0));
        b.extend_from_slice(&[0u8; JRN2_SLOT]);
        for (id, img) in &kept {
            Self::journal_record(&mut b, *id, img);
        }
        let jp = self.journal_path();
        let mut f = OpenOptions::new().create(true).read(true).write(true).truncate(true).open(&jp)?;
        f.write_all(&b)?;
        f.sync_all()?;
        if long_lived {
            // This journal must survive a crash long after the call that made it, so
            // its directory entry has to be as durable as its contents.
            sync_dir(&jp);
            self.jrn_ids.extend(kept.iter().map(|(id, _)| *id));
            self.jrn_records = kept.len() as u64;
            self.jrn_orig_pages = pages;
            self.jrn_seq = 2;
            self.jrn_file = Some(f);
            self.jrn_live = true;
        }
        Ok(())
    }

    /// Add the original images of pages first changed since the last spill.
    fn journal_append(&mut self, undo: &[(u64, Vec<u8>)]) -> R<()> {
        if undo.is_empty() {
            return Ok(());
        }
        let mut b = Vec::with_capacity(undo.len() * JRN_REC);
        for (id, img) in undo {
            Self::journal_record(&mut b, *id, img);
        }
        let at = JRN2_HEAD as u64 + self.jrn_records * JRN_REC as u64;
        let f = self.jrn_file.as_mut().ok_or_else(|| corrupt("the transaction journal is not open"))?;
        f.seek(SeekFrom::Start(at))?;
        f.write_all(&b)?;
        f.sync_all()?;
        self.jrn_records += undo.len() as u64;
        self.jrn_ids.extend(undo.iter().map(|(id, _)| *id));
        Ok(())
    }

    /// Declare every record appended so far to be durable. Written into the
    /// slot the newer one is *not*, and only after the records are on disk and
    /// before the container is touched for them — so a journal found later with
    /// fewer valid records than it certified has been truncated or damaged, and
    /// is refused rather than half-replayed.
    fn journal_certify(&mut self) -> R<()> {
        self.jrn_seq += 1;
        let slot = Self::journal_slot(self.jrn_seq, self.jrn_orig_pages, self.jrn_records);
        let at = 8 + (self.jrn_seq & 1) * JRN2_SLOT as u64;
        let f = self.jrn_file.as_mut().ok_or_else(|| corrupt("the transaction journal is not open"))?;
        f.seek(SeekFrom::Start(at))?;
        f.write_all(&slot)?;
        f.sync_all()
    }

    /// Remove the journal — the commit point of the transaction it describes.
    fn journal_finish(&mut self) -> R<()> {
        let was_long_lived = self.jrn_live;
        self.jrn_reset();
        self.journal_clear()?;
        if was_long_lived {
            // A long transaction's journal coming back after a power loss would
            // undo all of it, so the removal is made durable too.
            sync_dir(&self.journal_path());
        }
        Ok(())
    }

    /// Forget the journal in memory. The file, if there is one, is not touched.
    fn jrn_reset(&mut self) {
        self.jrn_live = false;
        self.jrn_file = None;
        self.jrn_orig_pages = 0;
        self.jrn_ids.clear();
        self.jrn_records = 0;
        self.jrn_seq = 0;
        self.spill_at = CHECKPOINT_PAGES;
    }

    /// Remove the journal file.
    fn journal_clear(&mut self) -> R<()> {
        match std::fs::remove_file(self.journal_path()) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        }
    }

    /// Undo a transaction a crash interrupted, if there is one.
    ///
    /// Runs before the header is read, because the header is one of the pages
    /// it may have to put back.
    fn journal_recover(&mut self) -> R<()> {
        let jp = self.journal_path();
        let Ok(b) = std::fs::read(&jp) else {
            return Ok(());
        };
        if b.len() >= 8 && &b[0..8] == JRN2_MAGIC {
            return self.journal_recover_v2(&jp, &b);
        }
        self.journal_recover_v1(&jp, &b)
    }

    /// Recover from a transaction journal (`PRCJRN02`).
    ///
    /// Every valid record, from the first, is put back, newest first, and the
    /// container is cut to the length it had. A record that is torn — short, or
    /// failing its checksum — ends the list: the journal is made durable before
    /// the container is touched for the records in it, so a torn tail only ever
    /// describes pages that were never written. What may *not* happen is a
    /// journal that holds fewer valid records than it certified: those were
    /// durable, and the container may depend on them, so the open fails with 90
    /// and leaves both files as they are.
    fn journal_recover_v2(&mut self, jp: &Path, b: &[u8]) -> R<()> {
        let slot = |i: usize| -> Option<(u64, u64, u64)> {
            let o = 8 + i * JRN2_SLOT;
            let s = b.get(o..o + JRN2_SLOT)?;
            let sum = u32::from_le_bytes(s[24..28].try_into().unwrap());
            (crate::indexed::crc32(&s[..24]) == sum).then(|| {
                (
                    u64::from_le_bytes(s[0..8].try_into().unwrap()),
                    u64::from_le_bytes(s[8..16].try_into().unwrap()),
                    u64::from_le_bytes(s[16..24].try_into().unwrap()),
                )
            })
        };
        let Some((_, pages, certified)) = [slot(0), slot(1)].into_iter().flatten().max_by_key(|s| s.0) else {
            // No readable slot. A journal that stopped before its first slot
            // reached the disk — cut short, or length without contents, as a
            // file system leaves a file it had not yet written — proves the
            // container was never touched. Anything else is damage.
            if b.len() < JRN2_HEAD || b[8..JRN2_HEAD].iter().all(|&x| x == 0) {
                let _ = std::fs::remove_file(jp);
                return Ok(());
            }
            return Err(corrupt("the recovery journal's header is damaged"));
        };
        let mut images = Vec::new();
        let mut o = JRN2_HEAD;
        while o + JRN_REC <= b.len() {
            let id = u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            let sum = u32::from_le_bytes(b[o + 8..o + 12].try_into().unwrap());
            let img = &b[o + 12..o + JRN_REC];
            if crate::indexed::crc32(img) != sum {
                break;
            }
            images.push((id, img.to_vec()));
            o += JRN_REC;
        }
        if (images.len() as u64) < certified {
            return Err(corrupt(&format!(
                "the recovery journal holds {} valid page images but certified {certified}",
                images.len()
            )));
        }
        for (id, img) in images.iter().rev() {
            self.write_page_raw(*id, img)?;
        }
        // Pages the transaction added are cut away with it.
        if self.disk_pages()? > pages {
            self.file_mut().set_len(pages * PAGE_SIZE as u64)?;
        }
        self.sync()?;
        std::fs::remove_file(jp)?;
        sync_dir(jp);
        Ok(())
    }

    /// Recover from an undo journal in the form written until 1.91.176
    /// (`PRCJRN01`): a count and that many page images, written whole before a
    /// commit point.
    ///
    /// A journal that is short, or any of whose records fails its checksum, is
    /// **discarded without undoing anything** — and that is not a compromise
    /// but the correct answer. The container is not touched until the whole
    /// journal is on disk, so an incomplete journal proves the operation never
    /// began writing. A complete one is replayed whole; restoring a page that
    /// was never modified writes back the bytes already there.
    fn journal_recover_v1(&mut self, jp: &Path, b: &[u8]) -> R<()> {
        const REC: usize = JRN_REC;
        // The record count comes from a file a crash may have left in any
        // state, so it is not trusted before it is checked: computing the
        // expected length from a corrupt count overflows, and the wrapped
        // result can pass for a plausible length and then index past the end
        // of the buffer. Checked arithmetic in `u64` turns every such file into
        // "not complete", which is already the right answer for it.
        let count = if b.len() >= 16 && &b[0..8] == JRN_MAGIC {
            u64::from_le_bytes(b[8..16].try_into().unwrap())
        } else {
            let _ = std::fs::remove_file(jp);
            return Ok(());
        };
        let complete = count
            .checked_mul(REC as u64)
            .and_then(|n| n.checked_add(16))
            .is_some_and(|need| b.len() as u64 >= need);
        if !complete {
            let _ = std::fs::remove_file(jp);
            return Ok(());
        }
        // Proven in range by `complete`: count * REC + 16 <= b.len().
        let count = count as usize;
        let mut images = Vec::with_capacity(count);
        for n in 0..count {
            let o = 16 + n * REC;
            let id = u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
            let sum = u32::from_le_bytes(b[o + 8..o + 12].try_into().unwrap());
            let img = &b[o + 12..o + 12 + PAGE_SIZE];
            if crate::indexed::crc32(img) != sum {
                // A torn record means the journal was still being written, so
                // the container was never touched. Nothing to put back.
                let _ = std::fs::remove_file(jp);
                return Ok(());
            }
            images.push((id, img.to_vec()));
        }
        for (id, img) in images.iter().rev() {
            self.write_page_raw(*id, img)?;
        }
        self.sync()?;
        std::fs::remove_file(jp)?;
        Ok(())
    }

    // ── Operation boundaries ─────────────────────────────────────────────────

    fn header_state(&self) -> HeaderState {
        HeaderState {
            next_page_id: self.next_page_id,
            free_list_head: self.free_list_head,
            record_count: self.record_count,
            data_tail: self.data_tail,
            primary_root: self.primary_root,
            alt_roots: self.alt_roots.clone(),
            dir_root: self.dir_root,
            dir_height: self.dir_height,
            dir_count: self.dir_count,
            next_alt_seq: self.next_alt_seq,
        }
    }

    fn restore_header_state(&mut self, s: HeaderState) {
        self.next_page_id = s.next_page_id;
        self.free_list_head = s.free_list_head;
        self.record_count = s.record_count;
        self.data_tail = s.data_tail;
        self.primary_root = s.primary_root;
        self.alt_roots = s.alt_roots;
        self.dir_root = s.dir_root;
        self.dir_height = s.dir_height;
        self.dir_count = s.dir_count;
        self.next_alt_seq = s.next_alt_seq;
    }

    fn op_begin(&mut self) {
        self.op_dirty.clear();
        self.op_undo.clear();
        self.op_snapshot = Some(self.header_state());
        self.in_op = true;
        self.in_tx = true;
    }

    /// Discard the operation in flight. Nothing it wrote ever left memory, and
    /// it is layered over the transaction's own write set, so the rest of the
    /// transaction is untouched — only the header fields need putting back.
    fn op_abort(&mut self) {
        self.in_op = false;
        self.op_dirty.clear();
        self.op_undo.clear();
        if let Some(s) = self.op_snapshot.take() {
            self.restore_header_state(s);
        }
    }

    /// End an operation according to the status it produced.
    ///
    /// A successful operation folds into the transaction; a failed one is
    /// dropped. The transaction reaches the disk at the next commit point, or
    /// at a spill, which this forces once the write set has grown to
    /// [`Self::spill_at`].
    fn op_finish(&mut self, st: &'static str) -> &'static str {
        self.in_op = false;
        if st != status::OK && st != status::DUP_ALT_OK {
            self.op_abort();
            return st;
        }
        self.op_snapshot = None;
        for (id, img) in std::mem::take(&mut self.op_undo) {
            self.undo_pages.push((id, img));
        }
        for (id, page) in std::mem::take(&mut self.op_dirty) {
            self.dirty.insert(id, page);
        }
        if self.dirty.len() >= self.spill_at {
            if self.tx_spill().is_err() {
                self.io_failed = true;
                return status::IO_ERROR;
            }
        }
        st
    }

    /// A checkpoint inside a transaction the program has not committed.
    ///
    /// The write set is journaled and written to the container, so memory stays
    /// bounded — but the journal is **kept**: from here to the program's
    /// `COMMIT` a crash is undone back to what the container held when the
    /// transaction began, not forward to the last slice that happened to reach
    /// the disk. See the notes on the transaction journal.
    fn tx_spill(&mut self) -> R<()> {
        self.tx_flush(true)
    }

    /// A commit point: journal, pages, header, remove the journal.
    ///
    /// Removing the journal is what makes the transaction durable. Up to that
    /// moment a crash undoes every page of it, header included, so the
    /// container is never left in a state no header describes.
    fn tx_commit(&mut self) -> R<()> {
        self.tx_flush(false)
    }

    /// Put the write set into the container behind a journal that can undo it;
    /// with `spill` leave the journal in place, otherwise remove it.
    fn tx_flush(&mut self, spill: bool) -> R<()> {
        if !self.in_tx && !self.jrn_live {
            return Ok(());
        }
        debug_assert!(!self.in_op, "a commit point cannot fall inside an operation");
        if self.in_tx {
            // Written while the transaction is still collecting, so page 0's
            // previous image joins the journal like any other page.
            self.write_header()?;
            self.in_tx = false;
        }
        let dirty = std::mem::take(&mut self.dirty);
        let undo = std::mem::take(&mut self.undo_pages);
        if dirty.is_empty() && !self.jrn_live {
            return Ok(());
        }
        if !dirty.is_empty() {
            if self.jrn_live {
                if !undo.is_empty() {
                    self.journal_append(&undo)?;
                    self.journal_certify()?;
                }
            } else if spill {
                self.journal_create(&undo, true)?;
                self.journal_certify()?;
            } else {
                self.journal_create(&undo, false)?;
            }
            self.write_pages_raw(&dirty)?;
            if let Some(page) = dirty.get(&0) {
                self.write_page_raw(0, page)?;
            }
        }
        if spill {
            // Not synced: a crash puts the container back from the journal,
            // which is on disk already, whatever part of these pages got there.
            self.spill_at = (self.spill_at * 2).min(CHECKPOINT_PAGES_MAX);
            Ok(())
        } else {
            // The pages of every spill too, before the journal that can undo
            // them goes.
            self.sync()?;
            self.journal_finish()
        }
    }

    // ── The RecordId directory ───────────────────────────────────────────────

    /// How many RecordIds a directory page at `level` covers.
    ///
    /// Saturating: past level 7 a page already covers more than a `u64` holds,
    /// and "covers everything" is the answer the callers want there.
    fn dir_span(level: u8) -> u64 {
        let mut s = DIR_LEAF_FAN;
        for _ in 0..level {
            s = s.saturating_mul(DIR_IDX_FAN);
        }
        s
    }

    /// Verify a directory page is the one the descent expected.
    ///
    /// A wrong child pointer, a page recycled underneath a reader, or a file
    /// truncated mid-write all show up here rather than as a plausible-looking
    /// record location. Reading page 0 as a directory page also lands here,
    /// since its first byte is `P` of `PRCIDXD1`, never a page tag.
    fn dir_check(p: &[u8], tag: u8, level: u8, first: u64) -> R<()> {
        if p.len() < DIR_HDR {
            return Err(corrupt("directory page shorter than its header"));
        }
        let got_first = u64::from_le_bytes(p[4..12].try_into().unwrap());
        if p[0] != tag || p[1] != level || got_first != first {
            return Err(corrupt(&format!(
                "directory page is tag {} level {} first {}, expected tag {tag} level {level} first {first}",
                p[0], p[1], got_first
            )));
        }
        Ok(())
    }

    /// Allocate an empty directory page covering `[first, first + span(level))`.
    fn dir_new_page(&mut self, level: u8, first: u64) -> R<u64> {
        let id = self.alloc_page()?;
        self.write_page(id, &Self::dir_page_image(level, first))?;
        Ok(id)
    }

    /// An empty directory page covering `[first, first + span(level))`.
    fn dir_page_image(level: u8, first: u64) -> Vec<u8> {
        let mut b = vec![0u8; PAGE_SIZE];
        b[0] = if level == 0 { PT_DIR } else { PT_DIRIDX };
        b[1] = level;
        b[4..12].copy_from_slice(&first.to_le_bytes());
        b
    }

    fn dir_decode(p: &[u8], off: usize) -> RecLoc {
        RecLoc {
            kind: p[off],
            slot: u16::from_le_bytes([p[off + 2], p[off + 3]]),
            len: u32::from_le_bytes(p[off + 4..off + 8].try_into().unwrap()),
            page: u64::from_le_bytes(p[off + 8..off + 16].try_into().unwrap()),
        }
    }

    fn dir_encode(p: &mut [u8], off: usize, loc: RecLoc) {
        p[off] = loc.kind;
        p[off + 1] = 0;
        p[off + 2..off + 4].copy_from_slice(&loc.slot.to_le_bytes());
        p[off + 4..off + 8].copy_from_slice(&loc.len.to_le_bytes());
        p[off + 8..off + 16].copy_from_slice(&loc.page.to_le_bytes());
    }

    /// Where a live record with this RecordId is, or [`RecLoc::FREE`].
    ///
    /// A RecordId that was never allocated, and one whose record has been
    /// deleted, both answer `FREE` — the caller cannot tell them apart and has
    /// no reason to.
    /// Empty the descent memo. Called by every write, by `OPEN` and by `CLOSE`,
    /// and the place for the shared-lock protocol to call when a reader's view
    /// of the container may have moved underneath it.
    fn dir_cache_clear(&mut self) {
        self.dir_cache.clear();
    }

    /// The position of a directory page in the memo, reading it in if absent.
    ///
    /// Returns an index rather than the page so the caller can borrow the bytes
    /// without copying them — a 4 KiB clone per level per record is most of what
    /// this memo exists to remove.
    fn dir_page(&mut self, id: u64) -> R<usize> {
        if let Some(i) = self.dir_cache.iter().position(|(p, _)| *p == id) {
            return Ok(i);
        }
        let page = self.read_page(id)?;
        if self.dir_cache.len() >= DIR_CACHE_MAX {
            self.dir_cache.remove(0);
        }
        self.dir_cache.push((id, page));
        Ok(self.dir_cache.len() - 1)
    }

    fn dir_get(&mut self, recid: u64) -> R<RecLoc> {
        if self.dir_root == 0 || self.dir_height == 0 || recid >= self.dir_count {
            return Ok(RecLoc::FREE);
        }
        let mut pid = self.dir_root;
        let mut level = self.dir_height - 1;
        let mut first = 0u64;
        while level > 0 {
            let child_span = Self::dir_span(level - 1);
            let i = ((recid - first) / child_span) as usize;
            let off = DIR_HDR + i * 8;
            let slot = self.dir_page(pid)?;
            let p = &self.dir_cache[slot].1;
            Self::dir_check(p, PT_DIRIDX, level, first)?;
            let child = u64::from_le_bytes(p[off..off + 8].try_into().unwrap());
            if child == 0 {
                // A hole: every RecordId under this subtree is unallocated.
                return Ok(RecLoc::FREE);
            }
            first += i as u64 * child_span;
            pid = child;
            level -= 1;
        }
        let slot = self.dir_page(pid)?;
        let p = &self.dir_cache[slot].1;
        Self::dir_check(p, PT_DIR, 0, first)?;
        Ok(Self::dir_decode(p, DIR_HDR + (recid - first) as usize * DIR_ENTRY))
    }

    /// Record where `recid` lives, creating whatever pages the path needs.
    ///
    /// Growth is additive only. A root that no longer covers `recid` gains a
    /// new level **above** it, so every existing page keeps its contents, its
    /// page id and the range it covers — nothing a concurrent reader may be
    /// looking at moves or changes meaning.
    fn dir_set(&mut self, recid: u64, loc: RecLoc) -> R<()> {
        if self.dir_root == 0 {
            self.dir_root = self.dir_new_page(0, 0)?;
            self.dir_height = 1;
        }
        while Self::dir_span(self.dir_height - 1) <= recid {
            let level = self.dir_height;
            let root = self.dir_new_page(level, 0)?;
            let mut p = self.read_page(root)?;
            p[DIR_HDR..DIR_HDR + 8].copy_from_slice(&self.dir_root.to_le_bytes());
            self.write_page(root, &p)?;
            self.dir_root = root;
            self.dir_height = level + 1;
        }
        let mut pid = self.dir_root;
        let mut level = self.dir_height - 1;
        let mut first = 0u64;
        while level > 0 {
            let mut p = self.read_page(pid)?;
            Self::dir_check(&p, PT_DIRIDX, level, first)?;
            let child_span = Self::dir_span(level - 1);
            let i = ((recid - first) / child_span) as usize;
            let off = DIR_HDR + i * 8;
            let mut child = u64::from_le_bytes(p[off..off + 8].try_into().unwrap());
            first += i as u64 * child_span;
            if child == 0 {
                child = self.dir_new_page(level - 1, first)?;
                p[off..off + 8].copy_from_slice(&child.to_le_bytes());
                self.write_page(pid, &p)?;
            }
            pid = child;
            level -= 1;
        }
        let mut p = self.read_page(pid)?;
        Self::dir_check(&p, PT_DIR, 0, first)?;
        Self::dir_encode(&mut p, DIR_HDR + (recid - first) as usize * DIR_ENTRY, loc);
        self.write_page(pid, &p)
    }

    // ── B+tree node (de)serialization ────────────────────────────────────────

    fn load_node(&mut self, id: u64) -> R<Node> {
        let p = self.read_page(id)?;
        match p[0] {
            PT_LEAF => {
                let count = u16::from_le_bytes([p[1], p[2]]) as usize;
                let next = u64::from_le_bytes(p[3..11].try_into().unwrap());
                let prev = u64::from_le_bytes(p[11..19].try_into().unwrap());
                let mut i = 19;
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let kl = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
                    i += 2;
                    let k = p[i..i + kl].to_vec();
                    i += kl;
                    let v = u64::from_le_bytes(p[i..i + 8].try_into().unwrap());
                    i += 8;
                    entries.push((k, v));
                }
                Ok(Node::Leaf {
                    next,
                    prev,
                    entries,
                })
            }
            PT_INTERNAL => {
                let count = u16::from_le_bytes([p[1], p[2]]) as usize;
                let child0 = u64::from_le_bytes(p[3..11].try_into().unwrap());
                let mut i = 11;
                let mut entries = Vec::with_capacity(count);
                for _ in 0..count {
                    let kl = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
                    i += 2;
                    let k = p[i..i + kl].to_vec();
                    i += kl;
                    let c = u64::from_le_bytes(p[i..i + 8].try_into().unwrap());
                    i += 8;
                    entries.push((k, c));
                }
                Ok(Node::Internal { child0, entries })
            }
            other => Err(corrupt(&format!("bad node type {other} at page {id}"))),
        }
    }

    fn store_node(&mut self, id: u64, node: &Node) -> R<()> {
        let mut buf = Vec::with_capacity(PAGE_SIZE);
        match node {
            Node::Leaf {
                next,
                prev,
                entries,
            } => {
                buf.push(PT_LEAF);
                buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
                buf.extend_from_slice(&next.to_le_bytes());
                buf.extend_from_slice(&prev.to_le_bytes());
                for (k, v) in entries {
                    buf.extend_from_slice(&(k.len() as u16).to_le_bytes());
                    buf.extend_from_slice(k);
                    buf.extend_from_slice(&v.to_le_bytes());
                }
            }
            Node::Internal { child0, entries } => {
                buf.push(PT_INTERNAL);
                buf.extend_from_slice(&(entries.len() as u16).to_le_bytes());
                buf.extend_from_slice(&child0.to_le_bytes());
                for (k, c) in entries {
                    buf.extend_from_slice(&(k.len() as u16).to_le_bytes());
                    buf.extend_from_slice(k);
                    buf.extend_from_slice(&c.to_le_bytes());
                }
            }
        }
        self.write_page(id, &buf)
    }

    fn new_leaf(&mut self, next: u64, prev: u64) -> R<u64> {
        let id = self.alloc_page()?;
        self.store_node(
            id,
            &Node::Leaf {
                next,
                prev,
                entries: Vec::new(),
            },
        )?;
        Ok(id)
    }

    // ── B+tree operations ────────────────────────────────────────────────────

    /// The leaf of the tree at `root` that `key` belongs in, and its page.
    ///
    /// Read on the page itself: decoding each node on the way down into a list
    /// of keys was most of what a `WRITE` cost.
    fn descend(&mut self, root: u64, key: &[u8]) -> R<(u64, Vec<u8>)> {
        let mut id = root;
        loop {
            let p = self.read_page(id)?;
            match p[0] {
                PT_LEAF => return Ok((id, p)),
                PT_INTERNAL => {
                    // The child of the largest separator <= key.
                    let mut child = u64::from_le_bytes(p[3..11].try_into().unwrap());
                    for e in PageEntries::of(&p) {
                        let e = e?;
                        if e.key > key {
                            break;
                        }
                        child = e.val;
                    }
                    id = child;
                }
                other => return Err(corrupt(&format!("bad node type {other} at page {id}"))),
            }
        }
    }

    /// Insert (key → value), returning the (possibly new) root page id.
    fn bt_insert(&mut self, root: u64, key: &[u8], val: u64) -> R<u64> {
        // Nearly every insertion fits the leaf it belongs in: move the entries
        // after it along and leave the rest of the tree alone. The page is the
        // one `store_node` would have written.
        let (id, mut p) = self.descend(root, key)?;
        let (mut at, mut end) = (None, LEAF_HDR);
        for e in PageEntries::of(&p) {
            let e = e?;
            if e.key == key {
                let end = e.end;
                p[end - 8..end].copy_from_slice(&val.to_le_bytes());
                self.write_page(id, &p)?;
                return Ok(root);
            }
            if at.is_none() && e.key > key {
                at = Some(e.start);
            }
            end = e.end;
        }
        let size = 2 + key.len() + 8;
        if end + size <= PAGE_SIZE {
            let at = at.unwrap_or(end);
            p.copy_within(at..end, at + size);
            p[at..at + 2].copy_from_slice(&(key.len() as u16).to_le_bytes());
            p[at + 2..at + 2 + key.len()].copy_from_slice(key);
            p[at + size - 8..at + size].copy_from_slice(&val.to_le_bytes());
            let count = u16::from_le_bytes([p[1], p[2]]) + 1;
            p[1..3].copy_from_slice(&count.to_le_bytes());
            self.write_page(id, &p)?;
            return Ok(root);
        }
        if let Some((sep, right)) = self.insert_rec(root, key, val)? {
            // Root split — grow a new internal root.
            let id = self.alloc_page()?;
            self.store_node(
                id,
                &Node::Internal {
                    child0: root,
                    entries: vec![(sep, right)],
                },
            )?;
            Ok(id)
        } else {
            Ok(root)
        }
    }

    fn insert_rec(&mut self, id: u64, key: &[u8], val: u64) -> R<Option<(Bytes, u64)>> {
        match self.load_node(id)? {
            Node::Leaf {
                next,
                prev,
                mut entries,
            } => {
                match entries.binary_search_by(|(k, _)| k.as_slice().cmp(key)) {
                    Ok(pos) => entries[pos].1 = val, // replace
                    Err(pos) => entries.insert(pos, (key.to_vec(), val)),
                }
                let node = Node::Leaf {
                    next,
                    prev,
                    entries,
                };
                if node.fits() {
                    self.store_node(id, &node)?;
                    return Ok(None);
                }
                // Split leaf.
                let Node::Leaf {
                    next,
                    prev,
                    entries,
                } = node
                else {
                    unreachable!()
                };
                let mid = entries.len() / 2;
                let right_entries = entries[mid..].to_vec();
                let left_entries = entries[..mid].to_vec();
                let sep = right_entries[0].0.clone();
                let right_id = self.alloc_page()?;
                // left.next = right ; right.next = old next ; fix prev links.
                self.store_node(
                    id,
                    &Node::Leaf {
                        next: right_id,
                        prev,
                        entries: left_entries,
                    },
                )?;
                self.store_node(
                    right_id,
                    &Node::Leaf {
                        next,
                        prev: id,
                        entries: right_entries,
                    },
                )?;
                if next != 0 {
                    if let Node::Leaf {
                        next: nn,
                        entries: ne,
                        ..
                    } = self.load_node(next)?
                    {
                        self.store_node(
                            next,
                            &Node::Leaf {
                                next: nn,
                                prev: right_id,
                                entries: ne,
                            },
                        )?;
                    }
                }
                Ok(Some((sep, right_id)))
            }
            Node::Internal {
                child0,
                mut entries,
            } => {
                // Choose child: largest separator <= key.
                let pos = entries.partition_point(|(k, _)| k.as_slice() <= key);
                let child = if pos == 0 { child0 } else { entries[pos - 1].1 };
                if let Some((sep, right)) = self.insert_rec(child, key, val)? {
                    let ip = entries.partition_point(|(k, _)| k.as_slice() < sep.as_slice());
                    entries.insert(ip, (sep, right));
                    let node = Node::Internal { child0, entries };
                    if node.fits() {
                        self.store_node(id, &node)?;
                        return Ok(None);
                    }
                    // Split internal — promote the median key.
                    let Node::Internal { child0, entries } = node else {
                        unreachable!()
                    };
                    let mid = entries.len() / 2;
                    let median = entries[mid].clone();
                    let left_entries = entries[..mid].to_vec();
                    let right_entries = entries[mid + 1..].to_vec();
                    let right_id = self.alloc_page()?;
                    self.store_node(
                        id,
                        &Node::Internal {
                            child0,
                            entries: left_entries,
                        },
                    )?;
                    self.store_node(
                        right_id,
                        &Node::Internal {
                            child0: median.1,
                            entries: right_entries,
                        },
                    )?;
                    Ok(Some((median.0, right_id)))
                } else {
                    Ok(None)
                }
            }
        }
    }

    fn bt_search(&mut self, root: u64, key: &[u8]) -> R<Option<u64>> {
        if root == 0 {
            return Ok(None);
        }
        let (_, p) = self.descend(root, key)?;
        for e in PageEntries::of(&p) {
            let e = e?;
            if e.key >= key {
                return Ok((e.key == key).then_some(e.val));
            }
        }
        Ok(None)
    }

    /// Lazy delete: remove `key` from its leaf (no merge/rebalance).
    fn bt_delete(&mut self, root: u64, key: &[u8]) -> R<bool> {
        if root == 0 {
            return Ok(false);
        }
        let (id, mut p) = self.descend(root, key)?;
        let (mut gone, mut end) = (None, LEAF_HDR);
        for e in PageEntries::of(&p) {
            let e = e?;
            if e.key == key {
                gone = Some((e.start, e.end));
            }
            end = e.end;
        }
        let Some((from, to)) = gone else {
            return Ok(false);
        };
        p.copy_within(to..end, from);
        p[end - (to - from)..end].fill(0);
        let count = u16::from_le_bytes([p[1], p[2]]) - 1;
        p[1..3].copy_from_slice(&count.to_le_bytes());
        self.write_page(id, &p)?;
        Ok(true)
    }

    fn leftmost_leaf(&mut self, root: u64) -> R<u64> {
        let mut id = root;
        loop {
            match self.load_node(id)? {
                Node::Leaf { .. } => return Ok(id),
                Node::Internal { child0, .. } => id = child0,
            }
        }
    }

    fn rightmost_leaf(&mut self, root: u64) -> R<u64> {
        let mut id = root;
        loop {
            match self.load_node(id)? {
                Node::Leaf { .. } => return Ok(id),
                Node::Internal { child0, entries } => {
                    id = entries.last().map(|(_, c)| *c).unwrap_or(child0);
                }
            }
        }
    }

    /// First leaf position `(leaf, index)` whose key is `>= key`.
    fn find_ge(&mut self, root: u64, key: &[u8]) -> R<Option<(u64, usize)>> {
        if root == 0 {
            return Ok(None);
        }
        // Scan forward across leaves to the first entry >= key.
        let (mut lid, mut p) = self.descend(root, key)?;
        loop {
            for (idx, e) in PageEntries::of(&p).enumerate() {
                if e?.key >= key {
                    return Ok(Some((lid, idx)));
                }
            }
            lid = u64::from_le_bytes(p[3..11].try_into().unwrap());
            if lid == 0 {
                return Ok(None);
            }
            p = self.read_page(lid)?;
            if p[0] != PT_LEAF {
                return Err(corrupt(&format!("page {lid} is not an index leaf")));
            }
        }
    }

    /// The entry after (or before) the one a scan is on, or that one itself when
    /// no READ has delivered it, whatever has been written, moved or deleted
    /// since it was found. When it is in the page this
    /// had to load, the entry itself comes with it, which saves the caller
    /// loading that page again.
    fn step_from(&mut self, place: &Place, dir: ReadDir) -> R<Option<Step>> {
        let (leaf, idx) = (place.leaf, place.idx);
        let mut there = false;
        if let Node::Leaf { mut entries, .. } = self.load_node(leaf)? {
            there = entries.get(idx).is_some_and(|(k, _)| *k == place.key);
            let near = match dir {
                _ if !place.read => Some(idx),
                ReadDir::Next => Some(idx + 1),
                ReadDir::Previous => idx.checked_sub(1),
            };
            if let Some(n) = near.filter(|n| there && *n < entries.len()) {
                return Ok(Some((leaf, n, Some(entries.swap_remove(n)))));
            }
        }
        let pos = if there {
            match dir {
                ReadDir::Next => self.step_forward(leaf, idx)?,
                ReadDir::Previous => self.step_back(leaf, idx)?,
            }
        } else {
            // The slot holds another entry now: find the key, or its successor
            // when the entry itself has gone.
            let root = self.root_of(place.kor);
            match (self.find_ge(root, &place.key)?, dir) {
                (Some((leaf, idx)), _) => {
                    let there = self.entry_at(leaf, idx)?.is_some_and(|(k, _)| k == place.key);
                    match dir {
                        _ if there && !place.read => Some((leaf, idx)),
                        ReadDir::Next if there => self.step_forward(leaf, idx)?,
                        ReadDir::Next => Some((leaf, idx)),
                        ReadDir::Previous => self.step_back(leaf, idx)?,
                    }
                }
                (None, ReadDir::Next) => None,
                // Every entry left is before the key.
                (None, ReadDir::Previous) => {
                    let last = self.rightmost_leaf(root)?;
                    self.last_nonempty_from(last)
                }
            }
        };
        Ok(pos.map(|(leaf, idx)| (leaf, idx, None)))
    }

    /// Entry at a cursor position, or `None` if the leaf is exhausted there.
    fn entry_at(&mut self, leaf: u64, idx: usize) -> R<Option<(Bytes, u64)>> {
        let p = self.read_page(leaf)?;
        if p[0] != PT_LEAF {
            return Ok(None);
        }
        PageEntries::of(&p).nth(idx).map(|e| e.map(|e| (e.key.to_vec(), e.val))).transpose()
    }

    /// Advance a cursor one entry forward, skipping empty leaves.
    fn step_forward(&mut self, leaf: u64, idx: usize) -> R<Option<(u64, usize)>> {
        let Node::Leaf { next, entries, .. } = self.load_node(leaf)? else {
            return Ok(None);
        };
        if idx + 1 < entries.len() {
            return Ok(Some((leaf, idx + 1)));
        }
        let mut nid = next;
        while nid != 0 {
            let Node::Leaf { next, entries, .. } = self.load_node(nid)? else {
                break;
            };
            if !entries.is_empty() {
                return Ok(Some((nid, 0)));
            }
            nid = next;
        }
        Ok(None)
    }

    /// Move a cursor one entry backward, skipping empty leaves.
    fn step_back(&mut self, leaf: u64, idx: usize) -> R<Option<(u64, usize)>> {
        if idx > 0 {
            return Ok(Some((leaf, idx - 1)));
        }
        let Node::Leaf { prev, .. } = self.load_node(leaf)? else {
            return Ok(None);
        };
        let mut pid = prev;
        while pid != 0 {
            let Node::Leaf { prev, entries, .. } = self.load_node(pid)? else {
                break;
            };
            if !entries.is_empty() {
                return Ok(Some((pid, entries.len() - 1)));
            }
            pid = prev;
        }
        Ok(None)
    }

    // ── Record storage (slotted pages + overflow chain) ──────────────────────

    fn store_record_bytes(&mut self, raw: &[u8]) -> R<RecLoc> {
        let payload = if self.compressing {
            compress::compress(raw)
        } else {
            raw.to_vec()
        };
        let max_inline = PAGE_SIZE - 5 /*hdr*/ - 4 /*one slot*/;
        if payload.len() <= max_inline {
            self.store_inline(&payload)
        } else {
            self.store_overflow(&payload)
        }
    }

    fn store_inline(&mut self, payload: &[u8]) -> R<RecLoc> {
        // Try the current tail page; if it can't fit, start a fresh one.
        let need = payload.len() + 4; // slot entry + data
        let page_id = if self.data_tail != 0 && self.inline_fits(self.data_tail, need)? {
            self.data_tail
        } else {
            let id = self.alloc_page()?;
            let mut buf = vec![0u8; 5];
            buf[0] = PT_DATA; // slot_count=0, free_top=0
            self.write_page(id, &buf)?;
            self.data_tail = id;
            id
        };
        let mut p = self.read_page(page_id)?;
        let slot_count = u16::from_le_bytes([p[1], p[2]]) as usize;
        let free_top = u16::from_le_bytes([p[3], p[4]]) as usize; // bytes used from page end
        let data_off = PAGE_SIZE - free_top - payload.len();
        p[data_off..data_off + payload.len()].copy_from_slice(payload);
        // Append slot (offset,len).
        let slot_pos = 5 + slot_count * 4;
        p[slot_pos..slot_pos + 2].copy_from_slice(&(data_off as u16).to_le_bytes());
        p[slot_pos + 2..slot_pos + 4].copy_from_slice(&(payload.len() as u16).to_le_bytes());
        p[1..3].copy_from_slice(&((slot_count + 1) as u16).to_le_bytes());
        p[3..5].copy_from_slice(&((free_top + payload.len()) as u16).to_le_bytes());
        self.write_page(page_id, &p)?;
        Ok(RecLoc {
            kind: 1,
            page: page_id,
            slot: slot_count as u16,
            len: payload.len() as u32,
        })
    }

    fn inline_fits(&mut self, page_id: u64, need: usize) -> R<bool> {
        let p = self.read_page(page_id)?;
        if p[0] != PT_DATA {
            return Ok(false);
        }
        let slot_count = u16::from_le_bytes([p[1], p[2]]) as usize;
        let free_top = u16::from_le_bytes([p[3], p[4]]) as usize;
        let slot_dir_end = 5 + (slot_count + 1) * 4;
        let data_start = PAGE_SIZE - free_top;
        Ok(slot_dir_end + need <= data_start + 4)
    }

    fn store_overflow(&mut self, payload: &[u8]) -> R<RecLoc> {
        // Chain of pages: [type][u64 next][u32 chunk_len][chunk].
        let cap = PAGE_SIZE - 13;
        let chunks: Vec<&[u8]> = payload.chunks(cap).collect();
        let mut page_ids = Vec::with_capacity(chunks.len());
        for _ in 0..chunks.len() {
            page_ids.push(self.alloc_page()?);
        }
        for (i, chunk) in chunks.iter().enumerate() {
            let next = if i + 1 < page_ids.len() {
                page_ids[i + 1]
            } else {
                0
            };
            let mut buf = vec![0u8; 13 + chunk.len()];
            buf[0] = PT_OVERFLOW;
            buf[1..9].copy_from_slice(&next.to_le_bytes());
            buf[9..13].copy_from_slice(&(chunk.len() as u32).to_le_bytes());
            buf[13..].copy_from_slice(chunk);
            self.write_page(page_ids[i], &buf)?;
        }
        Ok(RecLoc {
            kind: 2,
            page: page_ids[0],
            slot: 0,
            len: payload.len() as u32,
        })
    }

    fn load_record_bytes(&mut self, loc: RecLoc) -> R<Bytes> {
        let payload = match loc.kind {
            1 => {
                let p = self.read_page(loc.page)?;
                let slot_pos = 5 + loc.slot as usize * 4;
                let off = u16::from_le_bytes([p[slot_pos], p[slot_pos + 1]]) as usize;
                let len = u16::from_le_bytes([p[slot_pos + 2], p[slot_pos + 3]]) as usize;
                p[off..off + len].to_vec()
            }
            2 => {
                let mut out = Vec::with_capacity(loc.len as usize);
                let mut pid = loc.page;
                while pid != 0 {
                    let p = self.read_page(pid)?;
                    let next = u64::from_le_bytes(p[1..9].try_into().unwrap());
                    let clen = u32::from_le_bytes(p[9..13].try_into().unwrap()) as usize;
                    out.extend_from_slice(&p[13..13 + clen]);
                    pid = next;
                }
                out
            }
            _ => return Ok(Vec::new()),
        };
        Ok(if self.compressing {
            compress::decompress(&payload)
        } else {
            payload
        })
    }

    fn free_record_storage(&mut self, loc: RecLoc) -> R<()> {
        match loc.kind {
            1 => {
                // Mark the slot empty; free the page once every slot is empty.
                let mut p = self.read_page(loc.page)?;
                let slot_pos = 5 + loc.slot as usize * 4;
                p[slot_pos + 2..slot_pos + 4].copy_from_slice(&0u16.to_le_bytes()); // len = 0
                self.write_page(loc.page, &p)?;
                let slot_count = u16::from_le_bytes([p[1], p[2]]) as usize;
                let all_free = (0..slot_count).all(|s| {
                    let sp = 5 + s * 4;
                    u16::from_le_bytes([p[sp + 2], p[sp + 3]]) == 0
                });
                if all_free {
                    if self.data_tail == loc.page {
                        self.data_tail = 0;
                    }
                    self.free_page(loc.page)?;
                }
            }
            2 => {
                let mut pid = loc.page;
                while pid != 0 {
                    let p = self.read_page(pid)?;
                    let next = u64::from_le_bytes(p[1..9].try_into().unwrap());
                    self.free_page(pid)?;
                    pid = next;
                }
            }
            _ => {}
        }
        Ok(())
    }

    // ── Keys ─────────────────────────────────────────────────────────────────

    fn extract(spec: &KeySpec, rec: &[u8]) -> Bytes {
        spec.key_of(rec)
    }

    /// The B+tree key for an alternate index: the raw alt key, with a **join
    /// sequence** appended when duplicates are allowed.
    ///
    /// The suffix exists to keep entries unique, and its ORDER is the order the
    /// duplicate set iterates in. It used to be the RecordId, which is
    /// permanently the order records were written to the file; a record moved
    /// into a set by `REWRITE` then landed wherever its original write put it
    /// rather than at the end. Allocating the suffix when the entry joins fixes
    /// that, and costs nothing on disk — the width is unchanged, and the
    /// RecordId was never read back out of the key, because the tree stores it
    /// as the entry's *value*.
    fn alt_tree_key(spec: &KeySpec, rec: &[u8], seq: u64) -> Bytes {
        let mut k = Self::extract(spec, rec);
        if spec.duplicates {
            k.extend_from_slice(&seq.to_be_bytes());
        }
        k
    }

    /// Allocate the next join sequence.
    ///
    /// Never below the RecordId high-water mark: a **version 1** container
    /// carries RecordIds in the suffix, and an entry joining now must sort
    /// after every one of them. That makes an old file upgrade in place — its
    /// existing entries keep write order among themselves, and everything added
    /// from now on joins at the end, which is what join order means.
    fn next_seq(&mut self) -> u64 {
        let s = self.next_alt_seq.max(self.dir_count);
        self.next_alt_seq = s + 1;
        s
    }

    /// The full B+tree key of the alternate entry that points at `recid` inside
    /// the duplicate group `altval`, or `None` when there is none.
    ///
    /// Needed because the key can no longer be reconstructed from the record:
    /// its suffix is a join sequence the record does not carry. The group is
    /// walked instead and the entry matched on its *value*, which is the
    /// RecordId. Works on a version 1 container too, where the suffix happens
    /// to be that RecordId — the match is on the value either way.
    fn find_alt_key(&mut self, root: u64, altval: &[u8], recid: u64) -> R<Option<Bytes>> {
        let klen = altval.len();
        let Some((mut leaf, mut idx)) = self.find_ge(root, altval)? else {
            return Ok(None);
        };
        loop {
            let Some((k, v)) = self.entry_at(leaf, idx)? else {
                return Ok(None);
            };
            // Past the end of this duplicate group.
            if k.len() < klen || k[..klen] != *altval {
                return Ok(None);
            }
            if v == recid {
                return Ok(Some(k));
            }
            match self.step_forward(leaf, idx)? {
                Some((l, i)) => {
                    leaf = l;
                    idx = i;
                }
                None => return Ok(None),
            }
        }
    }

    // ── OPEN / CLOSE ─────────────────────────────────────────────────────────

    /// When the file is a `STORAGE IS MEMORY` container, rewrite it as a
    /// `PRCIDXD1` one with the same records. `None` when it is not one (nothing
    /// to do); otherwise the FILE STATUS of the conversion.
    fn convert_memory_container(&mut self, dest: &Path) -> Option<&'static str> {
        let magic = container_magic(&self.path)?;
        if &magic != b"PRCIDX1\0" && &magic != b"PRCISAM1" {
            return None;
        }
        let mut mem = crate::indexed::IndexedFile::new(
            &self.path,
            self.record_len,
            self.primary.clone(),
            self.alternates.clone(),
        );
        mem.set_strict_metadata(self.strict_metadata);
        let st = mem.open(OpenMode::Input);
        if st != status::OK {
            return Some(st);
        }
        let records = mem.records_in_key_order();
        mem.close();
        match write_disk_container(
            dest,
            self.record_len,
            &self.primary,
            &self.alternates,
            &self.key_names,
            self.compressing,
            self.definition.as_deref(),
            &records,
        ) {
            Ok(()) => Some(status::OK),
            Err(_) => Some(status::IO_ERROR),
        }
    }

    /// A fresh, private path for a temporary copy of this file.
    fn input_copy_path(&self) -> PathBuf {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let name = self
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        std::env::temp_dir().join(format!(
            "prcidxd-input-{}-{}-{name}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    /// From now on, for this `OPEN INPUT` only, read a temporary copy of the
    /// file — and of its recovery journal, when it has one — so that whatever
    /// the open must write (a journal replay, a directory migration) lands on
    /// the copy. The user's file is never touched: an `INPUT` open never
    /// changes a file (operator, 2026-09-24).
    fn read_from_copy(&mut self) -> std::io::Result<()> {
        let copy = self.input_copy_path();
        std::fs::copy(&self.path, &copy)?;
        let journal = self.journal_path();
        if journal.exists() {
            let mut copy_journal = copy.clone().into_os_string();
            copy_journal.push(".jrn");
            std::fs::copy(&journal, PathBuf::from(copy_journal))?;
        }
        self.input_copy = Some(std::mem::replace(&mut self.path, copy));
        Ok(())
    }

    /// Delete the temporary copy an `OPEN INPUT` read, and point back at the
    /// user's file.
    fn drop_input_copy(&mut self) {
        if let Some(original) = self.input_copy.take() {
            let _ = std::fs::remove_file(self.journal_path());
            let copy = std::mem::replace(&mut self.path, original);
            let _ = std::fs::remove_file(copy);
        }
    }

    pub fn open(&mut self, mode: OpenMode) -> &'static str {
        let st = self.open_inner(mode);
        if st != status::OK {
            self.file = None;
            self.drop_input_copy();
        }
        st
    }

    fn open_inner(&mut self, mode: OpenMode) -> &'static str {
        if self.open.is_some() {
            return status::LOGIC_ERROR;
        }
        let exists = self.path.exists();
        match mode {
            OpenMode::Output => {
                let f = match OpenOptions::new()
                    .read(true)
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(&self.path)
                {
                    Ok(f) => f,
                    Err(_) => return status::IO_ERROR,
                };
                self.file = Some(f);
                // A journal left by the container this one replaces describes
                // pages that no longer exist. Drop it with the data it refers
                // to, or the next open would undo this file back into the old
                // one's shape.
                let _ = self.journal_clear();
                if self.init_empty().is_err() {
                    return status::IO_ERROR;
                }
            }
            OpenMode::Input | OpenMode::Io | OpenMode::Extend => {
                if !exists {
                    if mode == OpenMode::Input {
                        return status::FILE_NOT_FOUND; // 35
                    }
                    // I-O / EXTEND create an empty file.
                    let f = match OpenOptions::new()
                        .read(true)
                        .write(true)
                        .create(true)
                        .truncate(true)
                        .open(&self.path)
                    {
                        Ok(f) => f,
                        Err(_) => return status::IO_ERROR,
                    };
                    self.file = Some(f);
                    // A journal left by the container this one replaces describes
                    // pages that no longer exist. Drop it with the data it refers
                    // to, or the next open would undo this file back into the old
                    // one's shape.
                    let _ = self.journal_clear();
                    if self.init_empty().is_err() {
                        return status::IO_ERROR;
                    }
                } else {
                    // A file a `STORAGE IS MEMORY` program wrote (`PRCIDX1`, or
                    // the legacy `PRCISAM1`) is converted to this container,
                    // every record kept, before it is opened. It used to be
                    // refused with 39, so a file could not move from MEMORY to
                    // DISK storage (operator, 2026-09-24).
                    //
                    // `OPEN INPUT` converts into a temporary copy instead, and
                    // reads that: an `INPUT` open never changes the user's file
                    // (operator, 2026-09-24). So does a leftover recovery
                    // journal, whose replay would write.
                    let input = mode == OpenMode::Input && self.input_copy.is_none();
                    if input {
                        let copy = self.input_copy_path();
                        match self.convert_memory_container(&copy) {
                            Some(st) if st != status::OK => return st,
                            Some(_) => {
                                self.input_copy = Some(std::mem::replace(&mut self.path, copy));
                            }
                            None if self.journal_path().exists() => {
                                if self.read_from_copy().is_err() {
                                    return status::IO_ERROR;
                                }
                            }
                            None => {}
                        }
                    } else if mode != OpenMode::Input {
                        let dest = self.path.clone();
                        if let Some(st) = self.convert_memory_container(&dest) {
                            if st != status::OK {
                                return st;
                            }
                        }
                    }
                    // Reading the user's own file for `INPUT` needs no write
                    // access, so a read-only file — or one on a read-only
                    // share — opens. A temporary copy is ours to write.
                    let write = mode != OpenMode::Input || self.input_copy.is_some();
                    let f = match OpenOptions::new().read(true).write(write).open(&self.path) {
                        Ok(f) => f,
                        Err(_) => return status::IO_ERROR,
                    };
                    self.file = Some(f);
                    // Undo an operation a crash interrupted, before anything
                    // reads the header — the header is one of the pages the
                    // journal may have to put back.
                    if self.journal_recover().is_err() {
                        self.file = None;
                        return status::IO_ERROR;
                    }
                    match self.load_header() {
                        Ok(Some(stored)) => {
                            if self.strict_metadata && !self.schema_matches(&stored) {
                                self.file = None;
                                return status::ATTR_MISMATCH; // 39
                            }
                            // Converting an old directory, or finishing an
                            // interrupted reclaim, writes. For `OPEN INPUT` of
                            // the user's own file, do that on a copy instead.
                            if mode == OpenMode::Input
                                && self.input_copy.is_none()
                                && (self.pending_migration.is_some() || self.dir_head != 0)
                            {
                                self.file = None;
                                if self.read_from_copy().is_err() {
                                    return status::IO_ERROR;
                                }
                                return self.open_inner(mode);
                            }
                            // A container older than version 3 is converted
                            // here, before a single verb runs against it, so
                            // there is never more than one directory format
                            // in play. An unconverted container left readable
                            // is a second format to maintain and a second set
                            // of bugs to find.
                            if self.migrate().is_err() {
                                self.file = None;
                                return status::IO_ERROR;
                            }
                            // Finish a reclaim that a crash interrupted after
                            // an earlier conversion had already been published.
                            if self.reclaim_legacy_chain().is_err() {
                                self.file = None;
                                return status::IO_ERROR;
                            }
                            // A file that carries no record definition gets the
                            // one this program declares — the conversion from
                            // version 3 to version 4, done by the first open
                            // that may write. `OPEN INPUT` reads the file as it
                            // is: it never changes one, and a copy is not the
                            // user's file to convert.
                            if mode != OpenMode::Input && self.publish_definition().is_err() {
                                self.file = None;
                                return status::IO_ERROR;
                            }
                        }
                        Ok(None) => {
                            self.file = None;
                            return status::ATTR_MISMATCH;
                        }
                        Err(_) => {
                            self.file = None;
                            return status::IO_ERROR;
                        }
                    }
                }
            }
        }
        self.open = Some(mode);
        self.kor = 0;
        self.cursor = None;
        self.current = None;
        self.undo.clear(); // a fresh transaction starts at OPEN
        // …and so does a fresh write set. A `CLOSE` whose commit failed leaves
        // pages pending and `in_tx` set; without this, reopening the same
        // handle would serve those pages to a reader from `read_page`'s write-
        // set probe, as changes that the container does not have and that no
        // verb in this run unit made.
        self.reset_pending_writes();
        status::OK
    }

    fn init_empty(&mut self) -> R<()> {
        self.next_page_id = 1;
        self.free_list_head = 0;
        self.record_count = 0;
        self.data_tail = 0;
        self.dir_head = 0;
        self.dir_root = 0;
        self.dir_height = 0;
        self.dir_count = 0;
        // The record definition first, so it sits at the start of the file:
        // pages 1.. directly after the header.
        self.meta_page = 0;
        self.meta_len = 0;
        self.meta_crc = 0;
        if let Some(text) = self.definition.clone() {
            let (first, len, crc) = self.write_meta_chain(&text)?;
            self.meta_page = first;
            self.meta_len = len;
            self.meta_crc = crc;
        }
        // Root leaf for the primary + each alternate index.
        self.primary_root = self.new_leaf(0, 0)?;
        let n = self.alternates.len();
        self.alt_roots = Vec::with_capacity(n);
        for _ in 0..n {
            let id = self.new_leaf(0, 0)?;
            self.alt_roots.push(id);
        }
        self.write_header()
    }

    pub fn close(&mut self) -> &'static str {
        if self.open.is_none() {
            return status::LOGIC_ERROR;
        }
        let writable = matches!(
            self.open,
            Some(OpenMode::Output | OpenMode::Io | OpenMode::Extend)
        );
        let mut code = status::OK;
        if writable {
            if self.tx_commit().is_err() || self.write_header().is_err() {
                code = status::IO_ERROR;
            }
            if let Some(f) = self.file.as_mut() {
                if f.flush().is_err() || f.sync_all().is_err() {
                    code = status::IO_ERROR;
                }
            }
            // A failure recorded by an earlier COMMIT/ROLLBACK is reported here
            // even when this close itself went through cleanly.
            if self.io_failed {
                code = status::IO_ERROR;
            }
        }
        self.open = None;
        self.file = None;
        self.drop_input_copy();
        self.cursor = None;
        self.current = None;
        // Whether or not the commit above succeeded, nothing may outlive the
        // close: a retained write set is both a megabyte held for no reason and
        // a set of pages a later open could mistake for its own.
        self.reset_pending_writes();
        code
    }

    /// Drop every page and flag belonging to a transaction that is over.
    fn reset_pending_writes(&mut self) {
        self.jrn_reset();
        self.dirty.clear();
        self.op_dirty.clear();
        self.undo_pages.clear();
        self.op_undo.clear();
        self.in_tx = false;
        self.in_op = false;
        self.op_snapshot = None;
        self.dir_cache_clear();
    }

    // ── WRITE ────────────────────────────────────────────────────────────────

    pub fn write(&mut self, rec: &[u8]) -> &'static str {
        self.op_begin();
        let st = self.write_inner(rec);
        self.op_finish(st)
    }

    /// Fill a container just opened for `OUTPUT` with all its records at once.
    ///
    /// For [`write_disk_container_in_join_order`], which writes a file nobody
    /// can see until it is complete. One [`Self::write`] per record gave it a
    /// journal, an `fsync` for each megabyte and a random insertion in every
    /// index, none of which it needs: closing a `STORAGE IS MEMORY` file of
    /// 400,000 records with two alternates took 33 s. Here each index is sorted
    /// and written leaf after leaf, and `CLOSE` syncs once.
    ///
    /// The container holds what the writes would have given: the RecordIds in
    /// the order of `records`, and the same join sequences. Only the pages are
    /// fuller.
    fn bulk_load(&mut self, records: &[Bytes], alt_seqs: Option<&[Vec<u64>]>) -> &'static str {
        debug_assert!(self.record_count == 0 && !self.in_tx && self.free_list_head == 0);
        if records.is_empty() {
            return status::OK;
        }
        match self.bulk_load_inner(records, alt_seqs) {
            Ok(true) => status::OK,
            Ok(false) => status::DUP_KEY,
            Err(_) => status::IO_ERROR,
        }
    }

    /// `Ok(false)` when two records share a value of a key without duplicates.
    fn bulk_load_inner(&mut self, records: &[Bytes], alt_seqs: Option<&[Vec<u64>]>) -> R<bool> {
        let alts = self.alternates.clone();
        // The sequence each entry of a duplicates alternate joins with.
        let mut seqs: Vec<Vec<u64>> = vec![Vec::new(); alts.len()];
        for n in 0..records.len() {
            self.dir_count = n as u64 + 1;
            for (i, _) in alts.iter().enumerate().filter(|(_, ks)| ks.duplicates) {
                let seq = match alt_seqs {
                    Some(s) => {
                        self.next_alt_seq = self.next_alt_seq.max(s[n][i] + 1);
                        s[n][i]
                    }
                    None => self.next_seq(),
                };
                seqs[i].push(seq);
            }
        }

        let locs = self.bulk_data(records)?;
        self.bulk_directory(&locs)?;
        drop(locs);

        let primary = self.primary.clone();
        let keys = records.iter().map(|r| Self::extract(&primary, &self.fit(r))).collect();
        let Some(root) = self.bulk_tree(self.primary_root, keys)? else {
            return Ok(false);
        };
        self.primary_root = root;
        for (i, ks) in alts.iter().enumerate() {
            let keys = records
                .iter()
                .enumerate()
                .map(|(n, r)| Self::alt_tree_key(ks, &self.fit(r), seqs[i].get(n).copied().unwrap_or(0)))
                .collect();
            let Some(root) = self.bulk_tree(self.alt_roots[i], keys)? else {
                return Ok(false);
            };
            self.alt_roots[i] = root;
        }
        self.record_count = records.len() as u64;
        Ok(true)
    }

    /// Take the next page at the end of the file, without writing it.
    fn bulk_page(&mut self) -> u64 {
        let id = self.next_page_id;
        self.next_page_id += 1;
        id
    }

    /// Pack every record into data pages, in order; where each one went.
    fn bulk_data(&mut self, records: &[Bytes]) -> R<Vec<RecLoc>> {
        let mut locs = Vec::with_capacity(records.len());
        // The page being filled: its slots so far and the bytes used at its end.
        let mut page = vec![0u8; PAGE_SIZE];
        let (mut slots, mut used) = (0usize, 0usize);
        for rec in records {
            let raw = self.fit(rec);
            let payload = if self.compressing { compress::compress(&raw) } else { raw };
            if payload.len() > PAGE_SIZE - 5 - 4 {
                locs.push(self.store_overflow(&payload)?);
                continue;
            }
            if self.data_tail != 0 && 5 + (slots + 1) * 4 + used + payload.len() > PAGE_SIZE {
                self.write_page(self.data_tail, &page)?;
                self.data_tail = 0;
            }
            if self.data_tail == 0 {
                self.data_tail = self.bulk_page();
                page.fill(0);
                page[0] = PT_DATA;
                (slots, used) = (0, 0);
            }
            used += payload.len();
            let (at, slot) = (PAGE_SIZE - used, 5 + slots * 4);
            page[at..at + payload.len()].copy_from_slice(&payload);
            page[slot..slot + 2].copy_from_slice(&(at as u16).to_le_bytes());
            page[slot + 2..slot + 4].copy_from_slice(&(payload.len() as u16).to_le_bytes());
            locs.push(RecLoc {
                kind: 1,
                page: self.data_tail,
                slot: slots as u16,
                len: payload.len() as u32,
            });
            slots += 1;
            page[1..3].copy_from_slice(&(slots as u16).to_le_bytes());
            page[3..5].copy_from_slice(&(used as u16).to_le_bytes());
        }
        if self.data_tail != 0 {
            self.write_page(self.data_tail, &page)?;
        }
        Ok(locs)
    }

    /// The RecordId directory over `locs`: its leaves, then each level above.
    fn bulk_directory(&mut self, locs: &[RecLoc]) -> R<()> {
        let mut ids = Vec::new();
        for (n, chunk) in locs.chunks(DIR_LEAF_FAN as usize).enumerate() {
            let mut p = Self::dir_page_image(0, n as u64 * Self::dir_span(0));
            for (i, loc) in chunk.iter().enumerate() {
                Self::dir_encode(&mut p, DIR_HDR + i * DIR_ENTRY, *loc);
            }
            let id = self.bulk_page();
            self.write_page(id, &p)?;
            ids.push(id);
        }
        let mut level = 0u8;
        while ids.len() > 1 {
            level += 1;
            let mut above = Vec::new();
            for (n, chunk) in ids.chunks(DIR_IDX_FAN as usize).enumerate() {
                let mut p = Self::dir_page_image(level, n as u64 * Self::dir_span(level));
                for (i, child) in chunk.iter().enumerate() {
                    p[DIR_HDR + i * 8..DIR_HDR + i * 8 + 8].copy_from_slice(&child.to_le_bytes());
                }
                let id = self.bulk_page();
                self.write_page(id, &p)?;
                above.push(id);
            }
            ids = above;
        }
        self.dir_root = ids[0];
        self.dir_height = level + 1;
        Ok(())
    }

    /// Build a B+tree over `keys`, the key of RecordId `n` at `n`, and give its
    /// root; `None` when a key repeats. `first_leaf` is the empty leaf the
    /// tree's root was, and becomes the first of the leaves.
    fn bulk_tree(&mut self, first_leaf: u64, keys: Vec<Bytes>) -> R<Option<u64>> {
        let mut entries: Vec<(Bytes, u64)> = keys.into_iter().zip(0u64..).collect();
        // Already in order for the primary key of a MEMORY file.
        if !entries.is_sorted_by(|a, b| a.0 <= b.0) {
            entries.sort_unstable();
        }
        if entries.windows(2).any(|w| w[0].0 == w[1].0) {
            return Ok(None);
        }
        let size = |k: &Bytes| 2 + k.len() + 8;
        if entries.iter().any(|(k, _)| 19 + size(k) > PAGE_SIZE) {
            return Err(std::io::Error::other("a key does not fit an index page"));
        }

        // Where each leaf ends, then the leaves, which name their neighbours.
        let mut ends = Vec::new();
        let mut used = 19;
        for (n, (k, _)) in entries.iter().enumerate() {
            if n > ends.last().copied().unwrap_or(0) && used + size(k) > BULK_FILL {
                ends.push(n);
                used = 19;
            }
            used += size(k);
        }
        ends.push(entries.len());
        let ids: Vec<u64> = (0..ends.len()).map(|n| if n == 0 { first_leaf } else { self.bulk_page() }).collect();
        // The lowest key under each node of the level just written, and its page.
        let mut level: Vec<(Bytes, u64)> = Vec::with_capacity(ids.len());
        let mut entries = entries.into_iter();
        let mut start = 0;
        for (n, end) in ends.iter().enumerate() {
            let entries: Vec<(Bytes, u64)> = entries.by_ref().take(end - start).collect();
            start = *end;
            level.push((entries[0].0.clone(), ids[n]));
            let next = ids.get(n + 1).copied().unwrap_or(0);
            let prev = if n == 0 { 0 } else { ids[n - 1] };
            self.store_node(ids[n], &Node::Leaf { next, prev, entries })?;
        }

        while level.len() > 1 {
            let mut above = Vec::new();
            let mut at = 0;
            while at < level.len() {
                // At least two children, which always fit, and as many as fill
                // the page; one is left behind for the last child, if it would
                // be alone in its node.
                let mut end = at + 1;
                let mut used = 11;
                while end < level.len() && (end == at + 1 || used + size(&level[end].0) <= BULK_FILL) {
                    used += size(&level[end].0);
                    end += 1;
                }
                if end + 1 == level.len() && end - at > 2 {
                    end -= 1;
                }
                let node = Node::Internal {
                    child0: level[at].1,
                    entries: level[at + 1..end].to_vec(),
                };
                let id = self.bulk_page();
                self.store_node(id, &node)?;
                above.push((level[at].0.clone(), id));
                at = end;
            }
            level = above;
        }
        Ok(Some(level[0].1))
    }

    fn write_inner(&mut self, rec: &[u8]) -> &'static str {
        if !matches!(
            self.open,
            Some(OpenMode::Output | OpenMode::Io | OpenMode::Extend)
        ) {
            return status::NOT_OPEN_OUTPUT;
        }
        // A durability failure recorded by an earlier COMMIT/ROLLBACK, which had
        // no status of its own to report it with. See `io_failed`.
        if self.io_failed && !self.tx_replay {
            return status::IO_ERROR;
        }
        let rec = self.fit(rec);
        let pkey = Self::extract(&self.primary, &rec);
        match self.bt_search(self.primary_root, &pkey) {
            Ok(Some(_)) => return status::DUP_KEY,
            Ok(None) => {}
            Err(_) => return status::IO_ERROR,
        }
        // A WITHOUT-DUPLICATES alternate must not already hold this value;
        // WITH-DUPLICATES alternates accept any value (a duplicate is a normal,
        // fully successful write — status 00, not the informational 02).
        let alts = self.alternates.clone();
        for (i, ks) in alts.iter().enumerate() {
            if ks.duplicates {
                continue;
            }
            match self.bt_search(self.alt_roots[i], &Self::extract(ks, &rec)) {
                Ok(Some(_)) => return status::DUP_KEY,
                Ok(None) => {}
                Err(_) => return status::IO_ERROR,
            }
        }
        // Allocate RecordId + store record bytes. RecordIds are dense and
        // monotonic, so the next one is simply the directory's length.
        let recid = self.dir_count;
        let loc = match self.store_record_bytes(&rec) {
            Ok(l) => l,
            Err(_) => return status::IO_ERROR,
        };
        if self.dir_set(recid, loc).is_err() {
            return status::IO_ERROR;
        }
        self.dir_count += 1;
        // Index it.
        if self.index_insert(&rec, recid).is_err() {
            return status::IO_ERROR;
        }
        self.record_count += 1;
        if !self.tx_replay {
            self.undo.push(DiskUndo::Insert(pkey));
        }
        status::OK
    }

    fn index_insert(&mut self, rec: &[u8], recid: u64) -> R<()> {
        let pkey = Self::extract(&self.primary, rec);
        self.primary_root = self.bt_insert(self.primary_root, &pkey, recid)?;
        let alts = self.alternates.clone();
        for (i, ks) in alts.iter().enumerate() {
            // A fresh sequence: this entry is joining its duplicate set now.
            let seq = if ks.duplicates { self.next_seq() } else { 0 };
            let k = Self::alt_tree_key(ks, rec, seq);
            self.alt_roots[i] = self.bt_insert(self.alt_roots[i], &k, recid)?;
        }
        Ok(())
    }

    fn index_remove(&mut self, rec: &[u8], recid: u64) -> R<()> {
        let pkey = Self::extract(&self.primary, rec);
        self.bt_delete(self.primary_root, &pkey)?;
        let alts = self.alternates.clone();
        for (i, ks) in alts.iter().enumerate() {
            // The key carries a join sequence the record does not know, so the
            // entry is found by its value (the RecordId) rather than rebuilt.
            let altval = Self::extract(ks, rec);
            let root = self.alt_roots[i];
            let k = if ks.duplicates {
                self.find_alt_key(root, &altval, recid)?
            } else {
                Some(altval)
            };
            if let Some(k) = k {
                self.bt_delete(root, &k)?;
            }
        }
        Ok(())
    }

    // ── READ ─────────────────────────────────────────────────────────────────

    pub fn read_key(&mut self, key: &[u8]) -> (Option<Bytes>, &'static str) {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return (None, status::NOT_OPEN_INPUT);
        }
        let key = pad(key, self.kor_key_len());
        let (root, prefixed) = if self.kor == 0 {
            (self.primary_root, false)
        } else {
            (
                self.alt_roots[self.kor - 1],
                self.alternates[self.kor - 1].duplicates,
            )
        };
        let found = if prefixed {
            // duplicates alt: first entry whose prefix == key
            match self.find_ge(root, &key) {
                Ok(Some((leaf, idx))) => match self.entry_at(leaf, idx) {
                    Ok(Some((k, recid))) if k.starts_with(&key) => Some((leaf, idx, k, recid)),
                    _ => None,
                },
                _ => None,
            }
        } else {
            match self.bt_search(root, &key) {
                Ok(Some(recid)) => {
                    // position the cursor at this key for a following READ NEXT
                    let pos = self.find_ge(root, &key).ok().flatten();
                    pos.map(|(l, i)| (l, i, key, recid))
                }
                _ => None,
            }
        };
        match found {
            Some((leaf, idx, key, recid)) => {
                self.cursor = Some(Place { kor: self.kor, leaf, idx, key, read: true });
                self.current = Some(recid);
                match self.dir_get(recid) {
                    Ok(loc) if loc.is_live() => match self.load_record_bytes(loc) {
                        Ok(b) => (Some(b), status::OK),
                        Err(_) => (None, status::IO_ERROR),
                    },
                    Ok(_) => (None, status::NOT_FOUND),
                    Err(_) => (None, status::IO_ERROR),
                }
            }
            None => (None, status::NOT_FOUND),
        }
    }

    pub fn read_seq(&mut self, dir: ReadDir) -> (Option<Bytes>, &'static str) {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return (None, status::NOT_OPEN_INPUT);
        }
        let next_pos = match self.cursor.take() {
            None => {
                let root = self.active_root();
                match dir {
                    ReadDir::Next => match self.leftmost_leaf(root) {
                        Ok(leaf) => self.first_nonempty_from(leaf),
                        Err(_) => return (None, status::IO_ERROR),
                    },
                    ReadDir::Previous => match self.rightmost_leaf(root) {
                        Ok(leaf) => self.last_nonempty_from(leaf),
                        Err(_) => return (None, status::IO_ERROR),
                    },
                }
                .map(|(leaf, idx)| (leaf, idx, None))
            }
            // The scan stays on this entry until another record is delivered.
            Some(place) => {
                let pos = self.step_from(&place, dir);
                self.cursor = Some(place);
                match pos {
                    Ok(p) => p,
                    Err(_) => return (None, status::IO_ERROR),
                }
            }
        };
        let Some((leaf, idx, entry)) = next_pos else {
            return (None, status::EOF);
        };
        self.deliver_at(leaf, idx, entry, dir)
    }

    /// Make the entry at `(leaf, idx)` the current record and return its bytes,
    /// **stepping over index entries whose directory slot is not live**.
    ///
    /// An index entry can outlive the record it names: a `DELETE` tombstones the
    /// RecordId slot, and under several run units another process may do so
    /// between this scan's two reads. Treating that as the end of the file is a
    /// silent wrong answer of the worst kind — the program takes its `AT END`
    /// branch, prints its totals, and the report is short by however many
    /// records followed, with no non-zero file status and no `USE` declarative
    /// to notice. A dead slot means "not this one", never "no more".
    ///
    /// The skip follows the scan's own direction, so a `READ PREVIOUS` steps
    /// back rather than forward. The walk terminates because the tree is finite
    /// and each step strictly advances.
    fn deliver_at(
        &mut self,
        leaf: u64,
        idx: usize,
        entry: Option<(Bytes, u64)>,
        dir: ReadDir,
    ) -> (Option<Bytes>, &'static str) {
        let (mut leaf, mut idx, mut entry) = (leaf, idx, entry);
        loop {
            let found = match entry.take() {
                Some(e) => Ok(Some(e)),
                None => self.entry_at(leaf, idx),
            };
            let Ok(Some((key, recid))) = found else {
                return (None, status::EOF);
            };
            let slot = match self.dir_get(recid) {
                Ok(loc) => loc,
                Err(_) => return (None, status::IO_ERROR),
            };
            match slot {
                loc if loc.is_live() => {
                    // Only a delivered record becomes the current one. Leaving
                    // the cursor on a dead entry would make the next sequential
                    // read step from a position no record occupies.
                    // The scan keeps the tree it is in: a keyed READ that
                    // finds nothing changes the key and not the position.
                    let kor = self.cursor.as_ref().map_or(self.kor, |c| c.kor);
                    self.cursor = Some(Place { kor, leaf, idx, key, read: true });
                    self.current = Some(recid);
                    return match self.load_record_bytes(loc) {
                        Ok(b) => (Some(b), status::OK),
                        Err(_) => (None, status::IO_ERROR),
                    };
                }
                _ => {
                    let stepped = match dir {
                        ReadDir::Next => self.step_forward(leaf, idx),
                        ReadDir::Previous => self.step_back(leaf, idx),
                    };
                    match stepped {
                        Ok(Some((l, i))) => {
                            leaf = l;
                            idx = i;
                        }
                        // Genuinely past the end — this one IS `AT END`.
                        Ok(None) => return (None, status::EOF),
                        Err(_) => return (None, status::IO_ERROR),
                    }
                }
            }
        }
    }

    fn first_nonempty_from(&mut self, leaf: u64) -> Option<(u64, usize)> {
        let mut lid = leaf;
        loop {
            let Node::Leaf { next, entries, .. } = self.load_node(lid).ok()? else {
                return None;
            };
            if !entries.is_empty() {
                return Some((lid, 0));
            }
            if next == 0 {
                return None;
            }
            lid = next;
        }
    }

    fn last_nonempty_from(&mut self, leaf: u64) -> Option<(u64, usize)> {
        let mut lid = leaf;
        loop {
            let Node::Leaf { prev, entries, .. } = self.load_node(lid).ok()? else {
                return None;
            };
            if !entries.is_empty() {
                return Some((lid, entries.len() - 1));
            }
            if prev == 0 {
                return None;
            }
            lid = prev;
        }
    }

    // ── START ────────────────────────────────────────────────────────────────

    pub fn start(&mut self, op: StartOp, key: &[u8]) -> &'static str {
        if !matches!(self.open, Some(OpenMode::Input | OpenMode::Io)) {
            return status::NOT_OPEN_INPUT;
        }
        let klen = self.kor_key_len();
        let root = self.active_root();
        let dup = self.kor != 0 && self.alternates[self.kor - 1].duplicates;
        // A `START` key may be **generic** — a subordinate item naming only the
        // leftmost part of the key — and is then matched on that prefix. `lo`
        // and `hi` bound the keys sharing it, so each relation stays a single
        // descent of the tree. A full-width key collapses both bounds onto
        // itself and behaves exactly as before.
        let (lo, hi, n) = crate::indexed::generic_key_bounds(key, klen);

        // Position helper using key prefixes (alt-with-duplicates keys carry a
        // trailing RecordId, so compare on the leading `klen` bytes).
        let matched = match op {
            StartOp::Eq => match self.find_ge(root, &lo) {
                Ok(Some((leaf, idx))) => self
                    .entry_at(leaf, idx)
                    .ok()
                    .flatten()
                    .filter(|(k, _)| {
                        let p = key_prefix(k, dup, klen);
                        p.len() >= n && p[..n] == lo[..n]
                    })
                    .map(|_| (leaf, idx)),
                _ => None,
            },
            StartOp::Ge => self.find_ge(root, &lo).ok().flatten(),
            // Past every key sharing the prefix, which is what `hi` marks.
            StartOp::Gt => self.first_gt(root, &hi, dup, klen),
            StartOp::Le => self.last_le(root, &hi, dup, klen),
            StartOp::Lt => self.last_lt(root, &lo, dup, klen),
        };
        match matched {
            Some((leaf, idx)) => {
                let key = match self.entry_at(leaf, idx) {
                    Ok(Some((key, _))) => key,
                    Ok(None) => return status::NOT_FOUND,
                    Err(_) => return status::IO_ERROR,
                };
                self.cursor = Some(Place { kor: self.kor, leaf, idx, key, read: false });
                self.current = None;
                status::OK
            }
            None => status::NOT_FOUND,
        }
    }

    /// First entry whose key prefix is strictly greater than `key`.
    fn first_gt(&mut self, root: u64, key: &[u8], dup: bool, klen: usize) -> Option<(u64, usize)> {
        let mut pos = self.find_ge(root, key).ok().flatten();
        while let Some((leaf, idx)) = pos {
            match self.entry_at(leaf, idx).ok().flatten() {
                Some((k, _)) if key_prefix(&k, dup, klen) <= key => {
                    pos = self.step_forward(leaf, idx).unwrap_or(None);
                }
                Some(_) => break,
                None => return None,
            }
        }
        pos
    }

    /// Last entry whose key prefix is `<= key` (the entry just before the first
    /// entry `> key`; or the last entry overall when every key is `<= key`).
    fn last_le(&mut self, root: u64, key: &[u8], dup: bool, klen: usize) -> Option<(u64, usize)> {
        match self.first_gt(root, key, dup, klen) {
            Some((leaf, idx)) => self.step_back(leaf, idx).unwrap_or(None),
            None => {
                let rl = self.rightmost_leaf(root).ok()?;
                self.last_nonempty_from(rl)
            }
        }
    }

    /// Last entry whose key prefix is `< key` (just before the first `>= key`).
    fn last_lt(&mut self, root: u64, key: &[u8], _dup: bool, _klen: usize) -> Option<(u64, usize)> {
        match self.find_ge(root, key).ok().flatten() {
            Some((leaf, idx)) => self.step_back(leaf, idx).unwrap_or(None),
            None => {
                let rl = self.rightmost_leaf(root).ok()?;
                self.last_nonempty_from(rl)
            }
        }
    }

    // ── REWRITE / DELETE ─────────────────────────────────────────────────────

    pub fn rewrite(&mut self, rec: &[u8], random_key: Option<&[u8]>) -> &'static str {
        self.op_begin();
        let st = self.rewrite_inner(rec, random_key);
        self.op_finish(st)
    }

    fn rewrite_inner(&mut self, rec: &[u8], random_key: Option<&[u8]>) -> &'static str {
        if self.open != Some(OpenMode::Io) {
            return status::NOT_OPEN_IO;
        }
        // A durability failure recorded by an earlier COMMIT/ROLLBACK, which had
        // no status of its own to report it with. See `io_failed`.
        if self.io_failed && !self.tx_replay {
            return status::IO_ERROR;
        }
        let rec = self.fit(rec);
        let pkey = Self::extract(&self.primary, &rec);
        let recid = match random_key {
            Some(_) => match self.bt_search(self.primary_root, &pkey) {
                Ok(Some(r)) => r,
                Ok(None) => return status::NOT_FOUND,
                Err(_) => return status::IO_ERROR,
            },
            None => match self.current {
                Some(r) => r,
                None => return status::NO_NEXT,
            },
        };
        // Old record (for alt-key diffing + primary-key invariance check).
        let old_loc = match self.dir_get(recid) {
            Ok(l) if l.is_live() => l,
            Ok(_) => return status::NOT_FOUND,
            Err(_) => return status::IO_ERROR,
        };
        let old = match self.load_record_bytes(old_loc) {
            Ok(b) => b,
            Err(_) => return status::IO_ERROR,
        };
        // A sequential REWRITE may not change the record's key — see the
        // in-memory engine. Status 21, the INVALID KEY condition.
        if Self::extract(&self.primary, &old) != pkey {
            return status::SEQUENCE_ERROR;
        }
        // Update alternate indexes whose value changed.
        let alts = self.alternates.clone();
        for (i, ks) in alts.iter().enumerate() {
            // Compare the alternate VALUES, not the tree keys: a duplicates key
            // now carries a join sequence, so two keys for the same record
            // differ even when its alternate value did not change.
            let vo = Self::extract(ks, &old);
            let vn = Self::extract(ks, &rec);
            if vo == vn {
                continue;
            }
            if !ks.duplicates {
                if let Ok(Some(_)) = self.bt_search(self.alt_roots[i], &vn) {
                    return status::DUP_KEY;
                }
            }
            let root = self.alt_roots[i];
            let ko = if ks.duplicates {
                match self.find_alt_key(root, &vo, recid) {
                    Ok(k) => k,
                    Err(_) => return status::IO_ERROR,
                }
            } else {
                Some(vo)
            };
            if let Some(ko) = ko {
                if self.bt_delete(root, &ko).is_err() {
                    return status::IO_ERROR;
                }
            }
            // The record is LEAVING one duplicate set and JOINING another, so
            // it takes a new sequence and lands at the end of the new set —
            // which is the whole point of this change.
            let seq = if ks.duplicates { self.next_seq() } else { 0 };
            let kn = Self::alt_tree_key(ks, &rec, seq);
            match self.bt_insert(root, &kn, recid) {
                Ok(r) => self.alt_roots[i] = r,
                Err(_) => return status::IO_ERROR,
            }
        }
        // Replace the record bytes; the RecordId (and thus all index entries)
        // is unchanged — only the directory location may move.
        if self.free_record_storage(old_loc).is_err() {
            return status::IO_ERROR;
        }
        match self.store_record_bytes(&rec) {
            Ok(loc) => {
                if self.dir_set(recid, loc).is_err() {
                    return status::IO_ERROR;
                }
            }
            Err(_) => return status::IO_ERROR,
        }
        if !self.tx_replay {
            self.undo.push(DiskUndo::Update(old));
        }
        status::OK
    }

    pub fn delete(&mut self, random_key: Option<&[u8]>) -> &'static str {
        self.op_begin();
        let st = self.delete_inner(random_key);
        self.op_finish(st)
    }

    fn delete_inner(&mut self, random_key: Option<&[u8]>) -> &'static str {
        if self.open != Some(OpenMode::Io) {
            return status::NOT_OPEN_IO;
        }
        // A durability failure recorded by an earlier COMMIT/ROLLBACK, which had
        // no status of its own to report it with. See `io_failed`.
        if self.io_failed && !self.tx_replay {
            return status::IO_ERROR;
        }
        let recid = match random_key {
            Some(k) => {
                let key = pad(k, self.primary.len);
                match self.bt_search(self.primary_root, &key) {
                    Ok(Some(r)) => r,
                    Ok(None) => return status::NOT_FOUND,
                    Err(_) => return status::IO_ERROR,
                }
            }
            None => match self.current {
                Some(r) => r,
                None => return status::NO_NEXT,
            },
        };
        let loc = match self.dir_get(recid) {
            Ok(l) if l.is_live() => l,
            Ok(_) => return status::NOT_FOUND,
            Err(_) => return status::IO_ERROR,
        };
        let rec = match self.load_record_bytes(loc) {
            Ok(b) => b,
            Err(_) => return status::IO_ERROR,
        };
        if self.index_remove(&rec, recid).is_err() {
            return status::IO_ERROR;
        }
        if self.free_record_storage(loc).is_err() {
            return status::IO_ERROR;
        }
        if self.dir_set(recid, RecLoc::FREE).is_err() {
            return status::IO_ERROR;
        }
        self.record_count = self.record_count.saturating_sub(1);
        self.current = None;
        if !self.tx_replay {
            self.undo.push(DiskUndo::Delete(rec));
        }
        status::OK
    }

    /// `COMMIT` — make all changes since the last `COMMIT`/`OPEN` durable and
    /// start a fresh transaction (drops the undo log).
    pub fn commit(&mut self) {
        self.undo.clear();
        // A file whose OPEN failed stays known to the program, and `COMMIT`
        // reaches every such file: with nothing open there is nothing to make
        // durable — persisting would reach for a handle that does not exist.
        if self.file.is_none() {
            return;
        }
        self.persist_and_sync();
    }

    /// `ROLLBACK` — undo every `WRITE`/`REWRITE`/`DELETE` since the last
    /// `COMMIT`/`OPEN`, in reverse order, then persist the reverted state.
    pub fn rollback(&mut self) {
        // Nothing open, nothing to undo (see `commit`).
        if self.file.is_none() {
            self.undo.clear();
            return;
        }
        let saved_open = self.open;
        self.open = Some(OpenMode::Io); // allow the inverse ops regardless of mode
        self.tx_replay = true;
        for entry in std::mem::take(&mut self.undo).into_iter().rev() {
            match entry {
                DiskUndo::Insert(pkey) => {
                    self.delete(Some(&pkey));
                }
                DiskUndo::Update(old) => {
                    let pk = Self::extract(&self.primary, &old);
                    self.rewrite(&old, Some(&pk));
                }
                DiskUndo::Delete(old) => {
                    self.write(&old);
                }
            }
        }
        self.tx_replay = false;
        self.open = saved_open;
        self.current = None;
        self.cursor = None;
        self.persist_and_sync();
    }

    /// Write the directory and header, then `fsync`, recording any failure in
    /// [`Self::io_failed`] so a verb that carries a FILE STATUS can report it.
    fn persist_and_sync(&mut self) {
        let mut failed = self.tx_commit().is_err();
        if !self.in_tx {
            // Nothing was pending, so the header still has to be published.
            failed |= self.write_header().is_err();
            failed |= self.sync().is_err();
        }
        self.io_failed |= failed;
    }

    // ── Helpers ──────────────────────────────────────────────────────────────

    fn fit(&self, rec: &[u8]) -> Bytes {
        let mut r = rec.to_vec();
        r.resize(self.record_len.max(rec.len()), b' ');
        r
    }

    fn active_root(&self) -> u64 {
        self.root_of(self.kor)
    }

    fn root_of(&self, kor: usize) -> u64 {
        if kor == 0 {
            self.primary_root
        } else {
            self.alt_roots[kor - 1]
        }
    }

    fn kor_key_len(&self) -> usize {
        if self.kor == 0 {
            self.primary.len
        } else {
            self.alternates[self.kor - 1].len
        }
    }

    // ── Schema / inspect ─────────────────────────────────────────────────────

    fn key_name(&self, idx: usize) -> Option<String> {
        self.key_names.get(idx).cloned().flatten()
    }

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

    pub fn inspect(&self) -> IndexedFileInfo {
        let primary = self.descriptor(1, &self.primary, 0);
        let alternates: Vec<KeyDescriptor> = self
            .alternates
            .iter()
            .enumerate()
            .map(|(i, ks)| self.descriptor((i + 2) as u16, ks, i + 1))
            .collect();
        let total =
            primary.total_length() + alternates.iter().map(|d| d.total_length()).sum::<u32>();
        IndexedFileInfo {
            record_format: RecordFormat::Fixed {
                length: self.record_len as u32,
            },
            key_count: 1 + alternates.len() as u16,
            total_key_length: total,
            primary,
            alternates,
            definition: self.definition.clone(),
        }
    }

    fn schema_matches(&self, stored: &IndexedFileInfo) -> bool {
        crate::indexed::schema_equivalent(&self.inspect(), stored)
    }

    // ── Header + directory persistence (page 0 / dir chain) ──────────────────

    fn write_header(&mut self) -> R<()> {
        let b = self.header_bytes(VERSION);
        self.write_page(0, &b)
    }

    /// Page 0 as container `version` writes it. Only [`Self::write_header`]
    /// asks for the current one; a test asks for 3 to have a file the previous
    /// release would have produced.
    fn header_bytes(&self, version: u16) -> Vec<u8> {
        let mut b = Vec::with_capacity(PAGE_SIZE);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&version.to_le_bytes());
        b.extend_from_slice(&(PAGE_SIZE as u32).to_le_bytes());
        b.push(1u8); // record format: fixed
        b.push(if self.compressing { 1 } else { 0 });
        b.extend_from_slice(&(self.record_len as u32).to_le_bytes());
        b.extend_from_slice(&self.next_page_id.to_le_bytes());
        b.extend_from_slice(&self.free_list_head.to_le_bytes());
        b.extend_from_slice(&self.record_count.to_le_bytes());
        b.extend_from_slice(&self.data_tail.to_le_bytes());
        b.extend_from_slice(&self.primary_root.to_le_bytes());
        b.extend_from_slice(&self.dir_head.to_le_bytes());
        b.extend_from_slice(&self.dir_count.to_le_bytes());
        b.extend_from_slice(&(self.alt_roots.len() as u16).to_le_bytes());
        for r in &self.alt_roots {
            b.extend_from_slice(&r.to_le_bytes());
        }
        // Key schema (for strict validation / inspect): primary + alternates.
        let info = self.inspect();
        let mut keys = vec![info.primary.clone()];
        keys.extend(info.alternates.iter().cloned());
        b.extend_from_slice(&(keys.len() as u16).to_le_bytes());
        for k in &keys {
            b.push(k.duplicates_allowed as u8);
            b.extend_from_slice(&(k.parts.len() as u16).to_le_bytes());
            for p in &k.parts {
                b.extend_from_slice(&p.offset.to_le_bytes());
                b.extend_from_slice(&p.length.to_le_bytes());
            }
        }
        // Version 2, after the variable-length schema so a version 1 reader
        // stops before it. This MUST persist: a `REWRITE` allocates a sequence
        // without adding a record, so the counter outruns the RecordId
        // high-water mark, and a reopen that restarted from it would hand out
        // sequences already on disk — two identical keys in one B+tree.
        b.extend_from_slice(&self.next_alt_seq.to_le_bytes());
        // Version 3: the radix directory's root and height. `dir_head` above is
        // 0 in a converted container, and non-zero only in the window between
        // the version flip and the old chain's pages being reclaimed.
        b.extend_from_slice(&self.dir_root.to_le_bytes());
        b.push(self.dir_height);
        // The container's only checksum, and the reason a torn header is
        // detectable at all. It covers every byte before it.
        let sum = crate::indexed::crc32(&b);
        b.extend_from_slice(&sum.to_le_bytes());
        // Version 4: where the record definition is. After version 3's
        // checksum, and with a checksum of its own, so a version 3 reader — which
        // verifies and stops at its own — never sees it.
        if version >= 4 {
            let ext = b.len();
            b.extend_from_slice(&self.meta_page.to_le_bytes());
            b.extend_from_slice(&self.meta_len.to_le_bytes());
            b.extend_from_slice(&self.meta_crc.to_le_bytes());
            let ext_sum = crate::indexed::crc32(&b[ext..]);
            b.extend_from_slice(&ext_sum.to_le_bytes());
        }
        b
    }

    // ── The record definition (version 4) ────────────────────────────────────

    /// Write `text` as a run of consecutive `PT_META` pages at the end of the
    /// container, and return where it starts, how long it is and its checksum.
    /// Nothing points at the pages until a header does.
    fn write_meta_chain(&mut self, text: &str) -> R<(u64, u32, u32)> {
        let bytes = text.as_bytes();
        let first = self.next_page_id;
        let mut pages = 0u64;
        for (seq, chunk) in bytes.chunks(META_PAYLOAD).enumerate() {
            let mut p = Vec::with_capacity(PAGE_SIZE);
            p.push(PT_META);
            p.push(META_KIND_FD_TEXT);
            p.extend_from_slice(&[0, 0]);
            p.extend_from_slice(&(seq as u32).to_le_bytes());
            p.extend_from_slice(&(chunk.len() as u32).to_le_bytes());
            p.extend_from_slice(&crate::indexed::crc32(chunk).to_le_bytes());
            p.extend_from_slice(chunk);
            self.write_page(first + seq as u64, &p)?;
            pages += 1;
        }
        self.next_page_id += pages;
        Ok((first, bytes.len() as u32, crate::indexed::crc32(bytes)))
    }

    /// The record definition the container carries, if it carries one.
    ///
    /// `Ok(None)` for a file written before version 4, or by a program that
    /// declared none. An error means the pages are damaged — which never makes
    /// the records unreadable: the definition describes them, it is not part of
    /// them.
    pub fn read_definition(&mut self) -> R<Option<String>> {
        if self.meta_page == 0 || self.meta_len == 0 {
            return Ok(None);
        }
        let total = self.meta_len as usize;
        let mut bytes = Vec::with_capacity(total);
        let mut seq = 0u32;
        while bytes.len() < total {
            let p = self.read_page(self.meta_page + seq as u64)?;
            let len = u32::from_le_bytes(p[8..12].try_into().unwrap()) as usize;
            let sum = u32::from_le_bytes(p[12..16].try_into().unwrap());
            let seq_stored = u32::from_le_bytes(p[4..8].try_into().unwrap());
            if p[0] != PT_META || p[1] != META_KIND_FD_TEXT || seq_stored != seq || len > META_PAYLOAD {
                return Err(corrupt("a page of the record definition is not one"));
            }
            let chunk = &p[META_HDR..META_HDR + len];
            if crate::indexed::crc32(chunk) != sum {
                return Err(corrupt("a page of the record definition does not match its checksum"));
            }
            bytes.extend_from_slice(chunk);
            seq += 1;
        }
        if bytes.len() != total || crate::indexed::crc32(&bytes) != self.meta_crc {
            return Err(corrupt("the record definition does not match its checksum"));
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|_| corrupt("the record definition is not UTF-8"))
    }

    /// Give a file that has no record definition the one the program declares:
    /// the conversion from version 3 to version 4.
    ///
    /// Done as a transaction of its own, so a crash leaves the file as it was:
    /// the definition goes into new pages at the end of the container, nothing
    /// refers to them until the header does, and the header is journalled like
    /// any other page. A file that already carries a definition is left alone —
    /// two programs may describe the same bytes differently, and neither should
    /// overwrite the other.
    fn publish_definition(&mut self) -> R<()> {
        let Some(text) = self.definition.clone() else {
            return Ok(());
        };
        if self.meta_page != 0 {
            return Ok(());
        }
        self.in_tx = true;
        let (first, len, crc) = self.write_meta_chain(&text)?;
        self.meta_page = first;
        self.meta_len = len;
        self.meta_crc = crc;
        self.tx_commit()
    }

    /// Load page 0 into the header fields; returns the stored schema.
    fn load_header(&mut self) -> R<Option<IndexedFileInfo>> {
        let p = self.read_page(0)?;
        if &p[0..8] != MAGIC {
            return Ok(None);
        }
        let mut i = 8 + 2 + 4; // magic + version + page_size
        let _rf = p[i];
        i += 1;
        self.compressing = p[i] != 0;
        i += 1;
        let read_u32 = |p: &[u8], i: usize| u32::from_le_bytes(p[i..i + 4].try_into().unwrap());
        let read_u64 = |p: &[u8], i: usize| u64::from_le_bytes(p[i..i + 8].try_into().unwrap());
        self.record_len = read_u32(&p, i) as usize;
        i += 4;
        self.next_page_id = read_u64(&p, i);
        i += 8;
        self.free_list_head = read_u64(&p, i);
        i += 8;
        self.record_count = read_u64(&p, i);
        i += 8;
        self.data_tail = read_u64(&p, i);
        i += 8;
        self.primary_root = read_u64(&p, i);
        i += 8;
        self.dir_head = read_u64(&p, i);
        i += 8;
        let dir_len = read_u64(&p, i) as usize;
        i += 8;
        let n_alt = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
        i += 2;
        self.alt_roots = Vec::with_capacity(n_alt);
        for _ in 0..n_alt {
            self.alt_roots.push(read_u64(&p, i));
            i += 8;
        }
        // Schema for validation.
        let key_count = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
        i += 2;
        let mut descs = Vec::with_capacity(key_count);
        for kn in 0..key_count {
            let dup = p[i] != 0;
            i += 1;
            let parts_n = u16::from_le_bytes([p[i], p[i + 1]]) as usize;
            i += 2;
            let mut parts = Vec::with_capacity(parts_n);
            for _ in 0..parts_n {
                let off = read_u32(&p, i);
                i += 4;
                let len = read_u32(&p, i);
                i += 4;
                parts.push(KeyPart {
                    offset: off,
                    length: len,
                    encoding: KeyEncoding::Bytes,
                });
            }
            descs.push(KeyDescriptor {
                key_number: (kn + 1) as u16,
                name: None,
                parts,
                duplicates_allowed: dup,
                ordering: KeyOrdering::Ascending,
            });
        }
        // Version 2 appends the alternate join-sequence counter here. A
        // version 1 container has nothing at `i`, and `next_seq` then lifts
        // itself to the RecordId high-water mark instead, which is correct for
        // a file whose suffixes *are* RecordIds.
        let version = u16::from_le_bytes([p[8], p[9]]);
        self.next_alt_seq = if version >= 2 && i + 8 <= p.len() {
            read_u64(&p, i)
        } else {
            0
        };
        i += 8;

        // Version 3 replaced the directory chain with a radix page table, and
        // gave the header the container's first checksum.
        if version >= 3 {
            self.dir_root = read_u64(&p, i);
            i += 8;
            self.dir_height = p[i];
            i += 1;
            let stored = read_u32(&p, i);
            if stored != crate::indexed::crc32(&p[..i]) {
                return Err(corrupt(
                    "the container header does not match its checksum — it was \
                     torn by a crash during the write that published it",
                ));
            }
            self.dir_count = dir_len as u64;
            self.pending_migration = None;
            // Version 4 appends where the record definition is, with a
            // checksum of its own. A bad one means no definition — the
            // records do not depend on it.
            self.meta_page = 0;
            self.meta_len = 0;
            self.meta_crc = 0;
            if version >= 4 {
                let ext = i + 4;
                if ext + 20 <= p.len() {
                    let ext_sum = read_u32(&p, ext + 16);
                    if ext_sum == crate::indexed::crc32(&p[ext..ext + 16]) {
                        self.meta_page = read_u64(&p, ext);
                        self.meta_len = read_u32(&p, ext + 8);
                        self.meta_crc = read_u32(&p, ext + 12);
                    }
                }
            }
        } else {
            // Unconverted. `dir_head` and `dir_len` describe the old chain;
            // `migrate()` reads it and publishes a radix directory in its place.
            self.dir_root = 0;
            self.dir_height = 0;
            self.dir_count = 0;
            self.pending_migration = Some(dir_len);
        }

        let primary = descs.first().cloned().unwrap_or(KeyDescriptor {
            key_number: 1,
            name: None,
            parts: vec![],
            duplicates_allowed: false,
            ordering: KeyOrdering::Ascending,
        });
        let alternates = if descs.len() > 1 {
            descs[1..].to_vec()
        } else {
            Vec::new()
        };
        let total =
            primary.total_length() + alternates.iter().map(|d| d.total_length()).sum::<u32>();
        Ok(Some(IndexedFileInfo {
            record_format: RecordFormat::Fixed {
                length: self.record_len as u32,
            },
            key_count: key_count as u16,
            total_key_length: total,
            primary,
            alternates,
            definition: None,
        }))
    }

    /// Convert a **version ≤ 2** container to version 3 — once, and provably
    /// only once.
    ///
    /// The whole design of this function is the answer to one constraint: *it
    /// must be incapable of looping*. So:
    ///
    /// * **The header's `version` field is the only source of truth.** Nothing
    ///   else is consulted, and nothing else can disagree with it.
    /// * **The version flip is the last durable act.** Everything the
    ///   conversion builds is written and fsynced first; publishing it is a
    ///   single page-0 write, and that write is the conversion's only commit
    ///   point.
    /// * **A retry starts clean.** Up to the flip the container is untouched:
    ///   the old chain is read, never written, and the pages the new directory
    ///   occupies were allocated only in memory — `next_page_id` and the free
    ///   list reach the disk with the header, so an interrupted attempt hands
    ///   the same page ids back to the next one. There is nothing to leak and
    ///   nothing to clean up, so repeated interruption converges rather than
    ///   accumulating.
    /// * **After the flip, one bounded step remains** — reclaiming the old
    ///   chain's pages. It is idempotent, it is driven by `dir_head` being
    ///   non-zero in a version 3 header, and it cannot send the container back
    ///   to version 2.
    fn migrate(&mut self) -> R<()> {
        let Some(dir_len) = self.pending_migration else {
            return Ok(());
        };
        let legacy = self.read_legacy_directory(dir_len)?;

        // Build the radix directory in pages that, until the header lands, no
        // durable state claims. Dead slots are simply not written: an absent
        // subtree already reads as FREE, so the conversion skips the holes.
        self.dir_root = 0;
        self.dir_height = 0;
        self.dir_count = 0;
        for (recid, loc) in legacy.iter().enumerate() {
            if loc.is_live() {
                self.dir_set(recid as u64, *loc)?;
            }
        }
        self.dir_count = legacy.len() as u64;
        if let Some(f) = self.file.as_mut() {
            f.sync_all()?;
        }

        // ── the commit point ────────────────────────────────────────────────
        // `dir_head` still names the old chain, deliberately: it is what tells
        // the next open that the chain's pages are waiting to be reclaimed.
        self.write_header()?;
        if let Some(f) = self.file.as_mut() {
            f.sync_all()?;
        }
        self.pending_migration = None;

        self.reclaim_legacy_chain()
    }

    /// Give the old directory chain's pages back to the free list.
    ///
    /// Runs after the version flip, and is safe to run any number of times: a
    /// container with `dir_head == 0` has nothing to do. If it is interrupted,
    /// the next open finds a version 3 header whose `dir_head` is still set and
    /// finishes the job. The worst outcome is pages that stay allocated, which
    /// costs space and breaks nothing.
    fn reclaim_legacy_chain(&mut self) -> R<()> {
        if self.dir_head == 0 {
            return Ok(());
        }
        for id in self.legacy_chain_pages()? {
            self.free_page(id)?;
        }
        self.dir_head = 0;
        self.write_header()?;
        if let Some(f) = self.file.as_mut() {
            f.sync_all()?;
        }
        Ok(())
    }

    /// Crash in the middle of a commit: write the journal, write only the
    /// first `pages` of the transaction's changed pages, and stop — no header,
    /// no journal removal.
    ///
    /// Test-only. It reproduces the exact state a power loss leaves, which is
    /// otherwise reachable only by killing a process at the right microsecond.
    #[cfg(test)]
    fn crash_mid_commit(&mut self, pages: usize) -> R<()> {
        assert!(self.in_tx, "there must be a transaction to interrupt");
        self.in_tx = false;
        let dirty = std::mem::take(&mut self.dirty);
        let undo = std::mem::take(&mut self.undo_pages);
        self.journal_create(&undo, false)?;
        for (id, page) in dirty.iter().take(pages) {
            self.write_page_raw(*id, page)?;
        }
        self.sync()?;
        // … and here the process dies. The journal stays, the header is the
        // one from before the transaction, and the container is part-written.
        self.open = None;
        self.file = None;
        Ok(())
    }

    /// Crash in the middle of a **spill**: the journal extended and certified, only the first `pages`
    /// of the write set in the container, and no commit. Test-only; the state a power loss leaves
    /// part-way through a checkpoint of a long transaction.
    #[cfg(test)]
    fn crash_mid_spill(&mut self, pages: usize) -> R<()> {
        assert!(self.in_tx, "there must be a transaction to interrupt");
        self.write_header()?;
        self.in_tx = false;
        let dirty = std::mem::take(&mut self.dirty);
        let undo = std::mem::take(&mut self.undo_pages);
        if self.jrn_live {
            self.journal_append(&undo)?;
        } else {
            self.journal_create(&undo, true)?;
        }
        self.journal_certify()?;
        for (id, page) in dirty.iter().take(pages) {
            self.write_page_raw(*id, page)?;
        }
        self.sync()?;
        self.open = None;
        self.file = None;
        self.jrn_file = None;
        Ok(())
    }

    /// Rewrite this container in the **version 2** form — the directory as a
    /// linked chain, and a header with neither radix fields nor a checksum.
    ///
    /// Test-only, and the only remaining writer of that format. It exists so
    /// the conversion can be exercised against a container the retired code
    /// would have produced, rather than against a hand-rolled approximation
    /// that drifts from what is actually in the field.
    #[cfg(test)]
    fn downgrade_to_v2(&mut self) -> R<()> {
        let mut dir = Vec::with_capacity(self.dir_count as usize);
        for recid in 0..self.dir_count {
            dir.push(self.dir_get(recid)?);
        }
        const ENTRY: usize = 15; // kind(1) + page(8) + slot(2) + len(4)
        let per_page = (PAGE_SIZE - 11) / ENTRY;
        let chunks: Vec<Vec<RecLoc>> = dir.chunks(per_page.max(1)).map(|c| c.to_vec()).collect();
        let mut ids = Vec::with_capacity(chunks.len());
        for _ in 0..chunks.len() {
            ids.push(self.alloc_page()?);
        }
        for (ci, chunk) in chunks.iter().enumerate() {
            let next = if ci + 1 < ids.len() { ids[ci + 1] } else { 0 };
            let mut b = Vec::with_capacity(PAGE_SIZE);
            b.push(PT_DIR);
            b.extend_from_slice(&next.to_le_bytes());
            b.extend_from_slice(&(chunk.len() as u16).to_le_bytes());
            for e in chunk.iter() {
                b.push(e.kind);
                b.extend_from_slice(&e.page.to_le_bytes());
                b.extend_from_slice(&e.slot.to_le_bytes());
                b.extend_from_slice(&e.len.to_le_bytes());
            }
            self.write_page(ids[ci], &b)?;
        }
        self.dir_head = ids.first().copied().unwrap_or(0);
        let dir_len = dir.len() as u64;

        // The version 2 header, byte for byte.
        let mut b = Vec::with_capacity(PAGE_SIZE);
        b.extend_from_slice(MAGIC);
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&(PAGE_SIZE as u32).to_le_bytes());
        b.push(1u8);
        b.push(if self.compressing { 1 } else { 0 });
        b.extend_from_slice(&(self.record_len as u32).to_le_bytes());
        b.extend_from_slice(&self.next_page_id.to_le_bytes());
        b.extend_from_slice(&self.free_list_head.to_le_bytes());
        b.extend_from_slice(&self.record_count.to_le_bytes());
        b.extend_from_slice(&self.data_tail.to_le_bytes());
        b.extend_from_slice(&self.primary_root.to_le_bytes());
        b.extend_from_slice(&self.dir_head.to_le_bytes());
        b.extend_from_slice(&dir_len.to_le_bytes());
        b.extend_from_slice(&(self.alt_roots.len() as u16).to_le_bytes());
        for r in &self.alt_roots {
            b.extend_from_slice(&r.to_le_bytes());
        }
        let info = self.inspect();
        let mut keys = vec![info.primary.clone()];
        keys.extend(info.alternates.iter().cloned());
        b.extend_from_slice(&(keys.len() as u16).to_le_bytes());
        for k in &keys {
            b.push(k.duplicates_allowed as u8);
            b.extend_from_slice(&(k.parts.len() as u16).to_le_bytes());
            for p in &k.parts {
                b.extend_from_slice(&p.offset.to_le_bytes());
                b.extend_from_slice(&p.length.to_le_bytes());
            }
        }
        b.extend_from_slice(&self.next_alt_seq.to_le_bytes());
        self.write_page(0, &b)?;
        if let Some(f) = self.file.as_mut() {
            f.sync_all()?;
        }
        Ok(())
    }

    /// Read a **version ≤ 2** directory chain into memory, for conversion.
    ///
    /// The chain is 15-byte entries packed 272 to a page, threaded head to
    /// tail. This is the only code left that understands it, and it reads
    /// without writing: the chain stays intact on disk until the converted
    /// directory has been published, so an interrupted conversion leaves the
    /// container exactly as it found it.
    fn read_legacy_directory(&mut self, dir_len: usize) -> R<Vec<RecLoc>> {
        let mut out = Vec::with_capacity(dir_len);
        let mut pid = self.dir_head;
        let mut guard = 0u64;
        while pid != 0 {
            // A chain that points back into itself must not spin.
            guard += 1;
            if guard > self.next_page_id + 1 {
                return Err(corrupt("the directory chain loops back on itself"));
            }
            let p = self.read_page(pid)?;
            if p[0] != PT_DIR {
                return Err(corrupt("a directory chain page is not a directory page"));
            }
            let next = u64::from_le_bytes(p[1..9].try_into().unwrap());
            let count = u16::from_le_bytes([p[9], p[10]]) as usize;
            let mut i = 11;
            for _ in 0..count {
                if i + 15 > PAGE_SIZE {
                    return Err(corrupt("a directory chain page claims more entries than it holds"));
                }
                out.push(RecLoc {
                    kind: p[i],
                    page: u64::from_le_bytes(p[i + 1..i + 9].try_into().unwrap()),
                    slot: u16::from_le_bytes([p[i + 9], p[i + 10]]),
                    len: u32::from_le_bytes(p[i + 11..i + 15].try_into().unwrap()),
                });
                i += 15;
            }
            pid = next;
        }
        Ok(out)
    }

    /// The page ids of a **version ≤ 2** directory chain.
    fn legacy_chain_pages(&mut self) -> R<Vec<u64>> {
        let mut ids = Vec::new();
        let mut pid = self.dir_head;
        while pid != 0 {
            if ids.len() as u64 > self.next_page_id + 1 {
                return Err(corrupt("the directory chain loops back on itself"));
            }
            let p = self.read_page(pid)?;
            ids.push(pid);
            pid = u64::from_le_bytes(p[1..9].try_into().unwrap());
        }
        Ok(ids)
    }

    /// Read a file's schema without opening it for I/O (the disk equivalent of
    /// `IndexedFile::inspect_path`).
    pub fn inspect_path(path: impl AsRef<Path>) -> R<Option<IndexedFileInfo>> {
        let mut probe = DiskIndexedFile::new(
            path.as_ref(),
            0,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 0,
                duplicates: false,
            },
            Vec::new(),
        );
        if !path.as_ref().exists() {
            return Ok(None);
        }
        let f = OpenOptions::new().read(true).open(path.as_ref())?;
        probe.file = Some(f);
        probe.strict_metadata = false;
        let mut info = probe.load_header()?;
        // The definition describes the records and never gates them: pages
        // that are damaged are reported as no definition, not as a bad file.
        if let Some(info) = info.as_mut() {
            info.definition = probe.read_definition().ok().flatten();
        }
        Ok(info)
    }

    /// Whether `OPEN INPUT` of this file would have to work on a temporary
    /// copy: a recovery journal beside it, a directory in an older format, or
    /// an interrupted reclaim. Reads the header only, without write access —
    /// so a registered file (spec 075) can be refused, or held in memory,
    /// instead of copied.
    pub fn input_needs_copy(path: impl AsRef<Path>) -> R<bool> {
        let mut probe = DiskIndexedFile::new(
            path.as_ref(),
            0,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 0,
                duplicates: false,
            },
            Vec::new(),
        );
        if probe.journal_path().exists() {
            return Ok(true);
        }
        let f = OpenOptions::new().read(true).open(path.as_ref())?;
        probe.file = Some(f);
        probe.strict_metadata = false;
        probe.load_header()?;
        Ok(probe.pending_migration.is_some() || probe.dir_head != 0)
    }
}

impl crate::indexed::IndexedStore for DiskIndexedFile {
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
    fn set_definition(&mut self, text: Option<String>) {
        DiskIndexedFile::set_definition(self, text)
    }
    fn commit(&mut self) {
        self.commit()
    }
    fn rollback(&mut self) {
        self.rollback()
    }
}

// ── Free helpers ─────────────────────────────────────────────────────────────

/// Make a file's directory entry durable: creating or removing a file is not,
/// by an `fsync` of the file alone, on every file system. Best effort — a
/// platform that cannot open a directory goes without.
fn sync_dir(file: &Path) {
    #[cfg(unix)]
    {
        let dir = match file.parent() {
            Some(d) if !d.as_os_str().is_empty() => d,
            _ => Path::new("."),
        };
        if let Ok(d) = File::open(dir) {
            let _ = d.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = file;
}

fn corrupt(msg: &str) -> std::io::Error {
    std::io::Error::new(std::io::ErrorKind::InvalidData, msg.to_string())
}

fn pad(key: &[u8], len: usize) -> Bytes {
    let mut k = key.to_vec();
    k.resize(len, b' ');
    k
}

/// The comparable prefix of a B+tree key: for a duplicates-allowed alternate
/// the trailing 8-byte RecordId is dropped so comparisons use the alt value.
fn key_prefix(k: &[u8], dup: bool, klen: usize) -> &[u8] {
    if dup && k.len() >= klen {
        &k[..klen]
    } else {
        k
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("prcidxd-{}-{}.idx", std::process::id(), name))
    }

    /// Record: 5-byte ID (primary @0) + 10-byte NAME (alt @5) = 15 bytes.
    fn rec(id: &str, name: &str) -> Bytes {
        let mut r = format!("{id:0>5}{name:<10}").into_bytes();
        r.truncate(15);
        r.resize(15, b' ');
        r
    }
    fn newfile(p: PathBuf, dup: bool, compress: bool) -> DiskIndexedFile {
        let mut f = DiskIndexedFile::new(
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
        f.set_compressing(compress);
        f
    }
    /// Primary-key-only file (no alternate) for tests that reuse the NAME field.
    fn newfile_pk(p: PathBuf) -> DiskIndexedFile {
        DiskIndexedFile::new(
            p,
            15,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 5,
                duplicates: false,
            },
            Vec::new(),
        )
    }

    /// The same file as the MEMORY engine sees it: same record, same keys.
    fn memfile(p: PathBuf, persist: bool) -> crate::indexed::IndexedFile {
        let mut f = crate::indexed::IndexedFile::new(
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
                duplicates: true,
            }],
        );
        f.set_persist(persist);
        f
    }

    fn names_by_key(recs: &[(String, String)]) -> String {
        recs.iter().map(|(k, n)| format!("{k}:{n}")).collect::<Vec<_>>().join(",")
    }

    fn scan_disk(p: &PathBuf) -> String {
        let mut f = newfile(p.clone(), true, false);
        assert_eq!(f.open(OpenMode::Input), status::OK, "DISK open");
        let mut out = Vec::new();
        while let (Some(r), _) = f.read_seq(ReadDir::Next) {
            out.push((
                String::from_utf8_lossy(&r[..5]).into_owned(),
                String::from_utf8_lossy(&r[5..]).trim().to_owned(),
            ));
        }
        f.close();
        names_by_key(&out)
    }

    /// A small generator, so that a failure repeats.
    struct Dice(u64);
    impl Dice {
        fn below(&mut self, n: u64) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0 % n
        }
    }

    /// What a bulk test's records look like: a primary key, an alternate with
    /// duplicates, one without, and a filler that sets the record's length.
    #[derive(Clone, Copy)]
    struct Shape {
        key: usize,
        filler: usize,
        compress: bool,
    }

    impl Shape {
        fn rec(&self, id: u64, group: u64, unique: u64) -> Bytes {
            let k = self.key;
            let mut r = format!("{id:0>k$}{group:0>k$}{unique:0>k$}").into_bytes();
            r.extend((0..self.filler).map(|n| b'A' + ((n as u64 * 7 + id) % 26) as u8));
            r
        }
        fn file(&self, p: &Path) -> DiskIndexedFile {
            let spec = |n: usize, duplicates| KeySpec { parts: Vec::new(), offset: n * self.key, len: self.key, duplicates };
            let mut f = DiskIndexedFile::new(p, self.key * 3 + self.filler, spec(0, false), vec![spec(1, true), spec(2, false)]);
            f.set_compressing(self.compress);
            f
        }
    }

    /// Every record by every key, forwards and backwards.
    fn all_scans(f: &mut DiskIndexedFile) -> Vec<Vec<Bytes>> {
        let mut out = Vec::new();
        for kor in 0..3 {
            for (op, edge, dir) in [(StartOp::Ge, 0u8, ReadDir::Next), (StartOp::Le, 0xFF, ReadDir::Previous)] {
                f.set_key_of_reference(kor);
                let key = vec![edge; f.primary.len];
                let mut scan = Vec::new();
                if f.start(op, &key) == status::OK {
                    while let (Some(r), _) = f.read_seq(dir) {
                        scan.push(r);
                    }
                }
                out.push(scan);
            }
        }
        out
    }

    /// The container [`DiskIndexedFile::bulk_load`] writes is the one a `WRITE`
    /// per record gives, and stays the same file under the same operations.
    #[test]
    fn a_bulk_loaded_container_is_the_one_the_writes_give() {
        let small = Shape { key: 8, filler: 20, compress: false };
        let packed = Shape { key: 8, filler: 300, compress: true };
        // Three keys to a leaf, and records that take an overflow chain.
        let large = Shape { key: 1100, filler: 5000, compress: false };
        let cases = [
            (small, 0u64),
            (small, 1),
            (small, 2),
            (small, 255),
            (small, 256),
            (small, 6000),
            (packed, 900),
            (large, 1),
            (large, 4),
            (large, 7),
            (large, 60),
        ];
        for (case, (shape, count)) in cases.into_iter().enumerate() {
            let mut dice = Dice(0x9E37_79B9 + case as u64);
            let records: Vec<Bytes> = (0..count)
                .map(|n| shape.rec(n * 10 + 5, dice.below(count / 20 + 3), (n * 7919) % 1_000_003))
                .collect();
            let (a, b) = (tmp(&format!("bulk-{case}-a")), tmp(&format!("bulk-{case}-b")));
            write_disk_container(&a, shape.key * 3 + shape.filler, &shape.file(&a).primary, &shape.file(&a).alternates, &[], shape.compress, None, &records)
                .unwrap();
            let mut written = shape.file(&b);
            assert_eq!(written.open(OpenMode::Output), status::OK);
            for r in &records {
                assert_eq!(written.write(r), status::OK);
            }
            assert_eq!(written.close(), status::OK);

            let mut bulk = shape.file(&a);
            assert_eq!((bulk.open(OpenMode::Io), written.open(OpenMode::Io)), (status::OK, status::OK));
            let facts = |f: &DiskIndexedFile| (f.record_count, f.dir_count, f.dir_height, f.next_alt_seq, f.free_list_head);
            assert_eq!(facts(&bulk), facts(&written), "case {case}");
            assert!(bulk.next_page_id <= written.next_page_id, "case {case}: more pages than the writes took");
            let scans = all_scans(&mut bulk);
            assert_eq!(scans[0], records, "case {case}");
            assert!(scans == all_scans(&mut written), "case {case}: the two files read differently");

            let steps = if shape.key > 100 { 150 } else { 1500 };
            for step in 0..steps {
                let id = dice.below(count * 10 + 20);
                let r = shape.rec(id, dice.below(count / 20 + 3), dice.below(1_000_003));
                let key = r[..shape.key].to_vec();
                let (x, y) = match dice.below(4) {
                    0 | 1 => (bulk.write(&r), written.write(&r)),
                    2 => (bulk.rewrite(&r, Some(&key)), written.rewrite(&r, Some(&key))),
                    _ => (bulk.delete(Some(&key)), written.delete(Some(&key))),
                };
                assert_eq!(x, y, "case {case}, step {step}");
            }
            assert!(all_scans(&mut bulk) == all_scans(&mut written), "case {case}: they differ after the same operations");
            assert_eq!((bulk.close(), written.close()), (status::OK, status::OK));
            let _ = (std::fs::remove_file(&a), std::fs::remove_file(&b));
        }
    }

    /// The order a MEMORY file's entries joined their duplicate sets is kept,
    /// and an entry that joins later goes after them.
    #[test]
    fn a_bulk_load_keeps_the_join_order_it_is_given() {
        let shape = Shape { key: 8, filler: 0, compress: false };
        let p = tmp("bulk-join");
        let records: Vec<Bytes> = (0..500).map(|n| shape.rec(n, n % 3, n)).collect();
        let seqs: Vec<Vec<u64>> = (0..500).map(|n| vec![(n * 173) % 500, 0]).collect();
        let f = shape.file(&p);
        write_disk_container_in_join_order(&p, 24, &f.primary, &f.alternates, &[], false, None, &records, Some(&seqs)).unwrap();
        let mut want: Vec<(u64, u64, usize)> = (0..500).map(|n| (n % 3, seqs[n as usize][0], n as usize)).collect();
        want.sort_unstable();
        let mut want: Vec<Bytes> = want.into_iter().map(|(_, _, n)| records[n].clone()).collect();
        let mut f = shape.file(&p);
        assert_eq!(f.open(OpenMode::Io), status::OK);
        assert!(all_scans(&mut f)[2] == want);
        let late = shape.rec(900, 2, 900);
        assert_eq!(f.write(&late), status::OK);
        want.push(late);
        assert!(all_scans(&mut f)[2] == want, "the newcomer is last of its set");
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    /// Two records with one value in a key without duplicates leave the file
    /// that was there alone, as the writes did.
    #[test]
    fn a_bulk_load_refuses_a_repeated_key() {
        let shape = Shape { key: 8, filler: 0, compress: false };
        let p = tmp("bulk-dup");
        std::fs::write(&p, b"before").unwrap();
        let f = shape.file(&p);
        for records in [vec![shape.rec(1, 1, 1), shape.rec(1, 2, 2)], vec![shape.rec(1, 1, 7), shape.rec(2, 1, 7)]] {
            let e = write_disk_container(&p, 24, &f.primary, &f.alternates, &[], false, None, &records).unwrap_err();
            assert!(e.to_string().contains("status 22"), "{e}");
            assert_eq!(std::fs::read(&p).unwrap(), b"before");
            assert!(!PathBuf::from(format!("{}.convert", p.display())).exists());
        }
        let _ = std::fs::remove_file(&p);
    }

    /// Enough records for a third level of the RecordId directory.
    #[test]
    fn a_bulk_load_builds_a_directory_of_three_levels() {
        let p = tmp("bulk-dir");
        let count = DIR_LEAF_FAN * DIR_IDX_FAN + 300;
        let records: Vec<Bytes> = (0..count).map(|n| format!("{n:0>7}").into_bytes()).collect();
        let key = KeySpec { parts: Vec::new(), offset: 0, len: 7, duplicates: false };
        write_disk_container(&p, 7, &key, &[], &[], false, None, &records).unwrap();
        let mut f = DiskIndexedFile::new(&p, 7, key, Vec::new());
        assert_eq!(f.open(OpenMode::Io), status::OK);
        assert_eq!((f.dir_height, f.dir_count), (3, count));
        for n in [0, 254, 255, DIR_LEAF_FAN * DIR_IDX_FAN - 1, DIR_LEAF_FAN * DIR_IDX_FAN, count - 1] {
            assert_eq!(f.read_key(&records[n as usize]).0.as_ref(), Some(&records[n as usize]));
        }
        assert_eq!(f.write(b"9999999"), status::OK);
        assert_eq!(f.read_key(b"9999999").0.unwrap(), b"9999999");
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A `STORAGE IS DISK` file opened as `STORAGE IS MEMORY` shows its records,
    /// and a MEMORY session `WITH PERSISTENCE` saves them back in the DISK
    /// format, its own changes included. It used to load EMPTY and then save the
    /// empty image over the file at CLOSE, destroying every record (operator,
    /// 2026-09-24).
    #[test]
    fn a_disk_file_opened_as_memory_keeps_its_records_and_its_format() {
        let p = tmp("disk-as-memory");
        let _ = std::fs::remove_file(&p);
        let mut d = newfile(p.clone(), true, false);
        assert_eq!(d.open(OpenMode::Output), status::OK);
        assert_eq!(d.write(&rec("1", "ALPHA")), status::OK);
        assert_eq!(d.write(&rec("2", "BETA")), status::OK);
        d.close();

        let mut m = memfile(p.clone(), true);
        assert_eq!(m.open(OpenMode::Io), status::OK);
        let (r, st) = m.read_key(b"00002");
        assert_eq!(st, status::OK, "the DISK file's record is visible as MEMORY");
        assert_eq!(&r.unwrap()[5..9], b"BETA");
        assert_eq!(m.write(&rec("3", "GAMMA")), status::OK);
        assert_eq!(m.close(), status::OK);

        assert!(is_disk_container(&p), "saved back as PRCIDXD1, not PRCIDX1");
        assert_eq!(scan_disk(&p), "00001:ALPHA,00002:BETA,00003:GAMMA");
        let _ = std::fs::remove_file(&p);
    }

    /// Opened `INPUT` as MEMORY, a DISK file is only read: a WRITE is refused,
    /// and `CLOSE` saves nothing even `WITH PERSISTENCE` — the file keeps every
    /// byte it had (operator, 2026-09-24: an INPUT open never persists).
    #[test]
    fn a_disk_file_opened_input_as_memory_is_never_written() {
        let p = tmp("disk-input-as-memory");
        let _ = std::fs::remove_file(&p);
        let mut d = newfile(p.clone(), true, false);
        assert_eq!(d.open(OpenMode::Output), status::OK);
        assert_eq!(d.write(&rec("1", "ALPHA")), status::OK);
        d.close();
        let before = std::fs::read(&p).unwrap();

        let mut m = memfile(p.clone(), true);
        assert_eq!(m.open(OpenMode::Input), status::OK);
        assert_eq!(m.read_key(b"00001").1, status::OK);
        assert_eq!(m.write(&rec("2", "BETA")), status::NOT_OPEN_OUTPUT, "INPUT refuses a WRITE");
        assert_eq!(m.close(), status::OK);

        assert_eq!(std::fs::read(&p).unwrap(), before, "not one byte of the file changed");
        let _ = std::fs::remove_file(&p);
    }

    /// A `STORAGE IS MEMORY` file opened as `STORAGE IS DISK` is converted, every
    /// record kept, instead of being refused with 39 — and the MEMORY engine can
    /// read it again afterwards.
    #[test]
    fn a_memory_file_opened_as_disk_is_converted_not_refused() {
        let p = tmp("memory-as-disk");
        let _ = std::fs::remove_file(&p);
        let mut m = memfile(p.clone(), true);
        assert_eq!(m.open(OpenMode::Output), status::OK);
        assert_eq!(m.write(&rec("7", "SEVEN")), status::OK);
        assert_eq!(m.write(&rec("8", "EIGHT")), status::OK);
        assert_eq!(m.close_as_legacy_prcidx1(), status::OK, "a MEMORY file written before 1.80.37");
        assert_eq!(container_magic(&p).as_ref().map(|m| &m[..]), Some(&b"PRCIDX1\0"[..]));

        let mut d = newfile(p.clone(), true, false);
        assert_eq!(d.open(OpenMode::Io), status::OK, "converted, not refused with 39");
        assert_eq!(d.write(&rec("9", "NINE")), status::OK);
        d.close();
        assert_eq!(scan_disk(&p), "00007:SEVEN,00008:EIGHT,00009:NINE");

        let mut again = memfile(p.clone(), false);
        assert_eq!(again.open(OpenMode::Input), status::OK);
        assert_eq!(again.read_key(b"00009").1, status::OK, "MEMORY reads the converted file");
        again.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A file that is no indexed container at all is refused — never taken for
    /// an empty file, which `WITH PERSISTENCE` would then save over it.
    #[test]
    fn an_unknown_file_is_refused_as_memory_and_left_untouched() {
        let p = tmp("not-a-container");
        std::fs::write(&p, b"this is somebody's text file, not an index").unwrap();
        let mut m = memfile(p.clone(), true);
        assert_eq!(m.open(OpenMode::Io), status::IO_ERROR);
        assert_eq!(
            std::fs::read(&p).unwrap(),
            b"this is somebody's text file, not an index"
        );
        let _ = std::fs::remove_file(&p);
    }

    /// `OPEN INPUT` never changes a file. A MEMORY-format file read by a DISK
    /// program is converted into a temporary copy, not in place: its bytes are
    /// the same after the read, and the copy is gone (operator, 2026-09-24).
    #[test]
    fn a_disk_input_open_of_a_memory_file_leaves_it_untouched() {
        let p = tmp("disk-input-of-memory");
        let _ = std::fs::remove_file(&p);
        let mut m = memfile(p.clone(), true);
        assert_eq!(m.open(OpenMode::Output), status::OK);
        assert_eq!(m.write(&rec("4", "FOUR")), status::OK);
        assert_eq!(m.close_as_legacy_prcidx1(), status::OK, "a MEMORY file written before 1.80.37");
        let before = std::fs::read(&p).unwrap();

        let mut d = newfile(p.clone(), true, false);
        assert_eq!(d.open(OpenMode::Input), status::OK);
        let (r, st) = d.read_key(b"00004");
        assert_eq!(st, status::OK, "the record is readable");
        assert_eq!(&r.unwrap()[5..9], b"FOUR");
        let copy = d.path.clone();
        assert_ne!(copy, p, "the read went to a temporary copy");
        assert_eq!(d.close(), status::OK);

        assert_eq!(std::fs::read(&p).unwrap(), before, "not one byte changed");
        assert!(!copy.exists(), "the temporary copy is deleted at CLOSE");
        let _ = std::fs::remove_file(&p);
    }

    /// A read-only file opens `INPUT`: reading needs no write access.
    #[test]
    fn a_read_only_file_opens_input() {
        let p = tmp("read-only-input");
        let _ = std::fs::remove_file(&p);
        let mut d = newfile(p.clone(), true, false);
        assert_eq!(d.open(OpenMode::Output), status::OK);
        assert_eq!(d.write(&rec("1", "ALPHA")), status::OK);
        d.close();
        let before = std::fs::read(&p).unwrap();
        let mut perms = std::fs::metadata(&p).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&p, perms.clone()).unwrap();

        let mut r = newfile(p.clone(), true, false);
        assert_eq!(r.open(OpenMode::Input), status::OK, "INPUT needs no write access");
        assert_eq!(r.read_key(b"00001").1, status::OK);
        r.close();
        assert_eq!(std::fs::read(&p).unwrap(), before);

        #[allow(clippy::permissions_set_readonly_false)]
        perms.set_readonly(false);
        std::fs::set_permissions(&p, perms).unwrap();
        let _ = std::fs::remove_file(&p);
    }

    /// A crash left a recovery journal. `OPEN INPUT` reads the recovered data
    /// from a copy, and leaves the file and the journal exactly as they were —
    /// the next write-mode open is the one that replays it.
    #[test]
    fn a_disk_input_open_after_a_crash_leaves_file_and_journal_untouched() {
        let p = tmp("crash-then-input");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "BEFORE")), status::OK);
        }
        f.close();
        let settled = read_all(&p, true);
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 21..=30u32 {
            assert_eq!(g.write(&rec(&i.to_string(), "AFTER")), status::OK);
        }
        g.crash_mid_commit(2).unwrap();
        drop(g);
        let file_before = std::fs::read(&p).unwrap();
        let journal_before = std::fs::read(journal_of(&p)).unwrap();

        assert_eq!(read_all(&p, true), settled, "INPUT sees the recovered data");
        assert_eq!(std::fs::read(&p).unwrap(), file_before, "the file is untouched");
        assert_eq!(
            std::fs::read(journal_of(&p)).unwrap(),
            journal_before,
            "the journal is untouched, left for a write-mode open"
        );
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
    }

    /// A commit interrupted part-way is undone whole, header included.
    #[test]
    fn a_crash_mid_commit_is_undone_completely() {
        let p = tmp("crash-mid-commit");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=50u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "BEFORE")), status::OK);
        }
        f.close();
        let settled = read_all(&p, true);
        assert_eq!(settled.len(), 50);

        // Start a transaction and interrupt it after only a few of its pages
        // have reached the container.
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 51..=70u32 {
            assert_eq!(g.write(&rec(&i.to_string(), "AFTER")), status::OK);
        }
        assert_eq!(g.delete(Some(b"00010")), status::OK);
        g.crash_mid_commit(4).unwrap();
        assert!(
            std::fs::metadata(journal_of(&p)).is_ok(),
            "the journal survives the crash — it is what recovery needs"
        );

        // Reopening undoes it.
        let mut h = newfile(p.clone(), true, false);
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert!(
            std::fs::metadata(journal_of(&p)).is_err(),
            "recovery removes the journal it replayed"
        );
        assert_eq!(
            read_all(&p, true),
            settled,
            "the container is exactly what it was before the interrupted transaction"
        );
        let _ = std::fs::remove_file(&p);
    }

    /// A commit that completed survives the crash that follows it.
    #[test]
    fn a_completed_commit_survives() {
        let p = tmp("commit-survives");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=10u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 11..=25u32 {
            assert_eq!(g.write(&rec(&i.to_string(), "N")), status::OK);
        }
        g.commit(); // the program said so — this is a commit point
        // … and now the process dies, without closing.
        g.open = None;
        g.file = None;
        assert!(
            std::fs::metadata(journal_of(&p)).is_err(),
            "a completed commit leaves no journal behind"
        );

        assert_eq!(read_all(&p, false).len(), 25, "every committed record is there");
        let _ = std::fs::remove_file(&p);
    }

    // ── The transaction journal (PRCJRN02) ───────────────────────────────────

    /// 1000-byte records, four to a page: a few hundred of them outgrow the write set.
    fn bigfile(p: PathBuf) -> DiskIndexedFile {
        DiskIndexedFile::new(
            p,
            1000,
            KeySpec { parts: Vec::new(), offset: 0, len: 5, duplicates: false },
            Vec::new(),
        )
    }

    fn big(id: u32, tag: &str) -> Bytes {
        let mut r = format!("{id:0>5}{tag}").into_bytes();
        r.resize(1000, b'x');
        r
    }

    /// Every record of a `bigfile` container in key order, checked to be strictly ascending.
    fn big_all(p: &PathBuf) -> Vec<Bytes> {
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Input), status::OK);
        let mut out: Vec<Bytes> = Vec::new();
        while let (Some(r), st) = f.read_seq(ReadDir::Next) {
            assert_eq!(st, status::OK);
            if let Some(last) = out.last() {
                assert!(last[..5] < r[..5], "keys ascend with no repeat");
            }
            out.push(r);
        }
        f.close();
        out
    }

    /// A container with 20 records settled, and a transaction of 1500 more that has outgrown the
    /// write set: spilled, uncommitted, its journal live. Returns the handle (still open), the
    /// settled records and the settled length of the container.
    fn spilled(p: &PathBuf) -> (DiskIndexedFile, Vec<Bytes>, u64) {
        let _ = std::fs::remove_file(journal_of(p));
        let _ = std::fs::remove_file(p);
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20u32 {
            assert_eq!(f.write(&big(i, "BEFORE")), status::OK);
        }
        f.close();
        let settled = big_all(p);
        let len = std::fs::metadata(p).unwrap().len();
        let mut g = bigfile(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 21..=1520u32 {
            assert_eq!(g.write(&big(i, "AFTER")), status::OK);
        }
        assert!(g.jrn_live, "the transaction outgrew {CHECKPOINT_PAGES} pages, so it spilled");
        assert!(std::fs::metadata(journal_of(p)).is_ok(), "and the journal stays until the program commits");
        (g, settled, len)
    }

    /// The process dies: no close, no destructor, the journal and the half-committed container stay.
    fn die(mut g: DiskIndexedFile) {
        g.open = None;
        g.file = None;
        g.jrn_file = None;
        drop(g);
    }

    /// `(pages, certified, records)` of a transaction journal.
    fn journal_facts(p: &PathBuf) -> (u64, u64, u64) {
        let b = std::fs::read(journal_of(p)).unwrap();
        assert_eq!(&b[..8], JRN2_MAGIC);
        let slot = |i: usize| {
            let o = 8 + i * JRN2_SLOT;
            let s = &b[o..o + JRN2_SLOT];
            let ok = crate::indexed::crc32(&s[..24]) == u32::from_le_bytes(s[24..28].try_into().unwrap());
            ok.then(|| (
                u64::from_le_bytes(s[0..8].try_into().unwrap()),
                u64::from_le_bytes(s[8..16].try_into().unwrap()),
                u64::from_le_bytes(s[16..24].try_into().unwrap()),
            ))
        };
        let (_, pages, certified) = [slot(0), slot(1)].into_iter().flatten().max_by_key(|s| s.0).unwrap();
        (pages, certified, ((b.len() - JRN2_HEAD) / JRN_REC) as u64)
    }

    /// Spec 001 R1–R3: a transaction too big for the write set is spilled to the container, and a
    /// crash before the program's `COMMIT` still leaves the container as the transaction found it —
    /// the 1500 uncommitted records are gone, the 20 settled ones are there, and the file is back to
    /// its length.
    #[test]
    fn a_transaction_larger_than_the_write_set_is_undone_by_a_crash() {
        let p = tmp("spill-crash");
        let (g, settled, len) = spilled(&p);
        let spilled_len = std::fs::metadata(&p).unwrap().len();
        let (pages, certified, records) = journal_facts(&p);
        assert!(spilled_len > len, "the spill put new pages in the container");
        assert_eq!(pages * PAGE_SIZE as u64, len, "the journal remembers the length it must cut back to");
        assert_eq!(certified, records, "every record on the journal is certified");
        die(g);

        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        assert!(std::fs::metadata(journal_of(&p)).is_err(), "recovery removes the journal it replayed");
        h.close();
        assert_eq!(big_all(&p), settled, "only what was committed is there");
        assert_eq!(std::fs::metadata(&p).unwrap().len(), len, "and the pages the transaction added are cut away");
        println!(
            "\n  spill crash: container {} → {} pages while uncommitted; journal {} page images ({} KiB); \
             recovered to {} records, {} pages",
            len / PAGE_SIZE as u64,
            spilled_len / PAGE_SIZE as u64,
            records,
            (records * JRN_REC as u64 + JRN2_HEAD as u64) / 1024,
            settled.len(),
            len / PAGE_SIZE as u64
        );
        let _ = std::fs::remove_file(&p);
    }

    /// A spill does not wait for its container pages to reach the disk, so a power loss may leave any
    /// of them old, new or torn. The journal is on disk before the first of them is written, and
    /// recovery gives back the file the transaction found, to the byte.
    #[test]
    fn a_crash_that_loses_a_spills_pages_is_undone() {
        let p = tmp("spill-lost-pages");
        let _ = std::fs::remove_file(&p);
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=2000u32 {
            assert_eq!(f.write(&big(i, "BEFORE")), status::OK);
        }
        f.close();
        let settled = std::fs::read(&p).unwrap();
        let mut g = bigfile(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 1..=2000u32 {
            assert_eq!(g.rewrite(&big(i, "AFTER"), Some(format!("{i:05}").as_bytes())), status::OK);
        }
        for i in 2001..=3000u32 {
            assert_eq!(g.write(&big(i, "AFTER")), status::OK);
        }
        assert!(g.jrn_live, "the transaction spilled");
        die(g);

        // Every page the transaction changed or added: torn, zeroed or left as written, in turn.
        let mut now = std::fs::read(&p).unwrap();
        let mut changed = 0;
        for id in 0..now.len() / PAGE_SIZE {
            let at = id * PAGE_SIZE;
            if settled.get(at..at + PAGE_SIZE) == Some(&now[at..at + PAGE_SIZE]) {
                continue;
            }
            match changed % 3 {
                0 => now[at + PAGE_SIZE / 2..at + PAGE_SIZE].fill(0xEE),
                1 => now[at..at + PAGE_SIZE].fill(0),
                _ => {}
            }
            changed += 1;
        }
        assert!(changed > 500, "the spill reached the container: {changed} pages");
        std::fs::write(&p, &now).unwrap();

        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        drop(h);
        assert!(std::fs::read(&p).unwrap() == settled, "the file is the one the transaction found");
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
    }

    /// The write set of a long transaction grows, and `COMMIT` puts it back.
    #[test]
    fn the_write_set_grows_with_the_transaction_and_commit_puts_it_back() {
        let p = tmp("spill-grows");
        let _ = std::fs::remove_file(&p);
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        let mut most = 0;
        for i in 1..=9000u32 {
            assert_eq!(f.write(&big(i, "X")), status::OK);
            assert!(f.dirty.len() <= f.spill_at, "never more than it may hold");
            most = most.max(f.spill_at);
        }
        assert!(most > CHECKPOINT_PAGES && most <= CHECKPOINT_PAGES_MAX, "{most}");
        f.commit();
        assert_eq!(f.spill_at, CHECKPOINT_PAGES);
        assert_eq!(f.close(), status::OK);
        assert_eq!(big_all(&p).len(), 9000);
        let _ = std::fs::remove_file(&p);
    }

    /// Index pages are searched and changed in place. After any mix of insertions, replacements and
    /// removals each page is the one its decoded entries encode to, and the tree answers as a sorted
    /// map does.
    #[test]
    fn index_pages_changed_in_place_are_the_ones_the_nodes_encode_to() {
        let p = tmp("in-place");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        let mut model: std::collections::BTreeMap<Bytes, u64> = Default::default();
        let mut root = f.new_leaf(0, 0).unwrap();
        let mut x = 0x2545F4914F6CDD1Du64;
        let mut next = || {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x
        };
        for n in 0..12_000u64 {
            // Keys of 1 to 60 bytes, from a range small enough to meet again.
            let k = next() % 3000;
            let key = format!("{k:04}{}", "k".repeat((k % 57) as usize)).into_bytes()[(k % 4) as usize..].to_vec();
            if next() % 3 == 0 {
                assert_eq!(f.bt_delete(root, &key).unwrap(), model.remove(&key).is_some());
            } else {
                root = f.bt_insert(root, &key, n).unwrap();
                model.insert(key.clone(), n);
            }
            assert_eq!(f.bt_search(root, &key).unwrap(), model.get(&key).copied());
        }
        let mut leaf = f.leftmost_leaf(root).unwrap();
        let mut found = Vec::new();
        let mut leaves = 0;
        while leaf != 0 {
            let before = f.read_page(leaf).unwrap();
            let node = f.load_node(leaf).unwrap();
            f.store_node(leaf, &node).unwrap();
            assert!(f.read_page(leaf).unwrap() == before, "leaf {leaf}");
            let Node::Leaf { next, entries, .. } = node else { panic!("a leaf") };
            found.extend(entries);
            leaves += 1;
            leaf = next;
        }
        assert!(leaves > 10, "{leaves}");
        assert!(found.iter().map(|(k, v)| (k, v)).eq(model.iter()), "the same entries in the same order");
        for k in 0..3000u64 {
            let key = format!("{k:04}").into_bytes();
            let want = model.range(key.clone()..).next().map(|(k, v)| (k.clone(), *v));
            let got = f.find_ge(root, &key).unwrap().map(|(leaf, i)| f.entry_at(leaf, i).unwrap().unwrap());
            assert_eq!(got, want);
        }
        drop(f);
        let _ = std::fs::remove_file(&p);
    }

    /// An index page whose entries run past its end is a damaged file: status 30, no panic.
    #[test]
    fn a_damaged_index_page_is_an_error() {
        let p = tmp("damaged-index");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20 {
            assert_eq!(f.write(&rec(&i.to_string(), "A")), status::OK);
        }
        let root = f.primary_root;
        assert_eq!(f.close(), status::OK);
        let mut b = std::fs::read(&p).unwrap();
        let at = root as usize * PAGE_SIZE + LEAF_HDR;
        b[at..at + 2].copy_from_slice(&u16::MAX.to_le_bytes());
        std::fs::write(&p, &b).unwrap();
        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        assert_eq!(g.write(&rec("30", "B")), status::IO_ERROR);
        assert_eq!(g.delete(Some(b"00005")), status::IO_ERROR);
        drop(g);
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
    }

    /// A transaction that spilled and was then committed is durable: nothing is undone by a crash that
    /// follows, and no journal is left.
    #[test]
    fn a_spilled_transaction_that_commits_survives_a_crash() {
        let p = tmp("spill-commit");
        let (mut g, settled, _) = spilled(&p);
        g.commit();
        assert!(std::fs::metadata(journal_of(&p)).is_err(), "a commit removes the journal");
        die(g);
        let all = big_all(&p);
        assert_eq!(all.len(), settled.len() + 1500);
        assert_eq!(&all[..settled.len()], &settled[..]);
        let _ = std::fs::remove_file(&p);
    }

    /// A transaction that changes pages the container already had — every record rewritten, some
    /// deleted, more added — spills more than once, and a crash leaves the file identical, byte for
    /// byte, to what it was before the transaction began. This is the case a journal of new pages
    /// alone would not cover: the images of the old pages are what it holds.
    #[test]
    fn a_big_update_transaction_is_undone_to_the_byte() {
        let p = tmp("spill-update");
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=1200u32 {
            assert_eq!(f.write(&big(i, "SETTLED")), status::OK);
        }
        f.close();
        let mut g = bigfile(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        let before = std::fs::read(&p).unwrap();
        let settled = big_all(&p);
        for i in 1..=1200u32 {
            assert_eq!(g.rewrite(&big(i, "CHANGED"), Some(format!("{i:0>5}").as_bytes())), status::OK);
        }
        for i in (3..=1200u32).step_by(3) {
            assert_eq!(g.delete(Some(format!("{i:0>5}").as_bytes())), status::OK);
        }
        for i in 2001..=2100u32 {
            assert_eq!(g.write(&big(i, "ADDED")), status::OK);
        }
        let (_, certified, records) = journal_facts(&p);
        assert!(g.jrn_live && certified == records && records > 100, "it spilled, and journaled the pages it changed");
        assert_ne!(std::fs::read(&p).unwrap(), before);
        die(g);
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert_eq!(std::fs::read(&p).unwrap(), before, "the container is what it was, byte for byte");
        assert_eq!(big_all(&p), settled);
        println!("\n  update transaction: {records} page images journaled; recovered byte-identical");
        let _ = std::fs::remove_file(&p);
    }

    /// A crash part-way through a later spill, with the journal already holding earlier ones.
    #[test]
    fn a_crash_in_the_middle_of_a_later_spill_is_undone() {
        let p = tmp("spill-mid");
        let (mut g, settled, len) = spilled(&p);
        // The natural spills have left the journal live; add pages to the write set and die while the
        // next checkpoint is only partly in the container.
        for i in 3001..=3040u32 {
            assert_eq!(g.write(&big(i, "LATE")), status::OK);
        }
        assert!(g.in_tx);
        g.crash_mid_spill(5).unwrap();
        drop(g);
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert_eq!(big_all(&p), settled);
        assert_eq!(std::fs::metadata(&p).unwrap().len(), len);
        let _ = std::fs::remove_file(&p);
    }

    /// `ROLLBACK` after a spill puts the records back and leaves no journal.
    #[test]
    fn a_spilled_transaction_that_rolls_back_leaves_what_it_found() {
        let p = tmp("spill-rollback");
        let (mut g, settled, _) = spilled(&p);
        g.rollback();
        assert!(std::fs::metadata(journal_of(&p)).is_err());
        g.close();
        assert_eq!(big_all(&p), settled);
        let _ = std::fs::remove_file(&p);
    }

    /// A load that mostly appends keeps a small journal: pages the transaction adds need no image,
    /// because recovery cuts the file back past them.
    #[test]
    fn a_bulk_load_keeps_a_small_journal() {
        let p = tmp("spill-small");
        let (g, _, len) = spilled(&p);
        let (_, _, records) = journal_facts(&p);
        let added = (std::fs::metadata(&p).unwrap().len() - len) / PAGE_SIZE as u64;
        assert!(added > 200, "the load added {added} pages");
        assert!(records < 40, "and its journal holds {records} page images, not {added}");
        println!("\n  bulk load: {added} pages added, {records} page images journaled");
        die(g);
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
    }

    /// AC7: a journal cut below the records it certified is refused — the open answers 90 and
    /// neither file is touched — and restoring it lets the same open succeed.
    #[test]
    fn a_journal_cut_below_what_it_certified_fails_the_open() {
        let p = tmp("spill-cut");
        let (g, settled, _) = spilled(&p);
        let (_, certified, _) = journal_facts(&p);
        assert!(certified > 2);
        die(g);
        let whole = std::fs::read(journal_of(&p)).unwrap();
        let container = std::fs::read(&p).unwrap();
        let cut = JRN2_HEAD + (certified as usize - 1) * JRN_REC + JRN_REC / 2;
        std::fs::write(journal_of(&p), &whole[..cut]).unwrap();

        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::IO_ERROR, "90, not a half-replayed file");
        assert_eq!(std::fs::read(&p).unwrap(), container, "the container is untouched");
        assert_eq!(std::fs::read(journal_of(&p)).unwrap(), &whole[..cut], "and so is the journal");

        std::fs::write(journal_of(&p), &whole).unwrap();
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert_eq!(big_all(&p), settled);
        let _ = std::fs::remove_file(&p);
    }

    /// A page image that fails its checksum inside the certified records is damage, not a torn tail.
    #[test]
    fn a_certified_record_that_fails_its_checksum_fails_the_open() {
        let p = tmp("spill-flip");
        let (g, _, _) = spilled(&p);
        die(g);
        let mut j = std::fs::read(journal_of(&p)).unwrap();
        j[JRN2_HEAD + 12 + 100] ^= 0xFF; // inside the first image
        std::fs::write(journal_of(&p), &j).unwrap();
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::IO_ERROR);
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);
    }

    /// What follows the certified records is a tail a crash may have torn — appended, never certified,
    /// the container never touched for it — and is ignored.
    #[test]
    fn a_torn_tail_after_the_certified_records_is_ignored() {
        let p = tmp("spill-tail");
        let (g, settled, _) = spilled(&p);
        die(g);
        let mut j = std::fs::read(journal_of(&p)).unwrap();
        j.extend_from_slice(&[0xAB; 1000]); // the start of a record that never finished
        j.extend_from_slice(&[0u8; JRN_REC]); // and a file system's zero-filled block after it
        std::fs::write(journal_of(&p), &j).unwrap();
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert_eq!(big_all(&p), settled);
        let _ = std::fs::remove_file(&p);
    }

    /// A journal with no readable slot. One that is zero-filled where its slots should be — length
    /// without contents, as a crash leaves a file it had not yet written — proves its creation never
    /// finished, and so that the container was never touched: it is discarded. One with something
    /// else there is damaged, and is refused.
    #[test]
    fn an_unreadable_journal_header_is_discarded_only_when_it_was_never_written() {
        let p = tmp("spill-header");
        let (g, _, _) = spilled(&p);
        die(g);
        let whole = std::fs::read(journal_of(&p)).unwrap();
        let mut damaged = whole.clone();
        damaged[8..JRN2_HEAD].fill(0x5A);
        std::fs::write(journal_of(&p), &damaged).unwrap();
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::IO_ERROR, "a damaged header is refused");
        assert!(std::fs::metadata(journal_of(&p)).is_ok(), "and left for the operator");
        let _ = std::fs::remove_file(journal_of(&p));
        let _ = std::fs::remove_file(&p);

        // A container nothing has touched, and a journal whose creation never finished.
        let mut f = bigfile(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20u32 {
            assert_eq!(f.write(&big(i, "SETTLED")), status::OK);
        }
        f.close();
        let before = std::fs::read(&p).unwrap();
        let mut blank = JRN2_MAGIC.to_vec();
        blank.resize(JRN2_HEAD + 3 * JRN_REC, 0);
        std::fs::write(journal_of(&p), &blank).unwrap();
        let mut h = bigfile(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK, "a header never written is thrown away");
        h.close();
        assert!(std::fs::metadata(journal_of(&p)).is_err());
        assert_eq!(std::fs::read(&p).unwrap(), before, "and nothing was put back");
        let _ = std::fs::remove_file(&p);
    }

    /// A journal that was still being written is discarded, not replayed.
    ///
    /// It proves the operation never began writing to the container, so there
    /// is nothing to put back — and replaying a half-written journal would put
    /// back images that were never taken.
    #[test]
    fn an_incomplete_journal_is_discarded() {
        let p = tmp("torn-journal");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=12u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();
        let good = std::fs::read(&p).unwrap();

        // A journal cut off mid-record.
        let mut j = vec![0u8; 16 + 8 + 4 + PAGE_SIZE / 2];
        j[0..8].copy_from_slice(JRN_MAGIC);
        j[8..16].copy_from_slice(&3u64.to_le_bytes()); // claims three records
        std::fs::write(journal_of(&p), &j).unwrap();

        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        g.close();
        assert!(std::fs::metadata(journal_of(&p)).is_err(), "it is thrown away");
        assert_eq!(std::fs::read(&p).unwrap(), good, "and nothing was written back");
        let _ = std::fs::remove_file(&p);
    }

    /// A failed verb leaves nothing behind — not even in memory.
    #[test]
    fn a_rejected_write_changes_nothing() {
        let p = tmp("rejected-write");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=5u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();
        let before = std::fs::read(&p).unwrap();

        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        assert_eq!(g.write(&rec("3", "DUP")), status::DUP_KEY);
        assert!(g.dirty.is_empty(), "a rejected verb leaves no page pending");
        assert_eq!(g.dir_count, 5, "and does not consume a RecordId");
        g.close();
        assert_eq!(std::fs::read(&p).unwrap(), before, "the container is untouched");
        let _ = std::fs::remove_file(&p);
    }

    /// The descent memo must never outlive a change to the page it holds.
    ///
    /// A REWRITE moves a record and rewrites its directory leaf. If the memo
    /// survived that, the very next READ of the same record would follow the
    /// old location — and on a slot the engine has since reused, return another
    /// record's bytes under the right key. This walks that exact sequence.
    #[test]
    fn a_rewrite_invalidates_the_directory_memo() {
        let p = tmp("memo-rewrite");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=300u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "BEFORE")), status::OK);
        }
        f.close();

        assert_eq!(f.open(OpenMode::Io), status::OK);
        // Read, so the memo holds the leaf covering this RecordId.
        let (b, st) = f.read_key(b"00100");
        assert_eq!(st, status::OK);
        assert_eq!(&b.unwrap()[5..11], b"BEFORE");
        assert!(!f.dir_cache.is_empty(), "the read populated the memo");

        // Change it. The record is longer, so it must move, which rewrites the
        // directory leaf the memo is holding.
        assert_eq!(
            f.rewrite(&rec("100", "AFTERXX"), Some(b"00100")),
            status::OK
        );
        assert!(f.dir_cache.is_empty(), "the write emptied the memo");

        let (b, st) = f.read_key(b"00100");
        assert_eq!(st, status::OK);
        assert_eq!(
            &b.unwrap()[5..12],
            b"AFTERXX",
            "the read after the rewrite must see the new record, not the memo"
        );
        f.close();

        // And it survives the round trip to disk.
        assert_eq!(f.open(OpenMode::Input), status::OK);
        let (b, st) = f.read_key(b"00100");
        assert_eq!(st, status::OK);
        assert_eq!(&b.unwrap()[5..12], b"AFTERXX");
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A scan reads every record correctly with the memo in play — the case
    /// the memo exists to speed up is also the case it could silently corrupt,
    /// since one stale leaf would serve 255 records the wrong locations.
    #[test]
    fn a_scan_through_the_memo_returns_every_record_intact() {
        let p = tmp("memo-scan");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        // More than one directory leaf (255 per leaf) and more than one B+tree
        // leaf, so the scan crosses both kinds of boundary.
        for i in 1..=900u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        let all = read_all(&p, false);
        assert_eq!(all.len(), 900);
        for (n, r) in all.iter().enumerate() {
            let want = format!("{:0>5}", n + 1);
            assert_eq!(
                &r[..5],
                want.as_bytes(),
                "record {} of the scan is the wrong record",
                n + 1
            );
        }
        let _ = std::fs::remove_file(&p);
    }

    /// Reopening a handle whose close could not commit must not hand the new
    /// session the old session's pages.
    #[test]
    fn a_reopened_handle_carries_nothing_from_the_last_one() {
        let p = tmp("handle-reuse");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        // Leave a transaction pending, exactly as a failed commit would.
        assert_eq!(f.open(OpenMode::Io), status::OK);
        assert_eq!(f.write(&rec("21", "N")), status::OK);
        assert!(!f.dirty.is_empty() && f.in_tx, "a transaction is pending");
        f.close();
        assert!(f.dirty.is_empty() && !f.in_tx, "CLOSE leaves nothing pending");

        assert_eq!(f.open(OpenMode::Input), status::OK);
        assert!(
            f.dirty.is_empty() && f.op_dirty.is_empty() && !f.in_tx && !f.in_op,
            "OPEN starts with an empty write set"
        );
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A journal whose record count is nonsense is discarded, not acted on.
    ///
    /// The count is read from a file a crash may have left in any state. Before
    /// this was checked, computing the expected length from a corrupt count
    /// overflowed, and the wrapped result could pass for plausible and then
    /// index past the end of the buffer.
    #[test]
    fn a_journal_with_an_impossible_record_count_is_discarded() {
        let p = tmp("journal-absurd-count");
        for count in [u64::MAX, u64::MAX / 2, 1 << 60, 1_000_000] {
            let _ = std::fs::remove_file(&p);
            let mut f = newfile_pk(p.clone());
            assert_eq!(f.open(OpenMode::Output), status::OK);
            for i in 1..=6u32 {
                assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
            }
            f.close();
            let good = std::fs::read(&p).unwrap();

            let mut j = Vec::new();
            j.extend_from_slice(JRN_MAGIC);
            j.extend_from_slice(&count.to_le_bytes());
            j.extend_from_slice(&[0u8; 64]); // far less than one record
            std::fs::write(journal_of(&p), &j).unwrap();

            let mut g = newfile_pk(p.clone());
            assert_eq!(
                g.open(OpenMode::Io),
                status::OK,
                "count {count} must be rejected, not acted on"
            );
            g.close();
            assert!(std::fs::metadata(journal_of(&p)).is_err());
            assert_eq!(
                std::fs::read(&p).unwrap()[..good.len()],
                good[..],
                "count {count}: nothing was written back"
            );
        }
        let _ = std::fs::remove_file(&p);
    }

    /// Read the container version straight out of page 0.
    fn container_version(path: &PathBuf) -> u16 {
        let b = std::fs::read(path).expect("container readable");
        assert_eq!(&b[0..8], MAGIC);
        u16::from_le_bytes([b[8], b[9]])
    }

    /// A version 2 container converts on open, and reads back identically.
    #[test]
    fn a_version_2_container_converts_and_reads_the_same() {
        let p = tmp("migrate-v2");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        // Enough records to need more than one directory leaf (255 per leaf),
        // so the conversion has to build an index level, not just one page.
        for i in 1..=600u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "NAME")), status::OK);
        }
        f.close();

        // Delete a few, so the conversion also has to carry holes across.
        assert_eq!(f.open(OpenMode::Io), status::OK);
        for k in ["00007", "00300", "00600"] {
            assert_eq!(f.delete(Some(k.as_bytes())), status::OK);
        }
        f.close();

        let before = read_all(&p, true);
        assert_eq!(before.len(), 597);

        // Put it back into the old form, exactly as the retired code wrote it.
        assert_eq!(f.open(OpenMode::Io), status::OK);
        f.downgrade_to_v2().unwrap();
        f.open = None;
        f.file = None;
        assert_eq!(container_version(&p), 2, "the fixture really is version 2");

        // Opening converts it.
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        g.close();
        assert_eq!(container_version(&p), VERSION, "the open published the current version");

        assert_eq!(read_all(&p, true), before, "every record survived, in order");
        let _ = std::fs::remove_file(&p);
    }

    /// Conversion is idempotent: opening a converted container again does not
    /// convert it a second time, and cannot send it back.
    #[test]
    fn converting_twice_changes_nothing() {
        let p = tmp("migrate-idempotent");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=40u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();
        assert_eq!(f.open(OpenMode::Io), status::OK);
        f.downgrade_to_v2().unwrap();
        f.open = None;
        f.file = None;

        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Io), status::OK);
        g.close();
        let after_first = std::fs::read(&p).unwrap();

        // Every further open must leave the bytes alone.
        for _ in 0..3 {
            let mut h = newfile_pk(p.clone());
            assert_eq!(h.open(OpenMode::Io), status::OK);
            h.close();
            assert_eq!(
                std::fs::read(&p).unwrap(),
                after_first,
                "a converted container is rewritten by neither the conversion nor a reopen"
            );
        }
        let _ = std::fs::remove_file(&p);
    }

    /// A conversion interrupted before the version flip leaves the container
    /// untouched, and the next open converts it cleanly.
    ///
    /// This is the constraint the whole migration is shaped around: repeated
    /// interruption must converge, never accumulate and never loop.
    #[test]
    fn a_conversion_interrupted_before_the_flip_leaves_the_file_as_it_was() {
        let p = tmp("migrate-interrupted");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=300u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();
        assert_eq!(f.open(OpenMode::Io), status::OK);
        f.downgrade_to_v2().unwrap();
        f.open = None;
        f.file = None;
        let v2_bytes = std::fs::read(&p).unwrap();

        // Interrupt three times: build the radix, then drop the handle without
        // ever writing the header. Each attempt must leave the file as it was.
        for attempt in 0..3 {
            let mut g = newfile_pk(p.clone());
            g.file = Some(
                OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&p)
                    .expect("reopen"),
            );
            g.load_header().unwrap();
            assert!(g.pending_migration.is_some(), "still unconverted");
            let legacy = g.read_legacy_directory(g.pending_migration.unwrap()).unwrap();
            g.dir_root = 0;
            g.dir_height = 0;
            for (recid, loc) in legacy.iter().enumerate() {
                if loc.is_live() {
                    g.dir_set(recid as u64, *loc).unwrap();
                }
            }
            // … and here the process dies. No header, so nothing is published.
            g.file = None;
            let now = std::fs::read(&p).unwrap();
            assert_eq!(
                &now[..v2_bytes.len()],
                &v2_bytes[..],
                "attempt {attempt}: every byte the version 2 container occupied is unchanged"
            );
            assert_eq!(container_version(&p), 2, "attempt {attempt}: still version 2");
        }

        // The real conversion still works, and the records are all there.
        let mut h = newfile_pk(p.clone());
        assert_eq!(h.open(OpenMode::Io), status::OK);
        h.close();
        assert_eq!(container_version(&p), VERSION);
        assert_eq!(read_all(&p, false).len(), 300);
        let _ = std::fs::remove_file(&p);
    }

    // ── The record definition (container version 4) ──────────────────────────

    /// The FD of the 15-byte test record, as the interpreter would hand it over.
    const DEF: &str = "FD CUST-FILE\n    RECORD CONTAINS 15 CHARACTERS.\n\
        01 CUST-REC. *> @0+15\n    05 ID PIC X(5). *> @0+5\n    05 NAME PIC X(10). *> @5+10\n";

    fn with_definition(p: PathBuf, text: &str) -> DiskIndexedFile {
        let mut f = newfile(p, true, false);
        f.set_definition(Some(text.to_owned()));
        f
    }

    fn definition_of(p: &PathBuf) -> Option<String> {
        DiskIndexedFile::inspect_path(p).unwrap().expect("a container").definition
    }

    /// A file carries the FD it was created with, and the definition sits at the
    /// start of the file: page 1, straight after the header.
    #[test]
    fn a_new_file_carries_its_definition_at_the_start() {
        let p = tmp("def-new");
        let _ = std::fs::remove_file(&p);
        let mut f = with_definition(p.clone(), DEF);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=50u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "NAME")), status::OK);
        }
        f.close();

        assert_eq!(definition_of(&p).as_deref(), Some(DEF));
        assert_eq!(container_version(&p), 4);
        let bytes = std::fs::read(&p).unwrap();
        assert_eq!(bytes[PAGE_SIZE], PT_META, "page 1 is the definition");
        let info = DiskIndexedFile::inspect_path(&p).unwrap().unwrap();
        assert_eq!(info.record_format, RecordFormat::Fixed { length: 15 });

        // The records are where they always were, behind the definition.
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        assert!(g.primary_root > g.meta_page, "the trees are allocated after the definition");
        g.close();
        assert_eq!(read_all(&p, true).len(), 50);
        let _ = std::fs::remove_file(&p);
    }

    /// Reopening, writing and closing again keeps the definition as it was.
    #[test]
    fn the_definition_survives_more_writing() {
        let p = tmp("def-survives");
        let _ = std::fs::remove_file(&p);
        let mut f = with_definition(p.clone(), DEF);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "ONE")), status::OK);
        f.close();
        let mut g = with_definition(p.clone(), DEF);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        for i in 2..=300u32 {
            assert_eq!(g.write(&rec(&i.to_string(), "MORE")), status::OK);
        }
        g.close();
        assert_eq!(definition_of(&p).as_deref(), Some(DEF));
        assert_eq!(read_all(&p, true).len(), 300);
        let _ = std::fs::remove_file(&p);
    }

    /// A definition longer than a page runs over consecutive pages and reads
    /// back whole.
    #[test]
    fn a_long_definition_spans_pages() {
        let p = tmp("def-long");
        let _ = std::fs::remove_file(&p);
        let mut text = String::from("FD BIG\n");
        for n in 0..900 {
            text.push_str(&format!("05 FIELD-{n:04} PIC X(2). *> @{}+2\n", n * 2));
        }
        assert!(text.len() > 3 * META_PAYLOAD, "{} bytes", text.len());
        let mut f = with_definition(p.clone(), &text);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "ONE")), status::OK);
        f.close();
        assert_eq!(definition_of(&p).as_deref(), Some(text.as_str()));
        assert_eq!(read_all(&p, true).len(), 1);
        let _ = std::fs::remove_file(&p);
    }

    /// A file written before version 4 is converted by the first open that may
    /// write — and by no open that may not.
    #[test]
    fn an_older_file_is_converted_by_the_first_open_that_may_write() {
        let p = tmp("def-convert");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=40u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "OLD")), status::OK);
        }
        f.close();
        // Put it back into the form release 1.91.x wrote: version 3, no definition.
        assert_eq!(f.open(OpenMode::Io), status::OK);
        let v3 = f.header_bytes(3);
        f.write_page_raw(0, &v3).unwrap();
        f.sync().unwrap();
        f.open = None;
        f.file = None;
        assert_eq!(container_version(&p), 3, "the fixture really is version 3");
        assert_eq!(definition_of(&p), None);
        let before = std::fs::read(&p).unwrap();

        // OPEN INPUT never changes a file, whatever the program declares.
        let mut r = with_definition(p.clone(), DEF);
        assert_eq!(r.open(OpenMode::Input), status::OK);
        r.close();
        assert_eq!(std::fs::read(&p).unwrap(), before, "an INPUT open left the file as it was");

        // The first open that may write gives it the definition.
        let mut w = with_definition(p.clone(), DEF);
        assert_eq!(w.open(OpenMode::Io), status::OK);
        w.close();
        assert_eq!(container_version(&p), 4);
        assert_eq!(definition_of(&p).as_deref(), Some(DEF));
        assert_eq!(read_all(&p, true).len(), 40, "every record survived");
        let _ = std::fs::remove_file(&p);
    }

    /// Two programs may describe the same bytes differently; the second does not
    /// overwrite the first.
    #[test]
    fn a_file_that_has_a_definition_keeps_it() {
        let p = tmp("def-keeps");
        let _ = std::fs::remove_file(&p);
        let mut f = with_definition(p.clone(), DEF);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "ONE")), status::OK);
        f.close();
        let mut g = with_definition(p.clone(), "FD OTHER.\n01 R PIC X(15).\n");
        assert_eq!(g.open(OpenMode::Io), status::OK);
        g.close();
        assert_eq!(definition_of(&p).as_deref(), Some(DEF));
        // …but OPEN OUTPUT makes a new file, and with it a new definition.
        let mut h = with_definition(p.clone(), "FD OTHER.\n01 R PIC X(15).\n");
        assert_eq!(h.open(OpenMode::Output), status::OK);
        h.close();
        assert_eq!(definition_of(&p).as_deref(), Some("FD OTHER.\n01 R PIC X(15).\n"));
        let _ = std::fs::remove_file(&p);
    }

    /// The definition describes the records; damage to it never makes them
    /// unreadable.
    #[test]
    fn a_damaged_definition_never_hides_the_records() {
        let p = tmp("def-damaged");
        let _ = std::fs::remove_file(&p);
        let mut f = with_definition(p.clone(), DEF);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=20u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "KEEP")), status::OK);
        }
        f.close();
        // Flip a byte inside the definition's page.
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[PAGE_SIZE + META_HDR + 3] ^= 0xFF;
        std::fs::write(&p, &bytes).unwrap();

        assert_eq!(definition_of(&p), None, "a bad definition is no definition");
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Io), status::OK, "the records still open");
        assert!(g.read_definition().is_err(), "…and the damage is reported to whoever asks");
        g.close();
        assert_eq!(read_all(&p, true).len(), 20);
        let _ = std::fs::remove_file(&p);
    }

    /// A header with nothing in the version-4 extension — what a version 3 writer
    /// leaves — has no definition, and opens.
    #[test]
    fn a_header_without_the_extension_has_no_definition() {
        let p = tmp("def-no-ext");
        let _ = std::fs::remove_file(&p);
        let mut f = with_definition(p.clone(), DEF);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "ONE")), status::OK);
        f.close();
        let mut bytes = std::fs::read(&p).unwrap();
        let v3 = f.header_bytes(3).len();
        // Blank everything after version 3's checksum, as an older writer leaves it.
        for b in &mut bytes[v3..PAGE_SIZE] {
            *b = 0;
        }
        std::fs::write(&p, &bytes).unwrap();
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Input), status::OK);
        assert_eq!(g.read_definition().unwrap(), None);
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    /// `STORAGE IS MEMORY WITH PERSISTENCE` rewrites the whole container on
    /// `CLOSE`; the definition goes into it, and an existing one is kept.
    #[test]
    fn a_memory_file_saves_the_definition_it_declares() {
        let p = tmp("def-memory");
        let _ = std::fs::remove_file(&p);
        let mut m = memfile(p.clone(), true);
        m.set_definition(Some(DEF.to_owned()));
        assert_eq!(m.open(OpenMode::Output), status::OK);
        assert_eq!(m.write(&rec("1", "ONE")), status::OK);
        m.close();
        assert_eq!(definition_of(&p).as_deref(), Some(DEF));

        let mut again = memfile(p.clone(), true);
        again.set_definition(Some("FD OTHER.\n01 R PIC X(15).\n".to_owned()));
        assert_eq!(again.open(OpenMode::Io), status::OK);
        assert_eq!(again.write(&rec("2", "TWO")), status::OK);
        again.close();
        assert_eq!(definition_of(&p).as_deref(), Some(DEF), "the description it was given stays");
        assert_eq!(read_all(&p, true).len(), 2);
        let _ = std::fs::remove_file(&p);
    }

    /// A header whose checksum does not match is refused, not believed.
    #[test]
    fn a_torn_header_is_refused() {
        let p = tmp("torn-header");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        assert_eq!(f.write(&rec("1", "N")), status::OK);
        f.close();

        // Flip one byte of the record count — the shape of a half-written
        // header, and before version 3 it was undetectable.
        let mut b = std::fs::read(&p).unwrap();
        b[28] ^= 0xFF;
        std::fs::write(&p, &b).unwrap();

        let mut g = newfile_pk(p.clone());
        assert_eq!(
            g.open(OpenMode::Io),
            status::IO_ERROR,
            "a header that fails its checksum must not be acted on"
        );
        let _ = std::fs::remove_file(&p);
    }

    /// The radix directory is addressed correctly across every level it grows.
    #[test]
    fn the_directory_addresses_every_recordid_across_levels() {
        let p = tmp("radix-levels");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        // 255 per leaf, 510 children per index page, so 130 051 forces a third
        // level. Probe the boundaries rather than filling it.
        for (n, recid) in [(0u64, 0u64), (1, 254), (2, 255), (3, 130_049), (4, 130_050)]
            .iter()
            .enumerate()
            .map(|(_, &(n, r))| (n, r))
        {
            let loc = RecLoc {
                kind: 1,
                page: 1000 + n,
                slot: n as u16,
                len: n as u32,
            };
            f.dir_set(recid, loc).unwrap();
            f.dir_count = f.dir_count.max(recid + 1);
        }
        assert_eq!(f.dir_height, 3, "130 050 needs three levels");
        for (n, recid) in [(0u64, 0u64), (1, 254), (2, 255), (3, 130_049), (4, 130_050)]
            .iter()
            .map(|&(n, r)| (n, r))
        {
            let got = f.dir_get(recid).unwrap();
            assert_eq!(got.page, 1000 + n, "RecordId {recid} reads back its own slot");
            assert_eq!(got.slot, n as u16);
        }
        // Everything between the probes is a hole, and a hole is FREE.
        assert!(!f.dir_get(1_000).unwrap().is_live());
        assert!(!f.dir_get(129_000).unwrap().is_live());
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    /// A tree entry whose RecordId slot is dead must be **stepped over**, not
    /// treated as the end of the file.
    ///
    /// The slot is tombstoned here without removing the index entry, which is
    /// exactly the state a reader sees when another run unit deletes a record
    /// between the reader's descent and its fetch. Before this was fixed the
    /// scan returned `AT END` at the hole: the program took its end-of-file
    /// branch and printed a report that was short by every record after it,
    /// with a `00` file status and no `USE` declarative to notice.
    #[test]
    fn a_dead_directory_slot_is_skipped_not_taken_for_end_of_file() {
        let p = tmp("dead-slot-next");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=5u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        // I-O, not INPUT: the test writes a dead slot into the directory below,
        // and an INPUT handle is read-only (1.70.184).
        assert_eq!(f.open(OpenMode::Io), status::OK);
        // Kill the slot behind record 00003, leaving its index entry in place.
        let (_, st) = f.read_key(b"00003");
        assert_eq!(st, status::OK);
        let victim = f.current.expect("record 3 is current");
        f.dir_set(victim, RecLoc::FREE).unwrap();
        f.cursor = None;
        f.current = None;

        let mut seen = Vec::new();
        loop {
            let (b, st) = f.read_seq(ReadDir::Next);
            if st != status::OK {
                assert_eq!(st, status::EOF, "the scan must end at EOF, not an error");
                break;
            }
            seen.push(String::from_utf8_lossy(&b.unwrap()[..5]).to_string());
        }
        f.close();
        assert_eq!(
            seen,
            vec!["00001", "00002", "00004", "00005"],
            "the hole is skipped and the scan runs to the real end"
        );
        let _ = std::fs::remove_file(&p);
    }

    /// The same, backwards: `READ PREVIOUS` must step *back* over the hole.
    #[test]
    fn a_dead_directory_slot_is_skipped_reading_backwards() {
        let p = tmp("dead-slot-prev");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=5u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        // I-O, not INPUT: the test writes a dead slot into the directory below,
        // and an INPUT handle is read-only (1.70.184).
        assert_eq!(f.open(OpenMode::Io), status::OK);
        let (_, st) = f.read_key(b"00003");
        assert_eq!(st, status::OK);
        let victim = f.current.expect("record 3 is current");
        f.dir_set(victim, RecLoc::FREE).unwrap();
        // An unpositioned READ PREVIOUS starts at the rightmost entry. (A
        // START would not: it stores the *predecessor* as the cursor so the
        // next READ NEXT yields the matched entry, which puts a READ PREVIOUS
        // two entries back — correct, but not the walk this test wants.)
        f.cursor = None;
        f.current = None;

        let mut seen = Vec::new();
        loop {
            let (b, st) = f.read_seq(ReadDir::Previous);
            if st != status::OK {
                assert_eq!(st, status::EOF);
                break;
            }
            seen.push(String::from_utf8_lossy(&b.unwrap()[..5]).to_string());
        }
        f.close();
        assert_eq!(seen, vec!["00005", "00004", "00002", "00001"]);
        let _ = std::fs::remove_file(&p);
    }

    /// A container whose whole tail is dead still terminates, and terminates
    /// with `AT END` rather than an error or a spin.
    #[test]
    fn an_entirely_dead_tail_still_reaches_end_of_file() {
        let p = tmp("dead-tail");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        assert_eq!(f.open(OpenMode::Output), status::OK);
        for i in 1..=4u32 {
            assert_eq!(f.write(&rec(&i.to_string(), "N")), status::OK);
        }
        f.close();

        // I-O, not INPUT: the test writes a dead slot into the directory below,
        // and an INPUT handle is read-only (1.70.184).
        assert_eq!(f.open(OpenMode::Io), status::OK);
        for k in [b"00002", b"00003", b"00004"] {
            let (_, st) = f.read_key(k);
            assert_eq!(st, status::OK);
            let victim = f.current.unwrap();
            f.dir_set(victim, RecLoc::FREE).unwrap();
        }
        f.cursor = None;
        f.current = None;

        let (b, st) = f.read_seq(ReadDir::Next);
        assert_eq!(st, status::OK);
        assert_eq!(&b.unwrap()[..5], b"00001");
        let (b, st) = f.read_seq(ReadDir::Next);
        assert_eq!(st, status::EOF, "a wholly dead tail ends the scan");
        assert!(b.is_none());
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    fn journal_of(path: &PathBuf) -> PathBuf {
        let mut s = path.clone().into_os_string();
        s.push(".jrn");
        PathBuf::from(s)
    }

    /// Every record in a container, in primary order.
    fn read_all(path: &PathBuf, dup_alt: bool) -> Vec<Bytes> {
        let mut f = if dup_alt {
            newfile(path.clone(), true, false)
        } else {
            newfile_pk(path.clone())
        };
        assert_eq!(f.open(OpenMode::Input), status::OK);
        let mut out = Vec::new();
        loop {
            let (b, st) = f.read_seq(ReadDir::Next);
            if st != status::OK {
                break;
            }
            out.push(b.unwrap());
        }
        f.close();
        out
    }

    #[test]
    fn pager_free_list_reuses_pages() {
        let p = tmp("pager");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        assert_eq!(f.open(OpenMode::Output), status::OK);
        let a = f.alloc_page().unwrap();
        let b = f.alloc_page().unwrap();
        assert_ne!(a, b);
        f.free_page(b).unwrap();
        let c = f.alloc_page().unwrap();
        assert_eq!(c, b, "freed page should be reused");
        f.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn write_read_random_and_duplicate_primary() {
        let p = tmp("wr");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        f.open(OpenMode::Output);
        assert_eq!(f.write(&rec("1", "ALICE")), status::OK);
        assert_eq!(f.write(&rec("2", "BOB")), status::OK);
        assert_eq!(f.write(&rec("1", "EVE")), status::DUP_KEY);
        f.close();

        let mut g = newfile(p.clone(), false, false);
        assert_eq!(g.open(OpenMode::Input), status::OK);
        let (r, s) = g.read_key(b"00002");
        assert_eq!(s, status::OK);
        assert_eq!(&r.unwrap()[5..10], b"BOB  ");
        assert_eq!(g.read_key(b"09999").1, status::NOT_FOUND);
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn sequential_next_previous_and_start() {
        let p = tmp("seq");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        f.open(OpenMode::Output);
        // Insert out of order.
        for (id, nm) in [("3", "C"), ("1", "A"), ("2", "B")] {
            assert_eq!(f.write(&rec(id, nm)), status::OK);
        }
        f.close();

        let mut g = newfile(p.clone(), false, false);
        g.open(OpenMode::Input);
        let ids: Vec<String> = (0..3)
            .map(|_| {
                let (r, _) = g.read_seq(ReadDir::Next);
                String::from_utf8_lossy(&r.unwrap()[0..5]).into_owned()
            })
            .collect();
        assert_eq!(ids, ["00001", "00002", "00003"]);
        assert_eq!(g.read_seq(ReadDir::Next).1, status::EOF);

        // START >= "00002", READ NEXT → 00002, READ PREVIOUS → 00001.
        assert_eq!(g.start(StartOp::Ge, b"00002"), status::OK);
        let (r, _) = g.read_seq(ReadDir::Next);
        assert_eq!(&r.unwrap()[0..5], b"00002");
        let (r, _) = g.read_seq(ReadDir::Previous);
        assert_eq!(&r.unwrap()[0..5], b"00001");
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn start_relations() {
        let p = tmp("startrel");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        f.open(OpenMode::Output);
        for id in ["10", "20", "30", "40"] {
            f.write(&rec(id, "x"));
        }
        f.close();
        let mut g = newfile_pk(p.clone());
        g.open(OpenMode::Input);

        assert_eq!(g.start(StartOp::Gt, b"00020"), status::OK);
        assert_eq!(&g.read_seq(ReadDir::Next).0.unwrap()[0..5], b"00030");

        assert_eq!(g.start(StartOp::Eq, b"00030"), status::OK);
        assert_eq!(&g.read_seq(ReadDir::Next).0.unwrap()[0..5], b"00030");
        assert_eq!(g.start(StartOp::Eq, b"00025"), status::NOT_FOUND);

        assert_eq!(g.start(StartOp::Le, b"00025"), status::OK);
        assert_eq!(&g.read_seq(ReadDir::Next).0.unwrap()[0..5], b"00020");

        assert_eq!(g.start(StartOp::Lt, b"00020"), status::OK);
        assert_eq!(&g.read_seq(ReadDir::Next).0.unwrap()[0..5], b"00010");
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn rewrite_and_delete_under_io() {
        let p = tmp("io");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "ALICE"));
        f.write(&rec("2", "BOB"));
        f.close();

        let mut g = newfile(p.clone(), false, false);
        assert_eq!(g.open(OpenMode::Io), status::OK);
        // REWRITE current after a READ.
        let (_, s) = g.read_key(b"00001");
        assert_eq!(s, status::OK);
        assert_eq!(g.rewrite(&rec("1", "ALICE2"), None), status::OK);
        // DELETE by random key.
        assert_eq!(g.delete(Some(b"00002")), status::OK);
        g.close();

        let mut h = newfile(p.clone(), false, false);
        h.open(OpenMode::Input);
        let (r, s) = h.read_key(b"00001");
        assert_eq!(s, status::OK);
        assert_eq!(&r.unwrap()[5..11], b"ALICE2");
        assert_eq!(h.read_key(b"00002").1, status::NOT_FOUND);
        h.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn alternate_key_with_and_without_duplicates() {
        // No-dup alt rejects a second record with the same NAME.
        let p = tmp("altnodup");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        f.open(OpenMode::Output);
        assert_eq!(f.write(&rec("1", "ACME")), status::OK);
        assert_eq!(f.write(&rec("2", "ACME")), status::DUP_KEY);
        f.close();
        let _ = std::fs::remove_file(&p);

        // With-dup alt allows it; read by alt key finds one and READ NEXT the other.
        let p = tmp("altdup");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        f.open(OpenMode::Output);
        assert_eq!(f.write(&rec("1", "ACME")), status::OK); // first
        assert_eq!(f.write(&rec("2", "ACME")), status::OK); // duplicate alt → still 00
        f.close();

        let mut g = newfile(p.clone(), true, false);
        g.open(OpenMode::Input);
        g.set_key_of_reference(1); // alternate
        let (r, s) = g.read_key(b"ACME");
        assert_eq!(s, status::OK);
        let id1 = String::from_utf8_lossy(&r.unwrap()[0..5]).into_owned();
        let (r2, s2) = g.read_seq(ReadDir::Next);
        assert_eq!(s2, status::OK);
        let id2 = String::from_utf8_lossy(&r2.unwrap()[0..5]).into_owned();
        let mut got = [id1, id2];
        got.sort();
        assert_eq!(got, ["00001", "00002"]);
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn many_records_force_btree_splits_and_persist() {
        // Enough records to split leaves and grow internal nodes, then reopen.
        let p = tmp("splits");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile_pk(p.clone());
        f.open(OpenMode::Output);
        let n = 2000u32;
        for i in 0..n {
            let id = format!("{i:05}");
            assert_eq!(f.write(&rec(&id, "x")), status::OK, "write {i}");
        }
        f.close();

        let mut g = newfile_pk(p.clone());
        assert_eq!(g.open(OpenMode::Input), status::OK);
        // Full ascending scan (from the start) returns all n in order.
        let mut count = 0u32;
        let mut last = String::new();
        loop {
            let (r, s) = g.read_seq(ReadDir::Next);
            if s == status::EOF {
                break;
            }
            assert_eq!(s, status::OK);
            let id = String::from_utf8_lossy(&r.unwrap()[0..5]).into_owned();
            assert!(id > last, "order broken at {id} after {last}");
            last = id;
            count += 1;
        }
        assert_eq!(count, n, "scan should see every record");
        // Random lookups (after the scan, so the cursor move doesn't matter).
        for i in [0u32, 1, 999, 1000, 1999] {
            let key = format!("{i:05}");
            let (r, s) = g.read_key(key.as_bytes());
            assert_eq!(s, status::OK, "lookup {i}");
            assert_eq!(&r.unwrap()[0..5], key.as_bytes());
        }
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    /// `COMMIT` / `ROLLBACK` reach every file the program knows, including
    /// one whose OPEN failed — which used to panic ("file open") on the
    /// missing handle instead of doing nothing.
    #[test]
    fn commit_and_rollback_on_a_file_that_never_opened_do_nothing() {
        let p = tmp("no-such-dir").join("never.idx");
        let mut f = newfile(p.clone(), false, false);
        assert_ne!(f.open(OpenMode::Io), status::OK, "the folder does not exist");
        f.commit();
        f.rollback();
        assert!(!p.exists());
    }

    #[test]
    fn open_input_missing_is_35() {
        let p = tmp("missing");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p, false, false);
        assert_eq!(f.open(OpenMode::Input), status::FILE_NOT_FOUND);
    }

    #[test]
    fn compression_round_trips_large_records() {
        // 600-byte padded records (force >50% compression) through the disk path.
        let p = tmp("zip");
        let _ = std::fs::remove_file(&p);
        let mut f = DiskIndexedFile::new(
            p.clone(),
            600,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 5,
                duplicates: false,
            },
            Vec::new(),
        );
        f.set_compressing(true);
        f.open(OpenMode::Output);
        for i in 0..50u32 {
            let mut r = format!("{i:05}").into_bytes();
            r.resize(600, b' ');
            assert_eq!(f.write(&r), status::OK);
        }
        f.close();
        // The file must be far smaller than 50 records × 600 bytes uncompressed.
        let file_len = std::fs::metadata(&p).unwrap().len();
        assert!(
            file_len < 50 * 600 / 2 + 4096 * 4,
            "compression ineffective: {file_len} bytes"
        );

        let mut g = DiskIndexedFile::new(
            p.clone(),
            600,
            KeySpec {
                parts: Vec::new(),
                offset: 0,
                len: 5,
                duplicates: false,
            },
            Vec::new(),
        );
        // compressing flag is read back from the header.
        assert_eq!(g.open(OpenMode::Input), status::OK);
        let (r, s) = g.read_key(b"00042");
        assert_eq!(s, status::OK);
        let r = r.unwrap();
        assert_eq!(r.len(), 600);
        assert_eq!(&r[0..5], b"00042");
        g.close();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn strict_schema_mismatch_is_39() {
        let p = tmp("mismatch");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), false, false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "X"));
        f.close();
        // Declare the alternate WITH DUPLICATES → schema differs.
        let mut g = newfile(p.clone(), true, false);
        assert_eq!(g.open(OpenMode::Input), status::ATTR_MISMATCH);
        let _ = std::fs::remove_file(&p);
    }

    /// Spec 075 T4 — the header probes need no write access and change
    /// nothing: a read-only file is inspected, reports no copy needed, and a
    /// recovery journal beside it is noticed; bytes and mtime are unchanged.
    #[test]
    #[cfg(unix)]
    fn header_probes_read_a_read_only_file_and_notice_a_journal() {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp("probe-ro");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        f.open(OpenMode::Output);
        f.write(&rec("1", "A"));
        f.close();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o444)).unwrap();
        let before = (std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap());

        let stored = DiskIndexedFile::inspect_path(&p).unwrap().expect("schema");
        assert!(crate::indexed::schema_equivalent(&newfile(p.clone(), true, false).inspect(), &stored));
        assert!(!crate::indexed::schema_equivalent(&newfile(p.clone(), false, false).inspect(), &stored));
        assert!(!DiskIndexedFile::input_needs_copy(&p).unwrap(), "a clean file is read in place");

        let mut jrn = p.clone().into_os_string();
        jrn.push(".jrn");
        std::fs::write(&jrn, b"pending").unwrap();
        assert!(DiskIndexedFile::input_needs_copy(&p).unwrap(), "a journal means a copy");
        assert_eq!(std::fs::read(&jrn).unwrap(), b"pending", "the journal is untouched");

        let after = (std::fs::read(&p).unwrap(), std::fs::metadata(&p).unwrap().modified().unwrap());
        assert!(before == after, "the file is byte-identical, same mtime");
        let _ = std::fs::remove_file(&jrn);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        let _ = std::fs::remove_file(&p);
    }

    #[test]
    fn inspect_path_reports_schema() {
        let p = tmp("inspect");
        let _ = std::fs::remove_file(&p);
        let mut f = newfile(p.clone(), true, false);
        f.set_key_names(vec![Some("ID".into()), Some("NAME".into())]);
        f.open(OpenMode::Output);
        f.write(&rec("1", "A"));
        f.close();
        let info = DiskIndexedFile::inspect_path(&p).unwrap().expect("schema");
        assert_eq!(info.key_count, 2);
        assert_eq!(info.record_format, RecordFormat::Fixed { length: 15 });
        assert_eq!(
            (info.primary.parts[0].offset, info.primary.parts[0].length),
            (0, 5)
        );
        assert!(info.alternates[0].duplicates_allowed);
        let _ = std::fs::remove_file(&p);
    }
}
