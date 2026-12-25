// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What the Developer's Guide (chapter 27) shows of a query is true: its sample file checks against the example's
//! sources, its formulas read, and every function it lists exists.

use cobolt_insight::flow::{Flow, FlowContext};
use cobolt_insight::formula::{self, Type};
use cobolt_insight::model::insight::Page;
use cobolt_insight::model::{ColumnType, DataSource};
use cobolt_insight::paper::{lay_out, problems, Data, Locale, Run};

fn guide() -> String {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../../docs/developers-guide-en.md");
    std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

/// The first fenced block of `lang` after `mark`.
fn block<'a>(guide: &'a str, mark: &str, lang: &str) -> &'a str {
    let after = &guide[guide.find(mark).unwrap_or_else(|| panic!("the Guide no longer says {mark}"))..];
    let fence = format!("```{lang}\n");
    let body = &after[after.find(&fence).unwrap() + fence.len()..];
    &body[..body.find("```").unwrap()]
}

#[test]
fn the_guides_query_checks_against_the_examples_sources() {
    let guide = guide();
    let flow = Flow::from_json(block(&guide, "A query, `sales_by_region.cflow`", "json")).unwrap();
    let mut sources = [include_str!("fixtures/LEDGER-PG.cdsrc"), include_str!("fixtures/CUSTMAST.cdsrc")].map(|t| DataSource::from_toml(t).unwrap());
    sources[0].name = "LEDGER".into();
    let a = flow.analyze(&FlowContext { sources: &sources, providers: &[] });
    assert!(a.is_ok(), "{:?}", a.problems);
    assert_eq!(a.fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["region", "revenue"]);
}

#[test]
fn the_guides_paper_page_checks_and_prints() {
    let guide = guide();
    let page: Page = serde_json::from_str(block(&guide, "a paper report page has no visuals", "json")).unwrap();
    let paper = page.paper.unwrap();
    let fields = [("invoice", ColumnType::Text), ("item", ColumnType::Text), ("amount", ColumnType::Decimal)].map(|(n, t)| (n.to_owned(), t));
    assert_eq!(problems(&paper, &fields), []);
    let rows = [["A-1", "Oil", "10.00"], ["A-1", "Filter", "5.50"], ["A-2", "Tyre", "80.00"]].map(|r| r.map(|v| Some(v.to_owned())).to_vec()).to_vec();
    let run = Run { locale: Locale::of("en"), printed: String::new(), user: String::new(), access: String::new(), insight: String::new() };
    let d = lay_out(&paper, &Data { fields: fields.to_vec(), rows }, &run);
    assert_eq!((d.sheets.len(), d.problems.len()), (2, 0), "{:?}", d.problems);
}

#[test]
fn the_guides_formulas_and_functions_exist() {
    let guide = guide();
    let columns = |name: &str| match name {
        "revenue" | "cost" => Some(Type::Number),
        "first_name" | "last_name" | "channel" => Some(Type::Text),
        "order_date" => Some(Type::Date),
        _ => None,
    };
    for line in block(&guide, "**Formulas** are written as in a spreadsheet", "text").lines() {
        let parsed = formula::parse(line).unwrap_or_else(|e| panic!("{line}: {e:?}"));
        formula::check(&parsed, &columns).unwrap_or_else(|e| panic!("{line}: {e:?}"));
    }
    let from = guide.find("| For | Functions |").unwrap();
    let table = &guide[from..from + guide[from..].find("\n\n").unwrap()];
    let names: Vec<&str> = table.split('`').skip(1).step_by(2).collect();
    assert!(names.len() > 40, "{names:?}");
    for name in names {
        // With no argument: TODAY answers, every other says how it is called.
        let said = match formula::parse(&format!("{name}()")).and_then(|p| formula::check(&p, &columns)) {
            Ok(_) => continue,
            Err(e) => format!("{e:?}"),
        };
        assert!(!said.contains("There is no function"), "{said}");
    }
}
