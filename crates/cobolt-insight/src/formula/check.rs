// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The formula's types (R17): every column known, every operator and function given values of the types it takes,
//! and the formula's own type. The Studio runs this as a formula is typed; the Backend runs it again before a flow
//! runs, so a formula the browser was talked out of checking is still refused.

use super::{BinaryOp, Expr, FormulaError, Type, UnaryOp};

/// The type of `expr`, given the type of each column a node receives (`None` for a column it does not receive).
pub fn check(expr: &Expr, column: &dyn Fn(&str) -> Option<Type>) -> Result<Type, FormulaError> {
    Checker { column }.ty(expr)
}

/// The columns a formula reads, each once, in the order first read, as written.
pub fn columns_used(expr: &Expr) -> Vec<String> {
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Column { name, .. } if !out.iter().any(|n| n.eq_ignore_ascii_case(name)) => out.push(name.clone()),
            Expr::Unary { expr, .. } => walk(expr, out),
            Expr::Binary { left, right, .. } => {
                walk(left, out);
                walk(right, out);
            }
            Expr::Call { args, .. } => args.iter().for_each(|a| walk(a, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(expr, &mut out);
    out
}

/// The parameters a formula reads, each once, in the order first read.
pub fn parameters_used(expr: &Expr) -> Vec<String> {
    fn walk(e: &Expr, out: &mut Vec<String>) {
        match e {
            Expr::Parameter { name, .. } if !out.contains(name) => out.push(name.clone()),
            Expr::Unary { expr, .. } => walk(expr, out),
            Expr::Binary { left, right, .. } => {
                walk(left, out);
                walk(right, out);
            }
            Expr::Call { args, .. } => args.iter().for_each(|a| walk(a, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    walk(expr, &mut out);
    out
}

/// Whether the argument `i` of `function` may be a parameter that holds a list.
pub(super) fn takes_list(function: &str, i: usize) -> bool {
    match function {
        "IN" => i > 0,
        "ISNULL" => i == 0,
        _ => false,
    }
}

/// Where an expression starts, for its errors.
pub(super) fn start(e: &Expr) -> usize {
    match e {
        Expr::Column { at, .. } | Expr::Parameter { at, .. } | Expr::Unary { at, .. } | Expr::Call { at, .. } => *at,
        Expr::Binary { left, .. } => start(left),
        _ => 0,
    }
}

struct Checker<'a> {
    column: &'a dyn Fn(&str) -> Option<Type>,
}

/// The one type two values share, NULL fitting either.
fn unify(a: Type, b: Type) -> Option<Type> {
    match (a, b) {
        (Type::Null, t) | (t, Type::Null) => Some(t),
        (a, b) if a == b => Some(a),
        _ => None,
    }
}

fn fits(t: Type, want: Type) -> bool {
    t == want || t == Type::Null
}

impl Checker<'_> {
    fn ty(&self, e: &Expr) -> Result<Type, FormulaError> {
        match e {
            Expr::Number(_) => Ok(Type::Number),
            Expr::Text(_) => Ok(Type::Text),
            Expr::Boolean(_) => Ok(Type::Boolean),
            Expr::Null => Ok(Type::Null),
            Expr::Column { name, at } => (self.column)(name).ok_or_else(|| FormulaError::new(*at, format!("There is no column [{name}] here. Pick one of the columns this step receives."))),
            Expr::Parameter { name, holds: None, at } => Err(FormulaError::new(*at, format!("There is no parameter [param:{name}] in this query. Add it to the query's parameters."))),
            Expr::Parameter { name, holds: Some(h), at } if h.list => {
                Err(FormulaError::new(*at, format!("The parameter [param:{name}] holds a list. Ask whether a value is in it, as in IN([column], [param:{name}]), or whether it is empty, with ISNULL([param:{name}]).")))
            }
            Expr::Parameter { holds: Some(h), .. } => Ok(h.ty),
            Expr::Unary { op: UnaryOp::Neg, expr, at } => {
                let t = self.ty(expr)?;
                if fits(t, Type::Number) {
                    Ok(Type::Number)
                } else {
                    Err(FormulaError::new(*at, format!("- before a value needs a number; this is {}.", t.word())))
                }
            }
            Expr::Unary { op: UnaryOp::Not, expr, at } => {
                let t = self.ty(expr)?;
                if fits(t, Type::Boolean) {
                    Ok(Type::Boolean)
                } else {
                    Err(FormulaError::new(*at, format!("NOT needs TRUE or FALSE, such as NOT [active]; this is {}.", t.word())))
                }
            }
            Expr::Binary { op, left, right, at } => self.binary(*op, left, right, *at),
            Expr::Call { name, args, at } => self.call(name, args, *at),
        }
    }

    fn binary(&self, op: BinaryOp, left: &Expr, right: &Expr, at: usize) -> Result<Type, FormulaError> {
        let (l, r) = (self.ty(left)?, self.ty(right)?);
        let sym = op.symbol();
        match op {
            BinaryOp::Add | BinaryOp::Sub => match (l, r) {
                (Type::Date, Type::Number | Type::Null) => Ok(Type::Date),
                (Type::Number | Type::Null, Type::Date) if op == BinaryOp::Add => Ok(Type::Date),
                (Type::Date, Type::Date) if op == BinaryOp::Sub => Ok(Type::Number),
                (a, b) if fits(a, Type::Number) && fits(b, Type::Number) => Ok(Type::Number),
                (Type::Text, _) | (_, Type::Text) if op == BinaryOp::Add => Err(FormulaError::new(at, "+ adds numbers. Join text with &, as in [first] & \" \" & [last].")),
                _ => Err(FormulaError::new(at, format!("{sym} needs numbers (or a date and a number of days); here it has {} and {}.", l.word(), r.word()))),
            },
            BinaryOp::Mul | BinaryOp::Div => {
                if fits(l, Type::Number) && fits(r, Type::Number) {
                    Ok(Type::Number)
                } else {
                    Err(FormulaError::new(at, format!("{sym} needs numbers; here it has {} and {}. NUMBER([column]) reads a number written as text.", l.word(), r.word())))
                }
            }
            BinaryOp::Concat => Ok(Type::Text),
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                if unify(l, r).is_some() {
                    Ok(Type::Boolean)
                } else {
                    Err(FormulaError::new(at, format!("{sym} compares two values of one type; here {} and {}. TEXT(…), NUMBER(…) and DATEVALUE(…) convert a value.", l.word(), r.word())))
                }
            }
            BinaryOp::And | BinaryOp::Or => {
                if fits(l, Type::Boolean) && fits(r, Type::Boolean) {
                    Ok(Type::Boolean)
                } else {
                    Err(FormulaError::new(at, format!("{sym} joins conditions, each TRUE or FALSE, such as [x] > 1 {sym} [y] = \"A\"; here it has {} and {}.", l.word(), r.word())))
                }
            }
        }
    }

    fn call(&self, name: &str, args: &[Expr], at: usize) -> Result<Type, FormulaError> {
        let types = args
            .iter()
            .enumerate()
            .map(|(i, a)| match a {
                Expr::Parameter { holds: Some(h), .. } if h.list && takes_list(name, i) => Ok(h.ty),
                _ => self.ty(a),
            })
            .collect::<Result<Vec<_>, _>>()?;
        let n = types.len();
        let count = |min: usize, max: Option<usize>, shape: &str| -> Result<(), FormulaError> {
            if n < min || max.is_some_and(|m| n > m) {
                return Err(FormulaError::new(at, format!("{name} is written {shape}.")));
            }
            Ok(())
        };
        // Argument `i` must be of `want`.
        let arg = |i: usize, want: Type| -> Result<(), FormulaError> {
            if fits(types[i], want) {
                Ok(())
            } else {
                Err(FormulaError::new(start(&args[i]), format!("{name}'s value {} must be {}; this is {}.", i + 1, want.word(), types[i].word())))
            }
        };
        let same = |items: &[usize], what: &str| -> Result<Type, FormulaError> {
            let mut t = Type::Null;
            for &i in items {
                t = unify(t, types[i]).ok_or_else(|| FormulaError::new(start(&args[i]), format!("{name}'s {what} must all be of one type; this one is {}.", types[i].word())))?;
            }
            Ok(t)
        };
        let unit = |i: usize, units: &[&str]| -> Result<(), FormulaError> {
            arg(i, Type::Text)?;
            match &args[i] {
                Expr::Text(u) if units.contains(&u.to_ascii_lowercase().as_str()) => Ok(()),
                _ => Err(FormulaError::new(start(&args[i]), format!("{name}'s unit is one of {}, in quotes.", units.iter().map(|u| format!("\"{u}\"")).collect::<Vec<_>>().join(", ")))),
            }
        };
        match name {
            "IF" => {
                count(2, Some(3), "IF(condition, value if true, value if false)")?;
                arg(0, Type::Boolean)?;
                let rest: Vec<usize> = (1..n).collect();
                same(&rest, "two results")
            }
            "IFS" => {
                count(3, None, "IFS(condition 1, value 1, condition 2, value 2, …, value otherwise)")?;
                if n % 2 == 0 {
                    return Err(FormulaError::new(at, "IFS takes pairs of a condition and a value, then the value otherwise."));
                }
                let mut values = Vec::new();
                for i in 0..n - 1 {
                    if i % 2 == 0 {
                        arg(i, Type::Boolean)?;
                    } else {
                        values.push(i);
                    }
                }
                values.push(n - 1);
                same(&values, "values")
            }
            "SWITCH" => {
                count(4, None, "SWITCH(value, match 1, result 1, …, result otherwise)")?;
                if n % 2 != 0 {
                    return Err(FormulaError::new(at, "SWITCH takes a value, pairs of a match and a result, then the result otherwise."));
                }
                let matches: Vec<usize> = std::iter::once(0).chain((1..n - 1).step_by(2)).collect();
                same(&matches, "value and matches")?;
                let results: Vec<usize> = (2..n - 1).step_by(2).chain(std::iter::once(n - 1)).collect();
                same(&results, "results")
            }
            "COALESCE" => {
                count(1, None, "COALESCE(value 1, value 2, …)")?;
                same(&(0..n).collect::<Vec<_>>(), "values")
            }
            "ISNULL" => {
                count(1, Some(1), "ISNULL(value)")?;
                Ok(Type::Boolean)
            }
            "NULLIF" => {
                count(2, Some(2), "NULLIF(value, value that means none)")?;
                same(&[0, 1], "two values")
            }
            "IN" => {
                count(2, None, "IN(value, choice 1, choice 2, …)")?;
                same(&(0..n).collect::<Vec<_>>(), "value and choices")?;
                Ok(Type::Boolean)
            }
            "LEN" => {
                count(1, Some(1), "LEN(text)")?;
                arg(0, Type::Text)?;
                Ok(Type::Number)
            }
            "UPPER" | "LOWER" | "PROPER" | "TRIM" => {
                count(1, Some(1), &format!("{name}(text)"))?;
                arg(0, Type::Text)?;
                Ok(Type::Text)
            }
            "LEFT" | "RIGHT" => {
                count(2, Some(2), &format!("{name}(text, characters)"))?;
                arg(0, Type::Text)?;
                arg(1, Type::Number)?;
                Ok(Type::Text)
            }
            "MID" => {
                count(3, Some(3), "MID(text, start, characters), the first character being 1")?;
                arg(0, Type::Text)?;
                arg(1, Type::Number)?;
                arg(2, Type::Number)?;
                Ok(Type::Text)
            }
            "REPLACE" => {
                count(3, Some(3), "REPLACE(text, what to find, what to put)")?;
                (0..3).try_for_each(|i| arg(i, Type::Text))?;
                Ok(Type::Text)
            }
            "CONTAINS" | "STARTSWITH" | "ENDSWITH" => {
                count(2, Some(2), &format!("{name}(text, part)"))?;
                arg(0, Type::Text)?;
                arg(1, Type::Text)?;
                Ok(Type::Boolean)
            }
            "CONCAT" => {
                count(1, None, "CONCAT(value 1, value 2, …)")?;
                Ok(Type::Text)
            }
            "TEXT" => {
                count(1, Some(1), "TEXT(value)")?;
                Ok(Type::Text)
            }
            "SPLIT" => {
                count(3, Some(3), "SPLIT(text, separator, which part), the first part being 1")?;
                arg(0, Type::Text)?;
                arg(1, Type::Text)?;
                arg(2, Type::Number)?;
                Ok(Type::Text)
            }
            "ROUND" => {
                count(1, Some(2), "ROUND(number) or ROUND(number, places)")?;
                (0..n).try_for_each(|i| arg(i, Type::Number))?;
                Ok(Type::Number)
            }
            "FLOOR" | "CEILING" | "ABS" => {
                count(1, Some(1), &format!("{name}(number)"))?;
                arg(0, Type::Number)?;
                Ok(Type::Number)
            }
            "MIN" | "MAX" => {
                count(1, None, &format!("{name}(value 1, value 2, …)"))?;
                let t = same(&(0..n).collect::<Vec<_>>(), "values")?;
                if t == Type::Boolean {
                    return Err(FormulaError::new(at, format!("{name} compares numbers, dates or text; TRUE and FALSE have no order.")));
                }
                Ok(t)
            }
            "MOD" | "DIVIDE" => {
                count(2, Some(2), &format!("{name}(number, divisor)"))?;
                arg(0, Type::Number)?;
                arg(1, Type::Number)?;
                Ok(Type::Number)
            }
            "NUMBER" => {
                count(1, Some(1), "NUMBER(text)")?;
                arg(0, Type::Text)?;
                Ok(Type::Number)
            }
            "DATE" => {
                count(3, Some(3), "DATE(year, month, day)")?;
                (0..3).try_for_each(|i| arg(i, Type::Number))?;
                Ok(Type::Date)
            }
            "TODAY" => {
                count(0, Some(0), "TODAY(), with nothing in the parentheses")?;
                Ok(Type::Date)
            }
            "YEAR" | "MONTH" | "DAY" | "QUARTER" | "WEEKDAY" => {
                count(1, Some(1), &format!("{name}(date)"))?;
                arg(0, Type::Date)?;
                Ok(Type::Number)
            }
            "MONTHNAME" => {
                count(1, Some(1), "MONTHNAME(date)")?;
                arg(0, Type::Date)?;
                Ok(Type::Text)
            }
            "FISCALQUARTER" => {
                count(2, Some(2), "FISCALQUARTER(date, first month of the fiscal year)")?;
                arg(0, Type::Date)?;
                arg(1, Type::Number)?;
                Ok(Type::Number)
            }
            "DATEADD" => {
                count(3, Some(3), "DATEADD(date, how many, \"day\" | \"week\" | \"month\" | \"quarter\" | \"year\")")?;
                arg(0, Type::Date)?;
                arg(1, Type::Number)?;
                unit(2, &["day", "week", "month", "quarter", "year"])?;
                Ok(Type::Date)
            }
            "DATEDIFF" => {
                count(3, Some(3), "DATEDIFF(start date, end date, \"day\" | \"week\" | \"month\" | \"quarter\" | \"year\")")?;
                arg(0, Type::Date)?;
                arg(1, Type::Date)?;
                unit(2, &["day", "week", "month", "quarter", "year"])?;
                Ok(Type::Number)
            }
            "DATEVALUE" => {
                count(1, Some(1), "DATEVALUE(text written YYYY-MM-DD)")?;
                arg(0, Type::Text)?;
                Ok(Type::Date)
            }
            other => Err(FormulaError::new(at, format!("There is no function {other}."))),
        }
    }
}
