// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **A menu of the IDE is never taller than 70% of its window; past that its items scroll inside the box** (operator,
//! 2026-12-26). egui's own menus grow with their items and run off the bottom of the window. Every menu, submenu and
//! right-click menu of the IDE opens through this trait; `every_menu_of_the_ide_is_capped` holds the sources to it.

use egui::{vec2, Frame, InnerResponse, Rect, Response, ScrollArea, Ui, WidgetText};

/// The tallest a menu may be, frame included, as a part of the window's height.
const TALLEST: f32 = 0.7;

/// `content` in a box that scrolls once the menu would pass [`TALLEST`].
fn scrolled<R>(ui: &mut Ui, content: impl FnOnce(&mut Ui) -> R) -> R {
    let frame = Frame::menu(ui.style()).total_margin().sum().y;
    let tallest = ui.ctx().content_rect().height() * TALLEST - frame;
    // egui gives any popup 400 points, whatever the window: too much for a small one, too little for a tall one.
    ui.set_max_height(tallest);
    // The bar is seen before the pointer is on the menu, so a cut list reads as one.
    ui.spacing_mut().scroll.dormant_handle_opacity = 0.6;
    ScrollArea::vertical().max_height(tallest).show(ui, content).inner
}

pub trait CappedMenu {
    /// [`Ui::menu_button`] with the height limit.
    fn capped_menu_button<R>(&mut self, title: impl Into<WidgetText>, content: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>>;
}

impl CappedMenu for Ui {
    fn capped_menu_button<R>(&mut self, title: impl Into<WidgetText>, content: impl FnOnce(&mut Ui) -> R) -> InnerResponse<Option<R>> {
        let title = title.into();
        // egui opens a submenu when the pointer is over its row, also where the row is scrolled out of the box.
        let row = Rect::from_min_size(self.cursor().min, vec2(1.0, self.spacing().interact_size.y));
        if egui::containers::menu::is_in_menu(self) && !self.clip_rect().intersects(row) {
            return self.add_enabled_ui(false, |ui| ui.menu_button(title, |ui| scrolled(ui, content))).inner;
        }
        self.menu_button(title, |ui| scrolled(ui, content))
    }
}

pub trait CappedContextMenu {
    /// [`Response::context_menu`] with the height limit.
    fn capped_context_menu(&self, content: impl FnOnce(&mut Ui)) -> Option<InnerResponse<()>>;
}

impl CappedContextMenu for Response {
    fn capped_context_menu(&self, content: impl FnOnce(&mut Ui)) -> Option<InnerResponse<()>> {
        self.context_menu(|ui| scrolled(ui, content))
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    use super::*;

    /// A window with a menu bar whose menu has a submenu of `rows` rows, and a label with a right-click menu as long.
    struct Rig {
        ctx: egui::Context,
        rows: usize,
        window: f32,
        time: f64,
        /// Where the menu's button, the submenu's row and the label were drawn.
        at: Cell<[Rect; 3]>,
        /// The rows of the open list as drawn, the box that holds them, and the row clicked.
        drawn: RefCell<Vec<Rect>>,
        clip: Cell<Rect>,
        layer: Cell<Option<egui::LayerId>>,
        clicked: Cell<Option<usize>>,
    }

    impl Rig {
        fn new(window: f32, rows: usize) -> Self {
            let none = Rect::NOTHING;
            Self { ctx: egui::Context::default(), rows, window, time: 0.0, at: Cell::new([none; 3]), drawn: RefCell::default(), clip: Cell::new(none), layer: Cell::new(None), clicked: Cell::new(None) }
        }

        fn list(&self, ui: &mut Ui) {
            self.clip.set(ui.clip_rect());
            self.layer.set(Some(ui.layer_id()));
            for i in 0..self.rows {
                let row = ui.button(format!("Row {i}"));
                self.drawn.borrow_mut().push(row.rect);
                if row.clicked() {
                    self.clicked.set(Some(i));
                    ui.close();
                }
            }
        }

        fn frame(&mut self, events: Vec<Event>) {
            self.time += 0.1;
            self.drawn.borrow_mut().clear();
            let window = Rect::from_min_size(Pos2::ZERO, vec2(900.0, self.window));
            let input = RawInput { screen_rect: Some(window), time: Some(self.time), events, ..Default::default() };
            let (ctx, this) = (self.ctx.clone(), &*self);
            let mut shown = ctx.run_ui(input, |ui| {
                let mut at = this.at.get();
                egui::MenuBar::new().ui(ui, |ui| {
                    let menu = ui.capped_menu_button("Menu", |ui| {
                        at[1] = ui.capped_menu_button("Long", |ui| this.list(ui)).response.rect;
                    });
                    at[0] = menu.response.rect;
                });
                let label = ui.add(egui::Label::new("Right-click").sense(egui::Sense::click()));
                label.capped_context_menu(|ui| this.list(ui));
                at[2] = label.rect;
                this.at.set(at);
            });
            shown.textures_delta.clear();
        }

        fn click(&mut self, at: Pos2, button: PointerButton) {
            self.frame(vec![Event::PointerMoved(at)]);
            for pressed in [true, false] {
                self.frame(vec![Event::PointerButton { pos: at, button, pressed, modifiers: Modifiers::NONE }]);
            }
            self.settle();
        }

        fn settle(&mut self) {
            for _ in 0..4 {
                self.frame(vec![]);
            }
        }

        /// The submenu, opened from the bar as a person does.
        fn open(window: f32, rows: usize) -> Self {
            let mut rig = Self::new(window, rows);
            rig.settle();
            rig.click(rig.at.get()[0].center(), PointerButton::Primary);
            rig.click(rig.at.get()[1].center(), PointerButton::Primary);
            rig
        }

        /// The height of the open list's box, frame included.
        fn height(&self) -> f32 {
            let menu = self.layer.get().expect("a menu is open");
            self.ctx.memory(|m| m.area_rect(menu.id)).expect("its rectangle").height()
        }
    }

    #[test]
    fn a_long_menu_stops_at_70_percent_and_its_last_row_is_reached_by_scrolling() {
        for window in [400.0, 900.0, 1400.0] {
            let part = Rig::open(window, 80).height() / window;
            assert!((part - TALLEST).abs() < 0.01, "{part} of a window of {window}");
        }
        let mut rig = Rig::open(600.0, 80);
        let last = |rig: &Rig| *rig.drawn.borrow().last().expect("the submenu is open");
        assert!(!rig.clip.get().intersects(last(&rig)), "the last row starts out of the box");

        let inside = rig.drawn.borrow()[2].center();
        rig.frame(vec![Event::PointerMoved(inside)]);
        for _ in 0..40 {
            rig.frame(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: vec2(0.0, -200.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE }]);
        }
        rig.settle();
        assert!(rig.clip.get().contains_rect(last(&rig)), "{:?} is not in {:?}", last(&rig), rig.clip.get());
        rig.click(last(&rig).center(), PointerButton::Primary);
        assert_eq!(rig.clicked.get(), Some(79));
        assert!(rig.drawn.borrow().is_empty(), "the choice closes the menu");
    }

    #[test]
    fn a_short_menu_is_as_tall_as_its_rows() {
        let rig = Rig::open(600.0, 4);
        let rows = rig.drawn.borrow();
        let tall = rows[3].bottom() - rows[0].top();
        assert!((tall..tall + 30.0).contains(&rig.height()), "{} for rows of {tall}", rig.height());
    }

    #[test]
    fn a_right_click_menu_has_the_same_limit() {
        let mut rig = Rig::new(400.0, 80);
        rig.settle();
        rig.click(rig.at.get()[2].center(), PointerButton::Secondary);
        assert_eq!(rig.drawn.borrow().len(), 80);
        assert!((rig.height() / 400.0 - TALLEST).abs() < 0.01, "{}", rig.height());
    }

    /// A menu opened with egui's own call would run off the window again.
    #[test]
    fn every_menu_of_the_ide_is_capped() {
        fn walk(dir: &std::path::Path, bare: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, bare);
                } else if path.extension().is_some_and(|e| e == "rs") && !path.ends_with("capped_menu.rs") {
                    let text = std::fs::read_to_string(&path).unwrap();
                    let found = text.lines().enumerate().filter(|(_, l)| l.contains(".menu_button(") || l.contains(".context_menu("));
                    bare.extend(found.map(|(i, l)| format!("{}:{} {}", path.display(), i + 1, l.trim())));
                }
            }
        }
        let mut bare = Vec::new();
        walk(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut bare);
        assert!(bare.is_empty(), "use capped_menu_button / capped_context_menu:\n{}", bare.join("\n"));
    }
}
