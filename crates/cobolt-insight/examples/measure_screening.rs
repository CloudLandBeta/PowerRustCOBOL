// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Measures the screening of spec 118 T13 on a list: how many listed names it still finds when they are written
//! another way, how many ordinary names it flags, and how long it takes. The list is a CSV whose first column is the
//! name, as `reference_install` writes one.
//!
//! `cargo run --release -p cobolt-insight --example measure_screening -- <list.csv> <ordinary-names.txt>`

use cobolt_insight::enrich::{read_csv, screening::Screen};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (_, rows) = read_csv(&std::fs::read_to_string(&args[1]).unwrap()).unwrap();
    let names: Vec<&str> = rows.iter().map(|r| r[0].as_str()).collect();
    let ordinary = std::fs::read_to_string(&args[2]).unwrap();
    let ordinary: Vec<&str> = ordinary.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let started = Instant::now();
    let screen = Screen::new(names.iter().copied());
    println!("{} names, ready in {:?}", names.len(), started.elapsed());

    // Every 17th name of two words or more, written four other ways.
    let sample: Vec<&str> = names.iter().copied().filter(|n| n.split_whitespace().count() > 1).step_by(17).collect();
    let longest = |n: &str| n.split_whitespace().max_by_key(|w| w.chars().count()).unwrap().to_string();
    type Way = (&'static str, Box<dyn Fn(&str) -> String>);
    let ways: [Way; 4] = [
        ("words reversed, lower case", Box::new(|n| n.to_lowercase().split_whitespace().rev().collect::<Vec<_>>().join(" "))),
        ("with a legal form", Box::new(|n| format!("{n} Ltd."))),
        ("one letter missing in the longest word", Box::new(move |n| {
            let w = longest(n);
            let c: Vec<char> = w.chars().collect();
            let m = c.len() / 2;
            n.replacen(&w, &c.iter().enumerate().filter(|(i, _)| *i != m).map(|(_, c)| *c).collect::<String>(), 1)
        })),
        ("last word left out", Box::new(|n| n.split_whitespace().rev().skip(1).collect::<Vec<_>>().join(" "))),
    ];
    for threshold in [80, 84, 88, 92] {
        println!("threshold {threshold}");
        for (what, way) in &ways {
            let found = sample.iter().filter(|n| screen.best(&way(n), threshold).is_some()).count();
            println!("  {what}: {:.1}% of {}", 100.0 * found as f32 / sample.len() as f32, sample.len());
            if threshold == 88 {
                for n in sample.iter().filter(|n| screen.best(&way(n), threshold).is_none()).step_by(23).take(10) {
                    println!("      missed: {} for {n}", way(n));
                }
            }
        }
        let started = Instant::now();
        let flagged: Vec<String> = ordinary.iter().filter_map(|n| screen.best(n, threshold).map(|h| format!("{n} ~ {} ({})", names[h.row], h.score))).collect();
        println!("  ordinary names flagged: {} of {}, {:?} each", flagged.len(), ordinary.len(), started.elapsed() / ordinary.len() as u32);
        for f in flagged.iter().take(12) {
            println!("    {f}");
        }
    }
}
