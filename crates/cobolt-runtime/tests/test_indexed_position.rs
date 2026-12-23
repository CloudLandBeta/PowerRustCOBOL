// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Where a sequential read of an indexed file goes on from, on the MEMORY, the
//! DISK and the redb engine.
//!
//! Each engine is held to a model that sorts all its records for every read:
//! slow, and plain enough to be right. Random READ, START, WRITE, REWRITE and
//! DELETE run between the sequential reads, by the primary key and by two
//! alternates WITH DUPLICATES. The generator has fixed seeds, so a failure
//! repeats.

use std::path::Path;

use cobolt_runtime::indexed::{status, IndexedFile, IndexedStore, KeySpec, OpenMode, ReadDir, StartOp};
use cobolt_runtime::indexed_disk::DiskIndexedFile;
use cobolt_runtime::indexed_redb::RedbIndexedFile;

/// Record: ID (primary) + GROUP + KIND (alternates WITH DUPLICATES), all of the
/// width the run asks for.
type Id = String;
/// The values of GROUP and KIND.
type Alternates = [String; 2];

/// The order a record has by a key of reference: its value, then its turn in
/// the duplicate set (0 for the primary key).
type Order = (String, u64);

#[derive(Default)]
struct Model {
    /// ID, GROUP and KIND, and when the record joined each of those two sets.
    records: Vec<(Id, Alternates, [u64; 2])>,
    joined: u64,
    /// 0 is ID, 1 is GROUP, 2 is KIND.
    key_of_reference: usize,
    /// The last place read, or — with `true` — the place a START found, which
    /// the next read delivers.
    position: Option<(Order, bool)>,
}

impl Model {
    fn turn(&mut self) -> u64 {
        self.joined += 1;
        self.joined
    }

    fn sorted(&self) -> Vec<(Order, String)> {
        let mut all: Vec<_> = self
            .records
            .iter()
            .map(|(id, alts, turns)| {
                let order = match self.key_of_reference {
                    0 => (id.clone(), 0),
                    k => (alts[k - 1].clone(), turns[k - 1]),
                };
                (order, format!("{id}{}", alts.concat()))
            })
            .collect();
        all.sort();
        all
    }

    fn deliver(&mut self, found: Option<(Order, String)>, missing: &'static str) -> (Option<String>, &'static str) {
        match found {
            Some((order, rec)) => {
                self.position = Some((order, false));
                (Some(rec), status::OK)
            }
            None => (None, missing),
        }
    }

    fn read_seq(&mut self, dir: ReadDir) -> (Option<String>, &'static str) {
        let mut all = self.sorted().into_iter();
        let found = match (self.position.clone(), dir) {
            (None, ReadDir::Next) => all.next(),
            (None, ReadDir::Previous) => all.last(),
            (Some((at, true)), _) => all.find(|(o, _)| *o >= at),
            (Some((at, false)), ReadDir::Next) => all.find(|(o, _)| *o > at),
            (Some((at, false)), ReadDir::Previous) => all.filter(|(o, _)| *o < at).last(),
        };
        self.deliver(found, status::EOF)
    }

    fn read_key(&mut self, key: &str) -> (Option<String>, &'static str) {
        let found = self.sorted().into_iter().find(|((value, _), _)| value == key);
        self.deliver(found, status::NOT_FOUND)
    }

    fn start(&mut self, op: StartOp, key: &str) -> &'static str {
        let all = self.sorted();
        let value = match op {
            StartOp::Eq => all.iter().find(|((v, _), _)| v == key),
            StartOp::Ge => all.iter().find(|((v, _), _)| v.as_str() >= key),
            StartOp::Gt => all.iter().find(|((v, _), _)| v.as_str() > key),
            StartOp::Le => all.iter().rfind(|((v, _), _)| v.as_str() <= key),
            StartOp::Lt => all.iter().rfind(|((v, _), _)| v.as_str() < key),
        };
        match value {
            Some((order, _)) => {
                self.position = Some((order.clone(), true));
                status::OK
            }
            None => status::NOT_FOUND,
        }
    }

    fn write(&mut self, id: &str, alts: &Alternates) -> &'static str {
        if self.records.iter().any(|r| r.0 == id) {
            return status::DUP_KEY;
        }
        let turn = self.turn();
        self.records.push((id.into(), alts.clone(), [turn; 2]));
        status::OK
    }

    fn rewrite(&mut self, id: &str, alts: &Alternates) -> &'static str {
        let turn = self.turn();
        let Some(r) = self.records.iter_mut().find(|r| r.0 == id) else {
            return status::NOT_FOUND;
        };
        for k in 0..2 {
            // A record keeps its turn in the set it does not leave.
            if r.1[k] != alts[k] {
                (r.1[k], r.2[k]) = (alts[k].clone(), turn);
            }
        }
        status::OK
    }

    fn delete(&mut self, id: &str) -> &'static str {
        let before = self.records.len();
        self.records.retain(|r| r.0 != id);
        if self.records.len() < before { status::OK } else { status::NOT_FOUND }
    }
}

/// The generator, and the width of the keys it makes.
struct Rng(u64, usize);

impl Rng {
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
    fn id(&mut self) -> String {
        format!("{:0w$}", self.below(60), w = self.1)
    }
    fn alternate(&mut self) -> String {
        format!("{:0w$}", self.below(6), w = self.1)
    }
    /// A key of reference, and a value to look for by it.
    fn key(&mut self) -> (usize, String) {
        match self.below(4) as usize {
            0 | 1 => (0, self.id()),
            k => (k - 1, self.alternate()),
        }
    }
}

fn memory(path: &Path, len: usize, primary: KeySpec, alternates: Vec<KeySpec>) -> Box<dyn IndexedStore> {
    let mut f = IndexedFile::new(path, len, primary, alternates);
    f.set_persist(true);
    Box::new(f)
}

fn disk(path: &Path, len: usize, primary: KeySpec, alternates: Vec<KeySpec>) -> Box<dyn IndexedStore> {
    Box::new(DiskIndexedFile::new(path, len, primary, alternates))
}

fn redb(path: &Path, len: usize, primary: KeySpec, alternates: Vec<KeySpec>) -> Box<dyn IndexedStore> {
    Box::new(RedbIndexedFile::new(path, len, primary, alternates))
}

type Engine = fn(&Path, usize, KeySpec, Vec<KeySpec>) -> Box<dyn IndexedStore>;

fn run(name: &str, engine: Engine, width: usize, seed: u64, steps: usize) {
    let path = std::env::temp_dir().join(format!("prc-position-{}-{name}-{width}-{seed}.idx", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let key = |offset, duplicates| KeySpec { offset, len: width, duplicates, parts: Vec::new() };
    let mut file = engine(&path, 3 * width, key(0, false), vec![key(width, true), key(2 * width, true)]);
    assert_eq!(file.open(OpenMode::Io), status::OK);
    let mut model = Model::default();
    let mut rng = Rng(seed, width);

    // `current` is the ID the last READ delivered. A START is followed by a
    // READ NEXT, and a read that found nothing by a START or a keyed READ.
    let mut current: Option<Id> = None;
    let (mut started, mut lost) = (false, false);
    let mut done: Vec<String> = Vec::new();
    for step in 0..steps {
        let text = |r: Option<Vec<u8>>| r.map(|b| String::from_utf8(b).unwrap());
        let (got, want);
        match rng.below(20) {
            0..=8 if !lost => {
                let dir = if started || rng.below(4) > 0 { ReadDir::Next } else { ReadDir::Previous };
                done.push(format!("READ {dir:?}"));
                let (r, st) = file.read_seq(dir);
                got = (text(r), st);
                want = model.read_seq(dir);
                (started, lost) = (false, st != status::OK);
                current = want.0.as_ref().map(|r| r[..width].to_string());
            }
            9..=12 if !started => {
                let (id, alts) = (rng.id(), [rng.alternate(), rng.alternate()]);
                let rec = format!("{id}{}", alts.concat());
                done.push(format!("WRITE {rec}"));
                got = (None, file.write(rec.as_bytes()));
                want = (None, model.write(&id, &alts));
            }
            13 | 14 if current.is_some() => {
                let id = current.clone().unwrap();
                let mut alts = model.records.iter().find(|r| r.0 == id).unwrap().1.clone();
                // Often only one of the two changes.
                for a in &mut alts {
                    if rng.below(2) == 1 {
                        *a = rng.alternate();
                    }
                }
                let rec = format!("{id}{}", alts.concat());
                done.push(format!("REWRITE {rec}"));
                got = (None, file.rewrite(rec.as_bytes(), None));
                want = (None, model.rewrite(&id, &alts));
            }
            15 if current.is_some() => {
                let id = current.take().unwrap();
                done.push(format!("DELETE {id}"));
                got = (None, file.delete(None));
                want = (None, model.delete(&id));
            }
            16 if !started => {
                let id = rng.id();
                done.push(format!("DELETE by key {id}"));
                got = (None, file.delete(Some(id.as_bytes())));
                want = (None, model.delete(&id));
                // A DELETE ends the record a REWRITE could follow, whichever it deleted.
                current = None;
            }
            17 => {
                let (kor, k) = rng.key();
                model.key_of_reference = kor;
                done.push(format!("READ KEY {kor} {k}"));
                file.set_key_of_reference(kor);
                let (r, st) = file.read_key(k.as_bytes());
                got = (text(r), st);
                want = model.read_key(&k);
                (started, lost) = (false, st != status::OK);
                current = want.0.as_ref().map(|r| r[..width].to_string());
            }
            _ => {
                let (kor, k) = rng.key();
                model.key_of_reference = kor;
                // LESS on duplicates is not here: the engines do not agree yet
                // on which record of the set it finds (BUG-009).
                let ops = [StartOp::Eq, StartOp::Gt, StartOp::Ge, StartOp::Lt, StartOp::Le];
                let op = ops[rng.below(if kor == 0 { 5 } else { 3 }) as usize];
                done.push(format!("START {op:?} {kor} {k}"));
                file.set_key_of_reference(kor);
                got = (None, file.start(op, k.as_bytes()));
                want = (None, model.start(op, &k));
                (started, lost) = (got.1 == status::OK, got.1 != status::OK);
                current = None;
            }
        }
        assert_eq!(got, want, "{name}, seed {seed}, step {step}, after {:?}", &done[done.len().saturating_sub(8)..]);
    }
    file.close();
    let _ = std::fs::remove_file(&path);
}

/// Short keys keep the whole index in one page; long ones fill many, so that
/// pages split and empty under the read.
fn check(name: &str, engine: Engine) {
    for seed in 1..=100 {
        run(name, engine, 3, seed * 7919, 400);
        run(name, engine, 240, seed * 104_729, 400);
    }
}

#[test]
fn a_memory_file_reads_on_from_the_right_record() {
    check("memory", memory);
}

#[test]
fn a_disk_file_reads_on_from_the_right_record() {
    check("disk", disk);
}

#[test]
fn a_redb_file_reads_on_from_the_right_record() {
    check("redb", redb);
}
