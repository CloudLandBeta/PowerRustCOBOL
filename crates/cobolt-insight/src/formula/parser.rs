// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The formula's grammar (plan §3.2), by recursive descent, one function per level, lowest precedence first.

use super::lexer::{lex, Tok};
use super::{BinaryOp, Expr, FormulaError, UnaryOp, FUNCTIONS};

/// The longest formula read: a formula is a column's definition, not a program.
pub const MAX_LEN: usize = 4000;

/// How deep parentheses and calls may nest.
const MAX_DEPTH: usize = 64;

/// A formula, parsed; or what is wrong with it.
pub fn parse(text: &str) -> Result<Expr, FormulaError> {
    if text.chars().count() > MAX_LEN {
        return Err(FormulaError::new(MAX_LEN, format!("A formula is at most {MAX_LEN} characters. Split it over two Calculate columns.")));
    }
    if text.trim().is_empty() {
        return Err(FormulaError::new(0, "The formula is empty. Write a value, a column such as [revenue], or a calculation such as [revenue] - [cost]."));
    }
    let toks = lex(text)?;
    let mut p = Parser { toks, i: 0, depth: 0 };
    let e = p.or()?;
    match p.peek() {
        Tok::End => Ok(e),
        Tok::RParen => Err(FormulaError::new(p.at(), "This ) closes nothing. Remove it, or add the ( it closes.")),
        Tok::Comma => Err(FormulaError::new(p.at(), "A comma separates a function's values, as in ROUND([price], 2); here there is no function.")),
        _ => Err(FormulaError::new(p.at(), "An operator is missing before this. Join values with + - * / & or compare them with = <> < <= > >=.")),
    }
}

struct Parser {
    toks: Vec<(Tok, usize)>,
    i: usize,
    depth: usize,
}

impl Parser {
    fn peek(&self) -> &Tok {
        &self.toks[self.i].0
    }

    fn at(&self) -> usize {
        self.toks[self.i].1
    }

    fn next(&mut self) -> (Tok, usize) {
        let t = self.toks[self.i].clone();
        if self.i < self.toks.len() - 1 {
            self.i += 1;
        }
        t
    }

    fn is_name(&self, word: &str) -> bool {
        matches!(self.peek(), Tok::Name(n) if n == word)
    }

    fn deeper(&mut self, at: usize) -> Result<(), FormulaError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(FormulaError::new(at, format!("The formula nests more than {MAX_DEPTH} levels. Split it over two Calculate columns.")));
        }
        Ok(())
    }

    fn or(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.and()?;
        while self.is_name("OR") {
            let (_, at) = self.next();
            let right = self.and()?;
            left = Expr::Binary { op: BinaryOp::Or, left: Box::new(left), right: Box::new(right), at };
        }
        Ok(left)
    }

    fn and(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.not()?;
        while self.is_name("AND") {
            let (_, at) = self.next();
            let right = self.not()?;
            left = Expr::Binary { op: BinaryOp::And, left: Box::new(left), right: Box::new(right), at };
        }
        Ok(left)
    }

    fn not(&mut self) -> Result<Expr, FormulaError> {
        if self.is_name("NOT") {
            let (_, at) = self.next();
            self.deeper(at)?;
            let e = self.not()?;
            self.depth -= 1;
            return Ok(Expr::Unary { op: UnaryOp::Not, expr: Box::new(e), at });
        }
        self.compare()
    }

    fn compare(&mut self) -> Result<Expr, FormulaError> {
        let left = self.concat()?;
        let op = match self.peek() {
            Tok::Op("=") => BinaryOp::Eq,
            Tok::Op("<>") => BinaryOp::Ne,
            Tok::Op("<") => BinaryOp::Lt,
            Tok::Op("<=") => BinaryOp::Le,
            Tok::Op(">") => BinaryOp::Gt,
            Tok::Op(">=") => BinaryOp::Ge,
            _ => return Ok(left),
        };
        let (_, at) = self.next();
        let right = self.concat()?;
        if matches!(self.peek(), Tok::Op("=" | "<>" | "<" | "<=" | ">" | ">=")) {
            return Err(FormulaError::new(self.at(), "Two comparisons in a row compare a TRUE or FALSE with a value. Join them with AND, as in [x] > 1 AND [x] < 5."));
        }
        Ok(Expr::Binary { op, left: Box::new(left), right: Box::new(right), at })
    }

    fn concat(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.add()?;
        while matches!(self.peek(), Tok::Op("&")) {
            let (_, at) = self.next();
            let right = self.add()?;
            left = Expr::Binary { op: BinaryOp::Concat, left: Box::new(left), right: Box::new(right), at };
        }
        Ok(left)
    }

    fn add(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.mul()?;
        loop {
            let op = match self.peek() {
                Tok::Op("+") => BinaryOp::Add,
                Tok::Op("-") => BinaryOp::Sub,
                _ => return Ok(left),
            };
            let (_, at) = self.next();
            let right = self.mul()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right), at };
        }
    }

    fn mul(&mut self) -> Result<Expr, FormulaError> {
        let mut left = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Op("*") => BinaryOp::Mul,
                Tok::Op("/") => BinaryOp::Div,
                _ => return Ok(left),
            };
            let (_, at) = self.next();
            let right = self.unary()?;
            left = Expr::Binary { op, left: Box::new(left), right: Box::new(right), at };
        }
    }

    fn unary(&mut self) -> Result<Expr, FormulaError> {
        if matches!(self.peek(), Tok::Op("-")) {
            let (_, at) = self.next();
            self.deeper(at)?;
            let e = self.unary()?;
            self.depth -= 1;
            return Ok(Expr::Unary { op: UnaryOp::Neg, expr: Box::new(e), at });
        }
        if matches!(self.peek(), Tok::Op("+")) {
            self.next();
            return self.unary();
        }
        self.atom()
    }

    fn atom(&mut self) -> Result<Expr, FormulaError> {
        let (tok, at) = self.next();
        match tok {
            Tok::Number(d) => Ok(Expr::Number(d)),
            Tok::Text(t) => Ok(Expr::Text(t)),
            Tok::Column(name) => Ok(Expr::Column { name, at }),
            Tok::Parameter(name) => Ok(Expr::Parameter { name, holds: None, at }),
            Tok::LParen => {
                self.deeper(at)?;
                let e = self.or()?;
                self.depth -= 1;
                if !matches!(self.peek(), Tok::RParen) {
                    return Err(FormulaError::new(self.at(), "A ( is not closed. Add the ) that closes it."));
                }
                self.next();
                Ok(e)
            }
            Tok::Name(n) if n == "TRUE" => Ok(Expr::Boolean(true)),
            Tok::Name(n) if n == "FALSE" => Ok(Expr::Boolean(false)),
            Tok::Name(n) if n == "NULL" => Ok(Expr::Null),
            Tok::Name(n) if matches!(self.peek(), Tok::LParen) => self.call(n, at),
            Tok::Name(n) if ["AND", "OR", "NOT"].contains(&n.as_str()) => Err(FormulaError::new(at, format!("{n} needs a value before it{}.", if n == "NOT" { "" } else { " and after it" }))),
            Tok::Name(n) => Err(FormulaError::new(
                at,
                if FUNCTIONS.contains(&n.as_str()) {
                    format!("{n} is a function: write its values in parentheses, as {n}(…).")
                } else {
                    format!("“{n}” is not a column or a function. Write a column in brackets, as [{}].", n.to_lowercase())
                },
            )),
            Tok::End => Err(FormulaError::new(at, "The formula ends where a value is needed: a number, \"text\", a [column] or a function.")),
            Tok::RParen => Err(FormulaError::new(at, "A value is missing before this ).")),
            Tok::Comma => Err(FormulaError::new(at, "A value is missing before this comma.")),
            Tok::Op(op) => Err(FormulaError::new(at, format!("A value is missing before {op}."))),
        }
    }

    fn call(&mut self, name: String, at: usize) -> Result<Expr, FormulaError> {
        if !FUNCTIONS.contains(&name.as_str()) {
            let near = nearest(&name);
            return Err(FormulaError::new(
                at,
                match near {
                    Some(n) => format!("There is no function {name}. Did you mean {n}?"),
                    None => format!("There is no function {name}. The Guide lists the functions a formula may use."),
                },
            ));
        }
        self.deeper(at)?;
        self.next(); // (
        let mut args = Vec::new();
        if matches!(self.peek(), Tok::RParen) {
            self.next();
        } else {
            loop {
                args.push(self.or()?);
                match self.peek() {
                    Tok::Comma => {
                        self.next();
                    }
                    Tok::RParen => {
                        self.next();
                        break;
                    }
                    _ => return Err(FormulaError::new(self.at(), format!("{name}( is not closed. Separate its values with commas and end them with )."))),
                }
            }
        }
        self.depth -= 1;
        Ok(Expr::Call { name, args, at })
    }
}

/// The catalogue's name nearest to `name`, when it is close enough to be a slip of the keyboard.
fn nearest(name: &str) -> Option<&'static str> {
    fn distance(a: &str, b: &str) -> usize {
        let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
        let mut prev: Vec<usize> = (0..=b.len()).collect();
        for (i, ca) in a.iter().enumerate() {
            let mut cur = vec![i + 1];
            for (j, cb) in b.iter().enumerate() {
                cur.push((prev[j] + usize::from(ca != cb)).min(prev[j + 1] + 1).min(cur[j] + 1));
            }
            prev = cur;
        }
        prev[b.len()]
    }
    let known = [("SUBSTRING", "MID"), ("SUBSTR", "MID"), ("LENGTH", "LEN"), ("CONCATENATE", "CONCAT"), ("UCASE", "UPPER"), ("LCASE", "LOWER"), ("NVL", "COALESCE"), ("IFNULL", "COALESCE"), ("ISBLANK", "ISNULL"), ("NOW", "TODAY"), ("CEIL", "CEILING"), ("DATEDIF", "DATEDIFF"), ("EDATE", "DATEADD"), ("VALUE", "NUMBER")];
    if let Some((_, to)) = known.iter().find(|(from, _)| *from == name) {
        return Some(to);
    }
    FUNCTIONS.iter().map(|f| (distance(name, f), *f)).filter(|(d, f)| *d <= 2 && *d < f.len()).min().map(|(_, f)| f)
}
