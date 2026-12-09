// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T10: the PartiQL dialect of the §7.4 grammar. The spec has no PartiQL statement of
//! its own (T2 finding), so the cases are T2's: the SQL statements in PartiQL's spelling, and
//! PartiQL's own constructs, each refused with a message that says what to write.
//!
//! ```text
//! cargo test -p cobolt-insight partiql
//! ```

use cobolt_insight::sql::{parse, parse_sent, switch, Dialect, Reason};

use Dialect::{Partiql as P, Sql as S};

const SPEC_QUERY: &str = "SELECT l.month, l.quarter, l.channel, l.revenue, l.cost, l.margin, l.orders, c.region, c.segment, t.target, k.csat\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id\nJOIN targets AS t ON t.region = c.region AND t.month = l.month\nJOIN tickets AS k ON k.cust_id = l.cust_id AND k.month = l.month";

/// T2's PartiQL statements the grammar accepts.
const ACCEPTED: [&str; 5] = [
    SPEC_QUERY,
    "SELECT k.month, k.csat FROM \"tickets\" AS k WHERE k.month IN ['Mar', 'Apr']",
    "SELECT * FROM tickets k WHERE k.channel = 'Web'",
    "SELECT k.csat, l.revenue FROM \"tickets\" k INNER JOIN \"ledger\" l ON l.cust_id = k.cust_id AND l.month = k.month",
    "SELECT \"k\".\"month\", k.csat FROM tickets k WHERE k.month IN ('Mar') -- PartiQL takes ( ) too",
];

#[test]
fn partiql_t2_statements_parse_and_switch_to_sql_and_back() {
    for text in ACCEPTED {
        let q = parse(text, P).unwrap_or_else(|r| panic!("{text}: {r}"));
        let sql = switch(text, P, S).unwrap();
        assert_eq!(parse(&sql, S).unwrap(), q, "{sql}");
        assert_eq!(switch(&sql, S, P).unwrap(), sql, "switching back changes nothing");
        assert!(!sql.contains('['), "the shared spelling of IN is ( ): {sql}");
    }
    // SQL's own spelling becomes the shared one.
    assert_eq!(switch("SELECT `t`.region FROM targets `t`", S, P).unwrap(), "SELECT t.region\nFROM targets AS t");
    // A SQL-only spelling is refused in PartiQL before the switch, naming it.
    let r = parse("SELECT `t`.region FROM targets t", P).unwrap_err();
    assert_eq!((r.reason, r.column), (Reason::BagLiteral, 8));
}

#[test]
fn partiql_the_sent_statement_reads_in_partiql() {
    let text = "SELECT \"c\".segment, SUM(l.revenue) AS revenue FROM ledger l JOIN customers c ON c.cust_id = l.cust_id WHERE l.month IN ['Mar', 'Apr'] GROUP BY c.segment ORDER BY revenue DESC LIMIT 20";
    let sent = parse_sent(text, P).unwrap();
    assert_eq!(parse_sent(&sent.to_string(), S).unwrap(), sent);
}

#[test]
fn partiql_content_types_name_the_language() {
    assert_eq!(P.content_type(), "application/partiql");
    assert_eq!(S.content_type(), "application/sql");
    assert_eq!(Dialect::from_content_type("Application/PartiQL; charset=utf-8"), Some(P));
    assert_eq!(Dialect::from_content_type("application/sql"), Some(S));
    assert_eq!(Dialect::from_content_type("application/json"), None);
    assert_eq!((S.name(), P.name()), ("SQL", "PartiQL"));
}

/// PartiQL's own constructs, refused with their reason, column and advice.
#[test]
fn partiql_own_constructs_are_refused_with_what_to_write() {
    let cases: [(&str, Reason, u32, &str); 12] = [
        ("SELECT k.attrs.score FROM tickets k", Reason::PathStep, 15, "alias.column"),
        ("SELECT k['csat'] FROM tickets k", Reason::PathStep, 9, "Path steps are refused"),
        ("SELECT k.month FROM tickets k WHERE k.tags[0] = 'x'", Reason::PathStep, 43, "Path steps are refused"),
        ("SELECT x.month FROM db.tickets x", Reason::PathStep, 23, "logical table only"),
        ("SELECT * FROM << {'a': 1} >>", Reason::BagLiteral, 15, "Bag literals"),
        ("SELECT k.month FROM tickets k WHERE k.month IN << 'Mar' >>", Reason::BagLiteral, 48, "IN ('a', 'b')"),
        ("SELECT k.month FROM tickets k WHERE k.meta = {'a': 1}", Reason::BagLiteral, 46, "Struct literals"),
        ("SELECT k.month FROM tickets k WHERE k.month = `\"Mar\"`", Reason::BagLiteral, 47, "Ion literals"),
        ("SELECT VALUE k.month FROM tickets k", Reason::Expression, 8, "List the columns"),
        ("SELECT @k.month FROM tickets k", Reason::PathStep, 8, "@ is refused"),
        ("SELECT k.month FROM tickets AS k AT i", Reason::Syntax, 34, "AT is refused"),
        ("SELECT i.name FROM tickets k, k.items i", Reason::Join, 29, "Unnesting"),
    ];
    for (text, reason, column, says) in cases {
        let r = parse(text, P).unwrap_err();
        assert_eq!((r.reason, r.line, r.column), (reason, 1, column), "{text}: {r}");
        assert!(r.message.contains(says), "{text}: {:?} should say {says:?}", r.message);
    }
    let r = parse("SELECT k.month FROM tickets k LET x = k.month", P).unwrap_err();
    assert!(r.message.starts_with("LET is refused"), "{r}");
    for write in ["INSERT INTO \"tickets\" VALUE {'month': 'Mar'}", "UPDATE tickets SET csat = 1", "DELETE FROM tickets", "PIVOT k.v AT k.n FROM tickets k"] {
        assert_eq!(parse(write, P).unwrap_err().reason, Reason::NotSelect, "{write}");
    }
}
