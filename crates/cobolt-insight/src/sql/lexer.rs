// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Tokens of the §7.4 grammar, with their line and column.

use super::{Dialect, Reason, Refusal};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Tok {
    /// A name; `quoted` when written `"name"`, which is never a keyword.
    Ident { text: String, quoted: bool },
    Text(String),
    Number(String),
    /// Punctuation and operators, as written (`,` `.` `(` `)` `=` `*` `;` `[`
    /// `]` `<<` `>>` `<` `<=` `>` `>=` `<>` `!=` `+` `-` `/` `||` `?` `{` `}` `:` `@`).
    Sym(&'static str),
    End,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Token {
    pub tok: Tok,
    pub line: u32,
    pub column: u32,
}

impl Token {
    /// The keyword this token spells, upper case; `None` for a quoted name or
    /// anything else.
    pub fn keyword(&self) -> Option<String> {
        match &self.tok {
            Tok::Ident { text, quoted: false } => Some(text.to_ascii_uppercase()),
            _ => None,
        }
    }

    pub fn is_kw(&self, kw: &str) -> bool {
        matches!(&self.tok, Tok::Ident { text, quoted: false } if text.eq_ignore_ascii_case(kw))
    }

    pub fn is(&self, sym: &str) -> bool {
        matches!(self.tok, Tok::Sym(s) if s == sym)
    }
}

pub(super) fn refuse(reason: Reason, message: impl Into<String>, line: u32, column: u32) -> Refusal {
    Refusal { reason, message: message.into(), line, column }
}

const SYMS: [&str; 26] = [
    "<<", ">>", "<=", ">=", "<>", "!=", "||", ",", ".", "(", ")", "=", "*", ";", "[", "]", "<", ">", "+", "-", "/",
    "?", "{", "}", ":", "@",
];

pub(super) fn lex(text: &str, dialect: Dialect) -> Result<Vec<Token>, Refusal> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let (mut i, mut line, mut col) = (0usize, 1u32, 1u32);

    // Advances over `n` characters, keeping line and column.
    let step = |i: &mut usize, line: &mut u32, col: &mut u32, n: usize| {
        for _ in 0..n {
            if chars.get(*i) == Some(&'\n') {
                *line += 1;
                *col = 1;
            } else {
                *col += 1;
            }
            *i += 1;
        }
    };

    while i < chars.len() {
        let c = chars[i];
        let (l, k) = (line, col);
        if c.is_whitespace() {
            step(&mut i, &mut line, &mut col, 1);
            continue;
        }
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                step(&mut i, &mut line, &mut col, 1);
            }
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            step(&mut i, &mut line, &mut col, 2);
            loop {
                if i >= chars.len() {
                    return Err(refuse(Reason::Syntax, "A comment opened with /* is not closed with */.", l, k));
                }
                if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                    step(&mut i, &mut line, &mut col, 2);
                    break;
                }
                step(&mut i, &mut line, &mut col, 1);
            }
            continue;
        }
        if c == '\'' {
            // 'text', with '' for a quote inside.
            let mut s = String::new();
            step(&mut i, &mut line, &mut col, 1);
            loop {
                match chars.get(i) {
                    None => return Err(refuse(Reason::Syntax, "A text value opened with ' is not closed.", l, k)),
                    Some('\'') if chars.get(i + 1) == Some(&'\'') => {
                        s.push('\'');
                        step(&mut i, &mut line, &mut col, 2);
                    }
                    Some('\'') => {
                        step(&mut i, &mut line, &mut col, 1);
                        break;
                    }
                    Some(&ch) => {
                        s.push(ch);
                        step(&mut i, &mut line, &mut col, 1);
                    }
                }
            }
            out.push(Token { tok: Tok::Text(s), line: l, column: k });
            continue;
        }
        if c == '`' && dialect == Dialect::Partiql {
            return Err(refuse(
                Reason::BagLiteral,
                "Ion literals (`…`) are refused. Write the value in single quotes: 'value'.",
                l,
                k,
            ));
        }
        if dialect.quotes_names_with(c) {
            let close = c;
            let mut s = String::new();
            step(&mut i, &mut line, &mut col, 1);
            loop {
                match chars.get(i) {
                    None => return Err(refuse(Reason::Syntax, format!("A name opened with {close} is not closed."), l, k)),
                    Some(&ch) if ch == close && chars.get(i + 1) == Some(&close) => {
                        s.push(close);
                        step(&mut i, &mut line, &mut col, 2);
                    }
                    Some(&ch) if ch == close => {
                        step(&mut i, &mut line, &mut col, 1);
                        break;
                    }
                    Some(&ch) => {
                        s.push(ch);
                        step(&mut i, &mut line, &mut col, 1);
                    }
                }
            }
            if s.is_empty() {
                return Err(refuse(Reason::Syntax, "A quoted name is empty.", l, k));
            }
            out.push(Token { tok: Tok::Ident { text: s, quoted: true }, line: l, column: k });
            continue;
        }
        if c.is_ascii_digit() {
            let start = i;
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.') {
                step(&mut i, &mut line, &mut col, 1);
            }
            out.push(Token { tok: Tok::Number(chars[start..i].iter().collect()), line: l, column: k });
            continue;
        }
        if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$') {
                step(&mut i, &mut line, &mut col, 1);
            }
            out.push(Token { tok: Tok::Ident { text: chars[start..i].iter().collect(), quoted: false }, line: l, column: k });
            continue;
        }
        let rest: String = chars[i..chars.len().min(i + 2)].iter().collect();
        if let Some(sym) = SYMS.iter().find(|s| rest.starts_with(**s)) {
            step(&mut i, &mut line, &mut col, sym.chars().count());
            out.push(Token { tok: Tok::Sym(sym), line: l, column: k });
            continue;
        }
        return Err(refuse(Reason::Syntax, format!("The character {c} is not part of a query."), l, k));
    }
    out.push(Token { tok: Tok::End, line, column: col });
    Ok(out)
}
