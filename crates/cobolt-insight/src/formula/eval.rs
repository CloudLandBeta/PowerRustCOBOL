// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A checked formula computed for one row (R18): exact decimals, NULL as SQL has it, text compared as the engine
//! compares it (trailing spaces ignored, as COBOL's fixed-width fields pad them). A conversion that fails (`NUMBER`,
//! `DATEVALUE`, a `DATE` that is not a date) is NULL; a division by zero and a value beyond the decimal's range stop
//! the row with an error.

use std::cmp::Ordering;

use super::check::start;
use super::date;
use super::{BinaryOp, Expr, FormulaError, UnaryOp, Value};
use crate::decimal::Dec;

/// What a formula reads besides the row: today's date, fixed for a whole run so every row sees the same day.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EvalContext {
    /// Days since 1970-01-01.
    pub today: i64,
}

impl EvalContext {
    /// Today in UTC, by this machine's clock.
    pub fn now() -> EvalContext {
        let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
        EvalContext { today: secs.div_euclid(86_400) }
    }
}

/// `expr` for the row whose columns `row` answers (by the name as written in the formula).
pub fn eval(expr: &Expr, row: &dyn Fn(&str) -> Value, ctx: &EvalContext) -> Result<Value, FormulaError> {
    Eval { row, ctx }.value(expr)
}

struct Eval<'a> {
    row: &'a dyn Fn(&str) -> Value,
    ctx: &'a EvalContext,
}

fn too_large(at: usize) -> FormulaError {
    FormulaError::new(at, "The result is too large for a number (38 digits).")
}

fn wrong(at: usize, what: &str) -> FormulaError {
    FormulaError::new(at, format!("This needs {what}."))
}

/// Two values of one type, ordered: numbers by value, dates by day, text with its trailing spaces ignored, FALSE
/// before TRUE. `None` when either is NULL or their types differ.
pub(crate) fn compare(a: &Value, b: &Value) -> Option<Ordering> {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => Some(x.cmp(y)),
        (Value::Text(x), Value::Text(y)) => Some(x.trim_end().cmp(y.trim_end())),
        (Value::Date(x), Value::Date(y)) => Some(x.cmp(y)),
        (Value::Boolean(x), Value::Boolean(y)) => Some(x.cmp(y)),
        _ => None,
    }
}

/// Text as `&` and `CONCAT` join it: NULL is empty.
fn joined(v: &Value) -> String {
    v.to_text().unwrap_or_default()
}

impl Eval<'_> {
    fn value(&self, e: &Expr) -> Result<Value, FormulaError> {
        match e {
            Expr::Number(d) => Ok(Value::Number(*d)),
            Expr::Text(t) => Ok(Value::Text(t.clone())),
            Expr::Boolean(b) => Ok(Value::Boolean(*b)),
            Expr::Null => Ok(Value::Null),
            Expr::Column { name, .. } => Ok((self.row)(name)),
            Expr::Parameter { holds, .. } => Ok(holds.as_ref().and_then(|h| h.values.first()).cloned().unwrap_or(Value::Null)),
            Expr::Unary { op: UnaryOp::Neg, expr, at } => match self.value(expr)? {
                Value::Null => Ok(Value::Null),
                Value::Number(d) => d.checked_neg().map(Value::Number).ok_or_else(|| too_large(*at)),
                _ => Err(wrong(*at, "a number")),
            },
            Expr::Unary { op: UnaryOp::Not, expr, at } => match self.value(expr)? {
                Value::Null => Ok(Value::Null),
                Value::Boolean(b) => Ok(Value::Boolean(!b)),
                _ => Err(wrong(*at, "TRUE or FALSE")),
            },
            Expr::Binary { op: BinaryOp::And, left, right, at } => self.logic(left, right, *at, false),
            Expr::Binary { op: BinaryOp::Or, left, right, at } => self.logic(left, right, *at, true),
            Expr::Binary { op, left, right, at } => {
                let (l, r) = (self.value(left)?, self.value(right)?);
                self.binary(*op, l, r, *at)
            }
            Expr::Call { name, args, at } => self.call(name, args, *at),
        }
    }

    /// `AND` (`or` false) and `OR` (`or` true), three-valued: the deciding value wins over NULL.
    fn logic(&self, left: &Expr, right: &Expr, at: usize, or: bool) -> Result<Value, FormulaError> {
        let side = |v: Value| match v {
            Value::Null => Ok(None),
            Value::Boolean(b) => Ok(Some(b)),
            _ => Err(wrong(at, "TRUE or FALSE on both sides")),
        };
        let l = side(self.value(left)?)?;
        if l == Some(or) {
            return Ok(Value::Boolean(or));
        }
        let r = side(self.value(right)?)?;
        Ok(match (l, r) {
            (_, Some(b)) if b == or => Value::Boolean(or),
            (Some(_), Some(_)) => Value::Boolean(!or),
            _ => Value::Null,
        })
    }

    fn binary(&self, op: BinaryOp, l: Value, r: Value, at: usize) -> Result<Value, FormulaError> {
        if op == BinaryOp::Concat {
            return Ok(Value::Text(joined(&l) + &joined(&r)));
        }
        if l.is_null() || r.is_null() {
            return Ok(Value::Null);
        }
        let num = |v: Value| match v {
            Value::Number(d) => Ok(d),
            _ => Err(wrong(at, "numbers")),
        };
        let days = |d: Dec| d.trunc().and_then(Dec::to_i64).ok_or_else(|| too_large(at));
        match op {
            BinaryOp::Add | BinaryOp::Sub => match (l, r) {
                (Value::Date(a), Value::Date(b)) if op == BinaryOp::Sub => Ok(Value::Number(Dec::from_i64(a - b))),
                (Value::Date(a), Value::Number(n)) => {
                    let n = days(n)?;
                    Ok(Value::Date(if op == BinaryOp::Add { a + n } else { a - n }))
                }
                (Value::Number(n), Value::Date(a)) if op == BinaryOp::Add => Ok(Value::Date(a + days(n)?)),
                (l, r) => {
                    let (a, b) = (num(l)?, num(r)?);
                    let v = if op == BinaryOp::Add { a.checked_add(b) } else { a.checked_sub(b) };
                    v.map(Value::Number).ok_or_else(|| too_large(at))
                }
            },
            BinaryOp::Mul => num(l)?.checked_mul(num(r)?).map(Value::Number).ok_or_else(|| too_large(at)),
            BinaryOp::Div => {
                let (a, b) = (num(l)?, num(r)?);
                if b.is_zero() {
                    return Err(FormulaError::new(at, "Division by zero. DIVIDE(number, divisor) answers NULL instead."));
                }
                a.checked_div(b).map(Value::Number).ok_or_else(|| too_large(at))
            }
            BinaryOp::Eq | BinaryOp::Ne | BinaryOp::Lt | BinaryOp::Le | BinaryOp::Gt | BinaryOp::Ge => {
                let o = compare(&l, &r).ok_or_else(|| wrong(at, "two values of one type"))?;
                Ok(Value::Boolean(match op {
                    BinaryOp::Eq => o == Ordering::Equal,
                    BinaryOp::Ne => o != Ordering::Equal,
                    BinaryOp::Lt => o == Ordering::Less,
                    BinaryOp::Le => o != Ordering::Greater,
                    BinaryOp::Gt => o == Ordering::Greater,
                    _ => o != Ordering::Less,
                }))
            }
            BinaryOp::Concat | BinaryOp::And | BinaryOp::Or => unreachable!("handled above"),
        }
    }

    fn call(&self, name: &str, args: &[Expr], at: usize) -> Result<Value, FormulaError> {
        // The conditional functions read only the arguments they need.
        match name {
            "IF" => {
                return match self.value(&args[0])? {
                    Value::Boolean(true) => self.value(&args[1]),
                    _ => args.get(2).map_or(Ok(Value::Null), |e| self.value(e)),
                };
            }
            "IFS" => {
                let n = args.len();
                for pair in args[..n - 1].chunks(2) {
                    if self.value(&pair[0])? == Value::Boolean(true) {
                        return self.value(&pair[1]);
                    }
                }
                return self.value(&args[n - 1]);
            }
            "SWITCH" => {
                let n = args.len();
                let x = self.value(&args[0])?;
                if !x.is_null() {
                    for pair in args[1..n - 1].chunks(2) {
                        if compare(&x, &self.value(&pair[0])?) == Some(Ordering::Equal) {
                            return self.value(&pair[1]);
                        }
                    }
                }
                return self.value(&args[n - 1]);
            }
            "COALESCE" => {
                for a in args {
                    let v = self.value(a)?;
                    if !v.is_null() {
                        return Ok(v);
                    }
                }
                return Ok(Value::Null);
            }
            _ => {}
        }
        // A list stands for the values it holds.
        if let ("IN", Some(x)) = (name, args.first()) {
            let x = self.value(x)?;
            if x.is_null() {
                return Ok(Value::Null);
            }
            for a in &args[1..] {
                let found = match a {
                    Expr::Parameter { holds: Some(h), .. } => h.values.iter().any(|c| compare(&x, c) == Some(Ordering::Equal)),
                    _ => compare(&x, &self.value(a)?) == Some(Ordering::Equal),
                };
                if found {
                    return Ok(Value::Boolean(true));
                }
            }
            return Ok(Value::Boolean(false));
        }
        let v = args.iter().map(|a| self.value(a)).collect::<Result<Vec<_>, _>>()?;
        let arg_at = |i: usize| args.get(i).map_or(at, start);
        let text = |i: usize| -> Result<Option<&str>, FormulaError> {
            match &v[i] {
                Value::Null => Ok(None),
                Value::Text(t) => Ok(Some(t.as_str())),
                _ => Err(wrong(arg_at(i), "text")),
            }
        };
        let number = |i: usize| -> Result<Option<Dec>, FormulaError> {
            match &v[i] {
                Value::Null => Ok(None),
                Value::Number(d) => Ok(Some(*d)),
                _ => Err(wrong(arg_at(i), "a number")),
            }
        };
        let whole = |i: usize| -> Result<Option<i64>, FormulaError> {
            number(i)?.map(|d| d.trunc().and_then(Dec::to_i64).ok_or_else(|| too_large(arg_at(i)))).transpose()
        };
        let day = |i: usize| -> Result<Option<i64>, FormulaError> {
            match &v[i] {
                Value::Null => Ok(None),
                Value::Date(d) => Ok(Some(*d)),
                _ => Err(wrong(arg_at(i), "a date")),
            }
        };
        let num = |n: i64| Value::Number(Dec::from_i64(n));
        let unit = |i: usize| -> String { text(i).ok().flatten().unwrap_or("day").to_ascii_lowercase() };
        // A function of one value that is NULL is NULL.
        macro_rules! or_null {
            ($e:expr) => {
                match $e {
                    Some(x) => x,
                    None => return Ok(Value::Null),
                }
            };
        }
        Ok(match name {
            "ISNULL" => Value::Boolean(v[0].is_null()),
            "NULLIF" => {
                if compare(&v[0], &v[1]) == Some(Ordering::Equal) {
                    Value::Null
                } else {
                    v[0].clone()
                }
            }
            "LEN" => num(or_null!(text(0)?).chars().count() as i64),
            "UPPER" => Value::Text(or_null!(text(0)?).to_uppercase()),
            "LOWER" => Value::Text(or_null!(text(0)?).to_lowercase()),
            "TRIM" => Value::Text(or_null!(text(0)?).split_whitespace().collect::<Vec<_>>().join(" ")),
            "PROPER" => {
                let t = or_null!(text(0)?);
                let mut out = String::with_capacity(t.len());
                let mut start_of_word = true;
                for c in t.chars() {
                    if c.is_alphanumeric() {
                        if start_of_word {
                            out.extend(c.to_uppercase());
                        } else {
                            out.extend(c.to_lowercase());
                        }
                        start_of_word = false;
                    } else {
                        out.push(c);
                        start_of_word = c != '\'';
                    }
                }
                Value::Text(out)
            }
            "LEFT" | "RIGHT" => {
                let t = or_null!(text(0)?);
                let n = or_null!(whole(1)?);
                if n < 0 {
                    return Err(FormulaError::new(arg_at(1), format!("{name} takes 0 or more characters.")));
                }
                let chars: Vec<char> = t.chars().collect();
                let n = (n as usize).min(chars.len());
                Value::Text(if name == "LEFT" { chars[..n].iter().collect() } else { chars[chars.len() - n..].iter().collect() })
            }
            "MID" => {
                let t = or_null!(text(0)?);
                let (s, n) = (or_null!(whole(1)?), or_null!(whole(2)?));
                if s < 1 || n < 0 {
                    return Err(FormulaError::new(at, "MID starts at character 1 or later and takes 0 or more characters."));
                }
                Value::Text(t.chars().skip(s as usize - 1).take(n as usize).collect())
            }
            "REPLACE" => {
                let (t, find, with) = (or_null!(text(0)?), or_null!(text(1)?), or_null!(text(2)?));
                if find.is_empty() {
                    return Err(FormulaError::new(arg_at(1), "REPLACE needs something to find."));
                }
                Value::Text(t.replace(find, with))
            }
            "CONTAINS" => Value::Boolean(or_null!(text(0)?).contains(or_null!(text(1)?))),
            "STARTSWITH" => Value::Boolean(or_null!(text(0)?).starts_with(or_null!(text(1)?))),
            "ENDSWITH" => Value::Boolean(or_null!(text(0)?).trim_end().ends_with(or_null!(text(1)?))),
            "CONCAT" => Value::Text(v.iter().map(joined).collect()),
            "TEXT" => v[0].to_text().map(Value::Text).unwrap_or(Value::Null),
            "SPLIT" => {
                let (t, sep, k) = (or_null!(text(0)?), or_null!(text(1)?), or_null!(whole(2)?));
                if sep.is_empty() {
                    return Err(FormulaError::new(arg_at(1), "SPLIT needs a separator, such as \",\"."));
                }
                if k < 1 {
                    return Err(FormulaError::new(arg_at(2), "SPLIT's parts are counted from 1."));
                }
                t.split(sep).nth(k as usize - 1).map(|p| Value::Text(p.to_string())).unwrap_or(Value::Null)
            }
            "ROUND" => {
                let x = or_null!(number(0)?);
                let places = if v.len() > 1 { or_null!(whole(1)?) } else { 0 };
                if !(-18..=18).contains(&places) {
                    return Err(FormulaError::new(arg_at(1), "ROUND keeps between -18 and 18 places."));
                }
                Value::Number(x.round(places as i32).ok_or_else(|| too_large(at))?)
            }
            "FLOOR" => Value::Number(or_null!(number(0)?).floor().ok_or_else(|| too_large(at))?),
            "CEILING" => Value::Number(or_null!(number(0)?).ceiling().ok_or_else(|| too_large(at))?),
            "ABS" => Value::Number(or_null!(number(0)?).abs().ok_or_else(|| too_large(at))?),
            "MIN" | "MAX" => {
                let mut best: Option<&Value> = None;
                for x in v.iter().filter(|x| !x.is_null()) {
                    best = match best {
                        None => Some(x),
                        Some(b) => {
                            let o = compare(x, b).ok_or_else(|| wrong(at, "values of one type"))?;
                            Some(if (name == "MIN") == (o == Ordering::Less) && o != Ordering::Equal { x } else { b })
                        }
                    };
                }
                best.cloned().unwrap_or(Value::Null)
            }
            "MOD" => {
                let (a, b) = (or_null!(number(0)?), or_null!(number(1)?));
                if b.is_zero() {
                    return Err(FormulaError::new(at, "MOD by zero has no remainder."));
                }
                Value::Number(a.modulo(b).ok_or_else(|| too_large(at))?)
            }
            "DIVIDE" => {
                let (a, b) = (or_null!(number(0)?), or_null!(number(1)?));
                if b.is_zero() {
                    Value::Null
                } else {
                    Value::Number(a.checked_div(b).ok_or_else(|| too_large(at))?)
                }
            }
            "NUMBER" => {
                let t: String = or_null!(text(0)?).chars().filter(|c| !c.is_whitespace()).collect();
                Dec::parse(&t).map(Value::Number).unwrap_or(Value::Null)
            }
            "DATE" => {
                let (y, m, d) = (or_null!(whole(0)?), or_null!(whole(1)?), or_null!(whole(2)?));
                date::from_ymd(y, m, d).map(Value::Date).unwrap_or(Value::Null)
            }
            "TODAY" => Value::Date(self.ctx.today),
            "YEAR" => num(date::to_ymd(or_null!(day(0)?)).0),
            "MONTH" => num(date::to_ymd(or_null!(day(0)?)).1),
            "DAY" => num(date::to_ymd(or_null!(day(0)?)).2),
            "QUARTER" => num((date::to_ymd(or_null!(day(0)?)).1 - 1) / 3 + 1),
            "WEEKDAY" => num(date::weekday(or_null!(day(0)?))),
            "MONTHNAME" => Value::Text(date::month_name(date::to_ymd(or_null!(day(0)?)).1).to_string()),
            "FISCALQUARTER" => {
                let (d, first) = (or_null!(day(0)?), or_null!(whole(1)?));
                if !(1..=12).contains(&first) {
                    return Err(FormulaError::new(arg_at(1), "FISCALQUARTER's first month is 1 to 12."));
                }
                num((date::to_ymd(d).1 - first).rem_euclid(12) / 3 + 1)
            }
            "DATEADD" => {
                let (d, n) = (or_null!(day(0)?), or_null!(whole(1)?));
                let moved = match unit(2).as_str() {
                    "day" => d.checked_add(n),
                    "week" => n.checked_mul(7).and_then(|k| d.checked_add(k)),
                    "month" => date::add_months(d, n),
                    "quarter" => n.checked_mul(3).and_then(|k| date::add_months(d, k)),
                    _ => n.checked_mul(12).and_then(|k| date::add_months(d, k)),
                };
                moved.filter(|x| date::to_ymd(*x).0 <= 9999).map(Value::Date).unwrap_or(Value::Null)
            }
            "DATEDIFF" => {
                let (a, b) = (or_null!(day(0)?), or_null!(day(1)?));
                num(match unit(2).as_str() {
                    "day" => b - a,
                    "week" => (b - a) / 7,
                    "month" => date::months_between(a, b),
                    "quarter" => date::months_between(a, b) / 3,
                    _ => date::months_between(a, b) / 12,
                })
            }
            "DATEVALUE" => date::parse(or_null!(text(0)?)).map(Value::Date).unwrap_or(Value::Null),
            other => return Err(FormulaError::new(at, format!("There is no function {other}."))),
        })
    }
}
