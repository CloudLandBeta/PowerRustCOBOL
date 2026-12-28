// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The formula's words: numbers, text, `[columns]`, names, operators and punctuation, each with where it starts.

use super::FormulaError;
use crate::decimal::Dec;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Number(Dec),
    Text(String),
    Column(String),
    /// `[param:name]`.
    Parameter(String),
    /// A name, in capitals: a function, `TRUE`, `FALSE`, `NULL`, `AND`, `OR`, `NOT`.
    Name(String),
    Op(&'static str),
    LParen,
    RParen,
    Comma,
    End,
}

/// The formula's words, the last one [`Tok::End`].
pub fn lex(text: &str) -> Result<Vec<(Tok, usize)>, FormulaError> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let at = i;
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        if c.is_ascii_digit() || (c == '.' && chars.get(i + 1).is_some_and(char::is_ascii_digit)) {
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                s.push(chars[i]);
                i += 1;
            }
            if i < chars.len() && (chars[i].is_alphabetic() || chars[i] == '_') {
                return Err(FormulaError::new(at, format!("“{s}{}” is not a number. Write a number as digits with an optional fraction, such as 12 or 0.25.", chars[i])));
            }
            let d = Dec::parse(&s).ok_or_else(|| FormulaError::new(at, format!("“{s}” is not a number. Write a number as digits with an optional fraction, such as 12 or 0.25.")))?;
            out.push((Tok::Number(d), at));
            continue;
        }
        match c {
            '"' => {
                let mut s = String::new();
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Err(FormulaError::new(at, "This text has no closing quote. End it with \", and write \"\" for a quote inside it.")),
                        Some('"') if chars.get(i + 1) == Some(&'"') => {
                            s.push('"');
                            i += 2;
                        }
                        Some('"') => {
                            i += 1;
                            break;
                        }
                        Some(ch) => {
                            s.push(*ch);
                            i += 1;
                        }
                    }
                }
                out.push((Tok::Text(s), at));
            }
            '\'' => return Err(FormulaError::new(at, "Text is written in double quotes, such as \"North\".")),
            '[' => {
                let mut s = String::new();
                i += 1;
                loop {
                    match chars.get(i) {
                        None => return Err(FormulaError::new(at, "This column has no closing ]. Write a column as [name].")),
                        Some(']') => {
                            i += 1;
                            break;
                        }
                        Some(ch) => {
                            s.push(*ch);
                            i += 1;
                        }
                    }
                }
                let name = s.trim().to_string();
                if name.is_empty() {
                    return Err(FormulaError::new(at, "[] names no column. Write a column as [name]."));
                }
                let param = name.split_once(':').filter(|(p, _)| p.trim().eq_ignore_ascii_case("param")).map(|(_, n)| n.trim().to_ascii_lowercase());
                out.push((
                    match param {
                        Some(n) if n.is_empty() => return Err(FormulaError::new(at, "[param:] names no parameter. Write one as [param:name].")),
                        Some(n) => Tok::Parameter(n),
                        None => Tok::Column(name),
                    },
                    at,
                ));
            }
            '(' => {
                out.push((Tok::LParen, at));
                i += 1;
            }
            ')' => {
                out.push((Tok::RParen, at));
                i += 1;
            }
            ',' => {
                out.push((Tok::Comma, at));
                i += 1;
            }
            '+' | '-' | '*' | '/' | '&' | '=' => {
                out.push((Tok::Op(match c {
                    '+' => "+",
                    '-' => "-",
                    '*' => "*",
                    '/' => "/",
                    '&' => "&",
                    _ => "=",
                }), at));
                i += 1;
                if c == '=' && chars.get(i) == Some(&'=') {
                    return Err(FormulaError::new(at, "Compare with one =, as in [region] = \"North\"."));
                }
            }
            '<' => {
                let op = match chars.get(i + 1) {
                    Some('=') => "<=",
                    Some('>') => "<>",
                    _ => "<",
                };
                i += op.len();
                out.push((Tok::Op(op), at));
            }
            '>' => {
                let op = if chars.get(i + 1) == Some(&'=') { ">=" } else { ">" };
                i += op.len();
                out.push((Tok::Op(op), at));
            }
            '!' if chars.get(i + 1) == Some(&'=') => return Err(FormulaError::new(at, "“Not equal” is written <>, as in [region] <> \"North\".")),
            c if c.is_alphabetic() || c == '_' => {
                let mut s = String::new();
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    s.push(chars[i]);
                    i += 1;
                }
                out.push((Tok::Name(s.to_uppercase()), at));
            }
            other => return Err(FormulaError::new(at, format!("“{other}” has no meaning in a formula. Columns are written [name], text \"in quotes\", and the operators are + - * / & = <> < <= > >= AND OR NOT."))),
        }
    }
    out.push((Tok::End, chars.len()));
    Ok(out)
}
