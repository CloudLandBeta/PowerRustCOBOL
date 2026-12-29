// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A dashboard page as it prints, in the player (spec 117 §12): the sheets are [`cobolt_insight_draw::board`]'s.
//!
//! Nothing is asked of the Backend: the sheets show the answers the host already has, under the reader's selection.

use cobolt_insight::model::Page;
use cobolt_insight::paper::data::{BoardData, Kept};
use cobolt_insight_draw::board::Printed;
use serde_json::{json, Value};

use crate::{text_of, Player};

impl Player {
    /// What the visuals of `page` show, as the host has it in `arg`: `{"answers", "messages"}`, by visual.
    pub(crate) fn shown(&self, page: &Page, arg: &Value) -> Result<BoardData, String> {
        fn by_visual<T: serde::de::DeserializeOwned + Default>(v: Option<&Value>) -> Result<T, String> {
            v.map_or_else(|| Ok(T::default()), |v| T::deserialize(v).map_err(|e| format!("What the visuals show cannot be read: {e}")))
        }
        let (cross, slicers) = self.session.filters(&self.doc, page);
        Ok(BoardData::of(Kept { cross, slicers }, by_visual(arg.get("answers"))?, by_visual(arg.get("messages"))?))
    }

    /// Lay the dashboard page of `arg` out on sheets: `{"page", "answers", "messages", "printed", "language"}`, by
    /// visual. Answers `{"sheets", "width", "height", "problems", "credits"}`, as a paper report page's last step.
    pub fn board(&mut self, arg: &Value) -> Result<Value, String> {
        let page = self.doc.page(&text_of(arg, "page")).map_err(|e| e.message)?;
        let data = self.shown(page, arg)?;
        let language = text_of(arg, "language");
        let mut board = Printed::new(page, &language, &cobolt_insight::paper::printed_at(&text_of(arg, "printed"), &language), data)?;
        board.now = text_of(arg, "now");
        board.views = self.session.views.clone();
        board.folded = self.session.folded.clone();
        let said = json!({ "sheets": board.layout.sheets.len(), "width": board.layout.width, "height": board.layout.height, "problems": [], "credits": [] });
        self.sheets.board = Some(board);
        Ok(said)
    }
}
