// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T9: the §7.4 grammar complete. The stored query and the statement the page sends
//! print to one canonical text that parses back to the same value. Every construct a query
//! leaves out is refused with its own reason, place and advice, and the statement the page
//! sends is refused as A14 says: not a single SELECT, a write, a function that is not one of
//! the model's aggregates, or a subquery.
//!
//! ```text
//! cargo test -p cobolt-insight sql
//! ```

use cobolt_insight::sql::{parse, parse_sent, quote_name, Aggregate, Dialect, Reason, SentItem};

use Dialect::{Partiql as P, Sql as S};

/// Spec §7.4, the query `q-sales-all-sources`. It is already canonical.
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

const SPEC_SENT_CANONICAL: &str = "SELECT c.segment, SUM(l.revenue) AS revenue\nFROM ledger AS l\nJOIN customers AS c ON c.cust_id = l.cust_id\nWHERE l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY c.segment\nORDER BY revenue DESC";

#[test]
fn sql_the_spec_query_is_its_own_canonical_text() {
    for d in [S, P] {
        assert_eq!(parse(SPEC_QUERY, d).unwrap().to_string(), SPEC_QUERY, "{d:?}");
    }
}

#[test]
fn sql_the_donut_statement_is_the_first_sent_statement() {
    let sent = parse_sent(SPEC_SENT, S).unwrap();
    assert_eq!(sent.items.len(), 2);
    let SentItem::Aggregate { agg, arg, name } = &sent.items[1] else { panic!("{:?}", sent.items[1]) };
    assert_eq!((*agg, arg.as_ref().map(|c| c.to_string()), name.as_str()), (Aggregate::Sum, Some("l.revenue".into()), "revenue"));
    assert_eq!(sent.group_by.len(), 1);
    assert!(sent.order_by[0].descending);
    assert_eq!(sent.limit, None);
    assert_eq!(sent.to_string(), SPEC_SENT_CANONICAL);
    assert_eq!(parse_sent(SPEC_SENT_CANONICAL, S).unwrap(), sent, "the canonical text reads back the same");
    assert_eq!(parse_sent(SPEC_SENT, P).unwrap(), sent, "and in PartiQL");
    // A stored query still refuses it: aggregates are the model's, not the query's.
    assert_eq!(parse(SPEC_SENT, S).unwrap_err().reason, Reason::Function);
}

#[test]
fn sql_every_accepted_statement_prints_to_a_fixed_point() {
    let queries = [
        (S, "select * from ledger", "SELECT *\nFROM ledger"),
        (S, "SELECT l.*, c.region area FROM ledger l LEFT OUTER JOIN customers c ON c.cust_id = l.cust_id WHERE c.region IN ('North','East') AND l.month = 'Mar';",
            "SELECT l.*, c.region AS area\nFROM ledger AS l\nLEFT JOIN customers AS c ON c.cust_id = l.cust_id\nWHERE c.region IN ('North', 'East') AND l.month = 'Mar'"),
        (S, "SELECT `l`.\"month\" FROM \"ledger\" AS \"l\" /* c */ INNER JOIN x y ON y.k = l.k WHERE l.channel = 'Web'",
            "SELECT l.month\nFROM ledger AS l\nJOIN x AS y ON y.k = l.k\nWHERE l.channel = 'Web'"),
        (S, "SELECT c.name, c.orders FROM customers c WHERE c.name = 'O''Brien' AND c.orders = -12.5",
            "SELECT c.name, c.orders\nFROM customers AS c\nWHERE c.name = 'O''Brien' AND c.orders = -12.5"),
        (S, "SELECT \"order\", \"my col\", \"say \"\"hi\"\"\" AS \"Ünïcode name\" FROM \"select\"",
            "SELECT \"order\", \"my col\", \"say \"\"hi\"\"\" AS \"Ünïcode name\"\nFROM \"select\""),
        (P, "SELECT k.month, k.csat FROM \"tickets\" AS k WHERE k.month IN ['Mar', 'Apr', 'Feb']",
            "SELECT k.month, k.csat\nFROM tickets AS k\nWHERE k.month IN ('Mar', 'Apr', 'Feb')"),
    ];
    for (d, text, canonical) in queries {
        let q = parse(text, d).unwrap_or_else(|r| panic!("{text}: {r}"));
        assert_eq!(q.to_string(), canonical, "{text}");
        for d2 in [S, P] {
            assert_eq!(parse(canonical, d2).unwrap(), q, "{canonical} in {d2:?}");
        }
    }
    let sent = [
        "SELECT l.month AS m, COUNT(*) AS n, AVG(\"l\".cost) AS cost, MIN(l.orders) low, MAX(l.orders) AS high FROM ledger l GROUP BY l.month ORDER BY l.month ASC, n DESC LIMIT 12",
        "select c.region, sum(l.revenue) as revenue from ledger l left join customers c on c.cust_id = l.cust_id where c.region = 'North' group by c.region",
        "SELECT l.revenue AS revenue FROM ledger l LIMIT 50000",
    ];
    for text in sent {
        let s = parse_sent(text, S).unwrap_or_else(|r| panic!("{text}: {r}"));
        let canonical = s.to_string();
        assert_eq!(parse_sent(&canonical, S).unwrap(), s, "{canonical}");
        assert_eq!(parse_sent(&canonical, S).unwrap().to_string(), canonical);
    }
    assert_eq!(
        parse_sent(sent[0], S).unwrap().to_string(),
        "SELECT l.month AS m, COUNT(*) AS n, AVG(l.cost) AS cost, MIN(l.orders) AS low, MAX(l.orders) AS high\nFROM ledger AS l\nGROUP BY l.month\nORDER BY l.month, n DESC\nLIMIT 12"
    );
}

#[test]
fn sql_a_name_is_quoted_only_when_it_needs_it() {
    assert_eq!(quote_name("revenue"), "revenue");
    assert_eq!(quote_name("Região_2$"), "Região_2$");
    for (name, quoted) in [("order", "\"order\""), ("Group", "\"Group\""), ("desc", "\"desc\""), ("2nd", "\"2nd\""), ("a b", "\"a b\""), ("a\"b", "\"a\"\"b\"")] {
        assert_eq!(quote_name(name), quoted);
    }
}

/// One refusal: the reason, the 1-based line and column, and words the message must hold.
fn refused(text: &str, sent: bool, reason: Reason, line: u32, column: u32, says: &str) {
    let r = if sent { parse_sent(text, S).unwrap_err() } else { parse(text, S).unwrap_err() };
    assert_eq!((r.reason, r.line, r.column), (reason, line, column), "{text}: {r}");
    assert!(r.message.contains(says), "{text}: {:?} should say {says:?}", r.message);
    assert!(r.to_string().starts_with(&format!("line {line}, column {column}: ")));
}

macro_rules! refusals {
    ($($test:ident: $text:expr, $sent:expr => $reason:ident at $line:expr, $col:expr, $says:expr;)*) => {
        $(#[test] fn $test() { refused($text, $sent, Reason::$reason, $line, $col, $says); })*
    };
}

const Q: bool = false;
const SENT: bool = true;

refusals! {
    // A query: everything §7.4 leaves out.
    sql_query_refuses_two_statements: "SELECT * FROM ledger;\nSELECT * FROM customers", Q => MoreThanOne at 2, 1, "one statement";
    sql_query_refuses_a_function: "SELECT SUM(l.revenue) FROM ledger l", Q => Function at 1, 8, "plain columns";
    sql_query_refuses_a_subquery: "SELECT l.month FROM ledger l\nWHERE l.cust_id IN (SELECT cust_id FROM customers)", Q => Subquery at 2, 21, "Join the table";
    sql_query_refuses_or: "SELECT l.month FROM ledger l WHERE l.month = 'Mar' OR l.month = 'Apr'", Q => Or at 1, 52, "IN ('North', 'East')";
    sql_query_refuses_group_by: "SELECT c.segment\nFROM customers c\nGROUP BY c.segment", Q => GroupBy at 3, 1, "Leave GROUP BY out";
    sql_query_refuses_order_by: "SELECT l.month FROM ledger l ORDER BY l.month", Q => OrderBy at 1, 30, "Leave ORDER BY out";
    sql_query_refuses_limit: "SELECT l.month FROM ledger l\n  LIMIT 10", Q => Limit at 2, 3, "Leave LIMIT out";
    sql_query_refuses_distinct: "SELECT DISTINCT l.month FROM ledger l", Q => Distinct at 1, 8, "Leave DISTINCT out";
    sql_query_refuses_a_write: "INSERT INTO ledger VALUES ('Mar')", Q => NotSelect at 1, 1, "INSERT is refused";
    sql_query_refuses_an_expression_pointing_at_the_model: "SELECT l.qty * l.unit_price FROM ledger l", Q => Expression at 1, 14, "measure of the semantic model";

    // The statement the page sends (A14).
    sql_sent_refuses_two_statements: "SELECT l.month FROM ledger l; DELETE FROM ledger", SENT => MoreThanOne at 1, 31, "one statement";
    sql_sent_refuses_a_write: "UPDATE ledger SET revenue = 0", SENT => NotSelect at 1, 1, "UPDATE is refused";
    sql_sent_refuses_a_function_that_is_not_an_aggregate: "SELECT UPPER(c.region) AS r FROM customers c", SENT => Function at 1, 8, "SUM, AVG, MIN, MAX or COUNT";
    sql_sent_refuses_a_call_inside_an_aggregate: "SELECT SUM(ABS(l.revenue)) AS r FROM ledger l", SENT => Function at 1, 12, "takes a column";
    sql_sent_refuses_arithmetic_inside_an_aggregate: "SELECT SUM(l.revenue - l.cost) AS r FROM ledger l", SENT => Expression at 1, 22, "measure of the semantic model";
    sql_sent_refuses_a_subquery: "SELECT l.month FROM ledger l WHERE l.cust_id IN (SELECT c.cust_id FROM customers c)", SENT => Subquery at 1, 50, "Join the table";
    sql_sent_refuses_count_distinct: "SELECT COUNT(DISTINCT l.cust_id) AS n FROM ledger l", SENT => Distinct at 1, 14, "COUNT(DISTINCT";
    sql_sent_refuses_an_unnamed_measure: "SELECT SUM(l.revenue) FROM ledger l", SENT => Syntax at 1, 8, "SUM(revenue) AS revenue";
    sql_sent_refuses_sum_of_star: "SELECT SUM(*) AS n FROM ledger", SENT => Syntax at 1, 12, "Name the column";
    sql_sent_refuses_having: "SELECT l.month, SUM(l.revenue) AS r FROM ledger l GROUP BY l.month HAVING l.month = 'Mar'", SENT => Having at 1, 68, "WHERE";
    sql_sent_refuses_clauses_out_of_order: "SELECT l.month FROM ledger l ORDER BY l.month GROUP BY l.month", SENT => Syntax at 1, 47, "in that order";
    sql_sent_refuses_a_position: "SELECT l.month FROM ledger l ORDER BY 1", SENT => Syntax at 1, 39, "not a position";
    sql_sent_refuses_limit_zero: "SELECT l.month FROM ledger l LIMIT 0", SENT => Syntax at 1, 36, "1 or more";
    sql_sent_refuses_offset: "SELECT l.month FROM ledger l LIMIT 10 OFFSET 20", SENT => Limit at 1, 39, "Leave OFFSET out";
    sql_sent_refuses_star: "SELECT * FROM ledger", SENT => Syntax at 1, 8, "names its columns";
    sql_sent_refuses_or: "SELECT l.month FROM ledger l WHERE l.month = 'Mar' OR l.month = 'Apr'", SENT => Or at 1, 52, "IN (";
}
