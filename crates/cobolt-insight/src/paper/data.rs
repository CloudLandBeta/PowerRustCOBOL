// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! What a dashboard page prints (spec 117 §12): the answer of each of its visuals, asked one after the other by a host
//! that has no page of its own, a desktop form's Viewer or a batch run. The browser's page has them already.

use std::collections::{BTreeMap, VecDeque};

use serde_json::Value;

use crate::cross::{ready, CrossFilter, Slicer};
use crate::model::Page;
use crate::player::{Answered, PlayerDoc};

/// What a visual says when its filters leave no row.
pub const NO_DATA: &str = "No data for these filters.";

/// The filters a page is read with: the selection made in one of its visuals, and the slicers.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Kept {
    pub cross: Vec<CrossFilter>,
    pub slicers: Vec<Slicer>,
}

/// What each visual of a page shows, by its id.
#[derive(Clone, Debug, Default)]
pub struct BoardData {
    pub kept: Kept,
    pub answers: BTreeMap<String, Answered>,
    /// What a visual says in place of its data.
    pub messages: BTreeMap<String, String>,
    /// The visuals not asked yet, in the page's order, and why the refused ones were.
    waiting: VecDeque<String>,
    refused: Vec<String>,
}

impl BoardData {
    /// `page`, to be asked with the filters `kept`. A visual that cannot ask, for want of a field, says so.
    pub fn start(doc: &PlayerDoc, page: &Page, kept: Kept) -> BoardData {
        let mut data = BoardData { kept, ..BoardData::default() };
        for v in &page.visuals {
            match ready(v, doc.fields_of(v)) {
                Ok(()) => data.waiting.push_back(v.id.clone()),
                Err(e) => {
                    data.messages.insert(v.id.clone(), e.message);
                }
            }
        }
        data
    }

    /// What a page that asked already shows.
    pub fn of(kept: Kept, answers: BTreeMap<String, Answered>, messages: BTreeMap<String, String>) -> BoardData {
        BoardData { kept, answers, messages, ..BoardData::default() }
    }

    /// The `INSIGHT-QUERY` of the next visual, as the page sends it; `None` once every one was asked.
    pub fn ask(&self, doc: &PlayerDoc, page: &Page, version: &str) -> Option<Value> {
        let next = self.waiting.front()?;
        let v = page.visuals.iter().find(|v| v.id == *next)?;
        Some(doc.query_record(page, v, version, &doc.filters(v, &self.kept.slicers, &self.kept.cross).0))
    }

    /// Takes the `INSIGHT-ANSWER` to the last [`BoardData::ask`]. A visual that is refused says why on its card, as on the
    /// screen; when every one is, the page is, with the first reason.
    pub fn answered(&mut self, answer: &Value) -> Result<(), String> {
        let answer = Answered::read(answer).map_err(|e| e.message)?;
        let Some(visual) = self.waiting.pop_front() else { return Ok(()) };
        match answer.status.as_str() {
            "90" => {
                let why = if answer.message.is_empty() { "The data could not be read.".to_owned() } else { answer.message };
                self.refused.push(why.clone());
                self.messages.insert(visual, why);
            }
            "20" => {
                self.messages.insert(visual, NO_DATA.to_owned());
            }
            _ => {
                self.answers.insert(visual, answer);
            }
        }
        if self.waiting.is_empty() && !self.refused.is_empty() && self.refused.len() == self.answers.len() + self.messages.len() {
            return Err(self.refused.swap_remove(0));
        }
        Ok(())
    }

    /// What the visuals of `page` say in place of their data, each with the visual's title: what did not print as asked.
    pub fn said(&self, page: &Page) -> Vec<String> {
        page.visuals.iter().filter_map(|v| self.messages.get(&v.id).filter(|m| *m != NO_DATA).map(|m| format!("{}: {m}", v.title))).collect()
    }

    /// How many rows the visuals show.
    pub fn rows(&self) -> usize {
        self.answers.values().map(|a| a.rows.len()).sum()
    }
}
