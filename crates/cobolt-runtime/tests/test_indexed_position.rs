// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Where a sequential read of an indexed file goes on from, on the MEMORY and
//! the DISK engine.
//!
//! Each engine is held to a model that sorts all its records for every read:
//! slow, and plain enough to be right. Random READ, START, WRITE, REWRITE and
//! DELETE run between the sequential reads, by the primary key and by an
//! alternate WITH DUPLICATES. The generator has fixed seeds, so a failure
//! repeats.
//!
//! The redb engine is not here yet: it skips the rest of a duplicate set after
//! a DELETE or a REWRITE in it (BUG-008).

use std::path::Path;

use cobolt_runtime::indexed::{status, IndexedFile, IndexedStore, KeySpec, OpenMode, ReadDir, StartOp};
use cobolt_runtime::indexed_disk::DiskIndexedFile;

/// Record: ID (primary) + GROUP (alternate WITH DUPLICATES), both of the width
/// the run asks for.
type Id = String;
type Group = String;

/// The order a record has by a key of reference: its value, then its turn in
/// the duplicate set (0 for the primary key).
type Order = (String, u64);

#[derive(Default)]
struct Model {
    /// ID, GROUP, and when the record joined its GROUP.
    records: Vec<(Id, Group, u64)>,
    joined: u64,
    alternate: bool,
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
            .map(|(id, group, turn)| {
                let order = if self.alternate { (group.clone(), *turn) } else { (id.clone(), 0) };
                (order, format!("{id}{group}"))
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

    fn write(&mut self, id: &str, group: &str) -> &'static str {
        if self.records.iter().any(|r| r.0 == id) {
            return status::DUP_KEY;
        }
        let turn = self.turn();
        self.records.push((id.into(), group.into(), turn));
        status::OK
    }

    fn rewrite(&mut self, id: &str, group: &str) -> &'static str {
        let turn = self.turn();
        match self.records.iter_mut().find(|r| r.0 == id) {
            // A record that keeps its GROUP keeps its turn in it.
            Some(r) if r.1 == group => status::OK,
            Some(r) => {
                (r.1, r.2) = (group.into(), turn);
                status::OK
            }
            None => status::NOT_FOUND,
        }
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
    fn group(&mut self) -> String {
        format!("{:0w$}", self.below(6), w = self.1)
    }
}

fn memory(path: &Path, len: usize, primary: KeySpec, alternate: KeySpec) -> Box<dyn IndexedStore> {
    let mut f = IndexedFile::new(path, len, primary, vec![alternate]);
    f.set_persist(true);
    Box::new(f)
}

fn disk(path: &Path, len: usize, primary: KeySpec, alternate: KeySpec) -> Box<dyn IndexedStore> {
    Box::new(DiskIndexedFile::new(path, len, primary, vec![alternate]))
}

type Engine = fn(&Path, usize, KeySpec, KeySpec) -> Box<dyn IndexedStore>;

fn run(name: &str, engine: Engine, width: usize, seed: u64, steps: usize) {
    let path = std::env::temp_dir().join(format!("prc-position-{}-{name}-{width}-{seed}.idx", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let key = |offset, duplicates| KeySpec { offset, len: width, duplicates, parts: Vec::new() };
    let mut file = engine(&path, 2 * width, key(0, false), key(width, true));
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
                let (id, group) = (rng.id(), rng.group());
                done.push(format!("WRITE {id}{group}"));
                got = (None, file.write(format!("{id}{group}").as_bytes()));
                want = (None, model.write(&id, &group));
            }
            13 | 14 if current.is_some() => {
                let (id, group) = (current.clone().unwrap(), rng.group());
                done.push(format!("REWRITE {id}{group}"));
                got = (None, file.rewrite(format!("{id}{group}").as_bytes(), None));
                want = (None, model.rewrite(&id, &group));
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
                model.alternate = rng.below(2) == 1;
                let k = if model.alternate { rng.group() } else { rng.id() };
                done.push(format!("READ KEY {k}"));
                file.set_key_of_reference(model.alternate as usize);
                let (r, st) = file.read_key(k.as_bytes());
                got = (text(r), st);
                want = model.read_key(&k);
                (started, lost) = (false, st != status::OK);
                current = want.0.as_ref().map(|r| r[..width].to_string());
            }
            _ => {
                model.alternate = rng.below(2) == 1;
                let k = if model.alternate { rng.group() } else { rng.id() };
                // LESS on duplicates is not here: the engines do not agree yet
                // on which record of the set it finds (BUG-009).
                let ops = [StartOp::Eq, StartOp::Gt, StartOp::Ge, StartOp::Lt, StartOp::Le];
                let op = ops[rng.below(if model.alternate { 3 } else { 5 }) as usize];
                done.push(format!("START {op:?} {k}"));
                file.set_key_of_reference(model.alternate as usize);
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
