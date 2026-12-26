// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Asking the insight in words (spec 117 M10): the page's side of [`cobolt_insight::ask`].
//!
//! The reader's question goes to the Backend, whose model answers a plan. The page shows it as a visual of its own above
//! the page's: this reader's, while the page is open. It reads its rows as every visual does, by name and with the page's
//! filters, and [`Player::draw`] draws it, given its plan.

use cobolt_insight::ask::{AskedOf, Plan, Question, Reply};
use cobolt_insight::fields::{FieldKind, Named, Slot};
use cobolt_insight::model::Aggregation;
use cobolt_insight::player::call_frame;
use serde_json::{json, Value};

use crate::{card_look, look, text_of, version_of, visuals, Player};

impl Player {
    /// The frame that asks `{"page", "version", "question"}`. A question that is none is said here, before anything is sent.
    pub fn ask(&self, arg: &Value) -> Result<String, String> {
        let q = Question::from_json(&json!({ "question": text_of(arg, "question") }).to_string())?;
        Ok(call_frame(&self.doc.ask_record(&text_of(arg, "page"), &version_of(arg), &q.question)))
    }

    /// The visual of `{"page", "version", "visual", "plan"}`, `visual` being what the page calls it: how its card looks,
    /// what it shows in words, and the frame that asks its rows with the page's filters, by themselves too (`filters`) so
    /// that the page asks again only when they changed.
    pub fn asked(&self, arg: &Value) -> Result<Value, String> {
        let page = self.doc.page(&text_of(arg, "page")).map_err(|e| e.message)?;
        let plan = plan_of(arg)?.ok_or("The request has no plan.")?;
        plan.check(&self.doc.fields)?;
        let mut v = plan.visual();
        v.id = text_of(arg, "visual");
        let (cross, slicers) = self.session.filters(&self.doc, page);
        let (filters, notes) = self.doc.filters(&v, &slicers, &cross);
        let theme = &self.doc.insight.theme;
        let sent = AskedOf { plan, filters };
        Ok(json!({
            "colors": visuals::Paint::of(theme, &v).colors(),
            "look": card_look(&look::resolve(theme, None), &v),
            "shows": self.shows(&sent.plan),
            "notes": notes,
            "filters": sent.filters.to_json(),
            "frame": call_frame(&self.doc.asked_record(&page.id, &version_of(arg), &sent)),
        }))
    }

    /// What a plan shows, by the labels a reader knows: a model chose it, so its reader is told what it chose.
    fn shows(&self, plan: &Plan) -> String {
        let fields = self.doc.fields.get(&plan.query).map(Vec::as_slice).unwrap_or_default();
        let field = |name: &str| fields.iter().find(|f| f.name == name);
        let label = |name: &str| field(name).map_or(name, |f| f.label.as_str()).to_string();
        let measure = |slot: Slot, name: &Option<String>| {
            let name = name.as_deref()?;
            let agg = plan.agg.get(slot.key()).copied().or(match field(name)?.kind() {
                FieldKind::Measure(agg) => Some(agg),
                FieldKind::Dimension => Some(Aggregation::Count),
            })?;
            Some(agg.caption().replacen("{}", &label(name), 1))
        };
        let measures: Vec<String> = [(Slot::Measure, &plan.measure), (Slot::Measure2, &plan.measure2), (Slot::Measure3, &plan.measure3)].into_iter().filter_map(|(s, f)| measure(s, f)).collect();
        let by: Vec<String> = [&plan.dim, &plan.dim2].into_iter().flatten().map(|d| label(d)).collect();
        let mut out = match (measures.is_empty(), by.is_empty()) {
            (_, true) => measures.join(", "),
            (true, false) => by.join(", "),
            (false, false) => format!("{} by {}", measures.join(", "), by.join(" and ")),
        };
        for f in &plan.filters {
            let kept = match (&f.from, &f.to) {
                (Some(a), Some(b)) => format!("{a} to {b}"),
                (Some(a), None) => format!("from {a}"),
                (None, Some(b)) => format!("up to {b}"),
                (None, None) => f.values.join(", "),
            };
            out.push_str(&format!(" · {}: {kept}", label(&f.field)));
        }
        if plan.limit > 0 {
            out.push_str(&format!(" · the first {}", plan.limit));
        }
        out
    }
}

/// The `plan` of an argument, if it has one.
pub(crate) fn plan_of(arg: &Value) -> Result<Option<Plan>, String> {
    arg.get("plan").filter(|p| !p.is_null()).map(|p| Plan::from_json(&p.to_string())).transpose()
}

/// The answer to a question, read from the `RETURNING` group's JSON: `{"plan": …}`, or `{"cannot": "why"}`.
pub fn read_reply(returning: &str) -> Result<Value, String> {
    let v: Value = serde_json::from_str(returning).map_err(|e| format!("The answer is not JSON: {e}"))?;
    Ok(match Reply::read(&v)? {
        Reply::Plan(p) => json!({ "plan": p }),
        Reply::Cannot(why) => json!({ "cannot": why }),
    })
}
