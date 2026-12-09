// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spike B (spec 117, T2): the §7.4 query grammar, over a corpus made from the
//! spec's statements and one statement per excluded construct, in SQL and in
//! PartiQL. The same corpus also goes through the runtime's PartiQL parser
//! (`cobolt-runtime/src/partiql`), to count what it accepts that the grammar
//! must refuse, and what it cannot read that the grammar needs.
//!
//! ```text
//! cargo test -p cobolt-insight sql -- --nocapture
//! ```
//!
//! The spec has no PartiQL statement of its own. The PartiQL cases are the SQL
//! ones in PartiQL's spelling (`"quoted"` names, `IN [ … ]`), plus PartiQL's own
//! constructs (path steps, bag literals, `SELECT VALUE`).

use std::collections::BTreeMap;
use std::time::Instant;

use cobolt_insight::sql::{parse, Columns, Dialect, JoinKind, Predicate, Reason};

/// Spec §7.4, the query `q-sales-all-sources`, as stored in the insight file.
const SPEC_QUERY: &str = "SELECT l.month, l.quarter, l.channel, l.revenue, l.cost, l.margin, l.orders, c.region, c.segment, t.target, k.csat\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id\nJOIN targets AS t ON t.region = c.region AND t.month = l.month\nJOIN tickets AS k ON k.cust_id = l.cust_id AND k.month = l.month";

/// Spec §7.4, the statement the page sends for the donut, as printed there.
const SPEC_SENT: &str = "-- POST /insight/v1/query · Content-Type: application/sql · X-Insight: sales-performance-2026/draft/overview · visual v-donut
SELECT c.segment,
       SUM(l.revenue) AS revenue
FROM   ledger AS l
JOIN   customers AS c ON c.cust_id = l.cust_id
WHERE  l.month IN ('Mar', 'Apr', 'May', 'Jun')   -- cross-filter from “Revenue vs target by month”
GROUP  BY c.segment
ORDER  BY revenue DESC;";

use Dialect::{Partiql as P, Sql as S};

struct Case {
    name: &'static str,
    dialect: Dialect,
    text: &'static str,
    /// `None`: accepted. `Some(reason)`: refused for that reason.
    refused: Option<Reason>,
}

const fn ok(name: &'static str, dialect: Dialect, text: &'static str) -> Case {
    Case { name, dialect, text, refused: None }
}

const fn no(name: &'static str, dialect: Dialect, text: &'static str, reason: Reason) -> Case {
    Case { name, dialect, text, refused: Some(reason) }
}

fn corpus() -> Vec<Case> {
    use Reason::*;
    vec![
        // Accepted.
        ok("spec §7.4 query q-sales-all-sources", S, SPEC_QUERY),
        ok("default query (R16)", S, "SELECT * FROM ledger"),
        ok("alias.*, rename, LEFT OUTER JOIN, fixed WHERE", S, "SELECT l.*, c.region AS area FROM ledger l LEFT OUTER JOIN customers c ON c.cust_id = l.cust_id WHERE c.region IN ('North', 'East') AND l.month = 'Mar';"),
        ok("quoted names and comments", S, "-- fixed filter\nSELECT \"l\".\"month\", l.revenue FROM \"ledger\" AS \"l\" /* web only */ WHERE l.channel = 'Web'"),
        ok("a number and a quote in a value", S, "SELECT c.name, c.orders FROM customers c WHERE c.name = 'O''Brien' AND c.orders = 12"),
        ok("spec §7.4 query, PartiQL", P, SPEC_QUERY),
        ok("PartiQL quoted names, IN [ ]", P, "SELECT k.month, k.csat FROM \"tickets\" AS k WHERE k.month IN ['Mar', 'Apr']"),
        ok("PartiQL alias without AS", P, "SELECT * FROM tickets k WHERE k.channel = 'Web'"),
        ok("PartiQL INNER JOIN on two keys", P, "SELECT k.csat, l.revenue FROM \"tickets\" k INNER JOIN \"ledger\" l ON l.cust_id = k.cust_id AND l.month = k.month"),
        // Refused: §7.4's list.
        no("spec §7.4 statement the page sends", S, SPEC_SENT, Function),
        no("GROUP BY", S, "SELECT c.segment FROM customers c GROUP BY c.segment", GroupBy),
        no("ORDER BY", S, "SELECT l.month FROM ledger l WHERE l.month = 'Mar' ORDER BY l.month", OrderBy),
        no("HAVING", S, "SELECT l.month FROM ledger l HAVING l.month = 'Mar'", Having),
        no("LIMIT", S, "SELECT l.month FROM ledger l LIMIT 10", Limit),
        no("TOP", S, "SELECT TOP 10 month FROM ledger", Limit),
        no("DISTINCT", S, "SELECT DISTINCT l.month FROM ledger l", Distinct),
        no("OR", S, "SELECT l.month FROM ledger l WHERE l.month = 'Mar' OR l.month = 'Apr'", Or),
        no("subquery in IN", S, "SELECT l.month FROM ledger l WHERE l.cust_id IN (SELECT cust_id FROM customers)", Subquery),
        no("subquery in FROM", S, "SELECT x.month FROM (SELECT month FROM ledger) x", Subquery),
        no("subquery as a column", S, "SELECT (SELECT 1) FROM ledger", Subquery),
        no("COUNT(*)", S, "SELECT COUNT(*) FROM ledger", Function),
        no("function in WHERE", S, "SELECT l.month FROM ledger l WHERE UPPER(l.month) = 'MAR'", Function),
        no("arithmetic", S, "SELECT l.revenue - l.cost FROM ledger l", Expression),
        no("CASE", S, "SELECT CASE WHEN l.revenue > 0 THEN 1 END FROM ledger l", Expression),
        no("comparison >", S, "SELECT l.month FROM ledger l WHERE l.revenue > 100", Expression),
        no("LIKE", S, "SELECT l.month FROM ledger l WHERE l.month LIKE 'M%'", Expression),
        no("NOT IN", S, "SELECT l.month FROM ledger l WHERE l.month NOT IN ('Mar')", Expression),
        no("UPDATE", S, "UPDATE ledger SET revenue = 0", NotSelect),
        no("DELETE", S, "DELETE FROM ledger WHERE month = 'Mar'", NotSelect),
        no("DROP", S, "DROP TABLE ledger", NotSelect),
        no("WITH", S, "WITH x AS (SELECT * FROM ledger) SELECT * FROM x", NotSelect),
        no("two statements", S, "SELECT * FROM ledger; SELECT * FROM customers", MoreThanOne),
        no("UNION", S, "SELECT month FROM ledger UNION SELECT month FROM targets", SetOperation),
        // Refused: the joins the grammar does not have.
        no("RIGHT JOIN", S, "SELECT l.month FROM ledger l RIGHT JOIN customers c ON c.cust_id = l.cust_id", Join),
        no("comma join", S, "SELECT l.month FROM ledger l, customers c", Join),
        no("ON with >", S, "SELECT l.month FROM ledger l JOIN customers c ON c.cust_id > l.cust_id", Join),
        no("ON with a value", S, "SELECT l.month FROM ledger l JOIN customers c ON c.region = 'North'", Join),
        // Refused: names and values.
        no("physical name in SQL", S, "SELECT x.month FROM ledger_pg.public.ledger x", PathStep),
        no("square brackets in SQL", S, "SELECT l.month FROM ledger l WHERE l.month IN ['Mar']", Syntax),
        no("a placeholder", S, "SELECT l.month FROM ledger l WHERE l.month = ?", Syntax),
        // Refused: PartiQL's own constructs, and the same exclusions in PartiQL.
        no("PartiQL path step a.b.c", P, "SELECT k.attrs.score FROM tickets k", PathStep),
        no("PartiQL index step", P, "SELECT k['csat'] FROM tickets k", PathStep),
        no("PartiQL bag literal in FROM", P, "SELECT * FROM << {'a': 1} >>", BagLiteral),
        no("PartiQL bag literal in IN", P, "SELECT k.month FROM tickets k WHERE k.month IN << 'Mar' >>", BagLiteral),
        no("PartiQL SELECT VALUE", P, "SELECT VALUE k.month FROM tickets k", Expression),
        no("PartiQL INSERT", P, "INSERT INTO \"tickets\" VALUE {'month': 'Mar'}", NotSelect),
        no("PartiQL OR", P, "SELECT * FROM \"tickets\" WHERE \"month\" = 'Mar' OR \"month\" = 'Apr'", Or),
        no("PartiQL ORDER BY", P, "SELECT * FROM \"tickets\" WHERE \"month\" = 'Mar' ORDER BY \"month\"", OrderBy),
        no("PartiQL function", P, "SELECT size(k.notes) FROM tickets k", Function),
    ]
}

#[test]
fn sql_spike_b_the_query_grammar_and_the_partiql_question() {
    let cases = corpus();
    let mut wrong = Vec::new();
    let mut by_reason: BTreeMap<String, usize> = BTreeMap::new();
    let mut parsed = 0;
    let mut times_us = Vec::new();

    for c in &cases {
        let got = parse(c.text, c.dialect);
        match (&got, c.refused) {
            (Ok(_), None) => parsed += 1,
            (Err(r), Some(want)) if r.reason == want => {
                assert!(!r.message.is_empty() && r.line >= 1 && r.column >= 1, "{}: {r:?}", c.name);
                *by_reason.entry(format!("{:?}", r.reason)).or_default() += 1;
            }
            _ => wrong.push(format!("{} ({:?}): expected {:?}, got {:?}", c.name, c.dialect, c.refused, got)),
        }
        const N: u32 = 2000;
        let t = Instant::now();
        for _ in 0..N {
            std::hint::black_box(parse(std::hint::black_box(c.text), c.dialect)).ok();
        }
        times_us.push(t.elapsed().as_secs_f64() * 1e6 / f64::from(N));
    }

    // The runtime's PartiQL parser over the same corpus.
    let mut runtime_takes_refused = Vec::new();
    let mut runtime_misses_accepted = Vec::new();
    let mut runtime_both = 0;
    for c in &cases {
        let runtime_ok = cobolt_runtime::partiql::parser::parse_statement(c.text).is_ok();
        match (runtime_ok, c.refused) {
            (true, Some(r)) => runtime_takes_refused.push(format!("{} [{r:?}]", c.name)),
            (false, None) => runtime_misses_accepted.push(c.name.to_string()),
            _ => runtime_both += 1,
        }
    }

    let refused: usize = by_reason.values().sum();
    times_us.sort_by(f64::total_cmp);
    let mean = times_us.iter().sum::<f64>() / times_us.len() as f64;
    println!();
    println!("=== Spike B result: the §7.4 query grammar (cobolt-insight::sql) ===");
    println!("statements: {} ({} SQL, {} PartiQL)", cases.len(), cases.iter().filter(|c| c.dialect == S).count(), cases.iter().filter(|c| c.dialect == P).count());
    println!("parsed:     {parsed}");
    println!("refused:    {refused}, by reason:");
    for (reason, n) in &by_reason {
        println!("    {reason:<13} {n}");
    }
    println!(
        "time per statement ({} build): mean {:.1} µs, median {:.1} µs, max {:.1} µs",
        if cfg!(debug_assertions) { "debug" } else { "release" },
        mean,
        times_us[times_us.len() / 2],
        times_us[times_us.len() - 1]
    );
    println!("the runtime's PartiQL parser (cobolt-runtime/src/partiql) over the same {} statements:", cases.len());
    println!("    agrees with the grammar: {runtime_both}");
    println!("    accepts what the grammar must refuse: {}", runtime_takes_refused.len());
    for n in &runtime_takes_refused {
        println!("        {n}");
    }
    println!("    refuses what the grammar must accept: {}", runtime_misses_accepted.len());
    for n in &runtime_misses_accepted {
        println!("        {n}");
    }
    println!("=== end ===");

    assert!(wrong.is_empty(), "outcomes that differ from the corpus:\n{}", wrong.join("\n"));
}

#[test]
fn sql_the_spec_query_reads_as_eleven_columns_and_three_joins_on_keys() {
    let q = parse(SPEC_QUERY, Dialect::Sql).unwrap();
    let Columns::Items(items) = &q.columns else { panic!("columns: {:?}", q.columns) };
    assert_eq!(items.len(), 11);
    assert_eq!(q.from.table, "ledger");
    assert_eq!(q.from.alias.as_deref(), Some("l"));
    let joined: Vec<(&str, usize)> = q.joins.iter().map(|j| (j.table.table.as_str(), j.on.len())).collect();
    assert_eq!(joined, [("customers", 1), ("targets", 2), ("tickets", 2)]);
    assert!(q.joins.iter().all(|j| j.kind == JoinKind::Inner));
    assert!(q.filter.is_empty());
    assert_eq!(parse(SPEC_QUERY, Dialect::Partiql).unwrap(), q, "both dialects read the spec query the same way");
}

#[test]
fn sql_a_refusal_says_where_and_what_to_do() {
    let r = parse("SELECT c.segment\nFROM customers c\nGROUP BY c.segment", Dialect::Sql).unwrap_err();
    assert_eq!((r.reason, r.line, r.column), (Reason::GroupBy, 3, 1));
    assert_eq!(r.message, "Leave GROUP BY out. The visual groups, sorts and limits the rows itself.");
    let r = parse("SELECT l.month FROM ledger l WHERE l.month = 'Mar' OR l.month = 'Apr'", Dialect::Sql).unwrap_err();
    assert!(r.message.contains("IN ('North', 'East')"), "{}", r.message);
}

#[test]
fn sql_a_value_with_sql_in_it_stays_one_value() {
    let q = parse("SELECT c.region FROM customers c WHERE c.region = 'x'' OR ''1''=''1'", Dialect::Sql).unwrap();
    assert_eq!(q.filter.len(), 1);
    let Predicate::Eq(_, v) = &q.filter[0] else { panic!() };
    assert_eq!(format!("{v:?}"), "Text(\"x' OR '1'='1\")");
}
