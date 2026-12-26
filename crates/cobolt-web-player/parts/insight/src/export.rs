// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The page's data as files the reader keeps (spec 117 §12.7, §13).
//!
//! Nothing is asked of the Backend: the files hold what the page shows, which the Backend answered this reader.

use cobolt_insight::export::{files, left_out, of_board, of_rows, Format};
use serde_json::{json, Value};

use crate::{paper, text_of, version_of, Player};

impl Player {
    /// The page of `arg` in a format: `{"page", "version", "format", "answers", "messages"}`, the last two by visual, as
    /// [`Player::board`] has them. Answers `{"files": [{"name", "text"}], "problems"}`: a problem is what is not in them.
    pub fn export(&self, arg: &Value) -> Result<Value, String> {
        let word = text_of(arg, "format");
        let format = Format::named(&word).ok_or_else(|| format!("{word} is not a format of data."))?;
        let page = self.doc.page(&text_of(arg, "page")).map_err(|e| e.message)?;
        let (tables, problems) = if page.paper.is_some() {
            let rows = self.sheets.rows(&page.id).ok_or("The rows of this page are still being read.")?;
            let fields = paper::query(page).and_then(|q| self.doc.fields.get(q)).map_or(&[][..], Vec::as_slice);
            (vec![of_rows(page, fields, rows)], Vec::new())
        } else {
            let data = self.shown(page, arg)?;
            let problems = left_out(page, &data);
            let tables = of_board(&self.doc, page, &data);
            if tables.is_empty() {
                return Err(problems.into_iter().next().unwrap_or_else(|| "This page has no data to export.".into()));
            }
            (tables, problems)
        };
        let (id, extension) = (&self.doc.insight.id, word.to_ascii_lowercase());
        let name = |part: Option<String>| [Some(id.clone()), Some(page.id.clone()), part].into_iter().flatten().collect::<Vec<_>>().join("-");
        let made: Vec<Value> = files(format, &self.doc, &version_of(arg), page, &tables).into_iter().map(|(part, text)| json!({ "name": format!("{}.{extension}", name(part)), "text": text })).collect();
        Ok(json!({ "files": made, "problems": problems }))
    }
}
