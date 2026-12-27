// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spec 117 T12: the statement a visual sends (§7.4), cross-filtering and slicers (§7.5, A17),
//! and what INSIGHT-SERVICE runs: the check against the frozen query (A14) and the row and
//! column policies (§10). Values are literals on the tree, never text (plan D11).
//!
//! ```text
//! cargo test -p cobolt-insight cross -- --nocapture
//! ```

use cobolt_insight::cross::{plan, CrossFilter, Filters, Selection, Slicer};
use cobolt_insight::fields::{query_fields, Catalog, QueryField};
use cobolt_insight::model::{ColumnAction, DataSource, Insight, SemanticModel};
use cobolt_insight::service::{check, run, Identity, Outcome};
use cobolt_insight::sql::{parse, parse_sent, Literal, Predicate, Sent};

const SAMPLE: &str = include_str!("fixtures/sales-performance-2026.cins");

struct World {
    sources: Vec<DataSource>,
    model: SemanticModel,
    insight: Insight,
}

fn world() -> World {
    let sources = [
        include_str!("fixtures/LEDGER-PG.cdsrc"),
        include_str!("fixtures/CUSTMAST.cdsrc"),
        include_str!("fixtures/TARGETS.cdsrc"),
        include_str!("fixtures/TICKETS.cdsrc"),
    ]
    .into_iter()
    .map(|t| DataSource::from_toml(t).unwrap())
    .collect();
    World {
        sources,
        model: SemanticModel::from_toml(include_str!("fixtures/sales.csem")).unwrap(),
        insight: Insight::from_json(SAMPLE).unwrap(),
    }
}

fn text(v: &str) -> Literal {
    Literal::Text(v.into())
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

fn north_east() -> Identity {
    Identity { claims: [("regions".to_string(), vec!["North".to_string(), "East".to_string()])].into(), groups: vec![] }
}

/// A17: brushing Mar–Jun on the line filters every other visual on its query to those months,
/// leaves the others alone with their reason, and the run statement keeps the region policy.
#[test]
fn cross_brushing_mar_jun_reaches_the_same_query_only() {
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let ins = &w.insight;
    let fields_of = |id: &str| query_fields(ins.queries.iter().find(|q| q.id == id).unwrap(), &cat).unwrap();
    let parsed_of = |id: &str| {
        let q = ins.queries.iter().find(|q| q.id == id).unwrap();
        parse(&q.text, q.lang.into()).unwrap()
    };

    let line = &ins.pages[0].visuals[4];
    let ledger_fields = fields_of(&line.query);
    let month: &QueryField = ledger_fields.iter().find(|f| f.name == "month").unwrap();
    let axis: Vec<Literal> = MONTHS.iter().map(|m| text(m)).collect();
    let brush = Selection::brush(month, &axis, &text("Jun"), &text("Mar")).unwrap();
    assert_eq!(brush.chip(), "Month = Mar–Jun");
    let cross = [CrossFilter { visual: line.id.clone(), title: line.title.clone(), query: line.query.clone(), selection: brush }];
    let filters = Filters { cross: &cross, ..Filters::default() };

    let mut updated = 0;
    let mut untouched = 0;
    for v in &ins.pages[0].visuals {
        let planned = plan(v, &parsed_of(&v.query), &fields_of(&v.query), &filters).unwrap();
        let sql = planned.sent.to_string();
        let filtered = sql.contains("month IN ('Mar', 'Apr', 'May', 'Jun')");
        if v.id == line.id {
            assert!(!filtered && planned.notes.is_empty(), "the brushed line keeps all its data:\n{sql}");
        } else if v.query == line.query {
            assert!(filtered, "{} is on the same query:\n{sql}", v.id);
            updated += 1;
        } else {
            assert!(!filtered, "{} is on another query", v.id);
            assert_eq!(planned.notes, ["Not cross-filtered by Month = Mar–Jun: “Revenue by month” uses another query"]);
            untouched += 1;
        }
        // Every statement a page sends reads back as the same tree.
        assert_eq!(parse_sent(&sql, cobolt_insight::sql::Dialect::Sql).unwrap(), planned.sent, "{sql}");
    }
    // Five visuals beside the line are on another query: the four KPIs and the heatmap.
    assert_eq!((updated, untouched), (4, 5));

    // The donut's statement, as the page sends it, and as INSIGHT-SERVICE runs it for North and East.
    let donut = &ins.pages[0].visuals[5];
    let sent = plan(donut, &parsed_of(&donut.query), &fields_of(&donut.query), &filters).unwrap().sent;
    assert_eq!(
        sent.to_string(),
        "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nWHERE l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY l.channel\nORDER BY revenue DESC"
    );
    let Outcome::Run { statement, notes, restricted } = run(&sent, &parsed_of(&donut.query), &cat, &[], &north_east(), 50_000).unwrap() else {
        panic!("North and East see rows")
    };
    assert_eq!(
        statement.to_string(),
        "SELECT l.channel, SUM(l.revenue) AS revenue\nFROM ledger AS l\nJOIN customers ON customers.cust_id = l.cust_id\nWHERE customers.region IN ('North', 'East') AND l.month IN ('Mar', 'Apr', 'May', 'Jun')\nGROUP BY l.channel\nORDER BY revenue DESC\nLIMIT 50000",
        "the policy's table is joined on the model's keys, and the policy comes first"
    );
    assert_eq!(notes, ["added: row-level security (customers.region from claim regions)", "added: LIMIT 50000 (max_rows_per_query)"]);
    assert!(restricted.is_empty());

    // The column chart reads customers already: the policy uses its alias, no join is added.
    let col = &ins.pages[1].visuals[0];
    let sent = plan(col, &parsed_of(&col.query), &fields_of(&col.query), &Filters::default()).unwrap().sent;
    let Outcome::Run { statement, .. } = run(&sent, &parsed_of(&col.query), &cat, &[], &north_east(), 0).unwrap() else { panic!() };
    assert_eq!(statement.joins.len(), 3);
    assert!(statement.to_string().contains("WHERE c.region IN ('North', 'East')"), "{statement}");
    println!("A17: {updated} visuals on the brushed query re-query with month IN (Mar..Jun), {untouched} on another query keep their data with a reason; the run statement adds the region policy (joining customers when needed)");
}

#[test]
fn cross_slicers_where_and_points_become_predicates_on_the_tree() {
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let ins = &w.insight;
    let q = &ins.queries[0];
    let (parsed, fields) = (parse(&q.text, q.lang.into()).unwrap(), query_fields(q, &cat).unwrap());
    let kpi = &ins.pages[0].visuals[0];

    // A value that is SQL stays one escaped literal.
    let slicers = [Slicer { field: "channel".into(), label: "Channel".into(), values: vec![text("x' OR '1'='1")], ..Default::default() }];
    let planned = plan(kpi, &parsed, &fields, &Filters { slicers: &slicers, ..Filters::default() }).unwrap();
    let sql = planned.sent.to_string();
    assert!(sql.contains("WHERE l.channel = 'x'' OR ''1''=''1'"), "{sql}");
    let back = parse_sent(&sql, cobolt_insight::sql::Dialect::Sql).unwrap();
    assert_eq!(back.filter, [Predicate::Eq(cobolt_insight::sql::ColumnRef { qualifier: Some("l".into()), name: "channel".into() }, text("x' OR '1'='1"))]);

    // A KPI has no dimension: one row, no GROUP BY.
    assert!(!sql.contains("GROUP BY"), "{sql}");
    assert!(sql.starts_with("SELECT SUM(l.revenue) AS revenue, SUM(t.target) AS target\n"), "{sql}");

    // Points: each value once, as IN; a slicer on a field the query lacks is named, not applied.
    let channel = fields.iter().find(|f| f.name == "channel").unwrap();
    let pts = Selection::points(channel, vec![text("Web"), text("Store"), text("Web")]);
    assert_eq!(pts.chip(), "Channel = Web, Store");
    let line = &ins.pages[0].visuals[4];
    let ledger_q = &ins.queries[1];
    let ledger_fields = query_fields(ledger_q, &cat).unwrap();
    let cross = [CrossFilter { visual: "v-other".into(), title: "Other".into(), query: line.query.clone(), selection: pts }];
    let slicers = [Slicer { field: "region".into(), label: "Region".into(), values: vec![text("North")], ..Default::default() }];
    let page: std::collections::BTreeMap<String, String> = [("quarter".to_string(), "Q2".to_string())].into();
    let planned = plan(line, &parse(&ledger_q.text, ledger_q.lang.into()).unwrap(), &ledger_fields, &Filters { page: Some(&page), slicers: &slicers, cross: &cross }).unwrap();
    assert_eq!(planned.notes, ["Not filtered by Region: no table in this query has it"]);
    assert_eq!(
        planned.sent.to_string(),
        "SELECT l.month, SUM(l.revenue) AS revenue\nFROM ledger AS l\nWHERE l.quarter = 'Q2' AND l.channel IN ('Web', 'Store')\nGROUP BY l.month"
    );

    // A visual that cannot send yet says why.
    let mut empty = kpi.clone();
    empty.measure = None;
    assert_eq!(plan(&empty, &parsed, &fields, &Filters::default()).unwrap_err().message, "Needs a measure. Add one in Field wells, or choose another query.");
}

#[test]
fn cross_policies_fail_closed_and_mask_what_a_group_may_not_see() {
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let ins = &w.insight;
    let q = &ins.queries[1];
    let frozen = parse(&q.text, q.lang.into()).unwrap();
    let table = &ins.pages[0].visuals[9]; // channel; revenue, margin, orders
    let sent = plan(table, &frozen, &query_fields(q, &cat).unwrap(), &Filters::default()).unwrap().sent;

    // Leadership's "*" sees every row: no policy predicate, no join.
    let all = Identity { claims: [("regions".to_string(), vec!["*".to_string()])].into(), groups: vec![] };
    let Outcome::Run { statement, .. } = run(&sent, &frozen, &cat, &[], &all, 0).unwrap() else { panic!() };
    assert_eq!(*statement, sent);

    // Without the claim: no rows, and nothing runs.
    let nobody = Identity::default();
    assert_eq!(
        run(&sent, &frozen, &cat, &[], &nobody, 0).unwrap(),
        Outcome::NoRows { reason: "The identity has no regions claim, so the row policy on customers.region leaves no rows.".into() }
    );

    // analysts-ne may not see cost and margin: margin is sent as NULL, flagged as hidden.
    let mut analyst = north_east();
    analyst.groups = vec!["analysts-ne".into()];
    let Outcome::Run { statement, notes, restricted } = run(&sent, &frozen, &cat, &[], &analyst, 0).unwrap() else { panic!() };
    let sql = statement.to_string();
    assert!(sql.starts_with("SELECT l.channel, SUM(l.revenue) AS revenue, NULL AS margin, SUM(l.orders) AS orders\n"), "{sql}");
    assert_eq!(restricted, [("margin".to_string(), ColumnAction::Hide)]);
    assert_eq!(notes.last().map(String::as_str), Some("added: column-level security (margin)"));

    // Nor may the page filter on what the group may not see.
    let mut filtering: Sent = sent.clone();
    filtering.filter.push(Predicate::Eq(cobolt_insight::sql::ColumnRef { qualifier: Some("l".into()), name: "cost".into() }, Literal::Number("0".into())));
    assert_eq!(run(&filtering, &frozen, &cat, &[], &analyst, 0).unwrap_err().message, "cost is restricted for this identity, so the statement cannot filter on it.");

    // A policy on a table the model cannot reach refuses the statement.
    let mut unreachable = w.model.clone();
    unreachable.joins.clear();
    let cat2 = Catalog::new(&w.sources, Some(&unreachable)).unwrap();
    assert_eq!(
        run(&sent, &frozen, &cat2, &[], &north_east(), 0).unwrap_err().message,
        "The row policy on customers cannot be applied: the model joins none of this statement's tables to it."
    );
}

/// A14 at the service: a statement outside the version's query is refused (status 90).
#[test]
fn cross_the_service_refuses_what_leaves_the_query() {
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let frozen = parse("SELECT l.month, l.channel, l.revenue FROM ledger AS l WHERE l.channel = 'Web'", cobolt_insight::sql::Dialect::Sql).unwrap();
    let ok = "SELECT l.month, SUM(l.revenue) AS revenue FROM ledger AS l WHERE l.channel = 'Web' AND l.month IN ('Mar') GROUP BY l.month ORDER BY revenue DESC LIMIT 10";
    let sent = |t: &str| parse_sent(t, cobolt_insight::sql::Dialect::Sql).unwrap();
    let checked = check(&sent(ok), &frozen, &cat, &[]).unwrap();
    assert_eq!((checked.items.clone(), checked.extra.clone()), (vec!["month".to_string(), "revenue".to_string()], vec![(1, "month".to_string())]));

    let cases = [
        ("SELECT l.month FROM ledger AS x WHERE x.channel = 'Web'", "The statement reads ledger AS x; its query reads ledger AS l. Send the query's FROM as it is."),
        ("SELECT l.month FROM ledger AS l JOIN tickets AS k ON k.cust_id = l.cust_id WHERE l.channel = 'Web'", "The statement's joins are not its query's. Send the query's JOIN clauses as they are."),
        ("SELECT l.month FROM ledger AS l", "The statement leaves out the query's fixed filter l.channel = 'Web'."),
        ("SELECT l.cost FROM ledger AS l WHERE l.channel = 'Web'", "l.cost is not a field of the version's query."),
        ("SELECT l.cust_id FROM ledger AS l WHERE l.channel = 'Web'", "l.cust_id is not a field of the version's query."),
        ("SELECT AVG(l.revenue) AS revenue FROM ledger AS l WHERE l.channel = 'Web'", "AVG(l.revenue) is not how the model adds up revenue: it uses SUM."),
        ("SELECT COUNT(l.month) AS n FROM ledger AS l WHERE l.channel = 'Web'", "month is a dimension; the model adds up measures only."),
        ("SELECT COUNT(*) AS n FROM ledger AS l WHERE l.channel = 'Web'", "COUNT(*) is not a measure of the model. Send a measure of the query."),
        ("SELECT l.month, SUM(l.revenue) AS revenue FROM ledger AS l WHERE l.channel = 'Web'", "month is listed beside a measure: add it to GROUP BY."),
        ("SELECT l.month FROM ledger AS l WHERE l.channel = 'Web' AND l.cost = 0", "l.cost is not a field of the version's query."),
        ("SELECT l.month FROM ledger AS l WHERE l.channel = 'Web' ORDER BY l.orders", "l.orders is not a field of the version's query."),
    ];
    for (text, why) in cases {
        assert_eq!(check(&sent(text), &frozen, &cat, &[]).unwrap_err().message, why, "{text}");
    }
    println!("A14 at the service: 1 statement inside the query accepted, {} outside it refused with their reason", cases.len());
}

/// T53: a visual's measure slot may add its field up another way than the model's. The plan sends
/// that aggregate, the service accepts it because the visual names it, and refuses it otherwise.
#[test]
fn cross_a_visuals_chosen_aggregation_is_sent_and_accepted_for_that_visual_only() {
    use cobolt_insight::fields::{set_aggregation, tidy_aggregations, Slot};
    use cobolt_insight::model::semantic::Aggregation;
    use cobolt_insight::service::chosen;
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let ins = &w.insight;
    let mut donut = ins.pages[0].visuals[5].clone();
    let q = ins.queries.iter().find(|q| q.id == donut.query).unwrap();
    let frozen = q.parsed().unwrap();
    let fields = query_fields(q, &cat).unwrap();

    // The model's own aggregation is not stored; another one is, and only for a slot holding a measure.
    set_aggregation(&mut donut, Slot::Measure, Aggregation::Sum, &fields);
    assert!(donut.agg.is_empty(), "SUM is revenue's own: nothing to keep");
    set_aggregation(&mut donut, Slot::Measure, Aggregation::Avg, &fields);
    assert_eq!(Slot::Measure.aggregation(&donut, &fields), Some(Aggregation::Avg));
    assert_eq!(serde_json::to_value(&donut).unwrap()["agg"], serde_json::json!({"measure": "avg"}));

    let sent = plan(&donut, &frozen, &fields, &Filters::default()).unwrap().sent;
    assert!(sent.to_string().starts_with("SELECT l.channel, AVG(l.revenue) AS revenue"), "{sent}");
    assert!(matches!(run(&sent, &frozen, &cat, &chosen(&donut), &north_east(), 0).unwrap(), Outcome::Run { .. }));
    assert_eq!(
        run(&sent, &frozen, &cat, &[], &north_east(), 0).unwrap_err().message,
        "AVG(l.revenue) is not how the model adds up revenue: it uses SUM.",
        "another visual, or one that did not choose AVG, cannot send it"
    );

    // Emptying the slot drops the choice.
    donut.measure = None;
    tidy_aggregations(&mut donut, &fields);
    assert!(donut.agg.is_empty());
}

/// T54: a dimension in a value slot is counted, and only counted. The plan sends COUNT, the
/// service runs it for the visual that counts it, and refuses it for any other.
#[test]
fn cross_a_dimension_in_a_value_slot_is_counted_for_that_visual_only() {
    use cobolt_insight::fields::{set_aggregation, Slot};
    use cobolt_insight::model::semantic::Aggregation;
    use cobolt_insight::service::chosen;
    use cobolt_insight::validate::validate;
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let mut ins = w.insight.clone();
    let donut = ins.pages[0].visuals[5].clone();
    let q = ins.queries.iter().find(|q| q.id == donut.query).unwrap().clone();
    let frozen = q.parsed().unwrap();
    let fields = query_fields(&q, &cat).unwrap();

    // Not counted, a dimension cannot be added up.
    let mut counted = donut.clone();
    counted.measure = Some("month".into());
    assert!(plan(&counted, &frozen, &fields, &Filters::default()).unwrap_err().message.contains("is a dimension"));
    // Counted, the slot holds it; only *count* is kept for a dimension.
    set_aggregation(&mut counted, Slot::Measure, Aggregation::Avg, &fields);
    assert!(counted.agg.is_empty(), "a dimension is not averaged");
    set_aggregation(&mut counted, Slot::Measure, Aggregation::Count, &fields);
    assert_eq!(Slot::Measure.aggregation(&counted, &fields), Some(Aggregation::Count));
    let sent = plan(&counted, &frozen, &fields, &Filters::default()).unwrap().sent;
    assert!(sent.to_string().starts_with("SELECT l.channel, COUNT(l.month) AS month"), "{sent}");
    assert!(matches!(run(&sent, &frozen, &cat, &chosen(&counted), &north_east(), 0).unwrap(), Outcome::Run { .. }));
    assert_eq!(run(&sent, &frozen, &cat, &[], &north_east(), 0).unwrap_err().message, "month is a dimension; the model adds up measures only.");

    // Beside itself, the count has a column of its own, and the order is by the count.
    let mut itself = counted.clone();
    itself.measure = Some("channel".into());
    itself.sort = cobolt_insight::model::Sort::Desc;
    let sent = plan(&itself, &frozen, &fields, &Filters::default()).unwrap().sent;
    assert!(sent.to_string().starts_with("SELECT l.channel, COUNT(l.channel) AS channel_counted\n"), "{sent}");
    assert!(sent.to_string().ends_with("ORDER BY channel_counted DESC"), "{sent}");
    assert!(matches!(run(&sent, &frozen, &cat, &chosen(&itself), &north_east(), 0).unwrap(), Outcome::Run { .. }));

    // The insight validates with it, and names the fix without it.
    ins.pages[0].visuals[5] = counted.clone();
    assert!(validate(&ins, &cat).iter().all(|i| !i.to_string().contains("visuals[5]")), "{:?}", validate(&ins, &cat));
    counted.agg.clear();
    ins.pages[0].visuals[5] = counted;
    assert!(validate(&ins, &cat).iter().any(|i| i.to_string().contains("counts the dimension")));
}

/// A word cloud asks for its largest words, no more than it shows, unless a row of the answer is no word.
#[test]
fn cross_a_word_cloud_asks_for_its_largest_words() {
    use cobolt_insight::model::VisualKind;
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let mut cloud = w.insight.pages[0].visuals[5].clone();
    let q = w.insight.queries.iter().find(|q| q.id == cloud.query).unwrap();
    let (frozen, fields) = (parse(&q.text, q.lang.into()).unwrap(), query_fields(q, &cat).unwrap());
    (cloud.kind, cloud.dim2, cloud.sort, cloud.limit) = (VisualKind::Cloud, None, cobolt_insight::model::Sort::Natural, 0);
    let sent = |v: &cobolt_insight::model::Visual| plan(v, &frozen, &fields, &Filters::default()).unwrap().sent.to_string().replace('\n', " ");
    let measure = cloud.measure.clone().unwrap();
    assert!(sent(&cloud).ends_with(&format!("ORDER BY {measure} DESC LIMIT 150")), "{}", sent(&cloud));
    cloud.limit = 20;
    assert!(sent(&cloud).ends_with("DESC LIMIT 20"), "{}", sent(&cloud));
    cloud.split = true;
    assert!(sent(&cloud).ends_with("DESC"), "a text is not a word: {}", sent(&cloud));
    (cloud.split, cloud.dim2) = (false, Some("month".into()));
    assert!(sent(&cloud).ends_with("DESC"), "a word has a row for each series: {}", sent(&cloud));
    // The file keeps the setting only where it is on.
    assert!(!serde_json::to_string(&cloud).unwrap().contains("split"));
}

/// A map asks for every place it has a value of, in any order; what it draws is checked with the insight.
#[test]
fn cross_a_map_asks_for_all_its_places() {
    use cobolt_insight::model::VisualKind;
    use cobolt_insight::validate::validate;
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let mut ins = w.insight.clone();
    let v = &mut ins.pages[0].visuals[5];
    (v.kind, v.limit, v.map) = (VisualKind::Map, 5, Some("us".into()));
    let v = v.clone();
    let q = ins.queries.iter().find(|q| q.id == v.query).unwrap();
    let sent = plan(&v, &parse(&q.text, q.lang.into()).unwrap(), &query_fields(q, &cat).unwrap(), &Filters::default()).unwrap().sent.to_string();
    assert!(sent.contains("GROUP BY") && !sent.contains("LIMIT") && !sent.contains("ORDER BY"), "{sent}");
    let of = |i: &Insight| validate(i, &cat).iter().map(|x| x.to_string()).filter(|x| x.contains("map")).collect::<Vec<_>>();
    assert!(of(&ins).is_empty(), "{:?}", of(&ins));
    ins.pages[0].visuals[5].map = Some("Atlantis".into());
    assert!(of(&ins)[0].contains("There is no map Atlantis"), "{:?}", of(&ins));
    // An own map whose lines are not there is said, and is still a map.
    ins.maps.insert("Atlantis".into(), serde_json::from_value(serde_json::json!({"name": "A", "size": [10, 10], "lines": [], "regions": [{"name": "x", "rings": [[4]]}]})).unwrap());
    assert!(of(&ins).len() == 1 && of(&ins)[0].contains("maps.Atlantis"), "{:?}", of(&ins));
}

/// A narrative asks for the fields its text names with the ones in its slots, an average with how many it is of; the
/// Backend takes that from the version's own visual, and from no other.
#[test]
fn cross_a_narrative_asks_for_the_fields_its_text_names() {
    use cobolt_insight::model::{semantic::Aggregation, VisualKind};
    use cobolt_insight::service::{chosen, chosen_over};
    use cobolt_insight::validate::validate;
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let mut told = w.insight.pages[0].visuals[5].clone();
    let q = w.insight.queries.iter().find(|q| q.id == told.query).unwrap().clone();
    let (frozen, fields) = (parse(&q.text, q.lang.into()).unwrap(), query_fields(&q, &cat).unwrap());
    (told.kind, told.dim, told.measure, told.limit) = (VisualKind::Narrative, None, Some("revenue".into()), 5);
    told.agg = [("measure".to_string(), Aggregation::Avg)].into();
    told.text = Some("[Channel:highest] in [month:last]: [value] of [param:time]. [margin]".into());
    let sent = plan(&told, &frozen, &fields, &Filters::default()).unwrap().sent;
    let text = sent.to_string();
    assert!(text.starts_with("SELECT l.channel, l.month, AVG(") && text.contains("AS revenue, COUNT(") && text.contains("AS revenue_counted, ") && text.contains("AS margin"), "{text}");
    assert!(text.contains("GROUP BY l.channel, l.month") && !text.contains("ORDER BY") && !text.contains("LIMIT"), "{text}");
    assert!(matches!(run(&sent, &frozen, &cat, &chosen_over(&told, &frozen, &cat), &north_east(), 0).unwrap(), Outcome::Run { .. }));
    assert!(run(&sent, &frozen, &cat, &chosen(&told), &north_east(), 0).is_err(), "the count is asked for by the text alone");

    // The insight says what its text cannot name.
    let mut ins = w.insight.clone();
    ins.pages[0].visuals[5] = told.clone();
    assert!(validate(&ins, &cat).iter().all(|i| !i.to_string().contains("visuals[5]")), "{:?}", validate(&ins, &cat));
    told.text = Some("[profit]".into());
    ins.pages[0].visuals[5] = told.clone();
    assert!(validate(&ins, &cat).iter().any(|i| i.to_string().contains("visuals[5].text") && i.to_string().contains("[profit] is not a field")));
    // Words alone ask for nothing.
    (told.text, told.measure) = (Some("Hello.".into()), None);
    assert!(plan(&told, &frozen, &fields, &Filters::default()).unwrap_err().message.starts_with("Needs a field"));
}

/// A field in a place its kind does not draw waits in the file for a kind that does (operator, 2026-12-24): the visual's
/// statement neither asks for it nor splits the numbers by it, and it is asked for once the kind draws it.
#[test]
fn cross_a_field_its_kind_does_not_draw_is_not_asked_for() {
    let w = world();
    let cat = Catalog::new(&w.sources, Some(&w.model)).unwrap();
    let mut donut = w.insight.pages[0].visuals[5].clone();
    let q = w.insight.queries.iter().find(|q| q.id == donut.query).unwrap();
    let (frozen, fields) = (parse(&q.text, q.lang.into()).unwrap(), query_fields(q, &cat).unwrap());
    let sent = |v: &cobolt_insight::model::Visual| plan(v, &frozen, &fields, &Filters::default()).unwrap().sent.to_string();
    let alone = sent(&donut);
    donut.dim2 = Some("month".into());
    donut.measure2 = Some("margin".into());
    assert_eq!(sent(&donut), alone, "a donut draws one dimension and one measure");
    donut.kind = cobolt_insight::model::VisualKind::Column;
    let column = sent(&donut);
    assert!(column.contains("l.month") && column.contains("margin") && column.contains("GROUP BY l.channel, l.month"), "{column}");
}
