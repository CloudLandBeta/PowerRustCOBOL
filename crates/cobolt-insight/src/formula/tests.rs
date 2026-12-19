// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The formula language case by case (spec 118 T2): each operator, function, NULL rule and error, typed and
//! evaluated on one row.

use super::*;

/// The row every case reads: a column of each type, and a NULL of each.
const ROW: &[(&str, Type, Option<&str>)] = &[
    ("revenue", Type::Number, Some("1250.50")),
    ("cost", Type::Number, Some("1000.25")),
    ("zero", Type::Number, Some("0")),
    ("qty", Type::Number, Some("3")),
    ("region", Type::Text, Some("North")),
    ("padded", Type::Text, Some("North   ")),
    ("name", Type::Text, Some("  ana   de  souza ")),
    ("email", Type::Text, Some("ana@example.com")),
    ("order_date", Type::Date, Some("2026-02-14")),
    ("ship_date", Type::Date, Some("2026-03-01")),
    ("active", Type::Boolean, Some("Y")),
    ("no_number", Type::Number, None),
    ("no_text", Type::Text, None),
    ("no_date", Type::Date, None),
    ("no_flag", Type::Boolean, None),
];

fn ty(name: &str) -> Option<Type> {
    ROW.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).map(|(_, t, _)| *t)
}

fn row(name: &str) -> Value {
    ROW.iter().find(|(n, ..)| n.eq_ignore_ascii_case(name)).map(|(_, t, v)| Value::from_text(*v, *t)).unwrap_or(Value::Null)
}

const CTX: EvalContext = EvalContext { today: 20_806 }; // 2026-12-19

/// The formula's type and value, as text (`NULL` for NULL), or the error.
fn run(f: &str) -> Result<(Type, String), FormulaError> {
    let e = parse(f)?;
    let t = check(&e, &ty)?;
    let v = eval(&e, &row, &CTX)?;
    Ok((t, v.to_text().unwrap_or_else(|| "NULL".into())))
}

fn value(f: &str) -> String {
    run(f).unwrap_or_else(|e| panic!("{f}: {e}")).1
}

fn error(f: &str) -> FormulaError {
    match run(f) {
        Err(e) => e,
        Ok(v) => panic!("{f} should be refused, and is {v:?}"),
    }
}

#[test]
fn today_is_the_contexts_day() {
    assert_eq!(date::format(CTX.today), "2026-12-19");
}

#[test]
fn arithmetic_is_exact_with_the_usual_precedence() {
    assert_eq!(run("[revenue] - [cost]").unwrap(), (Type::Number, "250.25".into()));
    assert_eq!(value("([revenue] - [cost]) / [revenue]"), "0.200119952019");
    assert_eq!(value("1 + 2 * 3"), "7");
    assert_eq!(value("(1 + 2) * 3"), "9");
    assert_eq!(value("-[qty] * 2"), "-6");
    assert_eq!(value("10 - 4 - 3"), "3", "left to right");
    assert_eq!(value("0.1 + 0.2"), "0.3", "no binary rounding");
    assert_eq!(value("[Revenue] * 1"), "1250.5", "columns match without regard to case");
}

#[test]
fn null_propagates_as_sql_has_it() {
    assert_eq!(value("[no_number] + 1"), "NULL");
    assert_eq!(value("[no_number] = 1"), "NULL");
    assert_eq!(value("NULL = NULL"), "NULL");
    assert_eq!(value("[no_flag] AND FALSE"), "false", "FALSE decides AND");
    assert_eq!(value("[no_flag] AND TRUE"), "NULL");
    assert_eq!(value("[no_flag] OR TRUE"), "true", "TRUE decides OR");
    assert_eq!(value("[no_flag] OR FALSE"), "NULL");
    assert_eq!(value("NOT [no_flag]"), "NULL");
    assert_eq!(value("[region] & [no_text] & \"!\""), "North!", "& reads NULL as empty");
    assert_eq!(value("ISNULL([no_date])"), "true");
    assert_eq!(value("COALESCE([no_number], [no_number], 7)"), "7");
    assert_eq!(value("NULLIF([qty], 3)"), "NULL");
    assert_eq!(value("UPPER([no_text])"), "NULL");
}

#[test]
fn comparisons_and_logic() {
    assert_eq!(value("[revenue] > [cost]"), "true");
    assert_eq!(value("[region] = \"North\""), "true");
    assert_eq!(value("[padded] = \"North\""), "true", "trailing spaces ignored, as the engine compares");
    assert_eq!(value("[region] <> \"South\" AND [qty] >= 3"), "true");
    assert_eq!(value("[region] = \"South\" OR [qty] < 3"), "false");
    assert_eq!(value("NOT [active]"), "false");
    assert_eq!(value("[order_date] < [ship_date]"), "true");
    assert_eq!(value("IN([region], \"East\", \"North\")"), "true");
    assert_eq!(value("IN([no_text], \"East\")"), "NULL");
}

#[test]
fn logic_functions() {
    assert_eq!(value("IF([revenue] = 0, NULL, [revenue] - [cost])"), "250.25");
    assert_eq!(value("IF([zero] = 0, NULL, 1 / [zero])"), "NULL", "the branch not taken is not computed");
    assert_eq!(value("IF([qty] > 5, \"many\")"), "NULL", "no else is NULL");
    assert_eq!(value("IFS([qty] > 5, \"many\", [qty] > 1, \"some\", \"one\")"), "some");
    assert_eq!(value("SWITCH([region], \"South\", 1, \"North\", 2, 0)"), "2");
    assert_eq!(value("SWITCH([no_text], \"South\", 1, 0)"), "0");
}

#[test]
fn text_functions() {
    assert_eq!(value("LEN([region])"), "5");
    assert_eq!(value("UPPER([region]) & LOWER(\"ABC\")"), "NORTHabc");
    assert_eq!(value("PROPER(TRIM([name]))"), "Ana De Souza");
    assert_eq!(value("PROPER(\"o'neil mcdonald-smith\")"), "O'neil Mcdonald-Smith");
    assert_eq!(value("TRIM([name])"), "ana de souza");
    assert_eq!(value("LEFT([region], 2) & RIGHT([region], 2) & MID([region], 2, 3)"), "Nothort");
    assert_eq!(value("LEFT([region], 99)"), "North");
    assert_eq!(value("REPLACE([email], \"example.com\", \"acme.test\")"), "ana@acme.test");
    assert_eq!(value("CONTAINS([email], \"@\")"), "true");
    assert_eq!(value("STARTSWITH([region], \"No\") AND ENDSWITH([padded], \"th\")"), "true");
    assert_eq!(value("CONCAT([region], \"-\", [qty], \"-\", [order_date], [no_text])"), "North-3-2026-02-14");
    assert_eq!(value("TEXT([revenue])"), "1250.5");
    assert_eq!(value("SPLIT([email], \"@\", 2)"), "example.com");
    assert_eq!(value("SPLIT([email], \"@\", 3)"), "NULL");
    assert_eq!(value("LEN(\"ação\")"), "4", "characters, not bytes");
}

#[test]
fn number_functions() {
    assert_eq!(value("ROUND([revenue] / 3, 2)"), "416.83");
    assert_eq!(value("ROUND(2.5)"), "3");
    assert_eq!(value("ROUND(1250, -2)"), "1300");
    assert_eq!(value("FLOOR(-2.5) & \" \" & CEILING(2.1) & \" \" & ABS(-4)"), "-3 3 4");
    assert_eq!(value("MIN([revenue], [cost], [no_number])"), "1000.25", "NULLs left out");
    assert_eq!(value("MAX([order_date], [ship_date])"), "2026-03-01");
    assert_eq!(value("MAX(\"a\", \"b\")"), "b");
    assert_eq!(value("MIN([no_number])"), "NULL");
    assert_eq!(value("MOD(-7, 3)"), "2");
    assert_eq!(value("DIVIDE([revenue], [zero])"), "NULL");
    assert_eq!(value("DIVIDE(10, 4)"), "2.5");
    assert_eq!(value("NUMBER(\" 1 250.50 \") + 1"), "1251.5");
    assert_eq!(value("NUMBER(\"n/a\")"), "NULL");
}

#[test]
fn date_functions() {
    assert_eq!(run("DATE(2026, 12, 19)").unwrap(), (Type::Date, "2026-12-19".into()));
    assert_eq!(value("DATE(2026, 2, 30)"), "NULL", "not a date");
    assert_eq!(value("TODAY()"), "2026-12-19");
    assert_eq!(value("YEAR([order_date]) & \"-\" & MONTH([order_date]) & \"-\" & DAY([order_date])"), "2026-2-14");
    assert_eq!(value("QUARTER([order_date])"), "1");
    assert_eq!(value("FISCALQUARTER([order_date], 4)"), "4", "a year that starts in April");
    assert_eq!(value("FISCALQUARTER(DATE(2026, 4, 1), 4)"), "1");
    assert_eq!(value("WEEKDAY([order_date])"), "6", "2026-02-14 is a Saturday");
    assert_eq!(value("MONTHNAME([ship_date])"), "March");
    assert_eq!(value("DATEADD([order_date], 1, \"month\")"), "2026-03-14");
    assert_eq!(value("DATEADD(DATE(2026, 1, 31), 1, \"month\")"), "2026-02-28");
    assert_eq!(value("DATEADD([order_date], 2, \"week\")"), "2026-02-28");
    assert_eq!(value("DATEADD([order_date], -1, \"year\")"), "2025-02-14");
    assert_eq!(value("DATEDIFF([order_date], [ship_date], \"day\")"), "15");
    assert_eq!(value("DATEDIFF(DATE(2025, 6, 1), [ship_date], \"month\")"), "9");
    assert_eq!(value("DATEDIFF(DATE(2020, 3, 2), [ship_date], \"year\")"), "5");
    assert_eq!(value("[ship_date] - [order_date]"), "15");
    assert_eq!(run("[order_date] + 30").unwrap(), (Type::Date, "2026-03-16".into()));
    assert_eq!(value("DATEVALUE(\"20261219\")"), "2026-12-19");
    assert_eq!(value("DATEVALUE(\"soon\")"), "NULL");
}

#[test]
fn errors_name_the_place_and_the_fix() {
    let e = error("[revenue] + [region]");
    assert_eq!(e.at, 10);
    assert!(e.message.contains("& ") && e.message.contains("Join text"), "{e}");
    let e = error("[revenu] * 2");
    assert_eq!((e.at, e.message.as_str()), (0, "There is no column [revenu] here. Pick one of the columns this step receives."));
    assert!(error("SUBSTRING([region], 1, 2)").message.contains("Did you mean MID?"));
    assert!(error("UPPR([region])").message.contains("Did you mean UPPER?"));
    assert!(error("region = 'North'").message.contains("double quotes"));
    assert!(error("revenue * 2").message.contains("[revenue]"));
    assert!(error("[region] == \"North\"").message.contains("one ="));
    assert!(error("[region] != \"North\"").message.contains("<>"));
    assert!(error("1 < [qty] < 5").message.contains("AND"));
    assert!(error("ROUND([revenue]").message.contains("not closed"));
    assert!(error("(1 + 2").message.contains("not closed"));
    assert!(error("1 + 2)").message.contains("closes nothing"));
    assert!(error("IF([qty], 1, 2)").message.contains("must be TRUE or FALSE"));
    assert!(error("IF([qty] > 1, 1, \"two\")").message.contains("of one type"));
    assert!(error("LEFT([region])").message.contains("LEFT(text, characters)"));
    assert!(error("DATEADD([order_date], 1, \"days\")").message.contains("\"day\""));
    assert!(error("[order_date] = \"2026-02-14\"").message.contains("DATEVALUE"));
    assert!(error("\"open").message.contains("closing quote"));
    assert!(error("[open").message.contains("closing ]"));
    assert!(error("").message.contains("empty"));
    assert!(error("1 +").message.contains("ends where a value is needed"));
    assert!(error("1 2").message.contains("operator is missing"));
    assert!(error("MAX(TRUE, FALSE)").message.contains("no order"));
    // At the row: division by zero, and a result beyond 38 digits.
    let e = error("[revenue] / [zero]");
    assert_eq!(e.at, 10);
    assert!(e.message.contains("DIVIDE"), "{e}");
    assert!(error("99999999999999999999999999999999999999 * 10").message.contains("too large"));
    let deep = "(".repeat(70) + "1" + &")".repeat(70);
    assert!(error(&deep).message.contains("nests"));
    assert_eq!(error("1 + \u{1F600}").to_string(), "At character 5: “\u{1F600}” has no meaning in a formula. Columns are written [name], text \"in quotes\", and the operators are + - * / & = <> < <= > >= AND OR NOT.");
}

#[test]
fn the_columns_a_formula_reads() {
    let e = parse("IF([Revenue] = 0, NULL, ([revenue] - [cost]) / [REVENUE]) & [region]").unwrap();
    assert_eq!(columns_used(&e), ["Revenue", "cost", "region"]);
}

#[test]
fn row_text_reads_as_the_columns_type() {
    assert_eq!(Value::from_text(Some("12.50-"), Type::Number).to_text().as_deref(), Some("-12.5"), "COBOL's trailing sign");
    assert_eq!(Value::from_text(Some("20260214"), Type::Date).to_text().as_deref(), Some("2026-02-14"));
    assert_eq!(Value::from_text(Some("n"), Type::Boolean), Value::Boolean(false));
    assert_eq!(Value::from_text(Some("x"), Type::Number), Value::Null);
    assert_eq!(Value::from_text(None, Type::Text), Value::Null);
}

#[test]
fn every_catalogue_function_is_checked_and_computed() {
    // A call of each, with the values it takes: none is listed and left without a rule.
    let calls = [
        "IF(TRUE, 1, 2)", "IFS(FALSE, 1, 2)", "SWITCH(1, 1, 2, 3)", "COALESCE(1)", "ISNULL(1)", "NULLIF(1, 2)", "IN(1, 1)",
        "LEN(\"a\")", "UPPER(\"a\")", "LOWER(\"a\")", "PROPER(\"a\")", "TRIM(\"a\")", "LEFT(\"a\", 1)", "RIGHT(\"a\", 1)",
        "MID(\"a\", 1, 1)", "REPLACE(\"a\", \"a\", \"b\")", "CONTAINS(\"a\", \"a\")", "STARTSWITH(\"a\", \"a\")",
        "ENDSWITH(\"a\", \"a\")", "CONCAT(\"a\")", "TEXT(1)", "SPLIT(\"a\", \",\", 1)", "ROUND(1)", "FLOOR(1)", "CEILING(1)",
        "ABS(1)", "MIN(1)", "MAX(1)", "MOD(1, 2)", "NUMBER(\"1\")", "DIVIDE(1, 2)", "DATE(2026, 1, 1)", "TODAY()",
        "YEAR(TODAY())", "MONTH(TODAY())", "DAY(TODAY())", "QUARTER(TODAY())", "WEEKDAY(TODAY())", "DATEADD(TODAY(), 1, \"day\")",
        "DATEDIFF(TODAY(), TODAY(), \"day\")", "MONTHNAME(TODAY())", "FISCALQUARTER(TODAY(), 1)", "DATEVALUE(\"2026-01-01\")",
    ];
    for f in FUNCTIONS {
        let call = calls.iter().find(|c| c.starts_with(&format!("{f}("))).unwrap_or_else(|| panic!("no case for {f}"));
        run(call).unwrap_or_else(|e| panic!("{call}: {e}"));
    }
    assert_eq!(calls.len(), FUNCTIONS.len());
}
