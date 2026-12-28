// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The tokens of §12.4: `{invoice_no}`, `{page}` of `{pages}`. `{{` and `}}` write a brace.

/// A piece of a text with tokens.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Part {
    Text(String),
    Token(Token),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    Page,
    Pages,
    /// The sheet's number within its group.
    GroupPage,
    GroupPages,
    Printed,
    User,
    Access,
    Insight,
    Rows,
    /// `{param:region}`: what a parameter of the insight holds, or its list.
    Parameter(String),
    /// Any other name is a field of the row.
    Field(String),
}

impl Token {
    fn of(name: &str) -> Token {
        match name {
            "page" => Token::Page,
            "pages" => Token::Pages,
            "gpage" => Token::GroupPage,
            "gpages" => Token::GroupPages,
            "printed" => Token::Printed,
            "user" => Token::User,
            "access" => Token::Access,
            "insight" => Token::Insight,
            "rows" => Token::Rows,
            _ => match name.strip_prefix("param:") {
                Some(p) => Token::Parameter(p.trim().to_owned()),
                None => Token::Field(name.to_owned()),
            },
        }
    }

    /// Whether its value is known only when every sheet is laid out.
    pub fn is_sheet(&self) -> bool {
        matches!(self, Token::Page | Token::Pages | Token::GroupPage | Token::GroupPages)
    }
}

/// Reads a text. A brace that opens no token is an error, which says where.
pub fn parse(text: &str) -> Result<Vec<Part>, String> {
    let mut parts = Vec::new();
    let mut plain = String::new();
    let mut rest = text;
    while let Some(at) = rest.find(['{', '}']) {
        plain.push_str(&rest[..at]);
        let brace = &rest[at..=at];
        rest = &rest[at + 1..];
        if let Some(after) = rest.strip_prefix(brace) {
            plain.push_str(brace);
            rest = after;
        } else if brace == "}" {
            return Err("A } closes no token. Write }} for the character itself.".into());
        } else {
            let end = rest.find('}').ok_or("A { opens a token that no } closes. Write {{ for the character itself.")?;
            if !plain.is_empty() {
                parts.push(Part::Text(std::mem::take(&mut plain)));
            }
            parts.push(Part::Token(Token::of(rest[..end].trim())));
            rest = &rest[end + 1..];
        }
    }
    plain.push_str(rest);
    if !plain.is_empty() {
        parts.push(Part::Text(plain));
    }
    Ok(parts)
}
