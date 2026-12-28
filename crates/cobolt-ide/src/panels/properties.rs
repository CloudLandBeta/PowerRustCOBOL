// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Properties inspector panel — rich, categorised property editor.
//!
//! Groups shown for any selected control:
//!   • Identity    — ID, Type (read-only)
//!   • Geometry    — X, Y, Width, Height, Z order, Anchor
//!   • Appearance  — BackColor, ForeColor, Caption/Text, font, Visible, Enabled, TabOrder
//!   • Data Binding— COBOL data item + format
//!   • Type-specific sections
//!   • Advanced    — Tooltip, Cursor
//!   • Events      — existing bindings + add-new
//!
//! When nothing is selected the panel shows Form Properties.

use crate::capped_menu::CappedContextMenu;
use crate::i18n::Tr;
use crate::panels::data_binding::{
    default_mappings_for_target, default_member_property, visibility_for_control,
    BindingEditorSourceKind, DataBindingVisibility,
};
use cobolt_ast::data::{DataDecl, PicKind};
use cobolt_ast::program::DataSection;
use cobolt_forms::model::{
    AnimKind, AnimRepeat, AnimTrigger, BgImageMode, DataGridAdvanced, DataGridCellFrame,
    DataGridDropdown, DataGridDropdownOrigin, DataGridGauge, DataGridGridLineStyle, DataGridTextAlignment, DataGridValueStyleRule,
    EasingKind, PropValue, DATAGRID_ADVANCED_PROP,
};
use cobolt_forms::{
    BindingDataType, BindingField, BindingMode, BindingSourceDescriptor, BindingTargetDescriptor,
    BindingTargetPath, Control, ControlType, DataBindingDef, FieldMapping, Form,
};
use cobolt_lexer::{tokenize, SourceFormat};
use cobolt_parser::parse;
use egui::{Color32, DragValue, Rect, RichText, ScrollArea, Sense, Ui};

/// A colour-swatch button that opens the colour picker in a pinned popup with a
/// fixed-size header (live swatch + editable `RRGGBBAA` hex) and fixed-width R/G/B/A
/// fields. The popup stays open while the user picks and closes only on a click
/// **outside** its area (or Escape).
// ── The colour picker's swatch grid ─────────────────────────────────────────
//
// Six columns by eight rows. The active theme's own colours come first — those
// are what a developer reaches for when styling a control in that theme — and
// whatever is left over is the operator's own memory of custom colours.
//
// The memory is deliberately session-scoped: it lives in egui's temp store, so
// closing the IDE forgets it. It is a convenience for the colours you are using
// right now, not a palette you curate.

const SWATCH_COLS: usize = 6;
const SWATCH_ROWS: usize = 8;
const SWATCH_SLOTS: usize = SWATCH_COLS * SWATCH_ROWS;

fn custom_color_memory_id() -> egui::Id {
    egui::Id::new("cobolt-custom-color-memory")
}

fn custom_color_memory(ctx: &egui::Context) -> Vec<Color32> {
    ctx.data(|d| d.get_temp::<Vec<Color32>>(custom_color_memory_id()))
        .unwrap_or_default()
}

/// Remember `color` as a custom choice, unless the theme already offers it or
/// it is already remembered.
///
/// When the memory is full the next colour becomes the FIRST again — and the
/// rest are cleared rather than shuffled, so the operator sees the cycle start
/// over instead of watching one colour silently drop off the end.
fn remember_custom_color(ctx: &egui::Context, theme: &[Color32], color: Color32) {
    let capacity = SWATCH_SLOTS.saturating_sub(theme.len());
    if capacity == 0 {
        return; // the theme fills the grid; there is nowhere to remember
    }
    let same = |a: Color32, b: Color32| a.to_array() == b.to_array();
    if theme.iter().any(|c| same(*c, color)) {
        return;
    }
    let mut mem = custom_color_memory(ctx);
    if mem.iter().any(|c| same(*c, color)) {
        return;
    }
    if mem.len() >= capacity {
        mem.clear();
    }
    mem.push(color);
    ctx.data_mut(|d| d.insert_temp(custom_color_memory_id(), mem));
}

/// Draw the grid and return a colour the operator clicked, if any.
fn swatch_grid(ui: &mut Ui, theme: &[Color32]) -> Option<Color32> {
    use egui::{Sense, Stroke, Vec2};

    let mem = custom_color_memory(ui.ctx());
    let cell = 26.0_f32;
    let gap = 4.0_f32;
    let mut picked = None;

    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(gap);
        for row in 0..SWATCH_ROWS {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(gap);
                for col in 0..SWATCH_COLS {
                    let slot = row * SWATCH_COLS + col;
                    let filled = theme
                        .get(slot)
                        .copied()
                        .or_else(|| mem.get(slot.saturating_sub(theme.len())).copied()
                            .filter(|_| slot >= theme.len()));
                    let sense = if filled.is_some() {
                        Sense::click()
                    } else {
                        Sense::hover()
                    };
                    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(cell), sense);
                    if !ui.is_rect_visible(rect) {
                        continue;
                    }
                    match filled {
                        Some(c) => {
                            egui::color_picker::show_color_at(ui.painter(), c, rect);
                            // An empty slot and a filled one must not read the
                            // same: the filled ones carry no outline, so the
                            // colour itself is the whole cell.
                            if resp.hovered() {
                                ui.painter().rect_stroke(
                                    rect,
                                    2.0,
                                    Stroke::new(2.0, Color32::WHITE),
                                    egui::StrokeKind::Middle,
                                );
                            }
                            if resp.clicked() {
                                picked = Some(c);
                            }
                        }
                        None => {
                            ui.painter().rect_stroke(
                                rect,
                                2.0,
                                Stroke::new(1.0, Color32::from_gray(150)),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                }
            });
        }
    });
    picked
}

// ── The picker's own sliders ────────────────────────────────────────────────
//
// egui's stock picker centres the saturation/value marker — a filled disc of
// radius `width / 12`, some 17 px across here — exactly on the picked position,
// so choosing black (the bottom-left corner) left half of that disc lying over
// the hue bar drawn right underneath it, and half of it outside the popup's
// frame. The 1-D bars had the same flaw: their pointer triangle hangs `height/4`
// past whichever end the value sits on.
//
// The sliders below never paint outside the rect they allocated: the gradient is
// inset by the marker's radius and the value maps to that *inset* rect, so an
// extreme value puts the marker's edge — not its centre — on the widget's
// border. Nothing else in the popup has to leave room for them.
//
// The inset is padding around the gradient, NOT a clamp on the value: the
// gradient's own bottom-left corner is still absolute black, s = v = 0, and the
// marker sits centred on it. Pointer positions are clamped into the gradient, so
// clicking (or dragging out) anywhere in that padding still picks the extreme —
// the corner colours are, if anything, easier to hit than before.

/// Radius of the saturation/value marker; also the horizontal inset of the bars.
const MARKER_R: f32 = 7.0;

/// The rect the saturation/value gradient is painted in.
fn square_gradient_rect(rect: Rect) -> Rect {
    rect.shrink(MARKER_R)
}

/// The rect a hue/alpha gradient is painted in — inset sideways only, since that
/// marker spans the bar's full height.
fn bar_gradient_rect(rect: Rect) -> Rect {
    rect.shrink2(egui::vec2(MARKER_R, 0.0))
}

/// The saturation/value a pointer at `p` picks. Clamped into the gradient, so the
/// inset padding — and anywhere the pointer wanders during a drag — still selects
/// the extremes: the bottom-left corner is absolute black.
fn square_value_at(area: Rect, p: egui::Pos2) -> (f32, f32) {
    (
        egui::remap_clamp(p.x, area.left()..=area.right(), 0.0..=1.0),
        egui::remap_clamp(p.y, area.bottom()..=area.top(), 0.0..=1.0),
    )
}

/// The value a pointer at `x` picks on a hue/alpha bar, clamped the same way.
fn bar_value_at(area: Rect, x: f32) -> f32 {
    egui::remap_clamp(x, area.left()..=area.right(), 0.0..=1.0)
}

fn square_marker_center(area: Rect, s: f32, v: f32) -> egui::Pos2 {
    egui::pos2(
        egui::lerp(area.left()..=area.right(), s),
        egui::lerp(area.bottom()..=area.top(), v),
    )
}

fn bar_marker_rect(area: Rect, t: f32) -> Rect {
    Rect::from_center_size(
        egui::pos2(egui::lerp(area.left()..=area.right(), t), area.center().y),
        egui::vec2(MARKER_R * 2.0, area.height()),
    )
}

/// White on a dark colour, black on a bright one — so a marker is visible
/// wherever it lands.
fn marker_outline(fill: Color32) -> Color32 {
    if egui::Rgba::from(fill).intensity() < 0.5 {
        Color32::WHITE
    } else {
        Color32::BLACK
    }
}

/// The transparency checkerboard drawn behind the alpha bar.
fn paint_checkers(painter: &egui::Painter, rect: Rect) {
    let rect = rect.shrink(0.5);
    if !rect.is_positive() {
        return;
    }
    painter.rect_filled(rect, 0.0, Color32::from_gray(32));
    let size = rect.height() / 2.0;
    let n = (rect.width() / size).ceil() as u32;
    for i in 0..n {
        let x = rect.left() + i as f32 * size;
        let y = if i % 2 == 0 { rect.top() } else { rect.center().y };
        let square =
            Rect::from_min_size(egui::pos2(x, y), egui::Vec2::splat(size)).intersect(rect);
        if square.is_positive() {
            painter.rect_filled(square, 0.0, Color32::from_gray(128));
        }
    }
}

/// The saturation (x) / value (y) square. Returns `true` when the operator moved it.
fn sv_square(ui: &mut Ui, hue: f32, s: &mut f32, v: &mut f32) -> bool {
    use egui::ecolor::HsvaGamma;
    use egui::epaint::Mesh;
    use egui::{lerp, pos2, Sense, Shape, Stroke, StrokeKind, Vec2};

    let side = ui.spacing().slider_width;
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click_and_drag());
    let area = square_gradient_rect(rect);

    let mut changed = false;
    if let Some(p) = resp.interact_pointer_pos() {
        let (ns, nv) = square_value_at(area, p);
        changed = ns != *s || nv != *v;
        *s = ns;
        *v = nv;
    }

    if ui.is_rect_visible(rect) {
        // A multiple of 6 so the mesh hits every peak hue exactly.
        const N: u32 = 36;
        let mut mesh = Mesh::default();
        for yi in 0..=N {
            for xi in 0..=N {
                let (xt, yt) = (xi as f32 / N as f32, yi as f32 / N as f32);
                mesh.colored_vertex(
                    pos2(
                        lerp(area.left()..=area.right(), xt),
                        lerp(area.bottom()..=area.top(), yt),
                    ),
                    HsvaGamma {
                        h: hue,
                        s: xt,
                        v: yt,
                        a: 1.0,
                    }
                    .into(),
                );
                if xi < N && yi < N {
                    let tl = yi * (N + 1) + xi;
                    mesh.add_triangle(tl, tl + 1, tl + N + 1);
                    mesh.add_triangle(tl + 1, tl + N + 1, tl + N + 2);
                }
            }
        }
        ui.painter().add(Shape::mesh(mesh));
        ui.painter().rect_stroke(
            area,
            0.0,
            ui.visuals().widgets.inactive.bg_stroke,
            StrokeKind::Inside,
        );

        let fill: Color32 = HsvaGamma {
            h: hue,
            s: *s,
            v: *v,
            a: 1.0,
        }
        .into();
        ui.painter().circle(
            square_marker_center(area, *s, *v),
            MARKER_R,
            fill,
            Stroke::new(2.0, marker_outline(fill)),
        );
    }
    changed
}

/// A hue or alpha bar. Returns `true` when the operator moved it.
fn color_bar(
    ui: &mut Ui,
    value: &mut f32,
    checkers: bool,
    color_at: impl Fn(f32) -> Color32,
) -> bool {
    use egui::epaint::Mesh;
    use egui::{lerp, pos2, vec2, Sense, Shape, Stroke, StrokeKind};

    let height = ui.spacing().interact_size.y.max(20.0);
    let (rect, resp) =
        ui.allocate_exact_size(vec2(ui.spacing().slider_width, height), Sense::click_and_drag());
    let area = bar_gradient_rect(rect);

    let mut changed = false;
    if let Some(p) = resp.interact_pointer_pos() {
        let nv = bar_value_at(area, p.x);
        changed = nv != *value;
        *value = nv;
    }

    if ui.is_rect_visible(rect) {
        if checkers {
            paint_checkers(ui.painter(), area);
        }
        const N: u32 = 36;
        let mut mesh = Mesh::default();
        for i in 0..=N {
            let t = i as f32 / N as f32;
            let color = color_at(t);
            let x = lerp(area.left()..=area.right(), t);
            mesh.colored_vertex(pos2(x, area.top()), color);
            mesh.colored_vertex(pos2(x, area.bottom()), color);
            if i < N {
                mesh.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
                mesh.add_triangle(2 * i + 1, 2 * i + 2, 2 * i + 3);
            }
        }
        ui.painter().add(Shape::mesh(mesh));
        ui.painter().rect_stroke(
            area,
            0.0,
            ui.visuals().widgets.inactive.bg_stroke,
            StrokeKind::Inside,
        );

        let fill = color_at(*value);
        ui.painter().rect(
            bar_marker_rect(area, *value),
            3.0,
            fill,
            Stroke::new(2.0, marker_outline(fill)),
            StrokeKind::Inside,
        );
    }
    changed
}

/// The picker body: R/G/B/A fields, the saturation/value square, the hue bar and
/// the alpha bar. Returns `true` when the colour changed.
///
/// `id` keys the working HSV state. A colour cannot survive a round trip through
/// `Color32` alone: black and any fully desaturated colour carry no hue, so
/// re-deriving HSV every frame would snap the hue bar back to red the moment the
/// operator drags the marker into the black corner. The working state is kept
/// beside the popup and only re-derived when the colour came from somewhere else
/// (the hex field, a swatch).
fn color_picker_body(ui: &mut Ui, id: egui::Id, color: &mut Color32) -> bool {
    use egui::ecolor::{Hsva, HsvaGamma};

    let mut hsvag = match ui.memory(|m| m.data.get_temp::<(Color32, HsvaGamma)>(id)) {
        Some((cached, hsvag)) if cached == *color => hsvag,
        _ => HsvaGamma::from(*color),
    };
    let mut changed = false;

    // R/G/B/A, 0-255 — straight (un-premultiplied) alpha, like the hex field.
    let mut rgba = Hsva::from(hsvag).to_srgba_unmultiplied();
    let mut edited = false;
    ui.horizontal(|ui| {
        for (prefix, ch) in [("R ", 0), ("G ", 1), ("B ", 2), ("A ", 3)] {
            edited |= ui
                .add(DragValue::new(&mut rgba[ch]).speed(0.5).prefix(prefix))
                .changed();
        }
    });
    if edited {
        hsvag = HsvaGamma::from(Hsva::from_srgba_unmultiplied(rgba));
        changed = true;
    }

    let hue = hsvag.h;
    changed |= sv_square(ui, hue, &mut hsvag.s, &mut hsvag.v);
    changed |= color_bar(ui, &mut hsvag.h, false, |h| {
        HsvaGamma {
            h,
            s: 1.0,
            v: 1.0,
            a: 1.0,
        }
        .into()
    });
    let opaque = HsvaGamma { a: 1.0, ..hsvag };
    changed |= color_bar(ui, &mut hsvag.a, true, |a| HsvaGamma { a, ..opaque }.into());

    if changed {
        *color = Color32::from(hsvag);
    }
    ui.memory_mut(|m| m.data.insert_temp(id, (*color, hsvag)));
    changed
}

/// THE colour picker — the one every RAD control property uses.
///
/// `pub(crate)` so surfaces outside this pane use the same one rather than
/// egui's default button: the Toolbar Editor's group and button colours are
/// picked here too (operator, 2026-08-17). The fixed grid is the active theme's
/// palette, which is the part that would be lost by rolling a second picker.
/// A picked file, stored the way a form must carry it: **project-relative**
/// when it is inside the project, absolute only when it genuinely is not.
///
/// The pickers stored `p.to_string_lossy()` — the full path — so every form
/// saved with an image carried `/Users/<someone>/…` into the repository, where
/// it was broken for every other machine and for the author too as soon as the
/// project moved (operator, 2026-09-04). The project directory is the asset
/// anchor set when the project was opened.
fn store_asset_path(p: &std::path::Path) -> String {
    match cobolt_forms::assets::current_base() {
        Some(root) => cobolt_forms::assets::store(&root, p),
        None => p.to_string_lossy().to_string(),
    }
}

/// A picked **image**, stored the way a form must carry it. One inside the
/// project is stored relative; one outside it is copied into the project's
/// `Assets/` first and stored relative to that copy — an absolute path into the
/// developer's Downloads folder reaches the browser bundle as it is, where the
/// file does not exist (PowerOficina: the sidebar logo showed in the Designer
/// and not in the page). The copy is queued so the project lists it.
fn store_image_path(p: &std::path::Path) -> String {
    match cobolt_forms::assets::current_base() {
        Some(root) => match crate::project_model::import_asset(&root, p) {
            Ok((rel, imported)) => {
                if imported {
                    crate::project_model::queue_imported_asset(rel.clone());
                }
                rel
            }
            Err(_) => cobolt_forms::assets::store(&root, p),
        },
        None => p.to_string_lossy().to_string(),
    }
}

pub(crate) fn color_edit_button_closing(ui: &mut Ui, color: &mut Color32) -> egui::Response {
    use egui::color_picker::show_color_at;
    use egui::{Sense, Stroke, Vec2};

    // ── Colour swatch button ──────────────────────────────────────────────────
    let size = Vec2::new(35.0, ui.spacing().interact_size.y.max(16.0));
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if ui.is_rect_visible(rect) {
        show_color_at(ui.painter(), *color, rect);
        ui.painter().rect_stroke(
            rect,
            2.0,
            Stroke::new(1.0, Color32::from_gray(120)),
            egui::StrokeKind::Middle,
        );
    }
    color_picker_popup(ui, &mut resp, color);
    resp
}

/// The IDE's colour picker, hanging under a swatch someone else drew: a click on `resp`
/// opens or closes it, and it closes on a click outside it or on `Esc`. `resp` is marked
/// changed when `color` changes. [`color_edit_button_closing`] is the swatch-and-picker the
/// Properties pane uses; a swatch of another shape — the Form Designer grid toolbar's
/// (spec 088 A3) — calls this with its own response, so the IDE has one colour picker.
pub(crate) fn color_picker_popup(ui: &mut Ui, resp: &mut egui::Response, color: &mut Color32) {
    use egui::color_picker::show_color_at;
    use egui::{Area, Frame, Key, Order, Pos2, Sense, Stroke, UiKind, Vec2};

    let popup_id = resp.id.with("__closing_color_popup");
    let anchor_id = resp.id.with("__closing_color_anchor");
    let open_id = resp.id.with("__closing_color_open");
    // Own the open/closed state ourselves (a bool in temp memory) instead of
    // egui's popup manager: since 0.32 the manager force-closes any popup that
    // isn't re-registered through the `Popup::show` API each frame, so a
    // hand-rolled Area popup registered via `Popup::toggle_id` dies after one
    // frame ("opens then closes by itself").
    let mut open: bool = ui.memory(|m| m.data.get_temp(open_id)).unwrap_or(false);
    if resp.clicked() {
        open = !open;
        // Pin the popup to where the swatch is *at open time*. Using the live
        // swatch rect each frame makes the popup drift when the panel reflows or
        // scrolls during a drag (e.g. dragging the 2-D picker to its border).
        ui.memory_mut(|m| m.data.insert_temp(anchor_id, resp.rect.left_bottom()));
    }

    if open {
        let anchor: Pos2 = ui
            .memory(|m| m.data.get_temp(anchor_id))
            .unwrap_or_else(|| resp.rect.left_bottom());
        let area = Area::new(popup_id)
            .kind(UiKind::Picker)
            .order(Order::Foreground)
            .fixed_pos(anchor)
            .constrain(true)
            .show(ui.ctx(), |ui| {
                // 25 % smaller than the previous 275 px picker (square + sliders all
                // size off `slider_width`).
                let slider_w = 206.0_f32;
                ui.spacing_mut().slider_width = slider_w;
                let inner = Frame::popup(ui.style()).show(ui, |ui| {
                    // Fix the width of every numeric field (R/G/B/A) so the row can't
                    // reflow as values change. egui sizes a DragValue from
                    // `interact_size.x`; the default (40) is just under the width of
                    // "R 255", so 3-digit values overflowed it and 1-digit values
                    // didn't — that digit-dependent jitter was the swaying. A value
                    // comfortably wider than "A 255" pins all four fields.
                    ui.spacing_mut().interact_size.x = 54.0;

                    let mut changed = false;

                    // ── Fixed header: live swatch + editable HTML hex (RRGGBBAA) ──
                    // Fixed-size widgets, so this readout never moves as the colour
                    // changes. The last two hex digits are the alpha channel.
                    ui.horizontal(|ui| {
                        let (sw_rect, _) =
                            ui.allocate_exact_size(Vec2::new(46.0, 20.0), Sense::hover());
                        show_color_at(ui.painter(), *color, sw_rect);
                        ui.painter().rect_stroke(
                            sw_rect,
                            2.0,
                            Stroke::new(1.0, Color32::from_gray(120)),
                            egui::StrokeKind::Middle,
                        );

                        ui.label("#");

                        // Editable hex buffer kept in memory so partial typing works;
                        // re-synced from `color` whenever the 2-D picker changes it.
                        let buf_id = popup_id.with("__hexbuf");
                        let last_id = popup_id.with("__hexlast");
                        let canonical = color32_to_hex(*color)[1..].to_string(); // drop '#'
                        let mut buf = ui
                            .memory(|m| m.data.get_temp::<String>(buf_id))
                            .unwrap_or_default();
                        let last = ui.memory(|m| m.data.get_temp::<Color32>(last_id));
                        if buf.is_empty() || last != Some(*color) {
                            buf = canonical;
                        }

                        let resp = ui.add(
                            egui::TextEdit::singleline(&mut buf)
                                .font(egui::TextStyle::Monospace)
                                .char_limit(8)
                                .desired_width(78.0)
                                .hint_text("RRGGBBAA"),
                        );
                        buf.retain(|c| c.is_ascii_hexdigit());
                        buf.make_ascii_uppercase();
                        if resp.changed() && (buf.len() == 8 || buf.len() == 6) {
                            let new_c = hex_to_color32(&buf);
                            if new_c != *color {
                                *color = new_c;
                                changed = true;
                            }
                        }
                        ui.memory_mut(|m| {
                            m.data.insert_temp(buf_id, buf);
                            m.data.insert_temp(last_id, *color);
                        });
                    });
                    ui.separator();

                    // The picker on the left, the theme's colours + the
                    // operator's memory on the right.
                    let theme = cobolt_forms::paint::active_theme_swatches(ui.ctx());
                    ui.horizontal_top(|ui| {
                        ui.vertical(|ui| {
                            changed |= color_picker_body(ui, popup_id.with("__hsv"), color);
                        });
                        if let Some(picked) = swatch_grid(ui, &theme) {
                            if picked != *color {
                                *color = picked;
                                changed = true;
                            }
                        }
                    });
                    changed
                });
                (inner.inner, inner.response.rect)
            });
        let (changed, _popup_rect) = area.inner;
        if changed {
            resp.mark_changed();
        }

        // Stay open while the user picks; close only on a click **outside** the
        // popup (or Escape). The `!resp.clicked()` guard stops the opening click
        // from immediately closing it.
        if !resp.clicked()
            && (ui.input(|i| i.key_pressed(Key::Escape)) || area.response.clicked_elsewhere())
        {
            open = false;
            // Remember the colour the operator SETTLED on — once, on close.
            // Recording every frame while they drag the 2-D square would fill
            // the memory with the path they took to get there rather than the
            // colour they chose.
            let theme = cobolt_forms::paint::active_theme_swatches(ui.ctx());
            remember_custom_color(ui.ctx(), &theme, *color);
        }
    }
    ui.memory_mut(|m| m.data.insert_temp(open_id, open));
}

// ── Action ────────────────────────────────────────────────────────────────────

/// What the inspector is looking at when more than one control is selected.
///
/// The pane still reads its values from the **primary** control; this says how
/// many others the caller will fan each edit out to, and whether they all share
/// a type — which decides whether the full pane applies or only the properties
/// the types have in common.
#[derive(Clone, Debug)]
pub struct MultiSelection {
    /// How many controls are selected.
    pub count: usize,
    /// Do they all have the same control type?
    pub uniform: bool,
    /// The property names every one of them carries. Only consulted when the
    /// selection is not uniform; a uniform one shares its whole vocabulary.
    pub common_keys: Vec<String>,
    /// WASM-036 — the selected controls' ids, so a property whose effective value differs among
    /// them is marked "mixed". Empty where the caller has not said.
    pub ids: Vec<String>,
}

/// What an empty API Key box means: the key lives in the machine-local store
/// now, never on the control, so the box is empty either way and has to say
/// WHICH empty it is. Without this a developer types a key, tabs away, sees a
/// blank box and concludes the save failed.
fn cred_hint(on_file: bool) -> &'static str {
    if on_file {
        crate::ui_text::tx("stored on this machine")
    } else {
        crate::ui_text::tx("no key on file")
    }
}

/// Actions the inspector wants the designer to perform this frame.
#[derive(Default)]
pub struct InspectorAction {
    pub set_props: Vec<(String, String, PropValue)>,
    /// `(ctrl_id, edits)` — several properties of one control changed as ONE undo step:
    /// a DataGrid column added, deleted or moved in its settings window rewrites
    /// `Columns`, `Rows` and `AdvancedGrid` together (spec 106 R7), and one Undo must
    /// put all three back.
    pub set_props_in_one_step: Vec<(String, Vec<(String, PropValue)>)>,
    /// Spec 056 R65 — "reset to base" on an overridden row: the property whose
    /// override for the viewed breakpoint is removed.
    pub reset_override: Option<String>,
    /// WASM-036 R10 — a CSS mark's "Go to the rule": the property whose winning declaration is shown.
    pub css_go_to: Option<String>,
    /// WASM-036 R10 — a CSS mark's "Remove the CSS declaration": the property whose winning
    /// declaration is to be taken out (after the designer asks).
    pub css_remove: Option<String>,
    /// `(ctrl_id, prop, secret)` — a credential the developer typed.
    ///
    /// Deliberately NOT `set_props`: a credential must never reach the control,
    /// because a control is what gets written to the `.cfrm`. The caller stores
    /// it in the machine-local credential file under the control's own slot,
    /// and the running form is handed it through the environment (R31).
    pub set_credentials: Vec<(String, String, String)>,
    pub form_props: Vec<(String, String)>,
    /// `(ctrl_id, event_name)` — emitted when the user clicks an event row to open the modal editor.
    /// `ctrl_id` is empty for form-level events.
    pub open_event_editor: Option<(String, String)>,
    /// `(ctrl_id, event_name)` — emitted when the user **double-clicks** an event row to
    /// jump to that event's paragraph in the generated COBOL code editor.
    /// `ctrl_id` is empty for form-level events.
    pub open_event_in_code: Option<(String, String)>,
    /// Set when a COBOL Structure section / procedure row is clicked — the caller
    /// opens the popup editor for that single block (spec 005).
    pub cs_open: Option<super::cobol_structure::CsTarget>,
    /// Set when the "Add procedure" button is clicked.
    pub cs_add_proc: bool,
    /// Set with the index when a user-procedure's delete button is clicked.
    pub cs_del_proc: Option<usize>,
    /// Set when the "Edit Menu..." button is clicked for a MenuBar control.
    pub open_menu_editor: Option<String>,
    /// A ToolBar whose groups and buttons the developer wants to edit. Every
    /// option a toolbar has lives in that modal, so this pane offers one button
    /// and nothing else (operator decision, 2026-08-16).
    pub open_toolbar_editor: Option<String>,
    /// Set when the data-binding editor creates a new form-level binding.
    pub create_data_binding: Option<DataBindingDef>,
    /// Set when the data-binding editor removes the binding of this control
    /// (its selection cleared, then applied) — the target control id.
    pub remove_data_binding: Option<String>,
    /// `(old_id, new_id)` — set when the user renames the selected control in the
    /// Identity header. The caller renames it throughout the form.
    pub rename_control: Option<(String, String)>,
    /// Spec 091 — the active layer's backdrop properties the developer edited, as
    /// `(property, value)` in the names of [`cobolt_forms::model::LAYER_PROPS`]. The
    /// caller applies each to the layer the tab bar has active, as one undo step.
    pub layer_props: Vec<(String, String)>,
    /// Spec 091 — the new name typed on the layer's `Name` row.
    pub rename_layer: Option<String>,
    /// Spec 091 R31 — the layer the selected controls were sent to from the `Layer`
    /// row: a layer's name, or `Form` (the base).
    pub move_to_layer: Option<String>,
    /// WASM-007 R5 — the form's **Stylesheet…** button: open its sheet in the stylesheet modal.
    pub open_stylesheet: bool,
}

/// Which pass of the type-specific properties is being drawn — see
/// [`InspectorPanel::show_type_specific`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum TypeSection {
    /// The control's **Basic** section, drawn directly below Geometry.
    Basic,
    /// Everything else the control type contributes, drawn further down.
    Rest,
}

/// A member control of a repeating-group target that a source field can map to.
#[derive(Debug, Clone)]
struct MemberTarget {
    id: String,
    property: String,
    type_label: String,
}

struct BindingEditorState {
    target_control_id: String,
    /// Non-empty only for a control-array (repeating GroupBox) target: the member
    /// controls a source field can be mapped onto.
    member_controls: Vec<MemberTarget>,
    selected_source: Option<BindingEditorSourceKind>,
    binding_id: String,
    display_name: String,
    /// "Definition for AI": what the binding brings to the control, for an agent reading the form.
    definition: String,
    /// Spec 095: whether the binding may be written back to its source. Off for a
    /// new binding; a binding that already exists keeps the mode it was saved with.
    mode: BindingMode,
    indexed_files: Vec<String>,
    cobol_tables: Vec<CobolTableBindingMeta>,
    selected_indexed_file: String,
    /// The record item of the selected `.cidx` — its level-01 field, read from the
    /// definition; empty when the file could not be read (1.91.225: it used to be
    /// the constant `CUSTOMER-RECORD`).
    indexed_record_name: String,
    selected_sql_control: String,
    /// The `SqlDatabase`, `RestClient` and `AgentObject` controls of the form — the
    /// only sources a binding can name (1.91.225: the pickers used to offer stand-in
    /// ids such as `SQL-CUSTOMERS` and `REST-API`).
    sql_controls: Vec<String>,
    rest_controls: Vec<String>,
    agent_controls: Vec<String>,
    selected_rest_control: String,
    /// Spec 094: the SELECT that fills a SQL-bound grid, and the table an edit updates.
    sql_query: String,
    sql_table: String,
    selected_cobol_table: String,
    selected_cobol_field_to_add: String,
    rest_endpoint: String,
    rest_method: RestMethod,
    rest_headers: Vec<HttpHeaderRow>,
    rest_auth: RestAuth,
    show_jsonpath_help: bool,
    rows: Vec<BindingFieldRow>,
    removed_rows: Vec<BindingFieldRow>,
    dropdown_config_row: Option<usize>,
    validation_error: Option<String>,
    confirm_clear: bool,
    /// Spec 108: the PartiQL source (T25).
    partiql: PartiqlEditor,
}

/// What the PartiQL section of the binding editor holds (spec 108, R39).
#[derive(Debug, Clone, Default)]
struct PartiqlEditor {
    /// The form's real `IndexedFile` controls, as `(id, .cidx path)`.
    controls: Vec<(String, String)>,
    selected: String,
    query: String,
    /// One entry per `?`: a data item, or `CONTROL::Property`, or free text.
    parameters: Vec<String>,
    /// What a parameter can name: the form's data items and control properties.
    choices: Vec<String>,
    /// The RECORD KEY fields of the selected file.
    key_parts: Vec<String>,
    /// Why the fields could not be seeded (the query or the definition).
    note: Option<String>,
    test: PartiqlTest,
}

/// The "Test query" area (R39): a value per `?`, then the read-only run.
#[derive(Debug, Clone, Default)]
struct PartiqlTest {
    open: bool,
    values: Vec<String>,
    result: Option<PartiqlTestOutcome>,
}

impl PartiqlEditor {
    /// The `.cidx` path the selected control names.
    fn cidx(&self) -> String {
        self.controls
            .iter()
            .find(|(id, _)| *id == self.selected)
            .map(|(_, cidx)| cidx.clone())
            .unwrap_or_default()
    }
}

impl BindingEditorState {
    fn new(
        form: &Form,
        control: &Control,
        source_kind: BindingEditorSourceKind,
        indexed_files: &[String],
    ) -> Option<Self> {
        // Validate the control is a bindable target, but key the editor by the
        // *control id*, not the target's primary id. For a ControlArray the
        // primary id is the array **name** (not a control id), which broke both
        // the "is this editor for the selected control?" match and the
        // target-descriptor lookup at apply time — so the source button opened a
        // modal that instantly closed and nothing happened.
        let target = form.binding_target_descriptor_for_control(&control.id)?;
        let target_id = control.id.to_owned();
        // For a control array, gather the member controls a source field can map
        // onto (with each control's default bindable property).
        let member_controls = if let BindingTargetDescriptor::ControlArray {
            member_control_ids,
            ..
        } = &target
        {
            member_control_ids
                .iter()
                .map(|member_id| MemberTarget {
                    id: member_id.clone(),
                    property: default_member_property(form, member_id),
                    type_label: form
                        .find_control(member_id)
                        .map(|c| c.control_type.as_str().to_owned())
                        .unwrap_or_default(),
                })
                .collect()
        } else {
            Vec::new()
        };
        let binding_id = next_panel_binding_id(form, source_kind, &target_id);
        let cobol_tables = cobol_table_binding_metadata(form);
        let selected_source =
            if source_kind == BindingEditorSourceKind::IndexedFile && indexed_files.is_empty() {
                None
            } else {
                Some(source_kind)
            };
        let selected_cobol_table = String::new();
        // 1.91.225: the pickers offer the form's own data controls, and an indexed
        // source starts from its definition's fields — no stand-ins. A SQL source
        // starts with no rows: its columns are the SELECT's, typed by hand.
        let sql_controls = control_ids_of_kind(form, cobolt_forms::ControlType::SqlDatabase);
        let rest_controls = control_ids_of_kind(form, cobolt_forms::ControlType::RestClient);
        let agent_controls = control_ids_of_kind(form, cobolt_forms::ControlType::AgentObject);
        let selected_indexed_file = indexed_files.first().cloned().unwrap_or_default();
        let (indexed_record_name, rows) = match source_kind {
            BindingEditorSourceKind::IndexedFile => {
                indexed_definition_rows(&selected_indexed_file).unwrap_or_default()
            }
            BindingEditorSourceKind::RestApi => (String::new(), sample_rest_field_rows()),
            BindingEditorSourceKind::Sql
            | BindingEditorSourceKind::CobolTable
            | BindingEditorSourceKind::AgentAi
            | BindingEditorSourceKind::PartiQl => (String::new(), Vec::new()),
        };
        let partiql = PartiqlEditor {
            controls: partiql_controls_of(form),
            selected: partiql_controls_of(form).first().map(|(id, _)| id.clone()).unwrap_or_default(),
            choices: partiql_parameter_choices(form),
            ..PartiqlEditor::default()
        };
        let mut editor = Self {
            target_control_id: target_id.clone(),
            member_controls,
            selected_source,
            binding_id,
            display_name: format!("{} -> {}", source_kind.id_fragment(), target_id),
            definition: String::new(),
            mode: BindingMode::ReadOnly,
            indexed_files: indexed_files.to_vec(),
            cobol_tables,
            selected_indexed_file,
            indexed_record_name,
            selected_sql_control: sql_controls.first().cloned().unwrap_or_default(),
            sql_controls,
            selected_rest_control: rest_controls.first().cloned().unwrap_or_default(),
            rest_controls,
            agent_controls,
            sql_query: String::new(),
            sql_table: String::new(),
            selected_cobol_table,
            selected_cobol_field_to_add: String::new(),
            rest_endpoint: "https://api.example.com/v1/products".to_owned(),
            rest_method: RestMethod::Get,
            rest_headers: Vec::new(),
            rest_auth: RestAuth::default(),
            show_jsonpath_help: true,
            rows,
            removed_rows: Vec::new(),
            dropdown_config_row: None,
            validation_error: None,
            confirm_clear: false,
            partiql,
        };
        if source_kind == BindingEditorSourceKind::PartiQl {
            editor.reseed_partiql();
        }
        Some(editor)
    }

    /// Spec 108 (R39): rebuild the field rows from the query's projection against
    /// the selected control's `.cidx`; a field that already has a row keeps the
    /// settings the developer gave it. A query or definition that cannot be read
    /// leaves the rows as they are and says why.
    fn reseed_partiql(&mut self) {
        let cidx = self.partiql.cidx();
        match partiql_seed(&cidx, &self.partiql.query) {
            Ok(seed) => {
                let old = std::mem::take(&mut self.rows);
                self.rows = seed
                    .rows
                    .into_iter()
                    .map(|mut row| {
                        if let Some(before) =
                            old.iter().find(|o| o.source_field.eq_ignore_ascii_case(&row.source_field))
                        {
                            row.friendly_name = before.friendly_name.clone();
                            row.edit_control = before.edit_control.clone();
                            row.dropdown = before.dropdown.clone();
                            row.required = before.required;
                            row.visible = before.visible;
                            row.enabled = before.enabled;
                        }
                        row
                    })
                    .collect();
                self.partiql.key_parts = seed.key_parts;
                self.partiql.note = None;
            }
            Err(message) => {
                self.partiql.note = Some(message);
                if let Ok(file) = partiql_load_file(&cidx) {
                    self.partiql.key_parts = file.key_parts();
                }
            }
        }
        self.removed_rows.clear();
        self.dropdown_config_row = None;
        self.partiql.test.result = None;
    }

    /// The RECORD KEY fields the rows do not hold (R39: what a writable target still needs).
    fn partiql_missing_key_parts(&self) -> Vec<String> {
        self.partiql
            .key_parts
            .iter()
            .filter(|part| !self.rows.iter().any(|row| row.source_field.eq_ignore_ascii_case(part)))
            .cloned()
            .collect()
    }

    /// Open the editor pre-filled from an **existing** binding so a databound
    /// control's settings can be edited instead of re-entered from scratch. Starts
    /// from [`new`] (to seed member-control targets, indexed files, cobol-table
    /// metadata) then overrides the source selection, id/name, field rows, and
    /// control-array member mappings from the persisted binding.
    fn from_existing(
        form: &Form,
        control: &Control,
        binding: &DataBindingDef,
        indexed_files: &[String],
    ) -> Option<Self> {
        use cobolt_forms::BindingSourceDescriptor as Src;
        let source_kind = match &binding.source {
            Src::IndexedFile { .. } => BindingEditorSourceKind::IndexedFile,
            Src::Sql { .. } => BindingEditorSourceKind::Sql,
            Src::CobolTable { .. } => BindingEditorSourceKind::CobolTable,
            Src::RestApi { .. } => BindingEditorSourceKind::RestApi,
            Src::AgentAi { .. } => BindingEditorSourceKind::AgentAi,
            Src::PartiQl { .. } => BindingEditorSourceKind::PartiQl,
        };
        let mut s = Self::new(form, control, source_kind, indexed_files)?;
        s.binding_id = binding.id.clone();
        s.mode = binding.mode.clone();
        if !binding.display_name.trim().is_empty() {
            s.display_name = binding.display_name.clone();
        }
        s.definition = binding.definition.clone();
        match &binding.source {
            Src::IndexedFile {
                definition_path,
                record_name,
                ..
            } if !definition_path.trim().is_empty() => {
                s.selected_indexed_file = definition_path.clone();
                // The record item from the definition — or the saved name when the
                // file cannot be read now, so the binding stays editable.
                s.indexed_record_name = indexed_definition_rows(definition_path)
                    .map(|(record, _)| record)
                    .unwrap_or_else(|| record_name.clone());
            }
            Src::Sql {
                source_control_id,
                query,
                table_name,
                ..
            } if !source_control_id.trim().is_empty() => {
                s.selected_sql_control = source_control_id.clone();
                s.sql_query = query.clone();
                s.sql_table = table_name.clone();
            }
            Src::CobolTable { table_name, .. } => {
                s.selected_cobol_table = table_name.clone();
            }
            Src::RestApi {
                source_control_id,
                endpoint_name,
                ..
            } => {
                if !source_control_id.trim().is_empty() {
                    s.selected_rest_control = source_control_id.clone();
                }
                if !endpoint_name.trim().is_empty() {
                    s.rest_endpoint = endpoint_name.clone();
                }
            }
            Src::PartiQl { source_control_id, query, parameters, .. } => {
                if !source_control_id.trim().is_empty() {
                    s.partiql.selected = source_control_id.clone();
                }
                s.partiql.query = query.clone();
                s.partiql.parameters = parameters.clone();
                s.partiql.key_parts = partiql_load_file(&s.partiql.cidx()).map(|f| f.key_parts()).unwrap_or_default();
            }
            _ => {}
        }
        // Rebuild the field rows from the persisted source fields.
        s.rows = binding
            .source
            .fields()
            .iter()
            .map(|f| {
                let friendly = if f.display_name.trim().is_empty() {
                    f.name.clone()
                } else {
                    f.display_name.clone()
                };
                let mut row = BindingFieldRow::new(
                    f.name.clone(),
                    f.cobol_mask.clone(),
                    f.data_type.clone(),
                    friendly,
                    BindingEditControl::from_label(&f.edit_control),
                    f.dropdown.as_ref().map_or_else(DropdownConfig::empty, DropdownConfig::from_model),
                );
                row.required = !f.nullable;
                row.key = f.key;
                row.visible = true;
                row.enabled = true;
                row
            })
            .collect();
        // A key the descriptor names but no field row flags (a hand-written
        // binding) is still a key: applying the editor must not drop it.
        let named_keys: Vec<&String> = match &binding.source {
            Src::IndexedFile { key_field, .. } => key_field.iter().collect(),
            Src::Sql { key_fields, .. } | Src::CobolTable { key_fields, .. } | Src::PartiQl { key_fields, .. } => {
                key_fields.iter().collect()
            }
            _ => Vec::new(),
        };
        for row in &mut s.rows {
            if named_keys.iter().any(|key| key.eq_ignore_ascii_case(&row.source_field)) {
                row.key = true;
            }
        }
        // Restore which source field maps onto which member control (arrays).
        for mapping in &binding.mappings {
            if let BindingTargetPath::ControlProperty { control_id, .. } = &mapping.target {
                if let Some(row) = s
                    .rows
                    .iter_mut()
                    .find(|r| r.source_field.eq_ignore_ascii_case(&mapping.source_field))
                {
                    row.target_member = control_id.clone();
                }
            }
        }
        Some(s)
    }

    fn select_source(&mut self, source_kind: BindingEditorSourceKind) {
        if self.selected_source == Some(source_kind) {
            return;
        }
        self.selected_source = Some(source_kind);
        self.validation_error = None;
        self.rows = match source_kind {
            BindingEditorSourceKind::CobolTable => self.rows_for_selected_cobol_table(&[]),
            BindingEditorSourceKind::IndexedFile => {
                if self.selected_indexed_file.trim().is_empty() {
                    self.selected_indexed_file = self.indexed_files.first().cloned().unwrap_or_default();
                }
                self.load_indexed_rows()
            }
            BindingEditorSourceKind::RestApi => sample_rest_field_rows(),
            BindingEditorSourceKind::Sql | BindingEditorSourceKind::AgentAi => Vec::new(),
            BindingEditorSourceKind::PartiQl => Vec::new(),
        };
        self.removed_rows.clear();
        self.dropdown_config_row = None;
        if source_kind == BindingEditorSourceKind::Sql && self.selected_sql_control.trim().is_empty() {
            self.selected_sql_control = self.sql_controls.first().cloned().unwrap_or_default();
        }
        if source_kind == BindingEditorSourceKind::RestApi && self.rest_endpoint.trim().is_empty() {
            self.rest_endpoint = "https://api.example.com/v1/products".to_owned();
        }
        if source_kind == BindingEditorSourceKind::PartiQl {
            self.reseed_partiql();
        }
    }

    /// Reads the selected `.cidx`: its record item into `indexed_record_name`, and
    /// answers one row per leaf field — none when the file cannot be read.
    fn load_indexed_rows(&mut self) -> Vec<BindingFieldRow> {
        match indexed_definition_rows(&self.selected_indexed_file) {
            Some((record, rows)) => {
                self.indexed_record_name = record;
                rows
            }
            None => {
                self.indexed_record_name.clear();
                Vec::new()
            }
        }
    }

    /// Field → member-property mappings from the "Map fields to controls" grid
    /// (control-array targets only). Unmapped fields are skipped.
    fn control_array_mappings(&self, array_id: &str) -> Vec<FieldMapping> {
        self.rows
            .iter()
            .filter(|row| !row.target_member.trim().is_empty())
            .map(|row| {
                let property = self
                    .member_controls
                    .iter()
                    .find(|member| member.id == row.target_member)
                    .map(|member| member.property.clone())
                    .unwrap_or_else(|| "Text".to_owned());
                FieldMapping::new(
                    row.source_field.clone(),
                    BindingTargetPath::ControlProperty {
                        array_id: array_id.to_owned(),
                        control_id: row.target_member.clone(),
                        property_name: property,
                    },
                )
            })
            .collect()
    }

    fn to_binding(&self, form: &Form) -> Option<DataBindingDef> {
        let source_kind = self.selected_source?;
        let target = form.binding_target_descriptor_for_control(&self.target_control_id)?;
        let fields = self.binding_fields();
        let source = self.to_source_descriptor(source_kind, fields.clone());
        let mappings = match &target {
            BindingTargetDescriptor::ControlArray { array_id, .. } => {
                self.control_array_mappings(array_id)
            }
            _ => default_mappings_for_target(form, &target, &fields),
        };
        let mut binding = DataBindingDef::new(
            clean_or_default(&self.binding_id, "BINDING"),
            clean_or_default(&self.display_name, "Data binding"),
            source,
            target,
        )
        .with_mappings(mappings);
        binding.definition = self.definition.clone();
        // Only a source the runtime can write back to may be writable.
        if source_kind.can_be_written() {
            binding.mode = self.mode.clone();
        }
        Some(binding)
    }

    fn to_source_descriptor(
        &self,
        source_kind: BindingEditorSourceKind,
        fields: Vec<BindingField>,
    ) -> BindingSourceDescriptor {
        let key_fields: Vec<String> = fields
            .iter()
            .filter(|field| field.key)
            .map(|field| field.name.clone())
            .collect();
        match source_kind {
            BindingEditorSourceKind::IndexedFile => BindingSourceDescriptor::IndexedFile {
                definition_path: self.selected_indexed_file.trim().to_owned(),
                record_name: self.indexed_record_name.trim().to_owned(),
                key_field: key_fields.first().cloned(),
                fields,
                writable: true,
            },
            BindingEditorSourceKind::Sql => BindingSourceDescriptor::Sql {
                source_control_id: self.selected_sql_control.trim().to_owned(),
                query_name: "DEFAULT-QUERY".to_owned(),
                result_set_name: "RESULT-SET".to_owned(),
                fields,
                key_fields,
                writable: true,
                query: self.sql_query.trim().to_owned(),
                table_name: self.sql_table.trim().to_owned(),
            },
            BindingEditorSourceKind::CobolTable => BindingSourceDescriptor::CobolTable {
                table_name: self.selected_cobol_table.trim().to_owned(),
                occurs_item: self.selected_cobol_occurs_item(),
                fields,
                key_fields,
                writable: true,
            },
            BindingEditorSourceKind::RestApi => BindingSourceDescriptor::RestApi {
                source_control_id: self.selected_rest_control.trim().to_owned(),
                endpoint_name: clean_or_default(&self.rest_endpoint, "PRODUCTS-ENDPOINT"),
                response_data_item: "REST-RESPONSE".to_owned(),
                fields,
                update: None,
            },
            BindingEditorSourceKind::AgentAi => BindingSourceDescriptor::AgentAi {
                source_control_id: self.agent_controls.first().cloned().unwrap_or_default(),
                output_name: "DEFAULT-OUTPUT".to_owned(),
                fields,
                update: None,
            },
            BindingEditorSourceKind::PartiQl => BindingSourceDescriptor::PartiQl {
                source_control_id: self.partiql.selected.trim().to_owned(),
                query: self.partiql.query.trim().to_owned(),
                parameters: self.partiql.parameters.iter().map(|p| p.trim().to_owned()).collect(),
                fields,
                key_fields,
                writable: self.mode == BindingMode::Writable,
            },
        }
    }

    fn binding_fields(&self) -> Vec<BindingField> {
        let choices = DropdownChoices {
            cobol_tables: self.cobol_tables.clone(),
            indexed_files: self.indexed_files.clone(),
        };
        self.rows
            .iter()
            .map(|row| {
                let mut field = BindingField::new(row.source_field.clone(), row.data_type.clone());
                field.display_name = row.friendly_name.clone();
                field.cobol_mask = row.cobol_mask.clone();
                field.edit_control = row.edit_control.label().to_owned();
                field.nullable = !row.required;
                field.key = row.key;
                // A Dropdown's list is kept with the binding (spec 095) — but only a
                // list the runtime can read.
                if row.edit_control == BindingEditControl::Dropdown {
                    field.dropdown = row.dropdown.to_model(&choices);
                }
                field
            })
            .collect()
    }

    fn validate(&self) -> Result<(), String> {
        let source = self
            .selected_source
            .ok_or_else(|| crate::ui_text::tx("A binding source must be selected.").to_owned())?;
        if source == BindingEditorSourceKind::IndexedFile
            && self.selected_indexed_file.trim().is_empty()
        {
            return Err(crate::ui_text::tx("Indexed file must be selected.").to_owned());
        }
        if source == BindingEditorSourceKind::IndexedFile && self.indexed_record_name.trim().is_empty() {
            return Err(crate::ui_text::txf(
                "Indexed file {} could not be read.",
                &[&self.selected_indexed_file],
            ));
        }
        if source == BindingEditorSourceKind::Sql && self.selected_sql_control.trim().is_empty() {
            return Err(crate::ui_text::tx("SQL control must be selected.").to_owned());
        }
        if source == BindingEditorSourceKind::CobolTable {
            self.validate_cobol_table_source()?;
        }
        if source == BindingEditorSourceKind::RestApi {
            self.validate_rest_source()?;
        }
        if source == BindingEditorSourceKind::PartiQl {
            self.validate_partiql_source()?;
        }
        if self.rows.is_empty() {
            return Err(crate::ui_text::tx("At least one source field must remain visible.").to_owned());
        }
        if !self.rows.iter().any(|row| row.visible) {
            return Err(crate::ui_text::tx("At least one source field must be visible.").to_owned());
        }
        for row in &self.rows {
            if row.friendly_name.trim().is_empty() {
                return Err(crate::ui_text::txf("{} needs a friendly name.", &[&row.source_field]));
            }
            if source == BindingEditorSourceKind::RestApi && row.source_field.trim().is_empty() {
                return Err(crate::ui_text::tx("Every REST source field needs a JSONPath expression.").to_owned());
            }
            if source == BindingEditorSourceKind::Sql && row.source_field.trim().is_empty() {
                return Err(crate::ui_text::tx("Every SQL source field needs a column name.").to_owned());
            }
            if source == BindingEditorSourceKind::RestApi && !is_valid_jsonpath(&row.source_field) {
                return Err(crate::ui_text::txf(
                    "{} is not a valid JSONPath expression.",
                    &[&row.source_field],
                ));
            }
            if row.data_type != BindingDataType::Boolean && row.cobol_mask.trim().is_empty() {
                return Err(crate::ui_text::txf("{} needs a COBOL mask.", &[&row.source_field]));
            }
            if source != BindingEditorSourceKind::RestApi
                && row.edit_control == BindingEditControl::Dropdown
            {
                row.dropdown.validate(&row.source_field)?;
            }
        }
        Ok(())
    }

    /// Spec 108: the source control is one of the form's, the query (when there is
    /// one) is one `SELECT`, and every `?` has a parameter. The query's names are
    /// judged against the `.cidx` by the Guardian and Check, not here.
    fn validate_partiql_source(&self) -> Result<(), String> {
        if self.partiql.selected.trim().is_empty()
            || !self.partiql.controls.iter().any(|(id, _)| *id == self.partiql.selected)
        {
            return Err(crate::ui_text::tx("An IndexedFile control must be selected.").to_owned());
        }
        if self.partiql.parameters.iter().any(|p| p.trim().is_empty()) {
            return Err(crate::ui_text::tx("Every parameter needs a data item or a CONTROL::Property.").to_owned());
        }
        if !self.partiql.query.trim().is_empty() {
            let count = partiql_param_count(&self.partiql.query)?;
            if count != self.partiql.parameters.len() {
                return Err(crate::ui_text::txf(
                    "The query has {} ? parameter(s) and {} are listed.",
                    &[&count, &self.partiql.parameters.len()],
                ));
            }
        }
        Ok(())
    }

    fn validate_rest_source(&self) -> Result<(), String> {
        if self.rest_endpoint.trim().is_empty() {
            return Err(crate::ui_text::tx("REST API endpoint must be selected.").to_owned());
        }
        if !is_valid_url(&self.rest_endpoint) {
            return Err(crate::ui_text::tx("REST API endpoint must be a valid URL.").to_owned());
        }
        for header in &self.rest_headers {
            if header.name.trim().is_empty() && !header.value.trim().is_empty() {
                return Err(crate::ui_text::tx("Header names must be filled when a value is provided.").to_owned());
            }
        }
        self.rest_auth.validate()
    }

    fn validate_cobol_table_source(&self) -> Result<(), String> {
        if self.selected_cobol_table.trim().is_empty() {
            return Err(crate::ui_text::tx("COBOL table must be selected.").to_owned());
        }
        if !self
            .cobol_tables
            .iter()
            .any(|table| table.name == self.selected_cobol_table)
        {
            return Err(crate::ui_text::tx(
                "Selected COBOL table must resolve to an item with OCCURS, at any level, inside a GLOBAL 01.",
            )
            .to_owned());
        }
        if self.selected_cobol_occurs_item().trim().is_empty() {
            return Err(crate::ui_text::tx("COBOL table occurs item must be resolved.").to_owned());
        }
        Ok(())
    }

    fn selected_cobol_occurs_item(&self) -> String {
        self.cobol_tables
            .iter()
            .find(|table| table.name == self.selected_cobol_table)
            .map(|table| table.occurs_item.clone())
            .unwrap_or_default()
    }

    fn selected_cobol_table_meta(&self) -> Option<&CobolTableBindingMeta> {
        self.cobol_tables
            .iter()
            .find(|table| table.name == self.selected_cobol_table)
    }

    fn rows_for_selected_cobol_table(
        &self,
        previous_rows: &[BindingFieldRow],
    ) -> Vec<BindingFieldRow> {
        let Some(table) = self.selected_cobol_table_meta() else {
            return Vec::new();
        };
        table
            .fields
            .iter()
            .map(|field| {
                previous_rows
                    .iter()
                    .find(|row| row.source_field == field.name)
                    .cloned()
                    .unwrap_or_else(|| field.to_row())
            })
            .collect()
    }

    fn missing_cobol_table_fields(&self) -> Vec<CobolTableFieldMeta> {
        let Some(table) = self.selected_cobol_table_meta() else {
            return Vec::new();
        };
        table
            .fields
            .iter()
            .filter(|field| {
                !self
                    .rows
                    .iter()
                    .any(|row| row.source_field.eq_ignore_ascii_case(&field.name))
            })
            .cloned()
            .collect()
    }

    fn clear_selection(&mut self) {
        self.selected_source = None;
        self.selected_indexed_file.clear();
        self.selected_sql_control.clear();
        self.sql_query.clear();
        self.sql_table.clear();
        self.selected_cobol_table.clear();
        self.rest_endpoint.clear();
        self.rest_headers.clear();
        self.selected_cobol_field_to_add.clear();
        self.partiql.query.clear();
        self.partiql.parameters.clear();
        self.partiql.note = None;
        self.partiql.test = PartiqlTest::default();
        self.rows.clear();
        self.removed_rows.clear();
        self.dropdown_config_row = None;
        self.validation_error = None;
        self.confirm_clear = false;
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum BindingEditControl {
    Textbox,
    Dropdown,
    Checkbox,
}

impl BindingEditControl {
    const ALL: [Self; 3] = [Self::Textbox, Self::Dropdown, Self::Checkbox];

    fn label(&self) -> &'static str {
        match self {
            Self::Textbox => "Textbox",
            Self::Dropdown => "Dropdown",
            Self::Checkbox => "Checkbox",
        }
    }

    /// Reverse of [`label`] — parse a persisted `BindingField::edit_control` string
    /// back into the editor's enum (defaults to Textbox for anything unknown).
    fn from_label(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "dropdown" => Self::Dropdown,
            "checkbox" => Self::Checkbox,
            _ => Self::Textbox,
        }
    }
}

/// Rows the caption editor shows once a control's `WordWrap` is on — enough to
/// see a wrapped caption as the paragraph it is, without the inspector row
/// growing tall enough to push the rest of Appearance off-screen.
pub(crate) const CAPTION_WRAP_ROWS: usize = 3;

const DATA_BINDING_MODAL_SOURCES: [BindingEditorSourceKind; 5] = [
    BindingEditorSourceKind::IndexedFile,
    BindingEditorSourceKind::Sql,
    BindingEditorSourceKind::CobolTable,
    BindingEditorSourceKind::RestApi,
    BindingEditorSourceKind::PartiQl,
];

const MOCK_SQL_CONTROLS: &[&str] = &[
    "SQL-CUSTOMERS",
    "SQL-COUNTRIES",
    "SQL-ORDERS",
    "SQL-INVOICES",
];
const MOCK_COBOL_TABLES: &[&str] = &[
    "CUSTOMER_TIERS",
    "PAYMENT_TERMS",
    "ORDER_STATUS",
    "WS-CATEGORY-TABLE",
];
const MOCK_INDEXED_LOOKUPS: &[&str] = &["COUNTRY-CODES (CNTRYIDX)", "REGION-CODES (REGIONST)"];
const MOCK_REST_CONTROLS: &[&str] = &["REST-LOOKUP", "REST-COUNTRIES", "REST-STATUS"];

#[derive(Debug, Clone, PartialEq, Eq)]
struct CobolTableBindingMeta {
    name: String,
    occurs_item: String,
    fields: Vec<CobolTableFieldMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct CobolTableFieldMeta {
    name: String,
    picture: String,
    data_type: BindingDataType,
}

impl CobolTableFieldMeta {
    fn to_row(&self) -> BindingFieldRow {
        let mut row = BindingFieldRow::new(
            self.name.clone(),
            self.picture.clone(),
            self.data_type.clone(),
            friendly_name_from_cobol_name(&self.name),
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        );
        row.cobol_mask = format!("PIC {}", normalize_pic_template(&self.picture));
        row
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestMethod {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl RestMethod {
    const ALL: [Self; 5] = [Self::Get, Self::Post, Self::Put, Self::Patch, Self::Delete];

    fn label(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

#[derive(Debug, Clone, Default)]
struct HttpHeaderRow {
    name: String,
    value: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RestAuthMode {
    None,
    ApiKey,
    BearerToken,
    BasicAuth,
}

impl RestAuthMode {
    const ALL: [Self; 4] = [Self::None, Self::ApiKey, Self::BearerToken, Self::BasicAuth];

    fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::ApiKey => "API key",
            Self::BearerToken => "Bearer token",
            Self::BasicAuth => "Basic auth",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ApiKeyLocation {
    Header,
    Query,
}

impl ApiKeyLocation {
    const ALL: [Self; 2] = [Self::Header, Self::Query];

    fn label(self) -> &'static str {
        match self {
            Self::Header => "Header",
            Self::Query => "Query",
        }
    }
}

#[derive(Debug, Clone)]
struct RestAuth {
    mode: RestAuthMode,
    api_key_name: String,
    api_key_value: String,
    api_key_location: ApiKeyLocation,
    bearer_token: String,
    username: String,
    password: String,
}

impl Default for RestAuth {
    fn default() -> Self {
        Self {
            mode: RestAuthMode::None,
            api_key_name: String::new(),
            api_key_value: String::new(),
            api_key_location: ApiKeyLocation::Header,
            bearer_token: String::new(),
            username: String::new(),
            password: String::new(),
        }
    }
}

impl RestAuth {
    fn validate(&self) -> Result<(), String> {
        match self.mode {
            RestAuthMode::None => Ok(()),
            RestAuthMode::ApiKey => {
                if self.api_key_name.trim().is_empty() || self.api_key_value.trim().is_empty() {
                    Err(crate::ui_text::tx("API key authentication needs key name and key value.").to_owned())
                } else {
                    Ok(())
                }
            }
            RestAuthMode::BearerToken => {
                if self.bearer_token.trim().is_empty() {
                    Err(crate::ui_text::tx("Bearer token authentication needs a token.").to_owned())
                } else {
                    Ok(())
                }
            }
            RestAuthMode::BasicAuth => {
                if self.username.trim().is_empty() || self.password.trim().is_empty() {
                    Err(crate::ui_text::tx("Basic auth needs username and password.").to_owned())
                } else {
                    Ok(())
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropdownOrigin {
    IndexedFile,
    SqlControl,
    CobolTable,
    RestApi,
    StaticValues,
}

impl DropdownOrigin {
    const ALL: [Self; 5] = [
        Self::IndexedFile,
        Self::SqlControl,
        Self::CobolTable,
        Self::RestApi,
        Self::StaticValues,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::IndexedFile => "Indexed file",
            Self::SqlControl => "SQL control (result set)",
            Self::CobolTable => "COBOL table",
            Self::RestApi => "REST API",
            Self::StaticValues => "Static values",
        }
    }

    fn summary(self) -> &'static str {
        match self {
            Self::IndexedFile => "Indexed file",
            Self::SqlControl => "SQL control",
            Self::CobolTable => "COBOL table",
            Self::RestApi => "REST API",
            Self::StaticValues => "Static values",
        }
    }

    fn source_label(self) -> Option<&'static str> {
        match self {
            Self::IndexedFile => Some("Select indexed file"),
            Self::SqlControl => Some("Select SQL control"),
            Self::CobolTable => Some("Select COBOL table"),
            Self::RestApi => Some("Select REST API control"),
            Self::StaticValues => None,
        }
    }
}

#[derive(Debug, Clone)]
struct DropdownConfig {
    origin: Option<DropdownOrigin>,
    source_ref: String,
    display_field: String,
    value_field: String,
    line_limit: i64,
    static_options: String,
}

impl DropdownConfig {
    fn city() -> Self {
        Self {
            origin: Some(DropdownOrigin::IndexedFile),
            source_ref: "CITY-MASTER (CITYMAST)".to_owned(),
            display_field: "CITY-NAME (X(30))".to_owned(),
            value_field: "CITY-ID (9(04))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn status() -> Self {
        Self {
            origin: Some(DropdownOrigin::IndexedFile),
            source_ref: "STATUS-CODES (STATCDS)".to_owned(),
            display_field: "STATUS-DESC (X(20))".to_owned(),
            value_field: "STATUS-CODE (X(10))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn country_sql() -> Self {
        Self {
            origin: Some(DropdownOrigin::SqlControl),
            source_ref: "SQL-COUNTRIES".to_owned(),
            display_field: "COUNTRY_NAME (X(100))".to_owned(),
            value_field: "COUNTRY_ID (9(5))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn tier_cobol_table() -> Self {
        Self {
            origin: Some(DropdownOrigin::CobolTable),
            source_ref: "CUSTOMER_TIERS".to_owned(),
            display_field: "TIER_NAME (X(30))".to_owned(),
            value_field: "TIER_ID (9(2))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn category_cobol_table() -> Self {
        Self {
            origin: Some(DropdownOrigin::CobolTable),
            source_ref: "WS-CATEGORY-TABLE".to_owned(),
            display_field: "CATEGORY-NAME (X(30))".to_owned(),
            value_field: "CATEGORY-ID (9(04))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn region_indexed_file() -> Self {
        Self {
            origin: Some(DropdownOrigin::IndexedFile),
            source_ref: "REGION-CODES (REGIONST)".to_owned(),
            display_field: "REGION-NAME (X(30))".to_owned(),
            value_field: "REGION-ID (9(04))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn empty() -> Self {
        Self {
            origin: Some(DropdownOrigin::IndexedFile),
            source_ref: "CITY-MASTER (CITYMAST)".to_owned(),
            display_field: "CITY-NAME (X(30))".to_owned(),
            value_field: "CITY-ID (9(04))".to_owned(),
            line_limit: 1000,
            static_options: String::new(),
        }
    }

    fn validate(&self, field_name: &str) -> Result<(), String> {
        let origin = self
            .origin
            .ok_or_else(|| crate::ui_text::txf("{} needs a dropdown origin.", &[&field_name]))?;
        match origin {
            DropdownOrigin::StaticValues => {
                if self.static_options.trim().is_empty() {
                    return Err(crate::ui_text::txf("{} needs at least one static option.", &[&field_name]));
                }
            }
            DropdownOrigin::IndexedFile
            | DropdownOrigin::SqlControl
            | DropdownOrigin::CobolTable
            | DropdownOrigin::RestApi => {
                if self.line_limit <= 0 {
                    return Err(crate::ui_text::txf(
                        "{} needs a positive dropdown line limit.",
                        &[&field_name],
                    ));
                }
                if self.source_ref.trim().is_empty() {
                    return Err(crate::ui_text::txf("{} needs a dropdown source.", &[&field_name]));
                }
                if self.display_field.trim().is_empty() {
                    return Err(crate::ui_text::txf("{} needs a dropdown display field.", &[&field_name]));
                }
                if self.value_field.trim().is_empty() {
                    return Err(crate::ui_text::txf("{} needs a dropdown value field.", &[&field_name]));
                }
            }
        }
        Ok(())
    }

    fn summary(&self) -> &'static str {
        match self.origin {
            Some(origin) => crate::ui_text::tx(origin.summary()),
            None => "-",
        }
    }

    fn reset_for_origin(&mut self, origin: DropdownOrigin) {
        self.origin = Some(origin);
        self.source_ref.clear();
        self.display_field.clear();
        self.value_field.clear();
        match origin {
            DropdownOrigin::IndexedFile => {
                self.source_ref = "COUNTRY-CODES (CNTRYIDX)".to_owned();
                self.display_field = "COUNTRY_NAME (X(100))".to_owned();
                self.value_field = "COUNTRY_ID (9(5))".to_owned();
            }
            DropdownOrigin::SqlControl => {
                self.source_ref = "SQL-COUNTRIES".to_owned();
                self.display_field = "COUNTRY_NAME (X(100))".to_owned();
                self.value_field = "COUNTRY_ID (9(5))".to_owned();
            }
            DropdownOrigin::CobolTable => {
                self.source_ref = "CUSTOMER_TIERS".to_owned();
                self.display_field = "TIER_NAME (X(30))".to_owned();
                self.value_field = "TIER_ID (9(2))".to_owned();
            }
            DropdownOrigin::RestApi => {
                self.source_ref = "REST-LOOKUP".to_owned();
                self.display_field = "NAME (X(100))".to_owned();
                self.value_field = "ID (9(9))".to_owned();
            }
            DropdownOrigin::StaticValues => {
                self.static_options = "Y=Yes\nN=No".to_owned();
            }
        }
    }
}

#[derive(Debug, Clone)]
struct BindingFieldRow {
    source_field: String,
    picture: String,
    cobol_mask: String,
    data_type: BindingDataType,
    key: bool,
    required: bool,
    visible: bool,
    enabled: bool,
    friendly_name: String,
    edit_control: BindingEditControl,
    dropdown: DropdownConfig,
    /// For a control-array target: the member control id this field maps to
    /// (empty = unmapped). Ignored for other target kinds.
    target_member: String,
}

impl BindingFieldRow {
    fn new(
        source_field: impl Into<String>,
        picture: impl Into<String>,
        data_type: BindingDataType,
        friendly_name: impl Into<String>,
        edit_control: BindingEditControl,
        dropdown: DropdownConfig,
    ) -> Self {
        let picture = picture.into();
        Self {
            source_field: source_field.into(),
            picture: picture.clone(),
            cobol_mask: picture,
            data_type,
            key: false,
            required: true,
            visible: true,
            enabled: true,
            friendly_name: friendly_name.into(),
            edit_control,
            dropdown,
            target_member: String::new(),
        }
    }
}

fn sample_rest_field_rows() -> Vec<BindingFieldRow> {
    let mut rows = vec![
        BindingFieldRow::new(
            "$.[*].title",
            "PIC X(60)",
            BindingDataType::Text,
            "Title",
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        ),
        BindingFieldRow::new(
            "$.[*].price",
            "PIC S9(9)V99",
            BindingDataType::Decimal,
            "Price",
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        ),
        BindingFieldRow::new(
            "$.[*].category",
            "PIC X(30)",
            BindingDataType::Text,
            "Category",
            BindingEditControl::Dropdown,
            DropdownConfig::empty(),
        ),
        BindingFieldRow::new(
            "$.[*].available",
            "PIC X",
            BindingDataType::Boolean,
            "Available",
            BindingEditControl::Checkbox,
            DropdownConfig::empty(),
        ),
    ];
    rows[0].cobol_mask = "X(60)".to_owned();
    rows[1].cobol_mask = "S9(9)V99".to_owned();
    rows[2].cobol_mask = "X(30)".to_owned();
    rows[2].required = false;
    rows[3].cobol_mask = "X".to_owned();
    rows[3].required = false;
    rows
}

/// The ids of the form's controls of one type, in form order — what a SQL, REST
/// or Agent source can name (1.91.225).
fn control_ids_of_kind(form: &Form, kind: cobolt_forms::ControlType) -> Vec<String> {
    form.controls
        .iter()
        .filter(|control| control.control_type == kind)
        .map(|control| control.id.clone())
        .collect()
}

/// The binding type a PICTURE implies: a numeric picture with `V` is a Decimal,
/// any other numeric picture an Integer, everything else Text.
fn binding_data_type_for_pic(pic: &str) -> BindingDataType {
    match cobolt_indexed::parse_pic(pic).category {
        cobolt_indexed::PicCategory::Numeric | cobolt_indexed::PicCategory::Indicator => {
            if pic.to_ascii_uppercase().contains('V') {
                BindingDataType::Decimal
            } else {
                BindingDataType::Integer
            }
        }
        _ => BindingDataType::Text,
    }
}

/// What an indexed source offers: the record item's name and one row per leaf
/// field of the `.cidx` at `definition_path` — the field's PICTURE, the type it
/// implies, and whether it is part of the primary key. `None` when the
/// definition cannot be read or has no field (1.91.225: the editor used to seed
/// six sample fields and the constant record name `CUSTOMER-RECORD`).
fn indexed_definition_rows(definition_path: &str) -> Option<(String, Vec<BindingFieldRow>)> {
    let path = definition_path.trim();
    if path.is_empty() {
        return None;
    }
    let def = cobolt_indexed::load_indexed(cobolt_forms::assets::resolve(path)).ok()?;
    let root = def.record_root()?;
    let rows: Vec<BindingFieldRow> = root
        .all_leaves()
        .into_iter()
        .map(|leaf| {
            let pic = leaf.pic.trim_start_matches('\u{200B}').to_owned();
            let mut row = BindingFieldRow::new(
                leaf.name.clone(),
                pic.clone(),
                binding_data_type_for_pic(&pic),
                leaf.name.clone(),
                BindingEditControl::Textbox,
                DropdownConfig::empty(),
            );
            row.key = def
                .keys
                .primary
                .parts
                .iter()
                .any(|part| part.field_name.eq_ignore_ascii_case(&leaf.name));
            row
        })
        .collect();
    if rows.is_empty() {
        return None;
    }
    Some((root.name.clone(), rows))
}


// ── Spec 108 (R39): the PartiQL source of the binding editor ────────────────

/// The form's real `IndexedFile` controls, as `(id, .cidx path)` — never a stand-in.
fn partiql_controls_of(form: &Form) -> Vec<(String, String)> {
    form.controls
        .iter()
        .filter(|control| control.control_type == cobolt_forms::ControlType::IndexedFile)
        .map(|control| {
            let cidx = control.get_prop("IndexedFile").map(|p| p.as_str().trim().to_owned()).unwrap_or_default();
            (control.id.clone(), cidx)
        })
        .collect()
}

/// What a PartiQL parameter can name: the form's WORKING-STORAGE data items, then
/// `CONTROL::Property` for the properties a control holds a value in.
fn partiql_parameter_choices(form: &Form) -> Vec<String> {
    let mut choices: Vec<String> = Vec::new();
    let ws = form.user_ws_source.trim();
    if !ws.is_empty() {
        let source = format!(
            "IDENTIFICATION DIVISION.\nPROGRAM-ID. BINDING-METADATA.\nDATA DIVISION.\nWORKING-STORAGE SECTION.\n{ws}\nPROCEDURE DIVISION.\nMAIN.\n    STOP RUN.\n"
        );
        if let Some(data) = parse(tokenize(&source, SourceFormat::Free)).program.and_then(|p| p.data) {
            fn walk(item: &DataDecl, out: &mut Vec<String>) {
                if item.level != 88 && item.level != 66 {
                    if let Some(name) = &item.name {
                        out.push(name.clone());
                    }
                }
                for child in &item.children {
                    walk(child, out);
                }
            }
            for section in &data.sections {
                if let DataSection::WorkingStorage(items) = section {
                    for item in items {
                        walk(item, &mut choices);
                    }
                }
            }
        }
    }
    for control in &form.controls {
        let id = &control.id;
        for property in ["Text", "Value", "SelectedValue"] {
            if control.get_prop(property).is_some() {
                choices.push(format!("{id}::{property}"));
            }
        }
    }
    choices
}

/// A `.cidx` read for the PartiQL section: its definition and the schema the
/// executor works on (the table is the `.cidx` stem, upper-case).
struct PartiqlFile {
    def: cobolt_indexed::IndexedDefinition,
    schema: cobolt_runtime::partiql::schema::Schema,
}

impl PartiqlFile {
    /// The RECORD KEY's fields.
    fn key_parts(&self) -> Vec<String> {
        self.schema.primary.parts.iter().map(|p| p.field_name.clone()).collect()
    }
}

fn partiql_load_file(cidx: &str) -> Result<PartiqlFile, String> {
    let cidx = cidx.trim();
    if cidx.is_empty() {
        return Err(crate::ui_text::tx("The IndexedFile control names no definition (.cidx).").to_owned());
    }
    let def = cobolt_indexed::load_indexed(cobolt_forms::assets::resolve(cidx))
        .map_err(|_| crate::ui_text::txf("The definition {} could not be read.", &[&cidx]))?;
    let table = std::path::Path::new(cidx)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_uppercase();
    let schema = cobolt_runtime::partiql::schema::Schema::from_definition(&table, &def)
        .map_err(|_| crate::ui_text::txf("The definition {} could not be read.", &[&cidx]))?;
    Ok(PartiqlFile { def, schema })
}

/// How many `?` the query holds, or the parser's own (English) message.
fn partiql_param_count(query: &str) -> Result<usize, String> {
    use cobolt_runtime::partiql::parser::{parse_statement, Statement};
    let parsed = parse_statement(query).map_err(|e| e.text())?;
    if !matches!(parsed.statement, Statement::Select(_)) {
        return Err(crate::ui_text::tx("A binding query must be one SELECT: the other statements write.").to_owned());
    }
    Ok(parsed.param_count)
}

/// The seed of the Fields grid.
struct PartiqlSeed {
    rows: Vec<BindingFieldRow>,
    key_parts: Vec<String>,
}

/// The rows a query's projection gives against the `.cidx`: one per column, with the
/// real field name and PICTURE (a plain field), the key flag for a RECORD KEY part,
/// and — for a computed column — the type the executor gives it (`S9(18)` / `X(60)`,
/// both editable). An empty query seeds every leaf of the record, as the control's
/// own result set shows them.
fn partiql_seed(cidx: &str, query: &str) -> Result<PartiqlSeed, String> {
    use cobolt_runtime::partiql::analyze::{analyze, RExpr, RStmt, Ty};
    use cobolt_runtime::partiql::parser::parse_statement;
    let file = partiql_load_file(cidx)?;
    let key_parts = file.key_parts();
    let is_key = |name: &str| key_parts.iter().any(|k| k.eq_ignore_ascii_case(name));
    let leaves = file.def.record_root().map(|root| root.all_leaves()).unwrap_or_default();
    let pic_of = |name: &str| {
        leaves
            .iter()
            .find(|leaf| leaf.name.eq_ignore_ascii_case(name))
            .map(|leaf| leaf.pic.trim_start_matches('\u{200B}').to_owned())
    };
    let row = |name: &str, pic: &str| {
        let mut row = BindingFieldRow::new(
            name.to_owned(),
            pic.to_owned(),
            binding_data_type_for_pic(pic),
            name.to_owned(),
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        );
        row.key = is_key(name);
        row
    };
    let rows: Vec<BindingFieldRow> = if query.trim().is_empty() {
        leaves.iter().map(|leaf| row(&leaf.name, leaf.pic.trim_start_matches('\u{200B}'))).collect()
    } else {
        let parsed = parse_statement(query).map_err(|e| e.text())?;
        let analyzed = analyze(&parsed, &file.schema, false).map_err(|e| e.text())?;
        let RStmt::Select(select) = &analyzed.stmt else {
            return Err(crate::ui_text::tx("A binding query must be one SELECT: the other statements write.").to_owned());
        };
        select
            .columns
            .iter()
            .map(|column| match &column.expr {
                RExpr::Field(at) => {
                    let field = &file.schema.fields[at.field];
                    let pic = pic_of(&field.name).unwrap_or_else(|| "X(30)".to_owned());
                    row(&column.name, &pic)
                }
                _ => match column.ty {
                    Some(Ty::Num) => {
                        let mut r = row(&column.name, "S9(18)");
                        r.key = false;
                        r
                    }
                    _ => {
                        let mut r = row(&column.name, "X(60)");
                        r.key = false;
                        r
                    }
                },
            })
            .collect()
    };
    Ok(PartiqlSeed { rows, key_parts })
}

/// Most items "Test query" lists.
const PARTIQL_TEST_SHOWN: usize = 50;

/// What "Test query" found: the read class, every item counted, the first
/// [`PARTIQL_TEST_SHOWN`] as `NAME = value | …` lines, or the error (the engine's
/// own text — `LastError` — stays English).
#[derive(Debug, Clone, Default, PartialEq)]
struct PartiqlTestOutcome {
    class: Option<&'static str>,
    count: usize,
    lines: Vec<String>,
    error: Option<String>,
}

impl PartiqlTestOutcome {
    fn failed(message: String) -> Self {
        Self { error: Some(message), ..Self::default() }
    }
}

/// The store a read-only test opens, chosen as the runtime chooses it: the data
/// file's own container first, then the definition's storage class.
fn partiql_open_input(
    def: &cobolt_indexed::IndexedDefinition,
    path: &std::path::Path,
) -> Result<Box<dyn cobolt_runtime::indexed::IndexedStore>, String> {
    use cobolt_runtime::indexed::{IndexedFile, IndexedStore, OpenMode};
    use cobolt_runtime::indexed_disk::DiskIndexedFile;
    use cobolt_runtime::indexed_redb::RedbIndexedFile;
    let (primary, alts) = cobolt_runtime::indexed_ide::key_specs_from_def(def);
    let reclen = (def.record_length() as usize).max(1);
    let names: Vec<Option<String>> = std::iter::once(def.keys.primary.name.clone())
        .chain(def.keys.alternates.iter().map(|k| k.name.clone()))
        .collect();
    let text = Some(cobolt_runtime::indexed_ide::definition_text_of(def));
    let mut magic = [0u8; 8];
    let n = {
        use std::io::Read as _;
        std::fs::File::open(path).and_then(|mut f| f.read(&mut magic)).unwrap_or(0)
    };
    let is_redb = n >= 4 && &magic[0..4] == b"redb";
    let p = path.to_string_lossy().to_string();
    let mut store: Box<dyn IndexedStore> = if is_redb && def.storage == cobolt_indexed::StorageMode::Disk {
        let mut e = RedbIndexedFile::new(&p, reclen, primary, alts);
        e.set_key_names(names);
        e.set_compressing(def.compression);
        e.set_definition(text);
        e.set_strict_metadata(false);
        Box::new(e)
    } else if def.storage == cobolt_indexed::StorageMode::Memory {
        let mut e = IndexedFile::new(&p, reclen, primary, alts);
        e.set_key_names(names);
        e.set_compressing(def.compression);
        e.set_persist(def.persistence);
        e.set_definition(text);
        Box::new(e)
    } else {
        let mut e = DiskIndexedFile::new(&p, reclen, primary, alts);
        e.set_key_names(names);
        e.set_compressing(def.compression);
        e.set_definition(text);
        Box::new(e)
    };
    let code = store.open(OpenMode::Input);
    if code.starts_with('0') {
        Ok(store)
    } else {
        Err(crate::ui_text::txf("The data file could not be opened for reading (FILE STATUS {}).", &[&code]))
    }
}

/// Run a binding query READ-ONLY against the control's data file: the file is opened
/// `INPUT`, only a `SELECT` runs, and each `?` takes the typed value in order (text
/// the executor coerces to the type it meets, as for a `CONTROL::Property`).
fn partiql_test_query(cidx: &str, query: &str, values: &[String]) -> PartiqlTestOutcome {
    use cobolt_runtime::partiql::analyze::{analyze, RStmt};
    use cobolt_runtime::partiql::exec::{bind, execute, Arg};
    use cobolt_runtime::partiql::parser::parse_statement;
    if query.trim().is_empty() {
        return PartiqlTestOutcome::failed(crate::ui_text::tx("Write a query to test.").to_owned());
    }
    let file = match partiql_load_file(cidx) {
        Ok(file) => file,
        Err(message) => return PartiqlTestOutcome::failed(message),
    };
    let analyzed = match parse_statement(query).and_then(|p| analyze(&p, &file.schema, false)) {
        Ok(analyzed) => analyzed,
        Err(e) => return PartiqlTestOutcome::failed(e.text()),
    };
    if !matches!(analyzed.stmt, RStmt::Select(_)) {
        return PartiqlTestOutcome::failed(
            crate::ui_text::tx("A binding query must be one SELECT: the other statements write.").to_owned(),
        );
    }
    let args: Vec<Arg> = values.iter().map(|v| Arg::Text(v.clone())).collect();
    let params = match bind(&[&analyzed], &args) {
        Ok(params) => params,
        Err(e) => return PartiqlTestOutcome::failed(e.text()),
    };
    let data_path = cobolt_forms::assets::resolve(&file.def.assign_path);
    if !data_path.exists() {
        return PartiqlTestOutcome::failed(crate::ui_text::txf(
            "The data file {} does not exist yet: there is nothing to read.",
            &[&data_path.display()],
        ));
    }
    let mut store = match partiql_open_input(&file.def, &data_path) {
        Ok(store) => store,
        Err(message) => return PartiqlTestOutcome::failed(message),
    };
    let outcome = execute(store.as_mut(), &file.schema, &analyzed, &params);
    store.close();
    if let Some(error) = &outcome.error {
        return PartiqlTestOutcome::failed(error.text());
    }
    let lines = outcome
        .items
        .iter()
        .take(PARTIQL_TEST_SHOWN)
        .map(|item| {
            item.cols
                .iter()
                .enumerate()
                .map(|(i, col)| format!("{} = {}", col.name, item.text(i)))
                .collect::<Vec<_>>()
                .join(" | ")
        })
        .collect();
    PartiqlTestOutcome {
        class: outcome.class.map(|class| class.name()),
        count: outcome.count,
        lines,
        error: None,
    }
}

fn cobol_table_binding_metadata(form: &Form) -> Vec<CobolTableBindingMeta> {
    let ws = form.user_ws_source.trim();
    if ws.is_empty() {
        return Vec::new();
    }
    let source = format!(
        "IDENTIFICATION DIVISION.\n\
         PROGRAM-ID. BINDING-METADATA.\n\
         DATA DIVISION.\n\
         WORKING-STORAGE SECTION.\n\
         {ws}\n\
         PROCEDURE DIVISION.\n\
         MAIN.\n\
             STOP RUN.\n"
    );
    let result = parse(tokenize(&source, SourceFormat::Free));
    let Some(program) = result.program else {
        return Vec::new();
    };
    let Some(data) = program.data else {
        return Vec::new();
    };
    data.sections
        .iter()
        .filter_map(|section| match section {
            DataSection::WorkingStorage(items) => Some(items),
            _ => None,
        })
        .flat_map(|items| items.iter())
        .flat_map(cobol_tables_under_root)
        .collect()
}

/// Every table under a GLOBAL 01: each item carrying OCCURS, at ANY level
/// (01 through 49), that is not itself inside another OCCURS. Only the 01
/// itself and its direct children used to be searched, and only the first
/// OCCURS found there, so a table declared deeper in a group was never
/// offered (operator, 2026-09-25). The table found by that old rule keeps
/// the 01's name, so bindings saved against it still resolve; any other
/// table is named by its own OCCURS item.
fn cobol_tables_under_root(root: &DataDecl) -> Vec<CobolTableBindingMeta> {
    if root.level != 1 || !root.is_global {
        return Vec::new();
    }
    let Some(root_name) = root.name.as_ref() else {
        return Vec::new();
    };
    let legacy: Option<&DataDecl> = if root.occurs.is_some() {
        Some(root)
    } else {
        root.children.iter().find(|child| child.occurs.is_some())
    };
    let mut found: Vec<&DataDecl> = Vec::new();
    outermost_occurs(root, &mut found);
    found
        .into_iter()
        .filter_map(|item| {
            let name = if legacy.is_some_and(|l| std::ptr::eq(l, item)) {
                root_name.clone()
            } else {
                item.name.as_ref()?.clone()
            };
            cobol_table_meta(name, item)
        })
        .collect()
}

fn outermost_occurs<'a>(item: &'a DataDecl, found: &mut Vec<&'a DataDecl>) {
    if item.occurs.is_some() {
        found.push(item);
        return;
    }
    for child in &item.children {
        outermost_occurs(child, found);
    }
}

fn cobol_table_meta(name: String, occurs_item: &DataDecl) -> Option<CobolTableBindingMeta> {
    let occurs_name = occurs_item.name.as_ref()?.clone();
    let mut fields = Vec::new();
    collect_cobol_table_fields(occurs_item, &mut fields);
    // An ELEMENTARY item with OCCURS (`05 UF PIC XX OCCURS 27.`, or a whole
    // `01 … PIC XX OCCURS 27`) is a one-column table: its own entries are the
    // column. It has no subordinate fields, so without this it was silently
    // left out of the table list (operator report, 2026-09-25).
    if fields.is_empty() {
        if let Some(pic) = &occurs_item.picture {
            fields.push(CobolTableFieldMeta {
                name: occurs_name.clone(),
                picture: pic.template.clone(),
                data_type: binding_data_type_from_pic(pic.kind, &pic.template),
            });
        }
    }
    if fields.is_empty() {
        return None;
    }
    Some(CobolTableBindingMeta {
        name,
        occurs_item: occurs_name,
        fields,
    })
}

fn collect_cobol_table_fields(item: &DataDecl, fields: &mut Vec<CobolTableFieldMeta>) {
    for child in &item.children {
        if let (Some(name), Some(pic)) = (&child.name, &child.picture) {
            fields.push(CobolTableFieldMeta {
                name: name.clone(),
                picture: pic.template.clone(),
                data_type: binding_data_type_from_pic(pic.kind, &pic.template),
            });
        }
        if !child.children.is_empty() {
            collect_cobol_table_fields(child, fields);
        }
    }
}

fn binding_data_type_from_pic(kind: PicKind, template: &str) -> BindingDataType {
    match kind {
        PicKind::Numeric | PicKind::NumericEdited => {
            if template.contains('V') || template.contains('v') {
                BindingDataType::Decimal
            } else {
                BindingDataType::Integer
            }
        }
        PicKind::Alphabetic
        | PicKind::Alphanumeric
        | PicKind::AlphanumericEdited
        | PicKind::National
        | PicKind::Utf8 => BindingDataType::Text,
    }
}

fn normalize_pic_template(template: &str) -> String {
    let mut normalized = String::with_capacity(template.len());
    let mut chars = template.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '(' {
            normalized.push(ch);
            let mut digits = String::new();
            while let Some(next) = chars.peek().copied() {
                if next == ')' {
                    break;
                }
                digits.push(next);
                chars.next();
            }
            if digits.chars().all(|ch| ch.is_ascii_digit()) {
                let trimmed = digits.trim_start_matches('0');
                normalized.push_str(if trimmed.is_empty() { "0" } else { trimmed });
            } else {
                normalized.push_str(&digits);
            }
        } else {
            normalized.push(ch);
        }
    }
    normalized
}

fn friendly_name_from_cobol_name(name: &str) -> String {
    name.split(['-', '_'])
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let mut word = String::new();
            word.push(first.to_ascii_uppercase());
            for ch in chars {
                word.push(ch.to_ascii_lowercase());
            }
            word
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn binding_data_type_label(data_type: &BindingDataType) -> &'static str {
    match data_type {
        BindingDataType::Text => "Text",
        BindingDataType::Integer => "Integer",
        BindingDataType::Decimal => "Decimal",
        BindingDataType::Boolean => "Boolean",
        BindingDataType::Date => "Date",
        BindingDataType::DateTime => "DateTime",
        BindingDataType::Json => "Json",
        BindingDataType::Unknown => "Unknown",
    }
}

fn rest_detected_type_label(data_type: &BindingDataType) -> &'static str {
    match data_type {
        BindingDataType::Text => "String",
        BindingDataType::Integer | BindingDataType::Decimal => "Number",
        BindingDataType::Boolean => "Boolean",
        BindingDataType::Json => "Object",
        BindingDataType::Date | BindingDataType::DateTime => "String",
        BindingDataType::Unknown => "Unknown",
    }
}

fn is_valid_url(value: &str) -> bool {
    let trimmed = value.trim();
    let Some(rest) = trimmed
        .strip_prefix("https://")
        .or_else(|| trimmed.strip_prefix("http://"))
    else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or_default();
    !host.is_empty() && host.contains('.')
}

fn is_valid_jsonpath(value: &str) -> bool {
    let trimmed = value.trim();
    trimmed.starts_with('$') && !trimmed.contains(' ')
}

fn rest_response_preview_json() -> &'static str {
    r#"[
  {
    "title": "Wireless Headphones",
    "price": 129.99,
    "category": "Electronics",
    "available": true
  },
  {
    "title": "Bluetooth Speaker",
    "price": 59.50,
    "category": "Audio",
    "available": true
  }
]"#
}

fn rest_help_sample_json() -> &'static str {
    r#"[
  {
    "title": "Wireless Headphones",
    "price": 129.99,
    "category": "Electronics",
    "available": true
  }
]"#
}

fn clean_or_default(value: &str, fallback: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        fallback.to_owned()
    } else {
        trimmed.to_owned()
    }
}

fn next_panel_binding_id(
    form: &Form,
    source_kind: BindingEditorSourceKind,
    target_control_id: &str,
) -> String {
    let mut normalized = String::with_capacity(target_control_id.len());
    for ch in target_control_id.chars() {
        if ch.is_ascii_alphanumeric() {
            normalized.push(ch.to_ascii_uppercase());
        } else {
            normalized.push('-');
        }
    }
    let normalized = normalized.trim_matches('-');
    let base = format!("BIND-{}-{}", source_kind.id_fragment(), normalized);
    if !form
        .data_bindings
        .iter()
        .any(|binding| binding.id.eq_ignore_ascii_case(&base))
    {
        return base;
    }
    for n in 2.. {
        let candidate = format!("{base}-{n}");
        if !form
            .data_bindings
            .iter()
            .any(|binding| binding.id.eq_ignore_ascii_case(&candidate))
        {
            return candidate;
        }
    }
    unreachable!("unbounded suffix search must return")
}

/// The binding editor's "Definition for AI": the same text area and tooltip as the Properties pane's rows.
fn show_binding_definition(ui: &mut Ui, editor: &mut BindingEditorState, tr: &Tr) {
    ui.horizontal_top(|ui| {
        ui.label(super::definition_box::label_with_colon(tr.lbl_definition_ai)).on_hover_ui(|ui| {
            ui.set_max_width(380.0);
            ui.label(tr.tip_def_ai_binding);
        });
        let id = egui::Id::new(("binding-definition", editor.target_control_id.clone()));
        super::definition_box::comment_editor_out(ui, &mut editor.definition, Some(id));
    });
}

fn show_binding_source_selector(ui: &mut Ui, editor: &mut BindingEditorState, tr: &Tr) {
    let selected_fill = Color32::from_rgba_unmultiplied(44, 111, 210, 70);
    let idle_fill = Color32::from_rgba_unmultiplied(16, 18, 22, 210);
    let selected_stroke = egui::Stroke::new(1.5, Color32::from_rgb(70, 145, 255));
    let idle_stroke = egui::Stroke::new(1.0, Color32::from_rgb(75, 80, 88));

    ui.horizontal_wrapped(|ui| {
        for source_kind in DATA_BINDING_MODAL_SOURCES {
            let enabled = source_kind != BindingEditorSourceKind::IndexedFile
                || !editor.indexed_files.is_empty();
            let selected = editor.selected_source == Some(source_kind);
            let icon = match source_kind {
                BindingEditorSourceKind::IndexedFile => "[file]",
                BindingEditorSourceKind::Sql => "(db)",
                BindingEditorSourceKind::CobolTable => "[grid]",
                BindingEditorSourceKind::RestApi => "(cloud)",
                BindingEditorSourceKind::AgentAi => "(ai)",
                BindingEditorSourceKind::PartiQl => "[?]",
            };
            let text_color = if selected {
                Color32::from_rgb(210, 230, 255)
            } else {
                Color32::from_rgb(205, 208, 216)
            };
            let button = egui::Button::new(
                RichText::new(format!("{icon} {}", source_kind.label(tr))).color(text_color),
            )
            .min_size(egui::vec2(170.0, 42.0))
            .fill(if selected { selected_fill } else { idle_fill })
            .stroke(if selected {
                selected_stroke
            } else {
                idle_stroke
            });
            if ui.add_enabled(enabled, button).clicked() {
                editor.select_source(source_kind);
            }
        }
    });
}

fn show_clear_selection_banner(ui: &mut Ui, editor: &mut BindingEditorState) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(78, 31, 30, 130))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(112, 58, 56)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.colored_label(Color32::from_rgb(255, 115, 100), "!");
                ui.label(crate::ui_text::tx("Clearing the selection will delete the previous binding configuration."));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(
                            RichText::new(crate::ui_text::tx("Clear selection"))
                                .color(Color32::from_rgb(255, 120, 110)),
                        )
                        .clicked()
                    {
                        editor.confirm_clear = true;
                    }
                });
            });
        });

    if editor.confirm_clear {
        let mut confirm_open = true;
        egui::Window::new(crate::ui_text::tx("Clear binding configuration?"))
            .collapsible(false)
            .resizable(false)
            .open(&mut confirm_open)
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .show(ui.ctx(), |ui| {
                ui.label(crate::ui_text::tx("The previous binding configuration will be deleted."));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::ui_text::tx("Cancel")).clicked() {
                        editor.confirm_clear = false;
                    }
                    if ui
                        .button(
                            RichText::new(crate::ui_text::tx("Confirm clear")).color(Color32::from_rgb(255, 120, 110)),
                        )
                        .clicked()
                    {
                        editor.clear_selection();
                    }
                });
            });
        if !confirm_open {
            editor.confirm_clear = false;
        }
    }
}

fn show_indexed_source_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("Indexed file source"));
    ui.add_space(8.0);
    // The project's definitions, and nothing else (1.91.225: the picker used to
    // offer a stand-in file, and a fake preview followed it).
    if editor.indexed_files.is_empty() {
        ui.label(
            RichText::new(crate::ui_text::tx("No indexed files in project"))
                .small()
                .color(Color32::GRAY),
        );
        return;
    }
    let before = editor.selected_indexed_file.clone();
    ui.horizontal(|ui| {
        ui.label(crate::ui_text::tx("Indexed file:"));
        egui::ComboBox::from_id_salt("data_binding_indexed_file")
            .selected_text(editor.selected_indexed_file.clone())
            .width(330.0)
            .show_ui(ui, |ui| {
                for file in editor.indexed_files.clone() {
                    ui.selectable_value(&mut editor.selected_indexed_file, file.clone(), file);
                }
            });
    });
    // Another definition: its own fields replace the rows.
    if editor.selected_indexed_file != before {
        editor.rows = editor.load_indexed_rows();
        editor.removed_rows.clear();
        editor.dropdown_config_row = None;
    }
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.label(crate::ui_text::tx("Record name:"));
        if editor.indexed_record_name.is_empty() {
            ui.label(
                RichText::new(crate::ui_text::txf(
                    "Indexed file {} could not be read.",
                    &[&editor.selected_indexed_file],
                ))
                .small()
                .color(Color32::GRAY),
            );
        } else {
            ui.monospace(&editor.indexed_record_name);
        }
    });
}

fn show_sql_source_section(ui: &mut Ui, editor: &mut BindingEditorState, tr: &Tr) {
    ui.heading(crate::ui_text::tx("SQL control"));
    ui.add_space(8.0);
    // The form's own SqlDatabase controls (1.91.225): nothing else can run the
    // query. The columns are the SELECT's, added by hand under the fields grid.
    if editor.sql_controls.is_empty() {
        ui.label(
            RichText::new(crate::ui_text::tx("No SqlDatabase control on this form."))
                .small()
                .color(Color32::GRAY),
        );
    } else {
        egui::ComboBox::from_id_salt("data_binding_sql_control")
            .selected_text(editor.selected_sql_control.clone())
            .width(330.0)
            .show_ui(ui, |ui| {
                for control in editor.sql_controls.clone() {
                    ui.selectable_value(&mut editor.selected_sql_control, control.clone(), control);
                }
            });
    }
    ui.add_space(8.0);
    // Spec 094: what fills the grid, and what an edit updates.
    ui.label(tr.dg_sql_query);
    ui.add(
        egui::TextEdit::multiline(&mut editor.sql_query)
            .id_salt("data_binding_sql_query")
            .desired_rows(3)
            .desired_width(330.0)
            .font(egui::TextStyle::Monospace),
    );
    ui.add_space(4.0);
    ui.label(tr.dg_sql_table);
    ui.add(egui::TextEdit::singleline(&mut editor.sql_table).id_salt("data_binding_sql_table").desired_width(330.0));
    ui.add_space(4.0);
    ui.label(RichText::new(tr.dg_sql_hint).small().color(Color32::GRAY));
}

/// Spec 108 (R39): the PartiQL source — the form's `IndexedFile` control, the
/// query, its parameters, and the read-only "Test query".
fn show_partiql_source_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("PartiQL source"));
    ui.add_space(8.0);
    // The form's own IndexedFile controls: nothing else can run the query.
    if editor.partiql.controls.is_empty() {
        ui.label(
            RichText::new(crate::ui_text::tx("No IndexedFile control on this form."))
                .small()
                .color(Color32::GRAY),
        );
        return;
    }
    let before = editor.partiql.selected.clone();
    ui.horizontal(|ui| {
        ui.label(crate::ui_text::tx("IndexedFile control"));
        egui::ComboBox::from_id_salt("data_binding_partiql_control")
            .selected_text(editor.partiql.selected.clone())
            .width(330.0)
            .show_ui(ui, |ui| {
                for (id, _) in editor.partiql.controls.clone() {
                    ui.selectable_value(&mut editor.partiql.selected, id.clone(), id);
                }
            });
    });
    if editor.partiql.selected != before {
        editor.reseed_partiql();
    }
    ui.add_space(8.0);
    ui.label(crate::ui_text::tx("Query (SELECT that fills the control)"));
    ui.add(
        egui::TextEdit::multiline(&mut editor.partiql.query)
            .id_salt("data_binding_partiql_query")
            .desired_rows(4)
            .desired_width(520.0)
            .font(egui::TextStyle::Monospace),
    );
    ui.label(RichText::new(crate::ui_text::tx(
        "One SELECT on the control's file; each ? takes the next parameter. Leave it empty to follow the control's own result set.",
    ))
    .small()
    .color(Color32::GRAY));
    ui.add_space(8.0);

    // Parameters: one per `?`, in order; add, remove, reorder.
    ui.label(crate::ui_text::tx("Parameters (one for each ?, in order)"));
    let mut remove_at: Option<usize> = None;
    let mut move_up: Option<usize> = None;
    let mut move_down: Option<usize> = None;
    let count = editor.partiql.parameters.len();
    let choices = editor.partiql.choices.clone();
    for index in 0..count {
        ui.horizontal(|ui| {
            ui.label(format!("{}.", index + 1));
            ui.add(
                egui::TextEdit::singleline(&mut editor.partiql.parameters[index])
                    .id_salt(format!("data_binding_partiql_param_{index}"))
                    .desired_width(260.0)
                    .font(egui::TextStyle::Monospace),
            );
            egui::ComboBox::from_id_salt(format!("data_binding_partiql_param_pick_{index}"))
                .selected_text("▾")
                .width(40.0)
                .show_ui(ui, |ui| {
                    if choices.is_empty() {
                        ui.label(RichText::new(crate::ui_text::tx("(none)")).small().color(Color32::GRAY));
                    }
                    for choice in &choices {
                        if ui.selectable_label(false, choice).clicked() {
                            editor.partiql.parameters[index] = choice.clone();
                        }
                    }
                })
                .response
                .on_hover_text(crate::ui_text::tx("Pick a data item or a control property"));
            if ui.add_enabled(index > 0, egui::Button::new("↑").small()).on_hover_text(crate::ui_text::tx("Move up")).clicked() {
                move_up = Some(index);
            }
            if ui
                .add_enabled(index + 1 < count, egui::Button::new("↓").small())
                .on_hover_text(crate::ui_text::tx("Move down"))
                .clicked()
            {
                move_down = Some(index);
            }
            if ui.small_button("X").on_hover_text(crate::ui_text::tx("Remove parameter")).clicked() {
                remove_at = Some(index);
            }
        });
    }
    if let Some(i) = move_up {
        editor.partiql.parameters.swap(i, i - 1);
    }
    if let Some(i) = move_down {
        editor.partiql.parameters.swap(i, i + 1);
    }
    if let Some(i) = remove_at {
        editor.partiql.parameters.remove(i);
    }
    if ui.button(crate::ui_text::tx("+ Add parameter")).clicked() {
        editor.partiql.parameters.push(String::new());
    }
    // The count the query asks for, against the list.
    if !editor.partiql.query.trim().is_empty() {
        match partiql_param_count(&editor.partiql.query) {
            Ok(wanted) if wanted != editor.partiql.parameters.len() => {
                ui.colored_label(
                    Color32::from_rgb(255, 176, 0),
                    crate::ui_text::txf(
                        "The query has {} ? parameter(s) and {} are listed.",
                        &[&wanted, &editor.partiql.parameters.len()],
                    ),
                );
            }
            _ => {}
        }
    }
    ui.add_space(8.0);

    ui.horizontal(|ui| {
        if ui
            .button(crate::ui_text::tx("Fields from the query"))
            .on_hover_text(crate::ui_text::tx(
                "Rebuild the fields from the query's columns and the PICTUREs of the .cidx; a field that already has a row keeps its settings.",
            ))
            .clicked()
        {
            editor.reseed_partiql();
        }
        if ui
            .button(crate::ui_text::tx("Test query"))
            .on_hover_text(crate::ui_text::tx("Run the query on the data file for reading only; nothing is changed."))
            .clicked()
        {
            editor.partiql.test.open = !editor.partiql.test.open;
        }
    });
    if let Some(note) = &editor.partiql.note {
        ui.colored_label(Color32::from_rgb(255, 120, 110), note);
    }
    if editor.partiql.test.open {
        show_partiql_test(ui, editor);
    }
}

/// The "Test query" area: a value per `?`, then the read-only run and its result.
/// A fixed-height list, so the window never grows with the result.
fn show_partiql_test(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.add_space(6.0);
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(18, 21, 25, 215))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(50, 57, 64)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.label(RichText::new(crate::ui_text::tx("Test query")).strong());
            if editor.partiql.query.trim().is_empty() {
                ui.label(RichText::new(crate::ui_text::tx("Write a query to test.")).small().color(Color32::GRAY));
                return;
            }
            let wanted = match partiql_param_count(&editor.partiql.query) {
                Ok(n) => n,
                Err(message) => {
                    ui.colored_label(Color32::from_rgb(255, 120, 110), message);
                    return;
                }
            };
            editor.partiql.test.values.resize(wanted, String::new());
            for index in 0..wanted {
                ui.horizontal(|ui| {
                    ui.label(crate::ui_text::txf("Value for parameter {}", &[&(index + 1)]));
                    ui.add(
                        egui::TextEdit::singleline(&mut editor.partiql.test.values[index])
                            .id_salt(format!("data_binding_partiql_test_value_{index}"))
                            .desired_width(200.0),
                    );
                });
            }
            if ui.button(crate::ui_text::tx("Run the test")).clicked() {
                let result = partiql_test_query(
                    &editor.partiql.cidx(),
                    &editor.partiql.query,
                    &editor.partiql.test.values,
                );
                editor.partiql.test.result = Some(result);
            }
            let Some(result) = &editor.partiql.test.result else { return };
            if let Some(error) = &result.error {
                ui.colored_label(Color32::from_rgb(255, 120, 110), error);
                return;
            }
            ui.horizontal(|ui| {
                ui.label(crate::ui_text::tx("Read class:"));
                ui.monospace(result.class.unwrap_or(""));
                ui.label(crate::ui_text::tx("Items:"));
                ui.monospace(result.count.to_string());
            });
            if result.count == 0 {
                ui.label(RichText::new(crate::ui_text::tx("No item matched.")).small().color(Color32::GRAY));
            } else if result.count > result.lines.len() {
                ui.label(
                    RichText::new(crate::ui_text::txf(
                        "Showing the first {} of {} items.",
                        &[&result.lines.len(), &result.count],
                    ))
                    .small()
                    .color(Color32::GRAY),
                );
            }
            egui::ScrollArea::vertical()
                .id_salt("data_binding_partiql_test_items")
                .max_height(160.0)
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    for line in &result.lines {
                        ui.add(egui::Label::new(RichText::new(line).monospace().small()).wrap_mode(egui::TextWrapMode::Extend));
                    }
                });
        });
}

fn show_rest_source_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("REST API source"));
    ui.add_space(10.0);
    egui::Grid::new("rest_api_source_settings")
        .num_columns(2)
        .spacing([18.0, 10.0])
        .show(ui, |ui| {
            // The form's own RestClient controls (1.91.225): the binding used to
            // name the stand-in `REST-API`, a control no form has.
            ui.label(crate::ui_text::tx("RestClient control"));
            if editor.rest_controls.is_empty() {
                ui.label(
                    RichText::new(crate::ui_text::tx("No RestClient control on this form."))
                        .small()
                        .color(Color32::GRAY),
                );
            } else {
                egui::ComboBox::from_id_salt("rest_api_source_control")
                    .selected_text(editor.selected_rest_control.clone())
                    .width(250.0)
                    .show_ui(ui, |ui| {
                        for control in editor.rest_controls.clone() {
                            ui.selectable_value(&mut editor.selected_rest_control, control.clone(), control);
                        }
                    });
            }
            ui.end_row();

            ui.label(crate::ui_text::tx("API endpoint"));
            ui.add(
                egui::TextEdit::singleline(&mut editor.rest_endpoint)
                    .desired_width(560.0)
                    .hint_text("https://api.example.com/v1/products"),
            );
            ui.end_row();

            ui.label(crate::ui_text::tx("Method"));
            egui::ComboBox::from_id_salt("rest_api_method")
                .selected_text(editor.rest_method.label())
                .width(150.0)
                .show_ui(ui, |ui| {
                    for method in RestMethod::ALL {
                        ui.selectable_value(&mut editor.rest_method, method, method.label());
                    }
                });
            ui.end_row();

            ui.label(crate::ui_text::tx("Headers (optional)"));
            ui.horizontal(|ui| {
                if ui.button(crate::ui_text::tx("+ Add header")).clicked() {
                    editor.rest_headers.push(HttpHeaderRow::default());
                }
            });
            ui.end_row();

            if !editor.rest_headers.is_empty() {
                ui.label("");
                ui.vertical(|ui| {
                    let mut remove_header = None;
                    for (index, header) in editor.rest_headers.iter_mut().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::TextEdit::singleline(&mut header.name)
                                    .desired_width(190.0)
                                    .hint_text(crate::ui_text::tx("Header name")),
                            );
                            ui.add(
                                egui::TextEdit::singleline(&mut header.value)
                                    .desired_width(250.0)
                                    .hint_text(crate::ui_text::tx("Header value")),
                            );
                            if ui.small_button("X").clicked() {
                                remove_header = Some(index);
                            }
                        });
                    }
                    if let Some(index) = remove_header {
                        editor.rest_headers.remove(index);
                    }
                });
                ui.end_row();
            }

            ui.label(crate::ui_text::tx("Authentication (optional)"));
            egui::ComboBox::from_id_salt("rest_api_auth")
                .selected_text(crate::ui_text::tx(editor.rest_auth.mode.label()))
                .width(150.0)
                .show_ui(ui, |ui| {
                    for mode in RestAuthMode::ALL {
                        ui.selectable_value(&mut editor.rest_auth.mode, mode, crate::ui_text::tx(mode.label()));
                    }
                });
            ui.end_row();
        });

    show_rest_auth_fields(ui, &mut editor.rest_auth);
    ui.add_space(12.0);
    ui.label(crate::ui_text::tx("API response preview"));
    ui.add_space(4.0);
    show_json_code_preview(ui, rest_response_preview_json(), 220.0);
    ui.add_space(8.0);
    show_jsonpath_hint_row(ui, editor);
    ui.add_space(16.0);
    show_rest_source_fields_section(ui, editor);
    ui.add_space(12.0);
    show_rest_field_actions(ui, editor);
    if editor.show_jsonpath_help {
        ui.add_space(14.0);
        show_jsonpath_help_panel(ui);
    }
}

fn show_cobol_table_source_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("Configure COBOL table binding"));
    ui.add_space(10.0);
    ui.label(
        RichText::new(crate::ui_text::tx("Table (an item with OCCURS, at any level, inside a GLOBAL 01)"))
            .small()
            .color(Color32::GRAY),
    );
    let before_table = editor.selected_cobol_table.clone();
    egui::ComboBox::from_id_salt("cobol_binding_table")
        .selected_text(clean_or_default(&editor.selected_cobol_table, "None"))
        .width(380.0)
        .show_ui(ui, |ui| {
            if editor.cobol_tables.is_empty() {
                ui.label(RichText::new(crate::ui_text::tx("None")).color(Color32::GRAY));
            }
            for table in &editor.cobol_tables {
                ui.selectable_value(
                    &mut editor.selected_cobol_table,
                    table.name.clone(),
                    table.name.as_str(),
                );
            }
        });
    if before_table != editor.selected_cobol_table {
        let previous_rows = std::mem::take(&mut editor.rows);
        editor.rows = editor.rows_for_selected_cobol_table(&previous_rows);
        editor.removed_rows.clear();
        editor.dropdown_config_row = None;
        editor.selected_cobol_field_to_add.clear();
    }
    ui.add_space(10.0);
    // The occurs item is derived from the selected 01 automatically — a 01-level
    // table with OCCURS is enough to bind to, so we no longer ask the user for it.
    let helper = if editor.selected_cobol_table.trim().is_empty() {
        if editor.cobol_tables.is_empty() {
            crate::ui_text::tx("No working-storage item with OCCURS was found inside a GLOBAL 01.").to_owned()
        } else {
            crate::ui_text::tx(
                "Select a working-storage item with OCCURS (any level, inside a GLOBAL 01). Pagination is not required.",
            )
            .to_owned()
        }
    } else {
        crate::ui_text::txf(
            "Binding occurs to the COBOL table structure ({}). Pagination is not required.",
            &[&editor.selected_cobol_table],
        )
    };
    ui.label(RichText::new(helper).small().color(Color32::GRAY));
}

fn show_rest_auth_fields(ui: &mut Ui, auth: &mut RestAuth) {
    match auth.mode {
        RestAuthMode::None => {}
        RestAuthMode::ApiKey => {
            egui::Grid::new("rest_auth_api_key")
                .num_columns(2)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    ui.label("");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut auth.api_key_name)
                                .desired_width(160.0)
                                .hint_text(crate::ui_text::tx("Key name")),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut auth.api_key_value)
                                .desired_width(220.0)
                                .hint_text(crate::ui_text::tx("Key value")),
                        );
                        egui::ComboBox::from_id_salt("rest_auth_api_key_location")
                            .selected_text(crate::ui_text::tx(auth.api_key_location.label()))
                            .width(100.0)
                            .show_ui(ui, |ui| {
                                for location in ApiKeyLocation::ALL {
                                    ui.selectable_value(
                                        &mut auth.api_key_location,
                                        location,
                                        crate::ui_text::tx(location.label()),
                                    );
                                }
                            });
                    });
                    ui.end_row();
                });
        }
        RestAuthMode::BearerToken => {
            egui::Grid::new("rest_auth_bearer")
                .num_columns(2)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    ui.label("");
                    ui.add(
                        egui::TextEdit::singleline(&mut auth.bearer_token)
                            .desired_width(360.0)
                            .hint_text(crate::ui_text::tx("Bearer token")),
                    );
                    ui.end_row();
                });
        }
        RestAuthMode::BasicAuth => {
            egui::Grid::new("rest_auth_basic")
                .num_columns(2)
                .spacing([18.0, 8.0])
                .show(ui, |ui| {
                    ui.label("");
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut auth.username)
                                .desired_width(180.0)
                                .hint_text(crate::ui_text::tx("Username")),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut auth.password)
                                .password(true)
                                .desired_width(180.0)
                                .hint_text(crate::ui_text::tx("Password")),
                        );
                    });
                    ui.end_row();
                });
        }
    }
}

fn show_json_code_preview(ui: &mut Ui, json: &str, max_height: f32) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(7, 10, 13, 235))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(55, 65, 78)))
        .corner_radius(egui::CornerRadius::same(5))
        .inner_margin(egui::Margin::symmetric(8, 8))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(max_height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for (index, line) in json.lines().enumerate() {
                        ui.horizontal(|ui| {
                            ui.add_sized(
                                [28.0, 16.0],
                                egui::Label::new(
                                    RichText::new(format!("{:>2}", index + 1))
                                        .monospace()
                                        .color(Color32::from_gray(120)),
                                ),
                            );
                            show_json_highlighted_line(ui, line);
                        });
                    }
                });
        });
}

fn show_json_highlighted_line(ui: &mut Ui, line: &str) {
    ui.horizontal_wrapped(|ui| {
        for token in line.split_inclusive([' ', ',', ':']) {
            let trimmed =
                token.trim_matches(|ch: char| ch == ',' || ch == ':' || ch.is_whitespace());
            let color = if trimmed.starts_with('"') {
                Color32::from_rgb(130, 220, 130)
            } else if matches!(trimmed, "true" | "false") || trimmed.parse::<f64>().is_ok() {
                Color32::from_rgb(135, 145, 255)
            } else {
                Color32::from_gray(210)
            };
            ui.label(RichText::new(token).monospace().color(color));
        }
    });
}

fn show_jsonpath_hint_row(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.horizontal(|ui| {
        ui.colored_label(Color32::from_rgb(70, 145, 255), "i");
        ui.label(
            RichText::new(
                crate::ui_text::tx("JSON keys are mapped to COBOL types using JSONPath syntax. Use the help panel for examples and guidance."),
            )
            .small()
            .color(Color32::GRAY),
        );
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(crate::ui_text::tx("ⓘ JSONPath help")).clicked() {
                editor.show_jsonpath_help = !editor.show_jsonpath_help;
            }
        });
    });
}

fn show_rest_source_fields_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("Source fields"));
    ui.add_space(8.0);
    egui::ScrollArea::horizontal()
        .id_salt("rest_data_binding_source_fields_scroll")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            egui::Frame::NONE
                .fill(Color32::from_rgba_unmultiplied(18, 21, 25, 215))
                .stroke(egui::Stroke::new(1.0, Color32::from_rgb(50, 57, 64)))
                .corner_radius(egui::CornerRadius::same(6))
                .inner_margin(egui::Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    let mut remove_at = None;
                    egui::Grid::new("rest_data_binding_source_fields")
                        .num_columns(11)
                        .spacing([8.0, 7.0])
                        .striped(true)
                        .show(ui, |ui| {
                            for header in [
                                "",
                                "",
                                "Source field / JSONPath",
                                "Detected type\nCOBOL type",
                                "COBOL mask",
                                "Required",
                                "Visible",
                                "Enabled",
                                "Friendly name",
                                "Edit control",
                                "Extra notes",
                            ] {
                                ui.label(
                                    RichText::new(crate::ui_text::tx(header)).small().color(crate::contrast::ink(Color32::from_gray(170))),
                                );
                            }
                            ui.end_row();

                            for row_index in 0..editor.rows.len() {
                                let row = &mut editor.rows[row_index];
                                ui.label(RichText::new("::").color(Color32::from_gray(130)));
                                if ui.small_button("X").clicked() {
                                    remove_at = Some(row_index);
                                }
                                ui.add(
                                    egui::TextEdit::singleline(&mut row.source_field)
                                        .desired_width(120.0),
                                );
                                ui.label(format!(
                                    "{}\n{}",
                                    rest_detected_type_label(&row.data_type),
                                    row.picture
                                ));
                                ui.add(
                                    egui::TextEdit::singleline(&mut row.cobol_mask)
                                        .desired_width(85.0),
                                );
                                ui.checkbox(&mut row.required, "");
                                ui.checkbox(&mut row.visible, "");
                                ui.checkbox(&mut row.enabled, "");
                                ui.add(
                                    egui::TextEdit::singleline(&mut row.friendly_name)
                                        .desired_width(95.0),
                                );
                                egui::ComboBox::from_id_salt(format!(
                                    "rest_data_binding_edit_control_{}",
                                    row_index
                                ))
                                .selected_text(row.edit_control.label())
                                .width(90.0)
                                .show_ui(ui, |ui| {
                                    for control in BindingEditControl::ALL {
                                        ui.selectable_value(
                                            &mut row.edit_control,
                                            control.clone(),
                                            control.label(),
                                        );
                                    }
                                });
                                ui.label("-");
                                ui.end_row();
                            }
                        });
                    if let Some(index) = remove_at {
                        if index < editor.rows.len() {
                            let removed = editor.rows.remove(index);
                            editor.removed_rows.push(removed);
                        }
                    }
                });
        });
}

fn show_rest_field_actions(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.horizontal(|ui| {
        if ui.button(crate::ui_text::tx("+ Add field")).clicked() {
            let mut row = BindingFieldRow::new(
                "",
                "PIC X(255)",
                BindingDataType::Unknown,
                "",
                BindingEditControl::Textbox,
                DropdownConfig::empty(),
            );
            row.cobol_mask = "X(255)".to_owned();
            row.required = false;
            row.visible = true;
            row.enabled = true;
            editor.rows.push(row);
        }
        if ui.button(crate::ui_text::tx("Restore removed fields")).clicked() {
            editor.rows.append(&mut editor.removed_rows);
        }
    });
}

/// A SQL source's columns are the SELECT's, which only the developer knows: a
/// row is added here and named in the grid (1.91.225; the six stand-in columns
/// the picker used to seed are gone).
fn show_sql_field_actions(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.horizontal(|ui| {
        if ui.button(crate::ui_text::tx("+ Add field")).clicked() {
            let mut row = BindingFieldRow::new(
                "",
                "X(255)",
                BindingDataType::Text,
                "",
                BindingEditControl::Textbox,
                DropdownConfig::empty(),
            );
            row.required = false;
            editor.rows.push(row);
        }
        if ui.button(crate::ui_text::tx("Restore removed fields")).clicked() {
            editor.rows.append(&mut editor.removed_rows);
        }
    });
}

fn show_cobol_table_field_actions(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.horizontal(|ui| {
        let missing_fields = editor.missing_cobol_table_fields();
        if !missing_fields.is_empty() {
            if !missing_fields
                .iter()
                .any(|field| field.name == editor.selected_cobol_field_to_add)
            {
                editor.selected_cobol_field_to_add = missing_fields[0].name.clone();
            }
            egui::ComboBox::from_id_salt("cobol_binding_add_field")
                .selected_text(clean_or_default(
                    &editor.selected_cobol_field_to_add,
                    missing_fields[0].name.as_str(),
                ))
                .width(220.0)
                .show_ui(ui, |ui| {
                    for field in &missing_fields {
                        ui.selectable_value(
                            &mut editor.selected_cobol_field_to_add,
                            field.name.clone(),
                            field.name.as_str(),
                        );
                    }
                });
            if ui.button(crate::ui_text::tx("+ Add field")).clicked() {
                if let Some(field) = missing_fields
                    .iter()
                    .find(|field| field.name == editor.selected_cobol_field_to_add)
                    .or_else(|| missing_fields.first())
                {
                    editor.rows.push(field.to_row());
                    editor.selected_cobol_field_to_add.clear();
                }
            }
        }
        if ui.button(crate::ui_text::tx("Restore removed fields")).clicked() {
            let available_names = editor
                .selected_cobol_table_meta()
                .map(|table| {
                    table
                        .fields
                        .iter()
                        .map(|field| field.name.clone())
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let mut restored = Vec::new();
            editor.removed_rows.retain(|row| {
                let can_restore = available_names
                    .iter()
                    .any(|name| row.source_field.eq_ignore_ascii_case(name))
                    && !editor
                        .rows
                        .iter()
                        .any(|active| active.source_field.eq_ignore_ascii_case(&row.source_field));
                if can_restore {
                    restored.push(row.clone());
                    false
                } else {
                    true
                }
            });
            editor.rows.append(&mut restored);
        }
    });
}

fn show_jsonpath_help_panel(ui: &mut Ui) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(14, 17, 21, 230))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(50, 57, 64)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.heading(crate::ui_text::tx("JSONPath help"));
            ui.add_space(8.0);
            ui.columns(2, |columns| {
                columns[0].label(
                    RichText::new(
                        crate::ui_text::tx("Use JSONPath expressions to extract values from the JSON response. JSON keys are mapped to COBOL types based on the detected data type."),
                    )
                    .small()
                    .color(Color32::from_gray(205)),
                );
                columns[0].add_space(8.0);
                columns[0].label(crate::ui_text::tx("Sample JSON response"));
                show_json_code_preview(&mut columns[0], rest_help_sample_json(), 130.0);

                columns[1].label(crate::ui_text::tx("Examples"));
                egui::Grid::new("jsonpath_examples")
                    .num_columns(2)
                    .spacing([28.0, 6.0])
                    .striped(true)
                    .show(&mut columns[1], |ui| {
                        ui.label(RichText::new(crate::ui_text::tx("Source field (JSONPath)")).small());
                        ui.label(RichText::new(crate::ui_text::tx("Friendly name")).small());
                        ui.end_row();
                        ui.monospace("$.[*].title");
                        ui.label("Title");
                        ui.end_row();
                        ui.monospace("$.[*].price");
                        ui.label("Price");
                        ui.end_row();
                    });
                columns[1].add_space(8.0);
                columns[1].label(RichText::new(crate::ui_text::tx("- $ : Root of the JSON document")).small());
                columns[1].label(RichText::new(crate::ui_text::tx("- [*] : All items in the root array")).small());
                columns[1].label(RichText::new(crate::ui_text::tx("- .key : Select the key from each item")).small());
                columns[1].add_space(8.0);
                let _ = columns[1].button(
                    RichText::new(crate::ui_text::tx("Learn more about JSONPath ↗"))
                        .color(Color32::from_rgb(85, 160, 255)),
                );
            });
        });
}

/// What a binding set to Writable still lacks before its grid writes an edit
/// back (spec 095 R2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WritableNeed {
    /// No field is marked *Key*: the row to write cannot be found.
    KeyField,
    /// The SQL source names no table for an edit to update.
    SqlTable,
    /// Spec 108: a PartiQL binding does not project the whole RECORD KEY, so the
    /// row an edit belongs to cannot be found.
    RecordKey,
    /// The grid does not allow cell editing, so no edit is ever made.
    CellEditing,
}

/// The needs of a Writable binding, from the editor's own state and the grid's
/// `AllowCellEditing` — not from the Guardian, which is a whole-form gate on
/// Save/Run/Check/Build and not an editor widget. A COBOL table needs no key: it
/// is rewritten whole from the grid (the section says so instead).
fn writable_needs(editor: &BindingEditorState, ctrl: &Control) -> Vec<WritableNeed> {
    let mut needs = Vec::new();
    let keyed = matches!(
        editor.selected_source,
        Some(BindingEditorSourceKind::IndexedFile) | Some(BindingEditorSourceKind::Sql)
    );
    if keyed && !editor.rows.iter().any(|row| row.key) {
        needs.push(WritableNeed::KeyField);
    }
    if editor.selected_source == Some(BindingEditorSourceKind::PartiQl) && !editor.partiql_missing_key_parts().is_empty() {
        needs.push(WritableNeed::RecordKey);
    }
    if editor.selected_source == Some(BindingEditorSourceKind::Sql) && editor.sql_table.trim().is_empty() {
        needs.push(WritableNeed::SqlTable);
    }
    let editing = ctrl.get_prop("AllowCellEditing").is_some_and(PropValue::as_bool);
    if ctrl.control_type == ControlType::DataGrid && !editing {
        needs.push(WritableNeed::CellEditing);
    }
    needs
}

/// The *Writable* switch, off by default, and — while it is on — what the grid
/// still needs, in plain words. Missing cell editing has a one-click fix (it
/// changes the grid's property, as an undoable step of its own); a missing key or
/// table points at the field.
fn show_writable_section(
    ui: &mut Ui,
    editor: &mut BindingEditorState,
    ctrl: &Control,
    action: &mut InspectorAction,
    tr: &Tr,
) {
    if !editor.selected_source.is_some_and(BindingEditorSourceKind::can_be_written) {
        return;
    }
    ui.add_space(14.0);
    ui.separator();
    ui.add_space(8.0);
    let mut writable = editor.mode == BindingMode::Writable;
    if ui.checkbox(&mut writable, tr.dg_writable_switch).changed() {
        editor.mode = if writable { BindingMode::Writable } else { BindingMode::ReadOnly };
    }
    ui.label(RichText::new(tr.dg_writable_hint).small().weak());
    if !writable {
        return;
    }
    ui.add_space(6.0);
    let needs = writable_needs(editor, ctrl);
    if needs.is_empty() {
        ui.label(RichText::new(tr.dg_writable_ready).color(Color32::from_rgb(110, 200, 140)));
    } else {
        ui.label(RichText::new(tr.dg_writable_needs).strong());
        for need in needs {
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(Color32::from_rgb(255, 176, 0), "•");
                ui.label(match need {
                    WritableNeed::RecordKey => crate::ui_text::txf(
                        "The whole RECORD KEY must be among the fields; {} is missing.",
                        &[&editor.partiql_missing_key_parts().join(", ")],
                    ),
                    WritableNeed::KeyField => tr.dg_writable_need_key.to_owned(),
                    WritableNeed::SqlTable => tr.dg_writable_need_table.to_owned(),
                    WritableNeed::CellEditing => tr.dg_writable_need_editing.to_owned(),
                });
                if need == WritableNeed::CellEditing && ui.button(tr.dg_writable_fix_editing).clicked() {
                    action.set_props.push((ctrl.id.clone(), "AllowCellEditing".to_owned(), PropValue::Bool(true)));
                }
            });
        }
    }
    if editor.selected_source == Some(BindingEditorSourceKind::CobolTable) {
        ui.add_space(4.0);
        ui.label(RichText::new(tr.dg_writable_whole_table).small().weak());
    }
}

fn show_source_fields_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    ui.heading(crate::ui_text::tx("Source fields"));
    ui.add_space(8.0);
    let show_sql_type = editor.selected_source == Some(BindingEditorSourceKind::Sql);
    let show_cobol_table = editor.selected_source == Some(BindingEditorSourceKind::CobolTable);
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(18, 21, 25, 215))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(50, 57, 64)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(8, 6))
        .show(ui, |ui| {
            let mut remove_at = None;
            egui::Grid::new("data_binding_source_fields")
                .num_columns(12)
                .spacing([10.0, 7.0])
                .striped(true)
                .show(ui, |ui| {
                    for header in [
                        "",
                        "",
                        "Source field",
                        if show_sql_type { "Type" } else { "Picture" },
                        "COBOL mask",
                        "Key",
                        "Req.",
                        "Visible",
                        "Enabled",
                        "Friendly name",
                        "Edit control",
                        "Extra configuration",
                    ] {
                        ui.label(RichText::new(crate::ui_text::tx(header)).small().color(crate::contrast::ink(Color32::from_gray(170))));
                    }
                    ui.end_row();

                    for row_index in 0..editor.rows.len() {
                        let row = &mut editor.rows[row_index];
                        let mut row_clicked = false;
                        let mut row_became_dropdown = false;
                        let mut row_stopped_being_dropdown = false;

                        if ui
                            .add(egui::Label::new(
                                RichText::new("::").color(Color32::from_gray(130)),
                            ))
                            .clicked()
                        {
                            row_clicked = true;
                        }
                        if ui.small_button("X").clicked() {
                            remove_at = Some(row_index);
                        }
                        if show_sql_type {
                            // A SQL column is named by hand (1.91.225).
                            ui.add(egui::TextEdit::singleline(&mut row.source_field).desired_width(120.0));
                        } else if ui
                            .add(egui::Label::new(&row.source_field).sense(egui::Sense::click()))
                            .clicked()
                        {
                            row_clicked = true;
                        }
                        let detail = if show_sql_type {
                            binding_data_type_label(&row.data_type)
                        } else {
                            &row.picture
                        };
                        if ui
                            .add(egui::Label::new(detail).sense(egui::Sense::click()))
                            .clicked()
                        {
                            row_clicked = true;
                        }
                        ui.add(egui::TextEdit::singleline(&mut row.cobol_mask).desired_width(92.0));
                        ui.checkbox(&mut row.key, "");
                        ui.checkbox(&mut row.required, "");
                        ui.checkbox(&mut row.visible, "");
                        ui.checkbox(&mut row.enabled, "");
                        ui.add(
                            egui::TextEdit::singleline(&mut row.friendly_name).desired_width(112.0),
                        );
                        let before_control = row.edit_control.clone();
                        ui.horizontal(|ui| {
                            egui::ComboBox::from_id_salt(format!(
                                "data_binding_edit_control_{row_index}"
                            ))
                            .selected_text(row.edit_control.label())
                            .width(98.0)
                            .show_ui(ui, |ui| {
                                for control in BindingEditControl::ALL {
                                    ui.selectable_value(
                                        &mut row.edit_control,
                                        control.clone(),
                                        control.label(),
                                    );
                                }
                            });
                            if row.edit_control == BindingEditControl::Dropdown
                                && ui.small_button(crate::ui_text::tx("Edit...")).clicked()
                            {
                                row_clicked = true;
                            }
                        });
                        if before_control != row.edit_control {
                            if row.edit_control == BindingEditControl::Dropdown {
                                row.dropdown = default_dropdown_for_field(&row.source_field);
                                row_became_dropdown = true;
                            } else {
                                row_stopped_being_dropdown = true;
                            }
                        }
                        let summary = if show_cobol_table {
                            "-"
                        } else if row.edit_control == BindingEditControl::Dropdown {
                            row.dropdown.summary()
                        } else {
                            "-"
                        };
                        if ui
                            .add(egui::Label::new(summary).sense(egui::Sense::click()))
                            .clicked()
                        {
                            row_clicked = true;
                        }
                        ui.end_row();

                        let is_dropdown = row.edit_control == BindingEditControl::Dropdown;
                        if row_stopped_being_dropdown
                            && editor.dropdown_config_row == Some(row_index)
                        {
                            editor.dropdown_config_row = None;
                        }
                        if remove_at != Some(row_index)
                            && is_dropdown
                            && (row_became_dropdown || row_clicked)
                        {
                            editor.dropdown_config_row = Some(row_index);
                        }
                    }
                });

            if let Some(index) = remove_at {
                if index < editor.rows.len() {
                    let removed = editor.rows.remove(index);
                    editor.removed_rows.push(removed);
                    if let Some(open_index) = editor.dropdown_config_row {
                        editor.dropdown_config_row = if open_index == index {
                            None
                        } else if open_index > index {
                            Some(open_index - 1)
                        } else {
                            Some(open_index)
                        };
                    }
                }
            }
        });
    if show_sql_type {
        ui.add_space(6.0);
        show_sql_field_actions(ui, editor);
    }
    show_control_array_mapping_section(ui, editor);
}

/// For a repeating-group (control-array) target only: a compact "field → control"
/// map. Each source field can be assigned to one member control; the control's
/// default bindable property is shown and used on apply. Unmapped fields are
/// skipped.
fn show_control_array_mapping_section(ui: &mut Ui, editor: &mut BindingEditorState) {
    if editor.member_controls.is_empty() {
        return;
    }
    let members = editor.member_controls.clone();
    ui.add_space(16.0);
    ui.heading(crate::ui_text::tx("Map fields to controls"));
    ui.label(
        RichText::new(
            crate::ui_text::tx("Each mapped source field fills a control's property in every repeated item."),
        )
        .small()
        .color(crate::contrast::ink(Color32::GRAY)),
    );
    ui.add_space(8.0);
    egui::Grid::new("data_binding_member_map")
        .num_columns(3)
        .spacing([12.0, 6.0])
        .striped(true)
        .show(ui, |ui| {
            for header in ["Source field", "Target control", "Property"] {
                ui.label(RichText::new(crate::ui_text::tx(header)).small().color(crate::contrast::ink(Color32::from_gray(170))));
            }
            ui.end_row();

            for row_index in 0..editor.rows.len() {
                let field_name = editor.rows[row_index].source_field.clone();
                ui.label(&field_name);

                let current = editor.rows[row_index].target_member.clone();
                let selected_text = if current.trim().is_empty() {
                    "(none)".to_owned()
                } else {
                    current.clone()
                };
                egui::ComboBox::from_id_salt(format!("member_map_{row_index}"))
                    .selected_text(selected_text)
                    .width(180.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut editor.rows[row_index].target_member,
                            String::new(),
                            crate::ui_text::tx("(none)"),
                        );
                        for member in &members {
                            ui.selectable_value(
                                &mut editor.rows[row_index].target_member,
                                member.id.clone(),
                                format!("{} — {}", member.id, member.type_label),
                            );
                        }
                    });

                let property = members
                    .iter()
                    .find(|member| member.id == editor.rows[row_index].target_member)
                    .map(|member| member.property.clone())
                    .unwrap_or_default();
                ui.label(
                    RichText::new(property)
                        .small()
                        .color(Color32::from_gray(150)),
                );
                ui.end_row();
            }
        });
}

fn show_dropdown_config_modal(ctx: &egui::Context, editor: &mut BindingEditorState) {
    let Some(row_index) = editor.dropdown_config_row else {
        return;
    };
    if row_index >= editor.rows.len()
        || editor.rows[row_index].edit_control != BindingEditControl::Dropdown
    {
        editor.dropdown_config_row = None;
        return;
    }

    let show_cobol_table = editor.selected_source == Some(BindingEditorSourceKind::CobolTable);
    let choices = DropdownChoices {
        cobol_tables: editor.cobol_tables.clone(),
        indexed_files: editor.indexed_files.clone(),
    };
    let title = crate::ui_text::txf("Dropdown configuration - {}", &[&editor.rows[row_index].source_field]);
    let mut open = true;
    egui::Window::new(title)
        .id(egui::Id::new((
            "data_binding_dropdown_config",
            &editor.target_control_id,
            row_index,
        )))
        .collapsible(false)
        .resizable(true)
        .default_size(egui::vec2(760.0, 340.0))
        .max_size(egui::vec2(860.0, 560.0))
        .open(&mut open)
        .show(ctx, |ui| {
            if show_cobol_table {
                show_cobol_table_dropdown_config_body(ui, &mut editor.rows[row_index], &choices);
            } else {
                show_dropdown_config_body(ui, &mut editor.rows[row_index], &choices);
            }
        });
    if !open {
        editor.dropdown_config_row = None;
    }
}

fn show_cobol_table_dropdown_config_body(ui: &mut Ui, row: &mut BindingFieldRow, choices: &DropdownChoices) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(10, 13, 16, 230))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(60, 67, 76)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.label(
                RichText::new(crate::ui_text::tx("Dropdown configuration"))
                    .small()
                    .color(Color32::from_gray(190)),
            );
            ui.separator();
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(crate::ui_text::tx("Origin of data")).small().color(Color32::GRAY));
                    for origin in [DropdownOrigin::CobolTable, DropdownOrigin::IndexedFile] {
                        let selected = row.dropdown.origin == Some(origin);
                        if ui.radio(selected, crate::ui_text::tx(origin.summary())).clicked() && !selected {
                            row.dropdown = match origin {
                                DropdownOrigin::CobolTable => {
                                    DropdownConfig::category_cobol_table()
                                }
                                DropdownOrigin::IndexedFile => {
                                    DropdownConfig::region_indexed_file()
                                }
                                _ => DropdownConfig::empty(),
                            };
                        }
                    }
                });
                ui.add_space(30.0);
                ui.vertical(|ui| {
                    let origin = row.dropdown.origin.unwrap_or(DropdownOrigin::CobolTable);
                    let source_label = match origin {
                        DropdownOrigin::IndexedFile => "Select source indexed file",
                        _ => "Select source COBOL table",
                    };
                    ui.label(RichText::new(crate::ui_text::tx(source_label)).small().color(Color32::GRAY));
                    egui::ComboBox::from_id_salt(format!(
                        "cobol_dropdown_source_{}",
                        row.source_field
                    ))
                    .selected_text(clean_or_default(
                        &row.dropdown.source_ref,
                        choices.sources(origin).first().map_or("", String::as_str),
                    ))
                    .width(235.0)
                    .show_ui(ui, |ui| {
                        for source in choices.sources(origin) {
                            ui.selectable_value(
                                &mut row.dropdown.source_ref,
                                source.clone(),
                                source,
                            );
                        }
                    });
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(crate::ui_text::tx("Display / name field (shown in dropdown)"))
                            .small()
                            .color(Color32::GRAY),
                    );
                    egui::ComboBox::from_id_salt(format!(
                        "cobol_dropdown_display_{}",
                        row.source_field
                    ))
                    .selected_text(&row.dropdown.display_field)
                    .width(235.0)
                    .show_ui(ui, |ui| {
                        for field in choices.fields(row.dropdown.origin, &row.dropdown.source_ref) {
                            ui.selectable_value(
                                &mut row.dropdown.display_field,
                                field.clone(),
                                field,
                            );
                        }
                    });
                    ui.label(
                        RichText::new(crate::ui_text::tx("Displayed to the user."))
                            .small()
                            .color(Color32::GRAY),
                    );
                });
                ui.add_space(24.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(crate::ui_text::tx("ID / value field (stored as bound value)"))
                            .small()
                            .color(Color32::GRAY),
                    );
                    egui::ComboBox::from_id_salt(format!(
                        "cobol_dropdown_value_{}",
                        row.source_field
                    ))
                    .selected_text(&row.dropdown.value_field)
                    .width(235.0)
                    .show_ui(ui, |ui| {
                        for field in choices.fields(row.dropdown.origin, &row.dropdown.source_ref) {
                            ui.selectable_value(
                                &mut row.dropdown.value_field,
                                field.clone(),
                                field,
                            );
                        }
                    });
                    ui.label(
                        RichText::new(crate::ui_text::tx("Stored as the selected value."))
                            .small()
                            .color(Color32::GRAY),
                    );
                    ui.add_space(8.0);
                    ui.label(RichText::new(crate::ui_text::tx("Line limit")).small().color(Color32::GRAY));
                    egui::ComboBox::from_id_salt(format!(
                        "cobol_dropdown_line_limit_{}",
                        row.source_field
                    ))
                    .selected_text(row.dropdown.line_limit.to_string())
                    .width(92.0)
                    .show_ui(ui, |ui| {
                        for limit in [100, 500, 1000, 5000, 10000] {
                            ui.selectable_value(
                                &mut row.dropdown.line_limit,
                                limit,
                                limit.to_string(),
                            );
                        }
                    });
                });
            });
        });
}

fn show_dropdown_config_body(ui: &mut Ui, row: &mut BindingFieldRow, choices: &DropdownChoices) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(10, 13, 16, 230))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(60, 67, 76)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.label(
                RichText::new(crate::ui_text::tx("Dropdown configuration"))
                    .small()
                    .color(Color32::from_gray(190)),
            );
            ui.separator();
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(crate::ui_text::tx("Origin of data")).small().color(Color32::GRAY));
                    egui::ComboBox::from_id_salt(format!("dropdown_origin_{}", row.source_field))
                        .selected_text(
                            row.dropdown
                                .origin
                                .map(|origin| crate::ui_text::tx(origin.label()))
                                .unwrap_or(crate::ui_text::tx("Select origin")),
                        )
                        .width(220.0)
                        .show_ui(ui, |ui| {
                            for origin in DropdownOrigin::ALL {
                                if ui
                                    .selectable_value(
                                        &mut row.dropdown.origin,
                                        Some(origin),
                                        crate::ui_text::tx(origin.label()),
                                    )
                                    .clicked()
                                {
                                    row.dropdown.reset_for_origin(origin);
                                }
                            }
                        });
                });
                ui.add_space(36.0);
                if let Some(origin) = row.dropdown.origin {
                    if let Some(source_label) = origin.source_label().map(crate::ui_text::tx) {
                        ui.vertical(|ui| {
                            ui.label(RichText::new(source_label).small().color(Color32::GRAY));
                            egui::ComboBox::from_id_salt(format!(
                                "dropdown_source_{}",
                                row.source_field
                            ))
                            .selected_text(clean_or_default(
                                &row.dropdown.source_ref,
                                choices.sources(origin).first().map_or("", String::as_str),
                            ))
                            .width(350.0)
                            .show_ui(ui, |ui| {
                                for source in choices.sources(origin) {
                                    ui.selectable_value(
                                        &mut row.dropdown.source_ref,
                                        source.clone(),
                                        source,
                                    );
                                }
                            });
                        });
                    } else {
                        ui.vertical(|ui| {
                            ui.label(
                                RichText::new(crate::ui_text::tx("Static value editor"))
                                    .small()
                                    .color(Color32::GRAY),
                            );
                            ui.add(
                                egui::TextEdit::multiline(&mut row.dropdown.static_options)
                                    .desired_rows(2)
                                    .desired_width(350.0)
                                    .hint_text("CODE=Label"),
                            );
                        });
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(crate::ui_text::tx("Display / name field (shown in dropdown)"))
                            .small()
                            .color(Color32::GRAY),
                    );
                    egui::ComboBox::from_id_salt(format!("dropdown_display_{}", row.source_field))
                        .selected_text(&row.dropdown.display_field)
                        .width(320.0)
                        .show_ui(ui, |ui| {
                            for field in choices.fields(row.dropdown.origin, &row.dropdown.source_ref) {
                                ui.selectable_value(
                                    &mut row.dropdown.display_field,
                                    field.clone(),
                                    field,
                                );
                            }
                        });
                    ui.label(
                        RichText::new(crate::ui_text::txf(
                            "{} will be displayed in the dropdown list.",
                            &[&field_name_only(&row.dropdown.display_field)],
                        ))
                        .small()
                        .color(Color32::GRAY),
                    );
                });
                ui.add_space(20.0);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new(crate::ui_text::tx("ID / value field (stored as option value)"))
                            .small()
                            .color(Color32::GRAY),
                    );
                    egui::ComboBox::from_id_salt(format!("dropdown_value_{}", row.source_field))
                        .selected_text(&row.dropdown.value_field)
                        .width(320.0)
                        .show_ui(ui, |ui| {
                            for field in choices.fields(row.dropdown.origin, &row.dropdown.source_ref) {
                                ui.selectable_value(
                                    &mut row.dropdown.value_field,
                                    field.clone(),
                                    field,
                                );
                            }
                        });
                    ui.label(
                        RichText::new(crate::ui_text::txf(
                            "{} will be stored as the selected value.",
                            &[&field_name_only(&row.dropdown.value_field)],
                        ))
                        .small()
                        .color(Color32::GRAY),
                    );
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(RichText::new(crate::ui_text::tx("Line limit")).small().color(Color32::GRAY));
                    egui::ComboBox::from_id_salt(format!(
                        "dropdown_line_limit_{}",
                        row.source_field
                    ))
                    .selected_text(row.dropdown.line_limit.to_string())
                    .width(150.0)
                    .show_ui(ui, |ui| {
                        for limit in [100, 500, 1000, 5000, 10000] {
                            ui.selectable_value(
                                &mut row.dropdown.line_limit,
                                limit,
                                limit.to_string(),
                            );
                        }
                    });
                });
                ui.add_space(10.0);
                ui.label(
                    RichText::new(crate::ui_text::tx("Maximum number of items to retrieve."))
                        .small()
                        .color(Color32::GRAY),
                );
            });
        });
}

fn default_dropdown_for_field(source_field: &str) -> DropdownConfig {
    match source_field {
        "COUNTRY_ID" => DropdownConfig::country_sql(),
        "TIER_ID" => DropdownConfig::tier_cobol_table(),
        "CITY-ID" => DropdownConfig::city(),
        "STATUS" => DropdownConfig::status(),
        "CATEGORY-ID" => DropdownConfig::category_cobol_table(),
        "REGION-ID" => DropdownConfig::region_indexed_file(),
        _ => DropdownConfig::empty(),
    }
}

/// The sources a Dropdown can really read, as the binding editor knows them
/// (spec 095): the form's own COBOL tables and the project's indexed-file
/// definitions. The fixed lists below them stand in only where the project has
/// none, and for the SQL and REST origins, which the runtime does not read.
struct DropdownChoices {
    cobol_tables: Vec<CobolTableBindingMeta>,
    indexed_files: Vec<String>,
}

impl DropdownChoices {
    fn sources(&self, origin: DropdownOrigin) -> Vec<String> {
        match origin {
            DropdownOrigin::IndexedFile if !self.indexed_files.is_empty() => self.indexed_files.clone(),
            DropdownOrigin::CobolTable if !self.cobol_tables.is_empty() => {
                self.cobol_tables.iter().map(|table| table.name.clone()).collect()
            }
            other => mock_dropdown_sources(other).iter().map(|s| (*s).to_owned()).collect(),
        }
    }

    /// `NAME (PICTURE)` of each field of `source`: the table's own items, or the
    /// leaves of the indexed definition; the stand-in names where `source` is not
    /// one the editor can read.
    fn fields(&self, origin: Option<DropdownOrigin>, source: &str) -> Vec<String> {
        let real: Option<Vec<String>> = match origin {
            Some(DropdownOrigin::CobolTable) => self
                .cobol_tables
                .iter()
                .find(|table| table.name.eq_ignore_ascii_case(source.trim()))
                .map(|table| table.fields.iter().map(|f| format!("{} ({})", f.name, f.picture)).collect()),
            Some(DropdownOrigin::IndexedFile) if self.indexed_files.iter().any(|f| f == source) => {
                cobolt_indexed::load_indexed(&cobolt_forms::assets::resolve(source.trim()))
                    .ok()
                    .map(|def| {
                        def.record_root()
                            .map(|root| root.all_leaves())
                            .unwrap_or_default()
                            .iter()
                            .map(|leaf| format!("{} ({})", leaf.name, leaf.pic))
                            .collect()
                    })
            }
            _ => None,
        };
        real.filter(|fields| !fields.is_empty())
            .unwrap_or_else(|| mock_dropdown_fields(origin, source).iter().map(|s| (*s).to_owned()).collect())
    }

    /// Whether `config` names a source the runtime can read — a Static list with
    /// items, a COBOL table of this form, or an indexed definition of this project.
    fn is_readable(&self, config: &DropdownConfig) -> bool {
        match config.origin {
            Some(DropdownOrigin::StaticValues) => !config.static_options.trim().is_empty(),
            Some(DropdownOrigin::CobolTable) => {
                self.cobol_tables.iter().any(|table| table.name.eq_ignore_ascii_case(config.source_ref.trim()))
            }
            Some(DropdownOrigin::IndexedFile) => self.indexed_files.iter().any(|f| *f == config.source_ref),
            _ => false,
        }
    }
}

impl DropdownConfig {
    /// What the form keeps of this configuration (spec 095): `None` unless the
    /// runtime can read it — so a stand-in source the editor offered when the
    /// project has no real one is never saved as if it were.
    fn to_model(&self, choices: &DropdownChoices) -> Option<DataGridDropdown> {
        if !choices.is_readable(self) {
            return None;
        }
        let origin = match self.origin? {
            DropdownOrigin::StaticValues => DataGridDropdownOrigin::Static,
            DropdownOrigin::CobolTable => DataGridDropdownOrigin::CobolTable,
            DropdownOrigin::IndexedFile => DataGridDropdownOrigin::IndexedFile,
            DropdownOrigin::SqlControl => DataGridDropdownOrigin::SqlControl,
            DropdownOrigin::RestApi => DataGridDropdownOrigin::RestApi,
        };
        Some(DataGridDropdown {
            origin,
            source: self.source_ref.trim().to_owned(),
            value_field: field_name_only(&self.value_field).to_owned(),
            display_field: field_name_only(&self.display_field).to_owned(),
            limit: self.line_limit.clamp(0, i64::from(u32::MAX)) as u32,
            items: self.static_options.clone(),
        })
    }

    fn from_model(model: &DataGridDropdown) -> Self {
        Self {
            origin: Some(match model.origin {
                DataGridDropdownOrigin::Static => DropdownOrigin::StaticValues,
                DataGridDropdownOrigin::CobolTable => DropdownOrigin::CobolTable,
                DataGridDropdownOrigin::IndexedFile => DropdownOrigin::IndexedFile,
                DataGridDropdownOrigin::SqlControl => DropdownOrigin::SqlControl,
                DataGridDropdownOrigin::RestApi => DropdownOrigin::RestApi,
            }),
            source_ref: model.source.clone(),
            display_field: model.display_field.clone(),
            value_field: model.value_field.clone(),
            line_limit: if model.limit == 0 { 1000 } else { i64::from(model.limit) },
            static_options: model.items.clone(),
        }
    }
}

fn mock_dropdown_sources(origin: DropdownOrigin) -> &'static [&'static str] {
    match origin {
        DropdownOrigin::IndexedFile => MOCK_INDEXED_LOOKUPS,
        DropdownOrigin::SqlControl => MOCK_SQL_CONTROLS,
        DropdownOrigin::CobolTable => MOCK_COBOL_TABLES,
        DropdownOrigin::RestApi => MOCK_REST_CONTROLS,
        DropdownOrigin::StaticValues => &[""],
    }
}

fn mock_dropdown_fields(
    origin: Option<DropdownOrigin>,
    source_ref: &str,
) -> &'static [&'static str] {
    match (origin, source_ref) {
        (Some(DropdownOrigin::SqlControl), "SQL-COUNTRIES") => &[
            "COUNTRY_ID (9(5))",
            "COUNTRY_NAME (X(100))",
            "COUNTRY_CODE (X(2))",
        ],
        (Some(DropdownOrigin::CobolTable), "CUSTOMER_TIERS") => &[
            "TIER_ID (9(2))",
            "TIER_NAME (X(30))",
            "DISCOUNT_RATE (9(3)V99)",
        ],
        (Some(DropdownOrigin::CobolTable), "WS-CATEGORY-TABLE") => {
            &["CATEGORY-ID (9(04))", "CATEGORY-NAME (X(30))"]
        }
        (Some(DropdownOrigin::IndexedFile), "REGION-CODES (REGIONST)") => {
            &["REGION-ID (9(04))", "REGION-NAME (X(30))"]
        }
        (Some(DropdownOrigin::IndexedFile), _) => &[
            "COUNTRY_ID (9(5))",
            "COUNTRY_NAME (X(100))",
            "COUNTRY_CODE (X(2))",
        ],
        (Some(DropdownOrigin::RestApi), _) => &["ID (9(9))", "NAME (X(100))"],
        _ => &["VALUE (X(30))", "LABEL (X(100))"],
    }
}

fn field_name_only(field: &str) -> &str {
    field.split_whitespace().next().unwrap_or("Field")
}

fn source_placeholder(ui: &mut Ui, message: &str) {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(18, 21, 25, 215))
        .stroke(egui::Stroke::new(1.0, Color32::from_rgb(50, 57, 64)))
        .corner_radius(egui::CornerRadius::same(6))
        .inner_margin(egui::Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.label(RichText::new(message).color(Color32::GRAY));
        });
}

// ── Panel ─────────────────────────────────────────────────────────────────────

/// One text row's edit buffer, with the value it was last synced from so an
/// edit in progress can be told apart from an untouched box.
#[derive(Clone, Debug)]
struct HintBuf {
    ctrl_id: String,
    prop_key: String,
    text: String,
    base: String,
}

impl HintBuf {
    fn dirty(&self) -> bool {
        self.text != self.base
    }
}

/// The edit buffers of the hinted text rows, plus which of them were actually
/// drawn in the last panel build.
///
/// A text row commits when it loses focus — but clicking another control on the
/// canvas rebuilds the panel for the NEW selection, so the row that held the
/// edit is simply gone and that frame never comes. Typing a `GroupName` into a
/// RadioButton and then clicking the next one lost it every time, which is
/// exactly the case where a group name is being typed. Recording what was drawn
/// lets [`PropertiesPanel::flush_orphaned_text_edits`] commit a buffer whose row
/// has disappeared, whatever made it disappear.
#[derive(Default)]
struct HintState {
    bufs: std::collections::HashMap<String, HintBuf>,
    seen: std::collections::HashSet<String>,
}

/// What the Configuration combo calls "use this control's own settings".
/// One constant so the pane, its tests and the documentation agree.
pub const LOCAL_CONFIG_LABEL: &str = "(Local)";

pub struct PropertiesPanel {
    /// Spec 056 R65 — the properties the viewed breakpoint overrides on the
    /// selected control (lower-case keys): their rows carry a marker and a
    /// "reset to base" button. Empty while the design itself is viewed.
    pub overridden: std::collections::HashSet<String>,
    /// Spec 091 R30, R57 — set by the designer each frame: while a layer or the
    /// `Non-Visuals` tab is active the form cannot be resized, so the form's
    /// `Width` and `Height` rows are read only.
    pub form_size_locked: bool,
    /// WASM-017 R2 — set by its caller each frame: the open project is Web or
    /// Mobile, so the form's `Instances` row is shown (a Desktop form has no
    /// fixed memory and the property means nothing there).
    pub web_project: bool,
    /// Spec 117 T66 — set by the app each frame: the AwsCognito controls of the form, which a
    /// Viewer's `InsightIdentity` may name.
    pub cognito_controls: Vec<String>,
    /// WASM-007 R12 — the project's and the form's stylesheets, `(label, text)` in cascade order,
    /// set by the app on a web or mobile project (empty otherwise). The designer's badge reads them too.
    pub css_sheets: Vec<(String, String)>,
    /// The label of the project's own stylesheet among `css_sheets` (its rules sit in `@layer pr-app`, under the form's); `None` when the project has none.
    pub css_project_sheet: Option<String>,
    /// The file of each of `css_sheets`, in the same order: where an edit is written.
    pub css_sheet_files: Vec<std::path::PathBuf>,
    /// WASM-036 — what the canvas answers `@media` with (width, height, scheme) and the theme the
    /// form resolves to, set by the app each frame, so the rows show the values the canvas paints.
    pub css_env: Option<(f32, f32, cobolt_forms::css::Scheme)>,
    pub css_theme_id: String,
    /// Each control's effective values, computed once until something they depend on changes.
    css_cache: cobolt_forms::css_effective::EffectiveCache,
    /// When the app last looked at the sheets on disk.
    pub css_sheets_checked: Option<std::time::Instant>,
    /// Spec 091 — set by the designer each frame: the layer the tab bar has active,
    /// when one is. With no control selected the pane then shows the layer — its
    /// name and its backdrop — instead of the form, since a layer has the form's
    /// background properties and nothing else (R15, R16, R24).
    pub layer_view: Option<cobolt_forms::Layer>,
    hints: HintState,
    /// Spec 110: what is worth saying about the selected TextBox's caption (computed per frame).
    caption_warn: Vec<(String, cobolt_forms::caption::CaptionWarning)>,
    text_bufs: std::collections::HashMap<String, String>,
    form_bufs: std::collections::HashMap<String, String>,
    /// animation editor state per control: selected animation index
    anim_sel: std::collections::HashMap<String, usize>,
    /// new-animation staging fields
    new_anim_name: String,
    binding_editor: Option<BindingEditorState>,
    datagrid_editor: Option<String>,
    /// The DataGrid settings window's own size, selected column, pending delete and icon
    /// picker (spec 106).
    datagrid_settings: super::datagrid_settings::SettingsState,
    active_tab: InspectorTab,
    property_split: f32,
    /// The icon catalogue, shared with the toolbar editor. One state for the
    /// whole pane: it carries WHICH row is being picked for, so three icon rows
    /// do not need three of these.
    icon_picker: super::icon_picker::IconPickerState,
    /// The project's named REST connections, refreshed each frame by the app.
    ///
    /// Held here rather than threaded through `show`/`show_selection`/
    /// `show_control` like `indexed_files` is: a second threaded parameter
    /// would touch four signatures to deliver a list that only one control's
    /// arm reads.
    rest_connections: Vec<cobolt_forms::connections::RestConnection>,
    /// The project's named web-search connections, likewise.
    search_connections: Vec<cobolt_forms::connections::SearchConnection>,
    /// Spec 078 — the project's AWS connections, for an AWS control's
    /// Connection row.
    aws_connections: Vec<cobolt_forms::connections::AwsConnection>,
    /// The project's SQL connection names (spec 087 R40), for SqlDatabase.
    sql_connections: Vec<String>,
    /// The machine's configured model providers, for AgentObject bindings.
    agent_connections: Vec<cobolt_forms::connections::AgentConnection>,
    /// Control ids whose credential is on file in the machine-local store.
    /// The key itself never comes here -- only the fact that there is one, so
    /// an empty box can say so instead of looking like a failed save.
    stored_credentials: std::collections::HashSet<String>,
    /// What the developer typed in the User procedures search box.
    procedure_filter: String,
    /// What the developer typed in the Properties search box, and in the
    /// Events one (operator, 2026-10-04).
    property_filter: String,
    event_filter: String,
}

/// The user procedures to list, as `(index into form.user_procedures, name)`:
/// A–Z by name, ignoring case, unnamed ones last, and only those whose name
/// contains `filter` (ignoring case; an empty filter keeps them all).
///
/// Only the LIST is sorted. The stored order is the order the procedures are
/// written into the generated program, so reordering the form's own vector
/// would change the `.cbl` of every existing form.
fn procedure_rows<'a>(
    procedures: &'a [cobolt_forms::model::UserProcedure],
    filter: &str,
) -> Vec<(usize, &'a str)> {
    let needle = filter.trim().to_lowercase();
    let mut rows: Vec<(usize, &str)> = procedures
        .iter()
        .enumerate()
        .map(|(i, p)| (i, p.name.trim()))
        .filter(|(_, name)| needle.is_empty() || name.to_lowercase().contains(&needle))
        .collect();
    rows.sort_by(|(ia, a), (ib, b)| {
        a.is_empty()
            .cmp(&b.is_empty())
            .then_with(|| a.to_lowercase().cmp(&b.to_lowercase()))
            .then_with(|| ia.cmp(ib))
    });
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InspectorTab {
    Visuals,
    Events,
    /// The form's user procedures — a tab of their own, after Events
    /// (operator, 2026-09-29). They belong to the form, so the tab shows the
    /// same list whichever control is selected.
    Procedures,
    Animations,
}

impl PropertiesPanel {
    /// Put the inspector on its Events tab.
    ///
    /// Called when a double-click on the canvas opens a handler: the pane must
    /// be showing the events when the modal closes, or the developer lands back
    /// on the Visuals list with no sign of what they just edited (operator,
    /// 2026-09-06).
    /// What the Task Wizard reads of the pane for control `id` (spec 104): which of its
    /// editors are open for it and which tab is up — never a value typed into it.
    pub(crate) fn task_wizard_view(&self, id: &str) -> crate::panels::task_wizard::facts::PaneView {
        let editor = self
            .binding_editor
            .as_ref()
            .filter(|e| e.target_control_id.eq_ignore_ascii_case(id));
        crate::panels::task_wizard::facts::PaneView {
            binding_editor_open: editor.is_some(),
            binding_has_source: editor.is_some_and(|e| e.selected_source.is_some()),
            grid_settings_open: self
                .datagrid_editor
                .as_deref()
                .is_some_and(|g| g.eq_ignore_ascii_case(id)),
            events_tab: self.active_tab == InspectorTab::Events,
            anim_tab: self.active_tab == InspectorTab::Animations,
        }
    }

    pub fn show_events_tab(&mut self) {
        self.active_tab = InspectorTab::Events;
    }

    /// Open the binding editor on `control`'s saved binding, as its "Edit
    /// current binding" button does. `false` when the control has none.
    pub fn open_binding_editor(&mut self, form: &Form, control: &Control, indexed_files: &[String]) -> bool {
        let Some(binding) = form.binding_for_control(&control.id) else {
            return false;
        };
        self.binding_editor = BindingEditorState::from_existing(form, control, binding, indexed_files);
        self.binding_editor.is_some()
    }

    /// What the sheets make of control `c` at the canvas's size and scheme (WASM-036 R5); `None`
    /// where the form is not a Web or Mobile one.
    pub(crate) fn css_effective_of(&mut self, form: &Form, c: &Control) -> Option<cobolt_forms::css_effective::Effective> {
        use cobolt_forms::css_effective::{Origin, SheetSource};
        if !self.web_project {
            return None;
        }
        let (w, h, scheme) = self.css_env.unwrap_or((form.width as f32, form.height as f32, cobolt_forms::css::Scheme::Light));
        let env = cobolt_forms::css::MediaEnv { width: w, height: h, scheme };
        let project = self.css_project_sheet.as_deref();
        let sources: Vec<SheetSource<'_>> = self
            .css_sheets
            .iter()
            .map(|(label, text)| SheetSource { label, text, origin: if Some(label.as_str()) == project { Origin::Project } else { Origin::Form } })
            .collect();
        Some(self.css_cache.effective(form, &c.id, &sources, &self.css_theme_id, &env).clone())
    }

    /// `c` with the values the developer's rules decide (WASM-036 R5): what the page shows, for the rows.
    pub(crate) fn css_effective_control(&mut self, form: &Form, c: &Control) -> Option<Control> {
        let e = self.css_effective_of(form, c)?;
        let mut out = c.clone();
        let mut changed = false;
        for x in e.entries.iter().filter(|x| x.layer >= cobolt_forms::css_effective::Layer::Project) {
            out.set_prop(x.property, x.value.to_property_text());
            changed = true;
        }
        changed.then_some(out)
    }

    /// WASM-007 R12 / WASM-036 R5 — the marks of control `c`: each property a stylesheet rule or its
    /// `CssStyle` decides, with the text its mark's tooltip says: where it comes from and the value the
    /// form file stores (which the page does not use).
    pub(crate) fn css_marks_for(&mut self, form: &Form, c: &Control, tr: &Tr) -> std::collections::HashMap<String, String> {
        let Some(e) = self.css_effective_of(form, c) else {
            return Default::default();
        };
        let stored = |p: &str| c.get_prop(p).map(|v| v.as_str().to_owned()).filter(|v| !v.trim().is_empty());
        let with_stored = |text: String, p: &str| match stored(p) {
            Some(v) => format!("{text}\n{}", tr.css_stored_value.replacen("{}", &v, 1)),
            None => text,
        };
        let mut marks = std::collections::HashMap::new();
        // A rule that may apply (a state, a condition the IDE cannot decide) is a "may" mark, never over a certain one.
        for u in e.unpainted.iter().filter(|u| u.why == cobolt_forms::css_effective::Why::May) {
            for (css, props) in cobolt_forms::css_overrides::CSS_TO_PROPERTIES {
                if css.eq_ignore_ascii_case(&u.css) {
                    for p in *props {
                        let at = u.sheet.as_deref().map(|f| format!("{f}:{}", u.line)).unwrap_or_default();
                        marks.insert(p.to_ascii_lowercase(), with_stored(tr.css_may_be_overridden.replacen("{}", &at, 1), p));
                    }
                }
            }
        }
        for x in e.entries.iter().filter(|x| x.layer >= cobolt_forms::css_effective::Layer::Project) {
            let text = match x.sheet.as_deref().map(|f| format!("{f}:{}", x.line)) {
                None => tr.css_overridden_by_style.to_owned(),
                Some(at) => tr.css_overridden_by.replacen("{}", &at, 1),
            };
            marks.insert(x.property.to_ascii_lowercase(), with_stored(text, x.property));
        }
        marks
    }

    /// WASM-036 R10 — per property a stylesheet rule or `CssStyle` decides: the sheet it is in (`None`
    /// for `CssStyle`, which has no rule to go to).
    pub(crate) fn css_sources_for(&mut self, form: &Form, c: &Control) -> std::collections::HashMap<String, Option<String>> {
        let Some(e) = self.css_effective_of(form, c) else {
            return Default::default();
        };
        e.entries.iter().filter(|x| x.layer >= cobolt_forms::css_effective::Layer::Project).map(|x| (x.property.to_ascii_lowercase(), x.sheet.clone())).collect()
    }

    /// WASM-036 R5 — per property the page decides in a way the canvas cannot read (`calc()`, a
    /// `var()` with no value): the CSS as written, drawn read-only in place of the editor.
    pub(crate) fn css_unknown_of(&mut self, form: &Form, c: &Control, tr: &Tr) -> std::collections::HashMap<String, String> {
        let Some(e) = self.css_effective_of(form, c) else {
            return Default::default();
        };
        let mut out = std::collections::HashMap::new();
        for u in e.unpainted.iter().filter(|u| u.why == cobolt_forms::css_effective::Why::Unknown) {
            for (css, props) in cobolt_forms::css_overrides::CSS_TO_PROPERTIES {
                if css.eq_ignore_ascii_case(&u.css) {
                    for p in *props {
                        out.insert(p.to_ascii_lowercase(), tr.css_unknown_value.replacen("{}", &format!("{}: {}", u.css, u.value), 1));
                    }
                }
            }
        }
        out
    }

    /// WASM-036 R15 — with several controls selected, the properties whose effective value is not the
    /// same on all of them, with the values listed for the tooltip.
    pub(crate) fn css_mixed_of(&mut self, form: &Form, ids: &[String], tr: &Tr) -> std::collections::HashMap<String, String> {
        let mut values: std::collections::BTreeMap<&'static str, Vec<String>> = Default::default();
        let mut n = 0;
        for id in ids {
            let Some(c) = form.find_control(id) else { continue };
            n += 1;
            let Some(e) = self.css_effective_of(form, c) else { return Default::default() };
            for p in cobolt_forms::css_overrides::CSS_TO_PROPERTIES.iter().flat_map(|(_, props)| props.iter()) {
                let v = e
                    .entries
                    .iter()
                    .find(|x| x.property == *p && x.layer >= cobolt_forms::css_effective::Layer::Project)
                    .map(|x| x.value.to_property_text())
                    .or_else(|| c.get_prop(p).map(|v| v.as_str().to_owned()))
                    .unwrap_or_default();
                values.entry(p).or_default().push(v);
            }
        }
        let mut out = std::collections::HashMap::new();
        if n > 1 {
            for (p, vs) in values {
                let mut distinct = vs.clone();
                distinct.sort();
                distinct.dedup();
                // Only a property some rule decides for at least one of them can be mixed by CSS.
                let ruled = ids.iter().filter_map(|id| form.find_control(id)).any(|c| self.css_effective_of(form, c).is_some_and(|e| e.entries.iter().any(|x| x.property == p && x.layer >= cobolt_forms::css_effective::Layer::Project)));
                if distinct.len() > 1 && ruled {
                    out.insert(p.to_ascii_lowercase(), tr.css_mixed_values.replacen("{}", &distinct.join(", "), 1));
                }
            }
        }
        out
    }

    pub fn new() -> Self {
        Self {
            overridden: Default::default(),
            form_size_locked: false,
            web_project: false,
            cognito_controls: Vec::new(),
            css_sheets: Vec::new(),
            css_project_sheet: None,
            css_sheet_files: Vec::new(),
            css_env: None,
            css_theme_id: String::new(),
            css_cache: Default::default(),
            css_sheets_checked: None,
            layer_view: None,
            hints: Default::default(),
            caption_warn: Vec::new(),
            text_bufs: Default::default(),
            form_bufs: Default::default(),
            anim_sel: Default::default(),
            new_anim_name: String::new(),
            binding_editor: None,
            datagrid_editor: None,
            datagrid_settings: Default::default(),
            active_tab: InspectorTab::Visuals,
            property_split: 0.0,
            icon_picker: Default::default(),
            rest_connections: Vec::new(),
            search_connections: Vec::new(),
            aws_connections: Vec::new(),
            sql_connections: Vec::new(),
            agent_connections: Vec::new(),
            stored_credentials: Default::default(),
            procedure_filter: String::new(),
            property_filter: String::new(),
            event_filter: String::new(),
        }
    }

    /// Tell the pane which named REST connections the project defines.
    ///
    /// Called every frame from the app, so adding a connection in Settings
    /// shows up in an already-open inspector without a reselect.
    pub fn set_rest_connections(
        &mut self,
        connections: &[cobolt_forms::connections::RestConnection],
    ) {
        if self.rest_connections != connections {
            self.rest_connections = connections.to_vec();
        }
    }

    /// Tell the pane which SQL connections the project defines, by name.
    /// Called every frame, like [`Self::set_rest_connections`].
    pub fn set_sql_connections(&mut self, names: &[String]) {
        if self.sql_connections != names {
            self.sql_connections = names.to_vec();
        }
    }

    /// Tell the pane which named web-search connections the project defines.
    pub fn set_search_connections(
        &mut self,
        connections: &[cobolt_forms::connections::SearchConnection],
    ) {
        if self.search_connections != connections {
            self.search_connections = connections.to_vec();
        }
    }

    /// Tell the pane which AWS connections the project defines (spec 078).
    pub fn set_aws_connections(&mut self, connections: &[cobolt_forms::connections::AwsConnection]) {
        if self.aws_connections != connections {
            self.aws_connections = connections.to_vec();
        }
    }

    /// Tell the pane which model providers this machine has configured.
    /// Tell the pane which controls of the current form have a credential
    /// stored on this machine.
    pub fn set_stored_credentials(&mut self, ids: &[String]) {
        if self.stored_credentials.len() != ids.len()
            || ids.iter().any(|i| !self.stored_credentials.contains(i))
        {
            self.stored_credentials = ids.iter().cloned().collect();
        }
    }

    pub fn set_agent_connections(
        &mut self,
        connections: &[cobolt_forms::connections::AgentConnection],
    ) {
        if self.agent_connections != connections {
            self.agent_connections = connections.to_vec();
        }
    }

    pub fn show(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: Option<&Control>,
        indexed_files: &[String],
        tr: &Tr,
    ) -> InspectorAction {
        // Spec 110: the warnings for a captioned TextBox, said under its Caption group.
        self.caption_warn = match ctrl {
            Some(c) if c.caption_layout().is_some() => {
                cobolt_forms::caption::caption_warnings(&form.controls, form.width as f32, form.height as f32)
                    .into_iter()
                    .filter(|(id, _)| *id == c.id)
                    .collect()
            }
            _ => Vec::new(),
        };
        self.show_selection(ui, form, ctrl, indexed_files, tr, None)
    }

    /// The inspector for a **multi-selection**.
    ///
    /// `selection` is `(how many controls are selected, do they all share a
    /// type)`. `ctrl` stays the primary: it is what the rows read their current
    /// values from, and the caller fans every edit out to the rest.
    ///
    /// A uniform selection is drawn in full — every row the pane would show for
    /// one Button applies to five Buttons. A mixed selection is narrowed to the
    /// properties the types genuinely share, because a row that only some of
    /// them carry would silently do nothing to the others.
    pub fn show_multi(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        primary: Option<&Control>,
        indexed_files: &[String],
        tr: &Tr,
        selection: MultiSelection,
    ) -> InspectorAction {
        self.show_selection(ui, form, primary, indexed_files, tr, Some(selection))
    }

    fn show_selection(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: Option<&Control>,
        indexed_files: &[String],
        tr: &Tr,
        multi: Option<MultiSelection>,
    ) -> InspectorAction {
        let mut action = InspectorAction::default();
        // This frame's rows, from scratch (`rows_rect`).
        ROW_RECTS.with(|r| r.borrow_mut().clear());
        // The words that are not property names are drawn in the IDE's language (`ui_text`).
        crate::ui_text::begin(crate::i18n::current_language(ui.ctx()));
        self.hints.seen.clear();
        // The whole pane reads two points smaller than the IDE's body text —
        // tabs, labels and values alike (operator, 2026-09-30).
        for style in [
            egui::TextStyle::Body,
            egui::TextStyle::Button,
            egui::TextStyle::Monospace,
            egui::TextStyle::Small,
        ] {
            if let Some(font) = ui.style_mut().text_styles.get_mut(&style) {
                font.size = (font.size - PANE_FONT_STEP).max(PANE_FONT_MIN);
            }
        }
        // Labels take a little over half the width by default: long property
        // names wrap less, and the values still have room (operator,
        // 2026-09-30). The grip moves it; this is only where it starts.
        let auto_split = (ui.available_width() * PANE_LABEL_SHARE).clamp(96.0, 400.0);
        if !self.property_split.is_finite() || self.property_split <= 0.0 {
            self.property_split = auto_split;
        }
        // A layer has no events and no procedures of its own (spec 091 Q9): with
        // one in view and no control selected, there is one page and no tabs.
        let layer_view = ctrl.is_none().then(|| self.layer_view.clone()).flatten();
        // The tabs stay put above the rows, however far the rows scroll.
        if layer_view.is_none() {
            self.show_tabs(ui, tr);
        }
        // …and so does the search of the Properties and Events tabs: it
        // narrows the rows to a name, a word of their explanation, their
        // section or their purpose (operator, 2026-10-04).
        let lang = crate::i18n::current_language(ui.ctx());
        let shown_tab = if layer_view.is_some() { InspectorTab::Visuals } else { self.active_tab };
        match shown_tab {
            InspectorTab::Visuals => {
                search_box(ui, &mut self.property_filter, tr.prop_search_hint, tr.search_clear);
                begin_row_search(&self.property_filter, lang);
            }
            InspectorTab::Events => {
                search_box(ui, &mut self.event_filter, tr.event_search_hint, tr.search_clear);
                begin_row_search(&self.event_filter, lang);
            }
            _ => {}
        }
        let no_match = if shown_tab == InspectorTab::Events { tr.event_search_none } else { tr.prop_search_none };
        OVERRIDDEN.with(|o| *o.borrow_mut() = self.overridden.clone());
        let single = multi.as_ref().is_none_or(|m| m.count <= 1);
        let marks = match ctrl.filter(|_| self.web_project && single) {
            Some(c) => self.css_marks_for(form, c, tr),
            None => match (&multi, ctrl) {
                // Several controls: a property they do not agree on is marked mixed.
                (Some(m), Some(_)) if self.web_project && !m.ids.is_empty() => self.css_mixed_of(form, &m.ids, tr),
                _ => Default::default(),
            },
        };
        let sources = match ctrl.filter(|_| self.web_project && single) {
            Some(c) => self.css_sources_for(form, c),
            None => Default::default(),
        };
        CSS_SOURCES.with(|m| *m.borrow_mut() = sources);
        CSS_ROW_LABELS.with(|l| *l.borrow_mut() = (tr.css_go_to_rule, tr.css_remove_declaration));
        CSS_MARKS.with(|m| *m.borrow_mut() = marks);
        let unknown = match ctrl.filter(|_| self.web_project && single) {
            Some(c) => self.css_unknown_of(form, c, tr),
            None => Default::default(),
        };
        CSS_UNKNOWN.with(|m| *m.borrow_mut() = unknown);
        // The rows show the values the page shows: the control with the rules' values set.
        let css_ctrl: Option<Control> = ctrl.filter(|_| single).and_then(|c| self.css_effective_control(form, c));
        let ctrl = css_ctrl.as_ref().or(ctrl);
        WEB_FORM.with(|w| *w.borrow_mut() = self.web_project.then(|| tr.prop_web_approximate.to_owned()));
        RESET_LABEL.with(|l| *l.borrow_mut() = tr.prop_reset_to_base.to_owned());
        ScrollArea::vertical()
            .id_salt("properties_scroll")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = egui::vec2(3.0, 3.0);
                ui.data_mut(|d| d.insert_temp(property_split_id(), self.property_split));
                // What the hover text of each property name explains depends
                // on the control type (or the form) being inspected.
                set_help_type(&ctrl.map(|c| format!("{:?}", c.control_type)).unwrap_or_else(|| "Form".to_owned()));
                if let Some(ctrl) = ctrl {
                    match multi {
                        Some(m) if m.count > 1 => {
                            multi_selection_banner(ui, &m, tr);
                            if m.uniform {
                                self.show_control(ui, form, ctrl, indexed_files, &mut action, tr);
                            } else {
                                self.show_shared_properties(ui, ctrl, &m, &mut action, tr);
                            }
                        }
                        _ => self.show_control(ui, form, ctrl, indexed_files, &mut action, tr),
                    }
                } else if let Some(layer) = &layer_view {
                    self.show_layer(ui, layer, &mut action, tr);
                } else {
                    self.show_form(ui, form, &mut action, tr);
                }
                sort_end(ui);
                if end_row_search() == Some(0) {
                    ui.add_space(8.0);
                    ui.label(RichText::new(no_match).weak().italics());
                }
            });
        action.reset_override = RESET_REQUEST.with(|r| r.borrow_mut().take());
        if let Some((go, key)) = CSS_ROW_REQUEST.with(|r| r.borrow_mut().take()) {
            if go {
                action.css_go_to = Some(key);
            } else {
                action.css_remove = Some(key);
            }
        }
        // Read back whatever `property_row`'s grip wrote while the rows were
        // drawn, because the line above this block put `self.property_split`
        // into that same slot and will do it again next frame. Without this,
        // a drag is overwritten by the stale field one frame later and the
        // split snaps back, which reads as "cannot resize".
        //
        // It lives HERE, in the one place that WRITES the split, rather than
        // in each function that draws rows. It used to be duplicated into
        // `show_control` and `show_form`, and a mixed-type multi-selection —
        // which draws through `show_shared_properties` instead of either —
        // got no copy and could not be dragged at all (operator,
        // 2026-09-20: "I've lost the ability to resize the label/value
        // separation... when I select multiple controls"). One owner cannot
        // be forgotten by the next path that draws a row.
        if let Some(split) = ui.data(|d| d.get_temp::<f32>(property_split_id())) {
            self.property_split = split;
        }
        if let Some(ctrl) = ctrl {
            if ctrl.control_type == ControlType::DataGrid {
                self.show_datagrid_editor_modal(ui.ctx(), form, ctrl, &mut action, tr);
            }
        }
        self.flush_orphaned_text_edits(&mut action);
        action
    }

    /// Commit the edit in any text row that was NOT drawn in the build that just
    /// finished — its control was deselected, its section collapsed, the panel
    /// switched to the form. Such a row never gets the `lost_focus` frame it
    /// would normally commit on, so without this the typing is simply dropped.
    fn flush_orphaned_text_edits(&mut self, action: &mut InspectorAction) {
        let orphaned: Vec<String> = self
            .hints
            .bufs
            .keys()
            .filter(|k| !self.hints.seen.contains(*k))
            .cloned()
            .collect();
        for key in orphaned {
            if let Some(buf) = self.hints.bufs.remove(&key) {
                if buf.dirty() {
                    action.set_props.push((
                        buf.ctrl_id,
                        buf.prop_key,
                        PropValue::String(buf.text),
                    ));
                }
            }
        }
    }

    // ── Control inspector ─────────────────────────────────────────────────────

    fn show_control(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: &Control,
        indexed_files: &[String],
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        let id = ctrl.id.clone();

        // ── Identity ──────────────────────────────────────────────────────────
        // The control id is editable: rename it to a meaningful name (unique,
        // valid identifier) and every reference is updated form-wide.
        ui.horizontal(|ui| {
            let buf_key = format!("rename::{id}");
            let wid = egui::Id::new(&buf_key);
            let editing = ui.memory(|m| m.has_focus(wid));
            let buf = self
                .text_bufs
                .entry(buf_key.clone())
                .or_insert_with(|| id.clone());
            if !editing && *buf != id {
                *buf = id.clone();
            }
            let resp = ui.add(
                egui::TextEdit::singleline(buf)
                    .id(wid)
                    .desired_width(160.0)
                    .font(egui::TextStyle::Monospace),
            );
            if resp.lost_focus() {
                let new = buf.trim().to_owned();
                let unique = !form
                    .controls
                    .iter()
                    .any(|c| c.id.eq_ignore_ascii_case(&new) && !c.id.eq_ignore_ascii_case(&id));
                if new != id && cobolt_forms::model::is_valid_control_id(&new) && unique {
                    action.rename_control = Some((id.clone(), new));
                } else {
                    *buf = id.clone();
                }
            }
            // The type sits beside the name in the pane's own ink. It was a
            // hardcoded mid-grey, which on a glass theme is the colour of the
            // blurred backdrop behind the pane — drawn, but invisible.
            ui.label(RichText::new(format!("[{}]", ctrl.control_type.as_str())).small());
        });
        ui.separator();
        self.property_split = self
            .property_split
            .clamp(72.0, ui.available_width().max(72.0));
        ui.data_mut(|d| d.insert_temp(property_split_id(), self.property_split));

        match self.active_tab {
            InspectorTab::Visuals => {
                // ── Geometry ──────────────────────────────────────────────────────────
                // A non-visual control has none (spec 091 R49, R52): it is a card on
                // the `Non-Visuals` tab, whose cell and size the grid decides, so
                // there is no X, Y, Width, Height or Z order to set.
                if !ctrl.control_type.is_non_visual() {
                    self.show_geometry_grid(ui, form, ctrl, &id, action, tr);
                }
                if ctrl.get_prop("CornerRadius").is_some() {
                    // CornerRadius rounds a Shape only when it is a Rectangle
                    // (circles/triangles have no corners to round).
                    let inert = matches!(ctrl.control_type, ControlType::Shape)
                        && !matches!(
                            ctrl.get_prop("ShapeType").map(|v| v.as_str()),
                            None | Some("Rectangle") | Some("RoundRect")
                        );
                    rows_enabled(ui, !inert, |ui| {
                        int_row_inline(
                            ui,
                            &id,
                            "CornerRadius",
                            "Corner radius",
                            ctrl,
                            action,
                            0..=400,
                        );
                    });
                }
                ui.add_space(4.0);

                // ── Basic ─────────────────────────────────────────────────────────────
                // The control's own primary properties, directly below Geometry:
                // the two sections an operator reaches for first sit together.
                self.show_type_specific(
                    ui,
                    ctrl,
                    &id,
                    indexed_files,
                    action,
                    tr,
                    TypeSection::Basic,
                );

                // ── Backend (WASM-005 R14, R16) — web and mobile forms only ─────────
                self.show_backend_section(ui, ctrl, &id, action, tr);

                // Non-visual controls (Timer, AgentObject, RestClient, SqlDatabase,
                // IndexedFile) only
                // show geometry + type-specific settings + events — no style, no animations.
                if ctrl.control_type.is_non_visual() {
                    self.show_type_specific(
                        ui,
                        ctrl,
                        &id,
                        indexed_files,
                        action,
                        tr,
                        TypeSection::Rest,
                    );
                    return;
                }

                // ── Layout (spec 056) ────────────────────────────────────────────────
                self.show_layout_section(ui, form, ctrl, &id, action, tr);

                // ── Appearance ────────────────────────────────────────────────────────
                self.show_appearance_grid(ui, ctrl, &id, action, tr);

                // ── CSS (WASM-007 R2) — web and mobile forms only ──────────────────────
                self.show_css_section(ui, ctrl, &id, action, tr);

                // ── Drop Shadow ───────────────────────────────────────────────────────
                self.show_shadow_grid(ui, ctrl, &id, action, tr);

                match visibility_for_control(form, ctrl) {
                    DataBindingVisibility::Hidden => {}
                    DataBindingVisibility::ApprovedTarget(_) => {
                        section_header(ui, tr.sec_data_binding);
                        if !search_hides_extras() {
                        ui.label(
                            RichText::new(tr.data_binding_target_ready)
                                .color(Color32::GRAY)
                                .small()
                                .italics(),
                        );
                        ui.add_space(2.0);
                        // If this control is already bound, offer to edit the saved
                        // configuration (pre-filled) instead of forcing a fresh setup.
                        let existing = form.binding_for_control(&ctrl.id).cloned();
                        if let Some(binding) = &existing {
                            if ui
                                .button(crate::ui_text::txf("✎ Edit current binding ({})", &[&binding.display_name]))
                                .on_hover_text(crate::ui_text::tx("Reopen this control's saved binding configuration"))
                                .clicked()
                            {
                                self.binding_editor = BindingEditorState::from_existing(
                                    form,
                                    ctrl,
                                    binding,
                                    indexed_files,
                                );
                            }
                            ui.add_space(2.0);
                        }
                        ui.label(
                            RichText::new(tr.data_binding_choose_source)
                                .color(Color32::GRAY)
                                .small(),
                        );
                        let sources = ui.horizontal_wrapped(|ui| {
                    for source_kind in DATA_BINDING_MODAL_SOURCES {
                        let enabled = source_kind != BindingEditorSourceKind::IndexedFile
                            || !indexed_files.is_empty();
                        if ui
                            .add_enabled(enabled, egui::Button::new(source_kind.label(tr)))
                            .clicked()
                        {
                            // Re-selecting the SAME source as the saved binding
                            // pre-fills from it; a different source starts fresh.
                            self.binding_editor = existing
                                .as_ref()
                                .filter(|b| {
                                    matches!(
                                        (&b.source, source_kind),
                                        (cobolt_forms::BindingSourceDescriptor::IndexedFile { .. }, BindingEditorSourceKind::IndexedFile)
                                        | (cobolt_forms::BindingSourceDescriptor::Sql { .. }, BindingEditorSourceKind::Sql)
                                        | (cobolt_forms::BindingSourceDescriptor::CobolTable { .. }, BindingEditorSourceKind::CobolTable)
                                        | (cobolt_forms::BindingSourceDescriptor::RestApi { .. }, BindingEditorSourceKind::RestApi)
                                        | (cobolt_forms::BindingSourceDescriptor::AgentAi { .. }, BindingEditorSourceKind::AgentAi)
                                        | (cobolt_forms::BindingSourceDescriptor::PartiQl { .. }, BindingEditorSourceKind::PartiQl)
                                    )
                                })
                                .and_then(|b| {
                                    BindingEditorState::from_existing(form, ctrl, b, indexed_files)
                                })
                                .or_else(|| {
                                    BindingEditorState::new(form, ctrl, source_kind, indexed_files)
                                });
                        }
                    }
                });
                        // Spec 104 — the source buttons are where a binding starts.
                        crate::panels::task_wizard::anchors::mark(
                            ui,
                            crate::panels::task_wizard::AnchorId::PropertiesBinding,
                            sources.response.rect,
                        );
                        self.show_binding_editor(ui, form, ctrl, indexed_files, action, tr);
                        ui.add_space(4.0);
                        }
                    }
                    DataBindingVisibility::ArrayMemberMapping { .. } => {
                        section_header(ui, tr.sec_data_binding);
                        ui.label(
                            RichText::new(tr.data_binding_array_member)
                                .color(Color32::GRAY)
                                .small()
                                .italics(),
                        );
                        ui.add_space(4.0);
                    }
                }

                // ── Type-specific (everything after Basic) ────────────────────────────
                self.show_type_specific(
                    ui,
                    ctrl,
                    &id,
                    indexed_files,
                    action,
                    tr,
                    TypeSection::Rest,
                );

                // ── 3D perspective (spec 096) ────────────────────────────────────────
                self.show_perspective_grid(ui, ctrl, &id, action);

                // ── Deployed User Control child properties ───────────────────────────
                self.show_user_control_children(ui, form, ctrl, action, tr);

                // ── Advanced ──────────────────────────────────────────────────────────
                self.show_advanced_grid(ui, ctrl, &id, action, tr);
            }
            InspectorTab::Events => {
                Self::show_events(ui, ctrl, &id, action, tr);
            }
            InspectorTab::Procedures => {
                self.show_user_procedures(ui, form, action, tr);
            }
            InspectorTab::Animations => {
                self.show_animations(ui, ctrl, &id, action, tr);
            }
        }
    }

    /// The User Procedures tab: the form's procedures A–Z, a search box once
    /// there are any, and ➕ to add one. Moved here from the COBOL Structure
    /// section of the form's Visuals tab (operator, 2026-09-29).
    /// Spec 056 R32 — the Layout section: how this control is placed by its
    /// parent, its size limits and font scaling, and — on a container — how it
    /// places its own children. Shown only on a responsive form; a one-line
    /// hint otherwise. A control whose position another control owns (R27)
    /// shows that instead of rows.
    fn show_layout_section(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        use cobolt_forms::layout::{defaults as d, props, LayoutMode};
        section_header(ui, tr.sec_layout);
        let hint = |ui: &mut Ui, text: &str| {
            if search_hides_extras() {
                return;
            }
            ui.label(RichText::new(text).small().italics().color(Color32::GRAY));
            ui.add_space(4.0);
        };
        // Spec 091 R21 — only the base is laid out: a control in a layer keeps its
        // designed rectangle, so it is offered no Dock, Anchor or layout mode.
        let in_layer = form
            .layer_of(&ctrl.id)
            .is_some_and(|n| form.layer_index(n).is_some());
        if in_layer {
            hint(ui, tr.layer_layout_hint);
            return;
        }
        if !form.lays_out() {
            hint(ui, tr.layout_off_hint);
            return;
        }
        if layout_owner_positioned(form, ctrl) {
            hint(ui, tr.layout_owner_hint);
            return;
        }
        let parent = ctrl.parent.as_deref().and_then(|p| form.find_control(p));
        let mode = match parent {
            Some(p) => props::layout_mode(p),
            None => props::layout_mode(&props::FormBag(&form.layout)),
        };
        const ALIGN: [&str; 5] = ["Auto", "Stretch", "Start", "Center", "End"];
        match mode {
            LayoutMode::Absolute => {
                layout_edges_row(ui, id, ctrl, action, tr);
                combo_row_inline_labeled(
                    ui, id, "Dock", tr.lbl_dock, ctrl, action,
                    &["None", "Left", "Top", "Right", "Bottom", "Fill"], d::DOCK,
                );
            }
            LayoutMode::Flex => {
                layout_text_row(ui, &mut self.text_bufs, id, "FlexGrow", tr.lbl_flex_grow, ctrl, action, None);
                layout_text_row(ui, &mut self.text_bufs, id, "FlexShrink", tr.lbl_flex_shrink, ctrl, action, None);
                layout_text_row(ui, &mut self.text_bufs, id, "FlexBasis", tr.lbl_flex_basis, ctrl, action, None);
                combo_row_inline_labeled(ui, id, "AlignSelf", tr.lbl_align_self, ctrl, action, &ALIGN, d::ALIGN_SELF);
                int_row_inline(ui, id, "Order", tr.lbl_order, ctrl, action, -999..=999);
            }
            LayoutMode::Flow => {
                int_row_inline(ui, id, "Order", tr.lbl_order, ctrl, action, -999..=999);
                bool_row_inline(ui, id, "FlowBreak", tr.lbl_flow_break, ctrl, action);
            }
            LayoutMode::Grid => {
                // A cell is a column and how many it spans, then a row and how many.
                int_row_inline(ui, id, "GridColumn", tr.lbl_grid_column, ctrl, action, 0..=999);
                int_row_inline(ui, id, "ColumnSpan", tr.lbl_column_span, ctrl, action, 1..=999);
                int_row_inline(ui, id, "GridRow", tr.lbl_grid_row, ctrl, action, 0..=999);
                int_row_inline(ui, id, "RowSpan", tr.lbl_row_span, ctrl, action, 1..=999);
                combo_row_inline_labeled(ui, id, "JustifySelf", tr.lbl_justify_self, ctrl, action, &ALIGN, d::JUSTIFY_SELF);
                combo_row_inline_labeled(ui, id, "AlignSelf", tr.lbl_align_self, ctrl, action, &ALIGN, d::ALIGN_SELF);
            }
        }
        for (key, label) in [
            ("MinWidth", tr.lbl_min_width),
            ("MaxWidth", tr.lbl_max_width),
            ("MinHeight", tr.lbl_min_height),
            ("MaxHeight", tr.lbl_max_height),
        ] {
            int_row_inline(ui, id, key, label, ctrl, action, 0..=20000);
        }
        bool_row_inline(ui, id, "ScaleFont", tr.lbl_scale_font, ctrl, action);
        int_row_inline(ui, id, "MinFontSize", tr.lbl_min_font_size, ctrl, action, 0..=200);
        int_row_inline(ui, id, "MaxFontSize", tr.lbl_max_font_size, ctrl, action, 0..=200);

        if matches!(ctrl.control_type, ControlType::Panel | ControlType::GroupBox | ControlType::TabControl) {
            ui.add_space(4.0);
            int_row_inline(ui, id, "Padding", tr.lbl_padding, ctrl, action, 0..=500);
            for (key, label) in [
                ("PaddingLeft", tr.lbl_padding_left),
                ("PaddingTop", tr.lbl_padding_top),
                ("PaddingRight", tr.lbl_padding_right),
                ("PaddingBottom", tr.lbl_padding_bottom),
            ] {
                layout_text_row(ui, &mut self.text_bufs, id, key, label, ctrl, action, Some(tr.layout_inherit_hint));
            }
            combo_row_inline_labeled(
                ui, id, "LayoutMode", tr.lbl_layout_mode, ctrl, action,
                &["Absolute", "Flex", "Grid", "Flow"], d::LAYOUT_MODE,
            );
            layout_container_rows(ui, &mut self.text_bufs, id, props::layout_mode(ctrl), ctrl, action, tr);
        }
        ui.add_space(4.0);
    }

    /// Spec 056 R1, R32, R83 — the form's Layout section: the `Responsive
    /// design` switch and, when it is on, the form's own layout mode and
    /// container properties, padding, font scaling, smallest size and the
    /// breakpoint table.
    fn show_form_layout(&mut self, ui: &mut Ui, form: &Form, action: &mut InspectorAction, tr: &Tr) {
        use cobolt_forms::layout::{defaults as d, props, LayoutMode};
        use LayoutRowKind::*;
        section_header(ui, tr.sec_layout);
        let mut on = form.responsive;
        property_row_keyed(ui, tr.lbl_responsive, Some("Responsive"), |ui| {
            if ui.checkbox(&mut on, "").changed() {
                action.form_props.push(("Responsive".into(), on.to_string()));
            }
        });
        // Spec 081 — the PowerCOBOL-style compatibility mode. Shown on every
        // form, responsive or not: setting it is what lays a migrated form out.
        property_row_keyed(ui, tr.lbl_obsolete_scaling_style, Some("ObsoleteScalingStyle"), |ui| {
            let cur = cobolt_forms::layout::scale::style(&props::FormBag(&form.layout));
            let opts = [
                tr.val_scaling_0, tr.val_scaling_1, tr.val_scaling_2, tr.val_scaling_3,
                tr.val_scaling_4, tr.val_scaling_5, tr.val_scaling_6, tr.val_scaling_7,
            ];
            egui::ComboBox::from_id_salt("obsolete-scaling-style")
                .selected_text(opts[cur as usize])
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (v, label) in opts.iter().enumerate() {
                        if ui.selectable_label(cur as usize == v, *label).clicked() && cur as usize != v {
                            action.form_props.push(("ObsoleteScalingStyle".into(), v.to_string()));
                        }
                    }
                });
        });
        if !form.lays_out() {
            ui.add_space(4.0);
            return;
        }
        let bufs = &mut self.text_bufs;
        form_layout_row(ui, bufs, form, "LayoutMode", tr.lbl_layout_mode,
            Combo(&["Absolute", "Flex", "Grid", "Flow"], d::LAYOUT_MODE), action);
        let mode: LayoutMode = props::layout_mode(&props::FormBag(&form.layout));
        form_layout_rows(ui, bufs, form, mode, action, tr);
        form_layout_row(ui, bufs, form, "Padding", tr.lbl_padding, Int(0, 500), action);
        for (key, label) in [
            ("PaddingLeft", tr.lbl_padding_left),
            ("PaddingTop", tr.lbl_padding_top),
            ("PaddingRight", tr.lbl_padding_right),
            ("PaddingBottom", tr.lbl_padding_bottom),
        ] {
            form_layout_row(ui, bufs, form, key, label, Text(tr.layout_inherit_hint), action);
        }
        form_layout_row(ui, bufs, form, "FontScaling", tr.lbl_font_scaling,
            Combo(&["None", "Fluid", "Stepped"], d::FONT_SCALING), action);
        form_layout_row(ui, bufs, form, "MinFontScale", tr.lbl_min_font_scale, Text(d::MIN_FONT_SCALE), action);
        form_layout_row(ui, bufs, form, "MaxFontScale", tr.lbl_max_font_scale, Text(d::MAX_FONT_SCALE), action);
        form_layout_row(ui, bufs, form, "MinFormWidth", tr.lbl_min_form_width, Int(1, 20000), action);
        form_layout_row(ui, bufs, form, "MinFormHeight", tr.lbl_min_form_height, Int(1, 20000), action);
        self.show_breakpoint_editor(ui, form, action, tr);
        ui.add_space(4.0);
    }

    /// The breakpoint table (spec 056 R58, R83): name, minimum width and font
    /// factor per row; add, rename, remove. Every change goes out as the whole
    /// table in its `Name:MinWidth:FontFactor;…` form, which keeps the
    /// overrides of every name that survives.
    fn show_breakpoint_editor(&mut self, ui: &mut Ui, form: &Form, action: &mut InspectorAction, tr: &Tr) {
        use cobolt_forms::layout::breakpoints::{to_text, Breakpoint};
        ui.add_space(2.0);
        ui.label(RichText::new(tr.lbl_breakpoints).strong());
        let mut table: Vec<Breakpoint> = form.breakpoints.clone();
        let mut changed = false;
        let mut remove: Option<usize> = None;
        let vp = ui.ctx().viewport_id();
        egui::Grid::new("bp_editor").num_columns(4).striped(true).show(ui, |ui| {
            ui.label(RichText::new(tr.bp_col_name).small());
            ui.label(RichText::new(tr.bp_col_min_width).small());
            ui.label(RichText::new(tr.bp_col_factor).small());
            ui.label("");
            ui.end_row();
            for (i, bp) in table.iter_mut().enumerate() {
                let buf_key = format!("bp-name-{i}:{vp:?}");
                let wid = egui::Id::new(&buf_key);
                let focused = ui.memory(|m| m.has_focus(wid));
                let buf = self.text_bufs.entry(buf_key).or_insert_with(|| bp.name.clone());
                if *buf != bp.name && !focused {
                    *buf = bp.name.clone();
                }
                let resp = ui.add(egui::TextEdit::singleline(buf).id(wid).desired_width(90.0));
                let name = buf.trim().to_owned();
                if resp.lost_focus() && !name.is_empty() && name != bp.name && !name.contains([':', ';']) {
                    bp.name = name;
                    changed = true;
                }
                if ui.add(DragValue::new(&mut bp.min_width).speed(1).range(0..=20000)).changed() {
                    changed = true;
                }
                if ui
                    .add(DragValue::new(&mut bp.font_factor).speed(0.01).range(0.25..=4.0).max_decimals(2))
                    .changed()
                {
                    changed = true;
                }
                if ui.small_button("🗑").on_hover_text(tr.bp_remove).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
        if let Some(i) = remove {
            table.remove(i);
            changed = true;
        }
        if ui.small_button(tr.bp_add).clicked() {
            let next = table.iter().map(|b| b.min_width).max().unwrap_or(0) + 400;
            let mut n = table.len() + 1;
            while table.iter().any(|b| b.name == format!("Breakpoint{n}")) {
                n += 1;
            }
            table.push(Breakpoint {
                name: format!("Breakpoint{n}"),
                min_width: next,
                font_factor: cobolt_forms::layout::defaults::BREAKPOINT_FONT_FACTOR,
                overrides: Vec::new(),
            });
            changed = true;
        }
        if changed {
            action.form_props.push(("Breakpoints".into(), to_text(&table)));
        }
    }

    fn show_user_procedures(&mut self, ui: &mut Ui, form: &Form, action: &mut InspectorAction, tr: &Tr) {
        use super::cobol_structure::CsTarget;
        section_header(ui, tr.cs_user_procedures);
        if ui
            .small_button(format!("➕ {}", tr.cs_add_procedure))
            .clicked()
        {
            action.cs_add_proc = true;
        }
        // A search box once there is a list to search, and the list
        // itself A–Z (operator, 2026-09-29).
        if !form.user_procedures.is_empty() {
            search_box(ui, &mut self.procedure_filter, tr.cs_search_procedures, tr.search_clear);
        }
        let rows = procedure_rows(&form.user_procedures, &self.procedure_filter);
        if rows.is_empty() && !form.user_procedures.is_empty() {
            ui.label(egui::RichText::new(tr.cs_no_procedure_match).weak().italics());
        }
        for (i, name) in rows {
            let name = if name.is_empty() { "(…)" } else { name };
            property_row(ui, name, |ui| {
                if ui.small_button("🗑").on_hover_text(tr.cs_delete).clicked() {
                    action.cs_del_proc = Some(i);
                }
                if ui
                    .selectable_label(false, egui::RichText::new(crate::ui_text::tx("Open")).monospace())
                    .clicked()
                {
                    action.cs_open = Some(CsTarget::Procedure(i));
                }
            });
        }
    }

    /// The pane's four tabs, as one strip of equal tabs across the pane's
    /// width, the selected one in high contrast (operator, 2026-09-30).
    fn show_tabs(&mut self, ui: &mut Ui, tr: &Tr) {
        let theme = crate::theme::active();
        let tabs = [
            (InspectorTab::Visuals, tr.tab_props),
            (InspectorTab::Events, tr.tab_events),
            (InspectorTab::Procedures, tr.tab_procs),
            (InspectorTab::Animations, tr.tab_anim),
        ];
        let font = egui::TextStyle::Button.resolve(ui.style());
        let height = font.size + 12.0;
        let width = ui.available_width().max(1.0);
        let (strip, _) = ui.allocate_exact_size(egui::vec2(width, height), Sense::hover());
        let painter = ui.painter_at(strip);
        // A light theme keeps a light strip: darkened to half and washed with
        // the accent, Neumorphic Light's idle tabs were slate under 5:1 with
        // either black or white text (operator, 2026-10-02).
        let (strip_fill, idle_alpha, hover_alpha) = if theme.dark {
            (crate::theme::darken(theme.bg_panel, 0.5), 0.35, 0.55)
        } else {
            (crate::theme::darken(theme.bg_panel, 0.9), 0.18, 0.30)
        };
        painter.rect_filled(strip, 0.0, strip_fill);
        // The ink for a tab: the better of near-black and near-white on what
        // the tab actually paints, the accent laid over the strip.
        let tab_ink = |alpha: f32| {
            let over = strip_fill.lerp_to_gamma(Color32::from_rgb(theme.accent.r(), theme.accent.g(), theme.accent.b()), alpha);
            let (dark_ink, light_ink) = (Color32::from_rgb(18, 22, 27), Color32::from_rgb(245, 247, 250));
            if crate::contrast::contrast_ratio(dark_ink, over) >= crate::contrast::contrast_ratio(light_ink, over) {
                dark_ink
            } else {
                light_ink
            }
        };
        let each = width / tabs.len() as f32;
        // High contrast: the selected tab is the opposite of the pane — light
        // on a dark theme, dark on a light one — with the other tone's text.
        let (sel_fill, sel_text) = if theme.dark {
            (Color32::from_rgb(245, 247, 250), Color32::from_rgb(18, 22, 27))
        } else {
            (Color32::from_rgb(18, 22, 27), Color32::from_rgb(245, 247, 250))
        };
        for (i, (tab, label)) in tabs.into_iter().enumerate() {
            let rect = Rect::from_min_size(
                egui::pos2(strip.left() + each * i as f32, strip.top()),
                egui::vec2(each, height),
            )
            .shrink2(egui::vec2(1.0, 0.0));
            let id = ui.id().with(("inspector_tab", i));
            let resp = ui.interact(rect, id, Sense::click());
            // Spec 104 — the tabs a Task Wizard step points at, or reopens through.
            use crate::panels::task_wizard::{anchors, AnchorId};
            match tab {
                InspectorTab::Visuals => anchors::mark(ui, AnchorId::PropsTabVisuals, rect),
                InspectorTab::Events => anchors::mark(ui, AnchorId::PropsTabEvents, rect),
                InspectorTab::Animations => anchors::mark(ui, AnchorId::AnimTab, rect),
                InspectorTab::Procedures => {}
            }
            let selected = self.active_tab == tab;
            // Aurora Pastel gives each idle tab its own pastel (Props sky,
            // Events blue, Procs mint, Anim lavender) under dark ink.
            let aurora_tabs = crate::aurora::palette().map(|p| p.tabs);
            let (fill, text) = if selected {
                match crate::aurora::palette() {
                    Some(p) => (p.tab_selected, p.tab_selected_ink),
                    None => (sel_fill, sel_text),
                }
            } else if let Some(tabs) = aurora_tabs {
                let base = tabs[i];
                let fill = if resp.hovered() { base.lerp_to_gamma(Color32::WHITE, 0.35) } else { base };
                (fill, theme.text_bright)
            } else if resp.hovered() {
                (theme.accent.gamma_multiply(hover_alpha), tab_ink(hover_alpha))
            } else {
                (theme.accent.gamma_multiply(idle_alpha), tab_ink(idle_alpha))
            };
            painter.rect_filled(
                rect,
                egui::CornerRadius { nw: 4, ne: 4, sw: 0, se: 0 },
                fill,
            );
            painter.text(rect.center(), egui::Align2::CENTER_CENTER, label, font.clone(), text);
            if resp.clicked() {
                self.active_tab = tab;
            }
        }
        ui.add_space(3.0);
    }

    fn show_geometry_grid(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        section_header(ui, tr.sec_geometry);
        // A StatusBar spans its window by rule, so its X and Width are the
        // form's, not the developer's — the mirror of a FullHeight SideMenu on
        // the other axis. Greyed rather than hidden: the numbers stay visible.
        let horizontal_inert = ctrl.control_type == ControlType::StatusBar;
        let mut x = ctrl.rect.x;
        rows_enabled(ui, !horizontal_inert, |ui| {
            property_row(ui, "X", |ui| {
                if ui.add(DragValue::new(&mut x).speed(1)).changed() {
                    action
                        .set_props
                        .push((id.to_owned(), "X".into(), PropValue::Int(x as i64)));
                }
            });
        });
        // 049 — a FullHeight SideMenu owns the window's whole vertical extent,
        // so its Y and Height are the shell's to set, not the developer's.
        // Greyed rather than hidden: the reported numbers stay visible.
        let vertical_inert = ctrl.side_menu_full_height();
        let mut y = ctrl.rect.y;
        rows_enabled(ui, !vertical_inert, |ui| {
            property_row(ui, "Y", |ui| {
                if ui.add(DragValue::new(&mut y).speed(1)).changed() {
                    action
                        .set_props
                        .push((id.to_owned(), "Y".into(), PropValue::Int(y as i64)));
                }
            });
        });
        let mut w = ctrl.rect.w;
        rows_enabled(ui, !horizontal_inert, |ui| {
            property_row(ui, "Width", |ui| {
                if ui
                    .add(DragValue::new(&mut w).speed(1).range(1..=9999))
                    .changed()
                {
                    action
                        .set_props
                        .push((id.to_owned(), "Width".into(), PropValue::Int(w as i64)));
                }
            });
        });
        let mut h = ctrl.rect.h;
        rows_enabled(ui, !vertical_inert, |ui| {
            property_row(ui, "Height", |ui| {
                if ui
                    .add(DragValue::new(&mut h).speed(1).range(1..=9999))
                    .changed()
                {
                    action
                        .set_props
                        .push((id.to_owned(), "Height".into(), PropValue::Int(h as i64)));
                }
            });
        });
        let mut z = ctrl.z_order as i64;
        property_row(ui, "Z order", |ui| {
            if ui
                .add(
                    DragValue::new(&mut z)
                        .speed(1)
                        .prefix("z=")
                        .range(-9999..=9999),
                )
                .changed()
            {
                action
                    .set_props
                    .push((id.to_owned(), "ZOrder".into(), PropValue::Int(z)));
            }
            ui.label(RichText::new(crate::ui_text::tx("(z-order)")).small().color(Color32::GRAY));
        });
        // Spec 091 R3, R31 — the layer a control is in. Every control but a
        // non-visual one (R47) names one; a control inside a container follows its
        // container (R8), so its row shows the container's layer and takes no input.
        if !ctrl.control_type.is_non_visual() && !form.layers.is_empty() {
            let current = form
                .layer_of(&ctrl.id)
                .and_then(|n| form.layers.iter().find(|l| l.name.eq_ignore_ascii_case(n)))
                .map_or(cobolt_forms::model::BASE_LAYER_NAME, |l| l.name.as_str());
            let inside = ctrl.parent.is_some();
            property_row_keyed(ui, tr.lbl_layer, Some("Layer"), |ui| {
                if inside {
                    ui.disable();
                }
                egui::ComboBox::from_id_salt(("control_layer", id))
                    .selected_text(current)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        let choices = std::iter::once(cobolt_forms::model::BASE_LAYER_NAME)
                            .chain(form.layers.iter().map(|l| l.name.as_str()));
                        for choice in choices {
                            if ui.selectable_label(choice.eq_ignore_ascii_case(current), choice).clicked() {
                                action.move_to_layer = Some(choice.to_owned());
                            }
                        }
                    });
            });
        }
        // Locked: the canvas position lock (spec 056 R34 — this was the boolean
        // `Anchor`, which now carries the parent edges a responsive control
        // follows). When on, the control can't be moved by dragging it with the
        // mouse on the canvas; X/Y above still accept keyboard entry.
        let mut locked = ctrl.is_locked();
        property_row_keyed(ui, tr.lbl_locked, Some("Locked"), |ui| {
            if ui.checkbox(&mut locked, "").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Locked".into(), PropValue::Bool(locked)));
            }
            ui.label(
                RichText::new(tr.lbl_locked_hint)
                    .small()
                    .color(Color32::GRAY),
            );
        });
    }

    /// A row for an image-path property: 📂 picks the file from disk, ✕ clears
    /// the path, and the field stays typable for a path already known (or a
    /// relative one).
    ///
    /// ONE implementation, so the sidebar's logo and its collapsed mark cannot
    /// drift into two different affordances for the same kind of value.
    #[allow(clippy::too_many_arguments)]
    fn image_picker_row(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        key: &'static str,
        label: &str,
        hint: &str,
        tr: &Tr,
        action: &mut InspectorAction,
    ) {
        let cur = ctrl
            .get_prop(key)
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default();
        // Namespaced by viewport so the in-window inspector and a detached
        // Designer window never share the buffer or the dialog slot.
        let vp = ui.ctx().viewport_id();
        let buf_key = format!("{id}-{key}:{vp:?}");
        let wid = egui::Id::new(&buf_key);
        let pick_key = format!("imgpick:{id}:{key}:{vp:?}");
        let focused = ui.memory(|m| m.has_focus(wid));
        let buf = self.text_bufs.entry(buf_key).or_insert_with(|| cur.clone());
        if *buf != cur && !focused {
            *buf = cur.clone();
        }
        property_row_keyed(ui, label, Some(key), |ui| {
            // Asynchronous picker — a synchronous dialog nests the OS event
            // loop and aborts winit 0.30.
            if ui
                .button("📂")
                .on_hover_text(tr.settings_bg_browse)
                .clicked()
            {
                crate::file_dialog::open_file(
                    ui.ctx(),
                    &pick_key,
                    "Images",
                    &["png", "jpg", "jpeg", "bmp", "gif", "ico", "webp", "svg"],
                );
            }
            // Keep repainting while the dialog is open so its result is
            // collected on the frame it arrives.
            if crate::file_dialog::is_open(&pick_key) {
                ui.ctx().request_repaint();
            }
            if let Some(Some(p)) = crate::file_dialog::take(&pick_key) {
                let picked = store_image_path(&p);
                *buf = picked.clone();
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(picked)));
            }
            if ui
                .add_enabled(!cur.is_empty(), egui::Button::new("✕"))
                .on_hover_text(tr.settings_bg_clear)
                .clicked()
            {
                buf.clear();
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(String::new())));
            }
            if ui
                .add(
                    egui::TextEdit::singleline(buf)
                        .id(wid)
                        .hint_text(crate::ui_text::tx(hint))
                        .desired_width(f32::INFINITY),
                )
                .lost_focus()
            {
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(buf.clone())));
            }
        });
    }

    /// A Viewer's document source: **browse**, **clear**, and a field that
    /// takes a path *or* a URL.
    ///
    /// Deliberately not `image_picker_row` with a different extension list.
    /// Two things differ and both matter: the field accepts `http(s)://`, which
    /// must survive untouched rather than be run through `store_asset_path`
    /// (that would turn a URL into a nonsense relative path); and a document
    /// the developer opens is routinely *outside* the project, where
    /// `store_asset_path` correctly returns the absolute path.
    ///
    /// The browse button exists because a Source the developer can only type is
    /// a Source they get wrong: the whole property is one long string with no
    /// feedback until Run (operator, 2026-09-20).
    #[allow(clippy::too_many_arguments)]
    fn document_picker_row(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        key: &'static str,
        label: &str,
        tr: &Tr,
        action: &mut InspectorAction,
    ) {
        if !search_shows(ui, label, Some(key)) {
            return;
        }
        let cur = ctrl
            .get_prop(key)
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default();
        // Namespaced by viewport, exactly as `image_picker_row` is: the
        // in-window inspector and a detached Designer window must not share
        // either the edit buffer or the dialog slot.
        let vp = ui.ctx().viewport_id();
        let buf_key = format!("{id}-{key}:{vp:?}");
        let wid = egui::Id::new(&buf_key);
        let pick_key = format!("docpick:{id}:{key}:{vp:?}");
        let focused = ui.memory(|m| m.has_focus(wid));
        let buf = self.text_bufs.entry(buf_key).or_insert_with(|| cur.clone());
        if *buf != cur && !focused {
            *buf = cur.clone();
        }
        property_row_keyed(ui, label, Some(key), |ui| {
            // Asynchronous picker — a synchronous dialog nests the OS event
            // loop and aborts winit 0.30.
            if ui
                .button("📂")
                .on_hover_text(tr.settings_bg_browse)
                .clicked()
            {
                crate::file_dialog::open_file(
                    ui.ctx(),
                    &pick_key,
                    "Documents",
                    &[
                        "txt", "md", "markdown", "log", "csv", "pdf", "htm", "html", "png", "jpg",
                        "jpeg", "bmp", "gif", "webp", "svg",
                    ],
                );
            }
            if crate::file_dialog::is_open(&pick_key) {
                ui.ctx().request_repaint();
            }
            if let Some(Some(p)) = crate::file_dialog::take(&pick_key) {
                let picked = store_asset_path(&p);
                *buf = picked.clone();
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(picked)));
            }
            if ui
                .add_enabled(!cur.is_empty(), egui::Button::new("✕"))
                .on_hover_text(tr.settings_bg_clear)
                .clicked()
            {
                buf.clear();
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(String::new())));
            }
            if ui
                .add(
                    egui::TextEdit::singleline(buf)
                        .id(wid)
                        .hint_text(tr.prop_viewer_source_hint)
                        .desired_width(f32::INFINITY),
                )
                .on_hover_text(tr.prop_viewer_source_tip)
                .lost_focus()
            {
                action
                    .set_props
                    .push((id.to_owned(), key.into(), PropValue::String(buf.clone())));
            }
        });
    }

    fn show_appearance_grid(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        section_header(ui, tr.sec_appearance);
        // 049 — the COLLAPSED rail's mark, FIRST: it is the one the operator
        // sees most, and a logo drawn for the open header cannot be read at
        // rail width, so the rail shows this instead of shrinking the image.
        if ctrl.control_type == ControlType::SideMenu {
            self.image_picker_row(
                ui,
                ctrl,
                id,
                "HeaderIcon",
                tr.prop_header_icon,
                "assets/mark.png",
                tr,
                action,
            );
        }
        // 049 — the sidebar's header logo. Appearance rather than Basic: it is
        // the rail's picture, alongside the other appearance choices.
        if ctrl.control_type == ControlType::SideMenu {
            self.image_picker_row(
                ui,
                ctrl,
                id,
                "HeaderImage",
                tr.prop_header_image,
                "assets/logo.png",
                tr,
                action,
            );
        }
        let text_key: Option<&str> = match ctrl.control_type {
            ControlType::Label
            | ControlType::Button
            | ControlType::CheckBox
            | ControlType::RadioButton
            | ControlType::GroupBox => Some("Caption"),
            ControlType::TextBox => Some("Text"),
            _ => None,
        };
        if let Some(cap_key) = text_key {
            let cur = ctrl
                .get_prop(cap_key)
                .map(|v| v.as_str().to_owned())
                .unwrap_or_default();
            let buf_key = format!("{id}-{cap_key}");
            let wid = egui::Id::new(&buf_key);
            let buf = self.text_bufs.entry(buf_key).or_insert_with(|| cur.clone());
            if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                *buf = cur.clone();
            }
            // A caption that WRAPS is written across lines, so it is edited
            // across lines: a single-line box shows one strip of a paragraph
            // and hides the rest behind the caret. Only when WordWrap is on —
            // a non-wrapping caption is one line by definition, and a taller
            // box there would just waste inspector height.
            let wraps = ctrl
                .get_prop("WordWrap")
                .map(|v| v.as_bool())
                .unwrap_or(false);
            property_row(ui, cap_key, |ui| {
                let resp = if wraps {
                    // A FIXED five-line window on the value, not a box that
                    // grows a line for every line typed.
                    //
                    // `desired_rows` is a FLOOR, not a ceiling: a paragraph of
                    // Lorem ipsum in a TextBox's `Text` stretched this row until
                    // it owned the whole inspector and every property under it
                    // was off the bottom (operator, 2026-08-23). This is the
                    // same bounded editor the Items list uses, for the same
                    // reason — the height comes from the row count and the
                    // font, never from the content.
                    bounded_multiline_editor(ui, wid, buf).response
                } else {
                    ui.add(
                        egui::TextEdit::singleline(buf)
                            .id(wid)
                            .desired_width(ui.available_width()),
                    )
                };
                if resp.lost_focus() {
                    action.set_props.push((
                        id.to_owned(),
                        cap_key.into(),
                        PropValue::String(buf.clone()),
                    ));
                }
            });
        }

        // A gradient REPLACES the plain colour — it does not layer over it — so
        // only the one in force is offered. Showing both invites the developer
        // to set a background that nothing will ever paint.
        let gradient_on = ctrl
            .get_prop("BackgroundGradientEnabled")
            .map(|value| value.as_bool())
            .unwrap_or(false);
        if !gradient_on {
            color_prop_row(
                ui,
                id,
                "BackgroundColor",
                tr.lbl_back_color,
                ctrl,
                action,
                "#F0F0F0",
            );
        }
        bool_prop_row(
            ui,
            id,
            "BackgroundGradientEnabled",
            tr.lbl_gradient,
            ctrl,
            action,
        );
        if gradient_on {
            color_prop_row(
                ui,
                id,
                "BackgroundGradientStartColor",
                tr.lbl_gradient_start,
                ctrl,
                action,
                "#F0F0F0FF",
            );
            color_prop_row(
                ui,
                id,
                "BackgroundGradientEndColor",
                tr.lbl_gradient_end,
                ctrl,
                action,
                "#C8D0DCFF",
            );
            combo_prop_row(
                ui,
                id,
                "BackgroundGradientDirection",
                tr.lbl_gradient_direction,
                ctrl,
                action,
                &[
                    "North",
                    "NorthEast",
                    "East",
                    "SouthEast",
                    "South",
                    "SouthWest",
                    "West",
                    "NorthWest",
                ],
                "South",
            );
        }
        color_prop_row(
            ui,
            id,
            "ForegroundColor",
            tr.lbl_fore_color,
            ctrl,
            action,
            "#000000",
        );

        let cur = ctrl
            .get_prop("FontName")
            .map(|v| v.as_str().to_owned())
            .unwrap_or_else(|| "Arial".into());
        let mut sel = cur.clone();
        let fonts = crate::fonts::system_fonts();
        property_row_keyed(ui, tr.lbl_font, Some("FontName"), |ui| {
            let sel_fid = crate::fonts::font_id(ui.ctx(), &cur, 14.0);
            egui::ComboBox::from_id_salt(format!("{id}-FontName"))
                .selected_text(egui::RichText::new(&cur).font(sel_fid))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    if !fonts.iter().any(|f| f == &cur) {
                        ui.selectable_value(
                            &mut sel,
                            cur.clone(),
                            crate::ui_text::txf("{} (not installed)", &[&cur]),
                        );
                    }
                    let row_h = ui.text_style_height(&egui::TextStyle::Button);
                    egui::ScrollArea::vertical().max_height(320.0).show_rows(
                        ui,
                        row_h,
                        fonts.len(),
                        |ui, range| {
                            for i in range {
                                let fam = &fonts[i];
                                let fid = crate::fonts::font_id(ui.ctx(), fam, 14.0);
                                ui.selectable_value(
                                    &mut sel,
                                    fam.clone(),
                                    egui::RichText::new(fam).font(fid),
                                );
                            }
                        },
                    );
                });
        });
        if sel != cur {
            action
                .set_props
                .push((id.to_owned(), "FontName".into(), PropValue::String(sel)));
        }

        let mut fs = ctrl.get_prop("FontSize").map(|v| v.as_i64()).unwrap_or(10);
        property_row_keyed(ui, tr.lbl_font_size, Some("FontSize"), |ui| {
            if ui
                .add(DragValue::new(&mut fs).speed(0.5).range(4..=200))
                .changed()
            {
                action
                    .set_props
                    .push((id.to_owned(), "FontSize".into(), PropValue::Int(fs)));
            }
        });
        property_row_keyed(ui, tr.lbl_style, Some("Bold"), |ui| {
            let mut bold = ctrl.get_prop("Bold").map(|v| v.as_bool()).unwrap_or(false);
            if ui.checkbox(&mut bold, "B").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Bold".into(), PropValue::Bool(bold)));
            }
            let mut italic = ctrl
                .get_prop("Italic")
                .map(|v| v.as_bool())
                .unwrap_or(false);
            if ui.checkbox(&mut italic, "I").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Italic".into(), PropValue::Bool(italic)));
            }
            let mut under = ctrl
                .get_prop("Underline")
                .map(|v| v.as_bool())
                .unwrap_or(false);
            if ui.checkbox(&mut under, "U").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Underline".into(), PropValue::Bool(under)));
            }
            let mut strike = ctrl
                .get_prop("Strikethrough")
                .map(|v| v.as_bool())
                .unwrap_or(false);
            if ui.checkbox(&mut strike, "S̶").changed() {
                action.set_props.push((
                    id.to_owned(),
                    "Strikethrough".into(),
                    PropValue::Bool(strike),
                ));
            }
        });

        let mut vis = ctrl.visible;
        property_row_keyed(ui, tr.lbl_visible, Some("Visible"), |ui| {
            if ui.checkbox(&mut vis, "").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Visible".into(), PropValue::Bool(vis)));
            }
        });
        let mut ena = ctrl.enabled;
        property_row_keyed(ui, tr.lbl_enabled, Some("Enabled"), |ui| {
            if ui.checkbox(&mut ena, "").changed() {
                action
                    .set_props
                    .push((id.to_owned(), "Enabled".into(), PropValue::Bool(ena)));
            }
        });
        let mut to = ctrl.tab_order as i64;
        property_row_keyed(ui, tr.lbl_tab_order, Some("TabOrder"), |ui| {
            if ui
                .add(DragValue::new(&mut to).speed(1).range(0..=999))
                .changed()
            {
                action
                    .set_props
                    .push((id.to_owned(), "TabOrder".into(), PropValue::Int(to)));
            }
        });
        // Enter moves on, as Tab does. Absent reads as on — see
        // `Control::enter_as_tab`.
        if ctrl.control_type.supports_enter_as_tab() {
            let mut enter_as_tab = ctrl
                .get_prop("EnterAsTab")
                .map(|v| v.as_bool())
                .unwrap_or(true);
            property_row(ui, "EnterAsTab", |ui| {
                if ui.checkbox(&mut enter_as_tab, "").changed() {
                    action.set_props.push((
                        id.to_owned(),
                        "EnterAsTab".into(),
                        PropValue::Bool(enter_as_tab),
                    ));
                }
            });
        }
        // Transparency, not Opacity: 0 % is opaque and 100 % lets the form (or
        // whatever control sits underneath) through completely. Reading through
        // `transparency_of` means a form saved before the rename still shows the
        // right number even if it reaches here unmigrated.
        {
            let mut v = cobolt_forms::model::transparency_of(ctrl);
            property_row_keyed(ui, tr.lbl_transparency, Some("Transparency"), |ui| {
                if ui
                    .add(DragValue::new(&mut v).speed(1).range(0..=100).suffix("%"))
                    .changed()
                {
                    action.set_props.push((
                        id.to_owned(),
                        "Transparency".into(),
                        PropValue::Int(v),
                    ));
                }
            });
        }
    }

    fn show_shadow_grid(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        section_header(ui, tr.sec_shadow);
        bool_prop_row(ui, id, "ShadowEnabled", tr.lbl_shadow_enabled, ctrl, action);
        int_prop_row(
            ui,
            id,
            "ShadowOpacity",
            tr.lbl_shadow_opacity,
            ctrl,
            action,
            0..=100,
            Some("%"),
            20,
        );
        color_prop_row(
            ui,
            id,
            "ShadowColor",
            tr.lbl_shadow_color,
            ctrl,
            action,
            "#000000",
        );
        color_prop_row(
            ui,
            id,
            "ShadowLightColor",
            "Light shadow color",
            ctrl,
            action,
            "#FFFFFFFF",
        );
        combo_prop_row(
            ui,
            id,
            "ShadowDirection",
            tr.lbl_shadow_direction,
            ctrl,
            action,
            &[
                "North",
                "NorthEast",
                "East",
                "SouthEast",
                "South",
                "SouthWest",
                "West",
                "NorthWest",
            ],
            "South",
        );
        int_prop_row(
            ui,
            id,
            "ShadowDistance",
            tr.lbl_shadow_distance,
            ctrl,
            action,
            0..=60,
            Some("px"),
            7,
        );
        bool_prop_row(ui, id, "ShadowBlur", tr.lbl_shadow_blur, ctrl, action);
        int_prop_row(
            ui,
            id,
            "ShadowBlurStrength",
            tr.lbl_shadow_blur_strength,
            ctrl,
            action,
            -20..=20,
            None,
            8,
        );
    }

    /// Spec 096 — `RotateX`, `RotateY` and `PerspectiveDistance`, for the twelve
    /// controls that only draw (`ControlType::has_perspective`). Any other control
    /// has no section: nothing it draws could follow a tilt.
    ///
    /// A form saved before the properties existed carries none of them; the rows
    /// then show the neutral values (strength 100 included), which is what the renderer reads.
    fn show_perspective_grid(&mut self, ui: &mut Ui, ctrl: &Control, id: &str, action: &mut InspectorAction) {
        if !ctrl.control_type.has_perspective() {
            return;
        }
        section_header(ui, "3D perspective");
        int_prop_row(ui, id, "RotateX", "Tilt top / bottom", ctrl, action, -60..=60, Some("°"), 0);
        int_prop_row(ui, id, "RotateY", "Tilt left / right", ctrl, action, -60..=60, Some("°"), 0);
        int_prop_row(ui, id, "PerspectiveDistance", "Distance from observer", ctrl, action, 0..=100, None, 50);
        int_prop_row(ui, id, "PerspectiveStrength", "Perspective strength", ctrl, action, 0..=100, Some("%"), 100);
        // Spec 098 — the corner pin: eight rows, one per corner coordinate. On the canvas the
        // same values are set by dragging the outline's corner handles.
        for (key, label) in [
            ("PinTopLeftX", "Pin top-left X"),
            ("PinTopLeftY", "Pin top-left Y"),
            ("PinTopRightX", "Pin top-right X"),
            ("PinTopRightY", "Pin top-right Y"),
            ("PinBottomRightX", "Pin bottom-right X"),
            ("PinBottomRightY", "Pin bottom-right Y"),
            ("PinBottomLeftX", "Pin bottom-left X"),
            ("PinBottomLeftY", "Pin bottom-left Y"),
        ] {
            int_prop_row(ui, id, key, label, ctrl, action, -9999..=9999, Some("px"), 0);
        }
    }

    fn show_advanced_grid(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        section_header(ui, tr.sec_advanced);
        let cur = ctrl
            .get_prop("Tooltip")
            .map(|v| v.as_str().to_owned())
            .unwrap_or_default();
        let buf_key = format!("{id}-Tooltip");
        let wid = egui::Id::new(&buf_key);
        let buf = self.text_bufs.entry(buf_key).or_insert_with(|| cur.clone());
        if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
            *buf = cur;
        }
        property_row_keyed(ui, tr.lbl_tooltip_lbl, Some("Tooltip"), |ui| {
            if ui
                .add(
                    egui::TextEdit::singleline(buf)
                        .id(wid)
                        .hint_text(crate::ui_text::tx("(shown on hover)"))
                        .desired_width(ui.available_width()),
                )
                .lost_focus()
            {
                action.set_props.push((
                    id.to_owned(),
                    "Tooltip".into(),
                    PropValue::String(buf.clone()),
                ));
            }
        });
        // "Definition for AI": what this control is for, written for an AI agent (a property of the control).
        {
            let cur = ctrl.get_prop("Definition").map(|v| v.as_str().to_owned()).unwrap_or_default();
            let tip = if ctrl.control_type.is_non_visual() { tr.tip_def_ai_nonvisual } else { tr.tip_def_ai_control };
            let salt = format!("{id}-Definition");
            let buf = self.text_bufs.entry(salt.clone()).or_insert_with(|| cur.clone());
            if let Some(text) = definition_row(ui, &salt, buf, &cur, tr.lbl_definition_ai, tip) {
                action.set_props.push((id.to_owned(), "Definition".into(), PropValue::String(text)));
            }
        }
        // WASM-004 T34 — the name a screen reader announces, on every control (empty: the caption, the Label
        // before it in tab order, or the Tooltip).
        let key = cobolt_forms::accessible::ACCESSIBLE_LABEL;
        let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
        text_row_hint(ui, &mut self.hints, id, key, &cur, tr.lbl_accessible_label_lbl, "", action);
        // Web and Mobile: barber-shop stripes over the control while a call to the Backend is in flight.
        bool_prop_row(ui, id, "LoadingEffect", tr.lbl_loading_effect_lbl, ctrl, action);
        combo_prop_row(
            ui,
            id,
            "Cursor",
            tr.lbl_cursor_lbl,
            ctrl,
            action,
            &[
                "Default",
                "Hand",
                "Text",
                "Wait",
                "Crosshair",
                "No",
                "SizeAll",
                "SizeNS",
                "SizeWE",
                "Help",
                "None",
            ],
            "Default",
        );
    }

    fn show_user_control_children(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: &Control,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        let user_control_name = ctrl
            .get_prop("UserControl")
            .map(|v| v.as_str().trim())
            .unwrap_or_default();
        if user_control_name.is_empty() {
            return;
        }

        let children = user_control_child_controls(form, &ctrl.id);
        if children.is_empty() {
            return;
        }

        egui::CollapsingHeader::new(tr.uc_child_controls)
            .id_salt(format!("uc_child_controls_{}", ctrl.id))
            .default_open(true)
            .show(ui, |ui| {
                for child in children {
                    egui::CollapsingHeader::new(format!(
                        "{} [{}]",
                        child.id,
                        child.control_type.as_str()
                    ))
                    .id_salt(format!("uc_child_{}", child.id))
                    .default_open(false)
                    .show(ui, |ui| {
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "X",
                            &PropValue::Int(child.rect.x as i64),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "Y",
                            &PropValue::Int(child.rect.y as i64),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "Width",
                            &PropValue::Int(child.rect.w as i64),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "Height",
                            &PropValue::Int(child.rect.h as i64),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "Visible",
                            &PropValue::Bool(child.visible),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "Enabled",
                            &PropValue::Bool(child.enabled),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "TabOrder",
                            &PropValue::Int(child.tab_order as i64),
                            action,
                        );
                        child_prop_row(
                            ui,
                            &mut self.text_bufs,
                            &child.id,
                            "ZOrder",
                            &PropValue::Int(child.z_order as i64),
                            action,
                        );

                        let mut props: Vec<_> = child.properties.iter().collect();
                        props.sort_by(|(a, _), (b, _)| a.cmp(b));
                        for (key, value) in props {
                            child_prop_row(ui, &mut self.text_bufs, &child.id, key, value, action);
                        }
                    });
                }
            });
        ui.add_space(4.0);
    }

    fn show_datagrid_editor_modal(
        &mut self,
        ctx: &egui::Context,
        form: &Form,
        ctrl: &Control,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        use super::datagrid_settings as dgs;
        let Some(open_id) = self.datagrid_editor.clone() else {
            return;
        };
        if !open_id.eq_ignore_ascii_case(&ctrl.id) {
            self.datagrid_editor = None;
            return;
        }
        self.datagrid_settings.for_grid(&ctrl.id);

        let mut open = true;
        let size = self.datagrid_settings.size;
        let window = egui::Window::new(crate::ui_text::tx("Edit DataGrid settings"))
            .id(egui::Id::new(("datagrid_settings", &ctrl.id)))
            .collapsible(false)
            // Never `resizable(true)` (CONVENTIONS' window rule): the size is ours, and
            // only the grip changes it. Centred on first open, movable after.
            .resizable(false)
            .fixed_size(size)
            .default_pos(ctx.content_rect().center() - size / 2.0)
            .open(&mut open)
            .show(ctx, |ui| {
                let id = ctrl.id.as_str();
                let width = super::fixed_dialog::content_width(ui, size.x);
                ui.set_width(width);
                let body_h = (size.y - dgs::CHROME_H).max(120.0);
                // Both ways: anything wider than the window scrolls sideways rather
                // than widening it.
                ScrollArea::both()
                    .id_salt(format!("datagrid_settings_scroll_{}", ctrl.id))
                    .max_height(body_h)
                    .min_scrolled_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        section_header(ui, tr.sec_grid_behavior);
                        egui::Grid::new(format!("dg_modal_behavior_{id}"))
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                datagrid_text_modal_row(ui, id, "Title", "Grid title", ctrl, action, "");
                                ui.end_row();
                                bool_row(ui, id, "AllowSorting", "Allow sorting", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "AllowColumnResize", "Allow column resize", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "AutoFitColumns", "Auto-fit columns", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "AllowColumnReorder", "Allow column reorder", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "AllowRowResize", "Allow row resize", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "AllowCellEditing", "Allow cell editing", ctrl, action);
                                ui.end_row();
                                // Spec 094: what a kept edit does on a bound grid.
                                bool_row(ui, id, "AutoCommit", tr.dg_auto_commit, ctrl, action);
                                ui.end_row();
                                ui.label("");
                                ui.label(RichText::new(tr.dg_writes_back_note).small().color(Color32::GRAY));
                                ui.end_row();
                                bool_row(ui, id, "ShowColumnFilters", "Show column filters", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "SelectableText", "Selectable text", ctrl, action);
                                ui.end_row();
                                combo_row_labeled(ui, id, "SelectionMode", "Selection mode", ctrl, action, &["Row", "Cell", "Column"]);
                                ui.end_row();
                                datagrid_advanced_int_modal_row(ui, id, "RowHeight", "Row height", ctrl, action, 14..=120, 22);
                                ui.end_row();
                                // `row=height` pairs, rows numbered from 1 —
                                // e.g. `1=40;8=64`.
                                datagrid_text_modal_row(ui, id, "RowHeightOverrides", "Row heights", ctrl, action, "");
                                ui.end_row();
                                datagrid_advanced_int_modal_row(ui, id, "FrozenColumns", "Frozen columns", ctrl, action, 0..=100, 0);
                                ui.end_row();
                                datagrid_advanced_int_modal_row(ui, id, "FrozenRows", "Frozen rows", ctrl, action, 0..=100, 0);
                                ui.end_row();
                                bool_row(ui, id, "FrozenShadow", "Frozen pane shadow", ctrl, action);
                                ui.end_row();
                                datagrid_grid_line_style_modal_row(ui, id, ctrl, action);
                                ui.end_row();
                            });

                        section_header(ui, tr.sec_grid_background);
                        egui::Grid::new(format!("dg_modal_bg_{id}"))
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                datagrid_color_modal_row(ui, id, "BackgroundColor", "Background color", ctrl, action, "#1A203A");
                                ui.end_row();
                                datagrid_text_modal_row(ui, id, "GridBackgroundImage", "Background image", ctrl, action, "");
                                ui.end_row();
                                combo_row_labeled(ui, id, "GridBackgroundImageMode", "Image mode", ctrl, action, &["Fill", "Fit", "Stretch", "Tile", "Center"]);
                                ui.end_row();
                                combo_row_labeled(ui, id, "GridBackgroundPattern", "Pattern", ctrl, action, &["None", "Stripes", "Dots", "Cross", "X", "X Dots", "O"]);
                                ui.end_row();
                                combo_row_labeled(ui, id, "RowBackgroundPattern", "Row pattern", ctrl, action, &["None", "Stripes", "Dots", "Cross", "X", "X Dots", "O"]);
                                ui.end_row();
                                datagrid_color_modal_row(ui, id, "HeaderBackgroundColor", "Header background", ctrl, action, "#E0E0E0");
                                ui.end_row();
                                datagrid_color_modal_row(ui, id, "HeaderForegroundColor", "Header text", ctrl, action, "#000000");
                                ui.end_row();
                                // The filter row sits inside the header band, so its two
                                // colours belong beside the header's. Both default to EMPTY
                                // ("" = let the form theme decide) rather than to a concrete
                                // colour, so an untouched grid stays readable on all 32
                                // palettes instead of inheriting one palette's choice.
                                datagrid_color_modal_row(ui, id, "FilterBackgroundColor", "Filter background", ctrl, action, "#1A203A");
                                ui.end_row();
                                datagrid_color_modal_row(ui, id, "FilterForegroundColor", "Filter text", ctrl, action, "#EBEEFA");
                                ui.end_row();
                                datagrid_color_modal_row(ui, id, "AlternatingRowColor", "Alternating color", ctrl, action, "#F0F8FF");
                                ui.end_row();
                                datagrid_int_modal_row(ui, id, "AlternatingRowOpacity", "Alternating opacity %", ctrl, action, 0..=100, 20);
                                ui.end_row();
                                combo_row_labeled(ui, id, "AlternatingMode", "Alternating mode", ctrl, action, &["Rows", "Columns", "None"]);
                                ui.end_row();
                                // Grid-line colour now lives in the Appearance section as the
                                // DataGrid's Fore color (see ForegroundColor). Kept out of this
                                // modal so there is a single source of truth.
                            });

                        // ── Columns (spec 106 R2–R6): the list on the left, the selected
                        // column's details on the right, each pane scrolling on its own
                        // inside a height taken from the window's stored size — so neither
                        // a click in the list nor a long column changes the window.
                        // (`columns_top`: where the Task Wizard's target for the section
                        // starts, spec 104.)
                        let columns_top = ui.cursor().min.y;
                        let header = section_header(ui, tr.sec_columns);
                        let st = &mut self.datagrid_settings;
                        let mut advanced = DataGridAdvanced::from_control(ctrl);
                        let mut changed_advanced = false;
                        let mut columns_action: Option<dgs::ColumnsAction> = None;
                        let problems = st.problems(form, ctrl);
                        // The + − ▲ ▼ sit on the COLUMNS band itself, in a child that takes
                        // no room from the section (a search defers the band: then a row).
                        if let Some(band) = header {
                            let mut bar = ui.new_child(
                                egui::UiBuilder::new()
                                    .max_rect(band.shrink2(egui::vec2(6.0, 2.0)))
                                    .layout(egui::Layout::right_to_left(egui::Align::Center)),
                            );
                            columns_action = st.header_buttons(&mut bar, &advanced.columns, tr);
                        } else {
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                columns_action = st.header_buttons(ui, &advanced.columns, tr);
                            });
                        }
                        let flagged: Vec<bool> =
                            (0..advanced.columns.len()).map(|i| problems.iter().any(|p| p.column == i)).collect();
                        let selected = st.selected_index(&advanced.columns);
                        let panes_h = st.panes_height();
                        let list_w = dgs::LIST_W;
                        const PAD: f32 = 6.0;
                        // Both panes, their frames and the gap between them, inside the body
                        // width less the body's own scroll bar.
                        let details_w = (width - list_w - 4.0 * PAD - ui.spacing().item_spacing.x - 22.0).max(220.0);
                        ui.add_space(4.0);
                        ui.horizontal_top(|ui| {
                            egui::Frame::group(ui.style()).inner_margin(PAD).show(ui, |ui| {
                                ui.set_width(list_w);
                                ui.set_height(panes_h);
                                ScrollArea::vertical()
                                    .id_salt(("dg_columns_list", &ctrl.id))
                                    .max_height(panes_h)
                                    .min_scrolled_height(panes_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        // Top-down: the row these panes sit in is left to right.
                                        ui.vertical(|ui| {
                                            if let Some(a) = st.list_ui(ui, &advanced.columns, &flagged, list_w - 12.0, tr) {
                                                columns_action = Some(a);
                                            }
                                        });
                                    });
                            });
                            egui::Frame::group(ui.style()).inner_margin(PAD).show(ui, |ui| {
                                ui.set_width(details_w);
                                ui.set_height(panes_h);
                                ScrollArea::both()
                                    .id_salt(("dg_columns_details", &ctrl.id))
                                    .max_height(panes_h)
                                    .min_scrolled_height(panes_h)
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| ui.vertical(|ui| {
                                        ui.set_width(details_w - 14.0);
                                        let Some(index) = selected else {
                                            ui.label(RichText::new(tr.dg_col_none_yet).weak());
                                            return;
                                        };
                                        let column = &mut advanced.columns[index];
                                        // R5 — Delete asks first, here, naming the column.
                                        if st.confirm_delete.as_deref() == Some(column.id.as_str()) {
                                            egui::Frame::group(ui.style()).show(ui, |ui| {
                                                ui.label(
                                                    RichText::new(tr.dg_col_delete_ask.replace("{}", dgs::shown_name(column)))
                                                        .color(ui.visuals().warn_fg_color),
                                                );
                                                ui.horizontal(|ui| {
                                                    if ui.button(tr.dg_col_delete_yes).clicked() {
                                                        columns_action = Some(dgs::ColumnsAction::Delete(index));
                                                    }
                                                    if ui.button(tr.btn_cancel).clicked() {
                                                        st.confirm_delete = None;
                                                    }
                                                });
                                            });
                                            ui.add_space(6.0);
                                        }
                                        changed_advanced |= datagrid_column_content(ui, &ctrl.id, index, column, &problems, st, tr);
                                egui::Grid::new(format!("dg_column_grid_{}_{}", ctrl.id, index))
                                    .num_columns(2)
                                    .spacing([8.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.label(crate::ui_text::tx("Source field"));
                                        ui.label(RichText::new(&column.source_name).monospace().color(Color32::GRAY));
                                        ui.end_row();
                                        // A Button column is an action, not data (R8): it has no
                                        // mask (it is not in DATAGRID-ROW-CONTENT) and its kind is
                                        // its Content.
                                        if !column.is_button() {
                                            ui.label(crate::ui_text::tx("COBOL mask"));
                                            changed_advanced |= ui.add(egui::TextEdit::singleline(&mut column.cobol_mask).desired_width(120.0)).changed();
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Edit control"));
                                            let before_edit = column.edit_control.clone();
                                            egui::ComboBox::from_id_salt(format!("dg_col_edit_{}_{}", ctrl.id, index))
                                                .selected_text(if column.edit_control.trim().is_empty() { "Textbox" } else { &column.edit_control })
                                                .width(140.0)
                                                .show_ui(ui, |ui| {
                                                    for opt in ["Textbox", "Dropdown", "Checkbox", "Gauge", "Image"] {
                                                        ui.selectable_value(&mut column.edit_control, opt.to_owned(), opt);
                                                    }
                                                });
                                            changed_advanced |= before_edit != column.edit_control;
                                            ui.end_row();
                                        }
                                        // Spec 095: what a Checkbox cell holds when it is checked and
                                        // when it is not. Empty: the pair the cell's data already uses.
                                        let kind = if column.control_kind.trim().is_empty() {
                                            column.edit_control.as_str()
                                        } else {
                                            column.control_kind.as_str()
                                        };
                                        if kind.eq_ignore_ascii_case("Checkbox") {
                                            ui.label(tr.dg_col_checked_value);
                                            changed_advanced |= ui
                                                .add(egui::TextEdit::singleline(&mut column.checked_value).desired_width(80.0))
                                                .changed();
                                            ui.end_row();
                                            ui.label(tr.dg_col_unchecked_value);
                                            changed_advanced |= ui
                                                .add(egui::TextEdit::singleline(&mut column.unchecked_value).desired_width(80.0))
                                                .changed();
                                            ui.end_row();
                                            ui.label("");
                                            ui.add(egui::Label::new(RichText::new(tr.dg_col_checkbox_hint).small().weak()).wrap());
                                            ui.end_row();
                                        }
                                        // Spec 095: a Dropdown cell's list. A grid with no binding gets
                                        // its items here; a list read from a table or a file was set in
                                        // the binding and is only named.
                                        if kind.eq_ignore_ascii_case("Dropdown") {
                                            ui.label(tr.dg_col_dropdown_items);
                                            let from = column
                                                .dropdown
                                                .as_ref()
                                                .filter(|d| d.origin != DataGridDropdownOrigin::Static)
                                                .map(|d| format!("{:?} {}", d.origin, d.source));
                                            if let Some(from) = from {
                                                ui.add(egui::Label::new(RichText::new(tr.dg_col_dropdown_from.replace("{}", &from)).small().weak()).wrap());
                                            } else {
                                                let mut items = column.dropdown.as_ref().map(|d| d.items.clone()).unwrap_or_default();
                                                if ui
                                                    .add(
                                                        egui::TextEdit::multiline(&mut items)
                                                            .desired_rows(3)
                                                            .desired_width(220.0)
                                                            .hint_text("CODE=Label"),
                                                    )
                                                    .changed()
                                                {
                                                    changed_advanced = true;
                                                    column.dropdown = if items.trim().is_empty() {
                                                        None
                                                    } else {
                                                        Some(DataGridDropdown { items, ..DataGridDropdown::default() })
                                                    };
                                                }
                                            }
                                            ui.end_row();
                                            ui.label("");
                                            ui.add(egui::Label::new(RichText::new(tr.dg_col_dropdown_hint).small().weak()).wrap());
                                            ui.end_row();
                                        }
                                        if column.edit_control.eq_ignore_ascii_case("Image") {
                                            ui.label(crate::ui_text::tx("Image corner radius"));
                                            changed_advanced |= ui
                                                .add(
                                                    DragValue::new(&mut column.image_corner_radius)
                                                        .speed(0.5)
                                                        .range(0.0..=200.0),
                                                )
                                                .changed();
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Image drop shadow"));
                                            changed_advanced |= ui
                                                .checkbox(&mut column.image_shadow, "")
                                                .changed();
                                            ui.end_row();
                                        }
                                        // Points or a percentage of the grid, per column: the
                                        // narrow predictable ones hold their size while the
                                        // prose ones follow the form. The range follows the
                                        // unit, because 32..=1600 is meaningless as a percent.
                                        ui.label(crate::ui_text::tx("Column width"));
                                        ui.horizontal(|ui| {
                                            let percent = matches!(
                                                column.width_unit,
                                                cobolt_forms::model::DataGridWidthUnit::Percent
                                            );
                                            changed_advanced |= if percent {
                                                ui.add(
                                                    DragValue::new(&mut column.width)
                                                        .speed(0.5)
                                                        .range(1.0..=100.0)
                                                        .suffix(" %"),
                                                )
                                                .changed()
                                            } else {
                                                ui.add(
                                                    DragValue::new(&mut column.width)
                                                        .speed(1.0)
                                                        .range(32.0..=1600.0)
                                                        .suffix(" pt"),
                                                )
                                                .changed()
                                            };
                                            let mut unit = column.width_unit;
                                            egui::ComboBox::from_id_salt((
                                                "dg-col-width-unit",
                                                index,
                                            ))
                                            .width(84.0)
                                            .selected_text(if percent { "percent" } else { "points" })
                                            .show_ui(ui, |ui| {
                                                changed_advanced |= ui
                                                    .selectable_value(
                                                        &mut unit,
                                                        cobolt_forms::model::DataGridWidthUnit::Points,
                                                        "points",
                                                    )
                                                    .changed();
                                                changed_advanced |= ui
                                                    .selectable_value(
                                                        &mut unit,
                                                        cobolt_forms::model::DataGridWidthUnit::Percent,
                                                        "percent",
                                                    )
                                                    .changed();
                                            });
                                            if unit != column.width_unit {
                                                // The number means something else now, so carry
                                                // it across rather than leaving 400 sitting in a
                                                // field that reads "400 %".
                                                column.width = match unit {
                                                    cobolt_forms::model::DataGridWidthUnit::Percent => {
                                                        (column.width / 8.0).clamp(1.0, 100.0)
                                                    }
                                                    cobolt_forms::model::DataGridWidthUnit::Points => {
                                                        (column.width * 8.0).clamp(32.0, 1600.0)
                                                    }
                                                };
                                                column.width_unit = unit;
                                                changed_advanced = true;
                                            }
                                        });
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Header font size"));
                                        let mut header_size = column.header_font_size as i64;
                                        if ui.add(DragValue::new(&mut header_size).speed(1).range(6..=72)).changed() {
                                            column.header_font_size = header_size as u16;
                                            changed_advanced = true;
                                        }
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Cell font size"));
                                        let mut cell_size = column.font_size as i64;
                                        if ui.add(DragValue::new(&mut cell_size).speed(1).range(0..=72)).changed() {
                                            column.font_size = cell_size as u16;
                                            changed_advanced = true;
                                        }
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Cell foreground"));
                                        let mut fg = hex_to_color32(&column.foreground_color);
                                        if color_edit_button_closing(ui, &mut fg).changed() {
                                            column.foreground_color = color32_to_hex(fg);
                                            changed_advanced = true;
                                        }
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Cell background"));
                                        let mut bg = hex_to_color32(&column.background_color);
                                        if color_edit_button_closing(ui, &mut bg).changed() {
                                            column.background_color = color32_to_hex(bg);
                                            changed_advanced = true;
                                        }
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Background pattern"));
                                        let before_pattern = column.background_pattern.clone();
                                        egui::ComboBox::from_id_salt(format!("dg_col_pattern_{}_{}", ctrl.id, index))
                                            .selected_text(if column.background_pattern.trim().is_empty() { "None" } else { &column.background_pattern })
                                            .width(120.0)
                                            .show_ui(ui, |ui| {
                                                for opt in ["None", "Stripes", "Dots", "Cross", "X", "X Dots", "O"] {
                                                    ui.selectable_value(&mut column.background_pattern, opt.to_owned(), opt);
                                                }
                                            });
                                        changed_advanced |= before_pattern != column.background_pattern;
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Background image"));
                                        changed_advanced |= ui.add(egui::TextEdit::singleline(&mut column.background_image).desired_width(180.0)).changed();
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Text align"));
                                        let before_align = column.text_alignment;
                                        egui::ComboBox::from_id_salt(format!("dg_col_align_{}_{}", ctrl.id, index))
                                            .selected_text(match column.text_alignment {
                                                DataGridTextAlignment::Left => "Left",
                                                DataGridTextAlignment::Center => "Center",
                                                DataGridTextAlignment::Right => "Right",
                                            })
                                            .width(120.0)
                                            .show_ui(ui, |ui| {
                                                ui.selectable_value(&mut column.text_alignment, DataGridTextAlignment::Left, "Left");
                                                ui.selectable_value(&mut column.text_alignment, DataGridTextAlignment::Center, "Center");
                                                ui.selectable_value(&mut column.text_alignment, DataGridTextAlignment::Right, "Right");
                                            });
                                        changed_advanced |= before_align != column.text_alignment;
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Filter enabled"));
                                        changed_advanced |= ui.checkbox(&mut column.filter_enabled, "").changed();
                                        ui.end_row();
                                        ui.label(crate::ui_text::tx("Inner shape"));
                                        if column.frame.is_none() {
                                            column.frame = Some(DataGridCellFrame::default());
                                        }
                                        if let Some(frame) = column.frame.as_mut() {
                                            changed_advanced |= ui.checkbox(&mut frame.enabled, crate::ui_text::tx("Enabled")).changed();
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Shape padding"));
                                            let mut padding = frame.padding as i64;
                                            if ui.add(DragValue::new(&mut padding).speed(1).range(0..=32)).changed() {
                                                frame.padding = padding as u16;
                                                changed_advanced = true;
                                            }
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Shape radius"));
                                            let mut radius = frame.corner_radius as i64;
                                            if ui.add(DragValue::new(&mut radius).speed(1).range(0..=64)).changed() {
                                                frame.corner_radius = radius as u16;
                                                changed_advanced = true;
                                            }
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Shape color"));
                                            let mut frame_bg = hex_to_color32(&frame.background_color);
                                            if color_edit_button_closing(ui, &mut frame_bg).changed() {
                                                frame.background_color = color32_to_hex(frame_bg);
                                                changed_advanced = true;
                                            }
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Inner shape color"));
                                            ui.vertical(|ui| {
                                                let mut remove_rule = None;
                                                for (rule_index, rule) in column.value_style_rules.iter_mut().enumerate() {
                                                    ui.horizontal(|ui| {
                                                        let value_resp = ui.add(
                                                            egui::TextEdit::singleline(&mut rule.value)
                                                                .hint_text(crate::ui_text::tx("Value"))
                                                                .desired_width(120.0),
                                                        );
                                                        changed_advanced |= value_resp.changed();
                                                        let mut color = hex_to_color32(&rule.frame_background_color);
                                                        if color_edit_button_closing(ui, &mut color).changed() {
                                                            rule.frame_background_color = color32_to_hex(color);
                                                            changed_advanced = true;
                                                        }
                                                        if ui.button("X").on_hover_text(crate::ui_text::tx("Remove value color")).clicked() {
                                                            remove_rule = Some(rule_index);
                                                        }
                                                    });
                                                }
                                                if let Some(rule_index) = remove_rule {
                                                    column.value_style_rules.remove(rule_index);
                                                    changed_advanced = true;
                                                }
                                                if ui.button(crate::ui_text::tx("New definition")).clicked() {
                                                    column.value_style_rules.push(DataGridValueStyleRule {
                                                        value: String::new(),
                                                        frame_background_color: "#1BC47D".to_owned(),
                                                        frame_foreground_color: "#FFFFFF".to_owned(),
                                                        ..DataGridValueStyleRule::default()
                                                    });
                                                    changed_advanced = true;
                                                }
                                            });
                                            ui.end_row();
                                        }
                                        ui.label("Gauge");
                                        if column.gauge.is_none() {
                                            column.gauge = Some(DataGridGauge::default());
                                        }
                                        if let Some(gauge) = column.gauge.as_mut() {
                                            changed_advanced |= ui.checkbox(&mut gauge.enabled, crate::ui_text::tx("Enabled")).changed();
                                            ui.end_row();
                                            ui.label(crate::ui_text::tx("Gauge min / max"));
                                            ui.horizontal(|ui| {
                                                changed_advanced |= ui.add(DragValue::new(&mut gauge.min).speed(1.0)).changed();
                                                changed_advanced |= ui.add(DragValue::new(&mut gauge.max).speed(1.0)).changed();
                                            });
                                            ui.end_row();
                                        }
                                    });
                                    }));
                            });
                        });
                        ui.add_space(6.0);

                        // R4–R7 — add, delete and move are the canvas edit mode's own
                        // edits, each sent as ONE undo step; the selection follows the
                        // column the edit is about.
                        let structural = matches!(
                            columns_action,
                            Some(dgs::ColumnsAction::Add | dgs::ColumnsAction::Delete(_) | dgs::ColumnsAction::Move { .. })
                        );
                        let shown = DataGridAdvanced::from_control(ctrl).columns;
                        match columns_action {
                            Some(dgs::ColumnsAction::Add) => {
                                let (edits, at, new_id) = dgs::add_column_after(ctrl, selected);
                                if !edits.is_empty() {
                                    action.set_props_in_one_step.push((ctrl.id.clone(), edits));
                                    st.select_pending(at, new_id);
                                }
                                st.confirm_delete = None;
                            }
                            Some(dgs::ColumnsAction::AskDelete) => {
                                st.confirm_delete = selected.and_then(|i| shown.get(i)).map(|c| c.id.clone());
                            }
                            Some(dgs::ColumnsAction::Delete(i)) => {
                                let edits = dgs::delete_column(ctrl, i);
                                if !edits.is_empty() {
                                    action.set_props_in_one_step.push((ctrl.id.clone(), edits));
                                }
                                st.confirm_delete = None;
                                // The neighbour that takes its place is selected.
                                let next = if i + 1 < shown.len() {
                                    Some((i, &shown[i + 1]))
                                } else {
                                    i.checked_sub(1).map(|p| (p, &shown[p]))
                                };
                                if let Some((at, c)) = next {
                                    st.select_pending(at, c.id.clone());
                                }
                            }
                            Some(dgs::ColumnsAction::Move { from, to }) => {
                                let edits = dgs::move_column(ctrl, from, to);
                                if !edits.is_empty() {
                                    action.set_props_in_one_step.push((ctrl.id.clone(), edits));
                                    if let Some(c) = shown.get(from) {
                                        st.select_pending(to, c.id.clone());
                                    }
                                }
                            }
                            None => {}
                        }
                        // Spec 104 — the Columns section, as one target.
                        crate::panels::task_wizard::anchors::mark(
                            ui,
                            crate::panels::task_wizard::AnchorId::GridSettingsColumns,
                            Rect::from_min_max(
                                egui::pos2(ui.min_rect().left(), columns_top),
                                egui::pos2(ui.min_rect().right(), ui.cursor().min.y),
                            ),
                        );

                        // A field edited in the same frame as a structural edit is dropped:
                        // the structural edit was made from the grid as it stood.
                        if changed_advanced && !structural {
                            if let Ok(json) = advanced.to_json() {
                                action.set_props.push((
                                    ctrl.id.clone(),
                                    DATAGRID_ADVANCED_PROP.to_owned(),
                                    PropValue::String(json),
                                ));
                            }
                        }

                        section_header(ui, tr.sec_csv_export);
                        egui::Grid::new(format!("dg_modal_csv_{id}"))
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                bool_row(ui, id, "ExportCSV", "Enable CSV export", ctrl, action);
                                ui.end_row();
                                bool_row(ui, id, "ShowCSVExportButton", "Show CSV button", ctrl, action);
                                ui.end_row();
                                combo_row_labeled(ui, id, "CSVExportMode", "CSV mode", ctrl, action, &["Filtered", "AllRows"]);
                                ui.end_row();
                                datagrid_text_modal_row(ui, id, "CSVDelimiter", "Delimiter", ctrl, action, ",");
                                ui.end_row();
                            });
                    });
            });
        if let Some(w) = &window {
            // Spec 104 — the window as a Task Wizard target.
            crate::panels::task_wizard::anchors::mark_window(
                ctx,
                crate::panels::task_wizard::AnchorId::GridSettingsWindow,
                &w.response,
            );
            self.datagrid_settings.resize_grip(ctx, w.response.rect);
        }
        // A Button column's icon, chosen in the catalogue (R9).
        if let Some((key, name)) = super::icon_picker::show(ctx, &mut self.datagrid_settings.icon_picker) {
            if let Some(column_id) = key.strip_prefix(DG_BUTTON_ICON_KEY) {
                let mut advanced = DataGridAdvanced::from_control(ctrl);
                if let Some(c) = advanced.columns.iter_mut().find(|c| c.id == column_id) {
                    c.button_icon = name;
                    if let Ok(json) = advanced.to_json() {
                        action
                            .set_props
                            .push((ctrl.id.clone(), DATAGRID_ADVANCED_PROP.to_owned(), PropValue::String(json)));
                    }
                }
            }
        }

        if !open {
            self.datagrid_editor = None;
            self.datagrid_settings.confirm_delete = None;
        }
    }

    fn show_binding_editor(
        &mut self,
        ui: &mut Ui,
        form: &Form,
        ctrl: &Control,
        indexed_files: &[String],
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        let Some(editor) = self.binding_editor.as_mut() else {
            return;
        };
        if !editor.target_control_id.eq_ignore_ascii_case(&ctrl.id) {
            self.binding_editor = None;
            return;
        }

        editor.indexed_files = indexed_files.to_vec();
        if editor.selected_source == Some(BindingEditorSourceKind::IndexedFile)
            && editor.selected_indexed_file.trim().is_empty()
        {
            editor.selected_indexed_file = indexed_files.first().cloned().unwrap_or_default();
        }

        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let modal_size = egui::vec2(
            (screen.width() * 0.80).clamp(720.0, 1180.0),
            (screen.height() * 0.84).max(560.0),
        );
        let mut open = true;
        let mut close_editor = false;
        let mut apply_binding = false;
        let mut remove_binding: Option<String> = None;
        use crate::panels::task_wizard::{anchors, AnchorId};
        let window = egui::Window::new(crate::ui_text::tx("Edit data binding settings"))
            .id(egui::Id::new((
                "data_binding_settings",
                &editor.target_control_id,
            )))
            .collapsible(false)
            .resizable(true)
            .default_size(modal_size)
            .max_size(modal_size)
            .min_size(egui::vec2(680.0, 500.0))
            .anchor(egui::Align2::CENTER_CENTER, egui::Vec2::ZERO)
            .open(&mut open)
            .show(&ctx, |ui| {
                ui.set_max_width((modal_size.x - 34.0).max(640.0));
                ui.add_space(6.0);
                ui.label(crate::ui_text::tx("Create binding from:"));
                ui.add_space(6.0);
                let top = ui.cursor().min.y;
                show_binding_source_selector(ui, editor, tr);
                anchors::mark(
                    ui,
                    AnchorId::BindingSource,
                    Rect::from_min_max(
                        egui::pos2(ui.min_rect().left(), top),
                        egui::pos2(ui.min_rect().right(), ui.min_rect().bottom()),
                    ),
                );
                ui.add_space(10.0);
                show_clear_selection_banner(ui, editor);
                ui.add_space(10.0);
                ui.separator();
                ui.add_space(10.0);

                let scroll_height = (modal_size.y - 190.0).max(320.0);
                let body = egui::ScrollArea::vertical()
                    .id_salt(format!("data_binding_settings_scroll_{}", ctrl.id))
                    .max_height(scroll_height)
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        show_binding_definition(ui, editor, tr);
                        ui.add_space(10.0);
                        match editor.selected_source {
                        Some(BindingEditorSourceKind::IndexedFile) => {
                            show_indexed_source_section(ui, editor);
                            ui.add_space(16.0);
                            show_source_fields_section(ui, editor);
                            show_writable_section(ui, editor, ctrl, action, tr);
                        }
                        Some(BindingEditorSourceKind::Sql) => {
                            show_sql_source_section(ui, editor, tr);
                            ui.add_space(16.0);
                            show_source_fields_section(ui, editor);
                            show_writable_section(ui, editor, ctrl, action, tr);
                        }
                        Some(BindingEditorSourceKind::CobolTable) => {
                            show_cobol_table_source_section(ui, editor);
                            ui.add_space(16.0);
                            show_source_fields_section(ui, editor);
                            ui.add_space(12.0);
                            show_cobol_table_field_actions(ui, editor);
                            show_writable_section(ui, editor, ctrl, action, tr);
                        }
                        Some(BindingEditorSourceKind::RestApi) => {
                            show_rest_source_section(ui, editor);
                        }
                        Some(BindingEditorSourceKind::PartiQl) => {
                            show_partiql_source_section(ui, editor);
                            ui.add_space(16.0);
                            show_source_fields_section(ui, editor);
                            show_writable_section(ui, editor, ctrl, action, tr);
                        }
                        Some(BindingEditorSourceKind::AgentAi) | None => {
                            source_placeholder(
                                ui,
                                crate::ui_text::tx("Select a binding source to configure settings."),
                            );
                        }
                        }
                    });
                anchors::mark(ui, AnchorId::BindingFields, body.inner_rect);
                show_dropdown_config_modal(&ctx, editor);

                if let Some(message) = &editor.validation_error {
                    ui.add_space(8.0);
                    ui.colored_label(Color32::from_rgb(255, 120, 110), message);
                }

                ui.add_space(10.0);
                ui.separator();
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if editor.selected_source != Some(BindingEditorSourceKind::RestApi)
                        && editor.selected_source != Some(BindingEditorSourceKind::CobolTable)
                    {
                        if editor.selected_source != Some(BindingEditorSourceKind::PartiQl)
                            && ui.button(crate::ui_text::tx("+ Add field")).clicked()
                        {
                            let (field_prefix, mask, data_type) =
                                if editor.selected_source == Some(BindingEditorSourceKind::Sql) {
                                    ("SQL_FIELD", "X(30)", BindingDataType::Text)
                                } else {
                                    ("FIELD", "X(10)", BindingDataType::Text)
                                };
                            editor.rows.push(BindingFieldRow::new(
                                format!("{field_prefix}_{}", editor.rows.len() + 1),
                                mask,
                                data_type,
                                format!("Field {}", editor.rows.len() + 1),
                                BindingEditControl::Textbox,
                                DropdownConfig::empty(),
                            ));
                        }
                        if ui.button(crate::ui_text::tx("Restore removed fields")).clicked() {
                            editor.rows.append(&mut editor.removed_rows);
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let apply = ui.add(
                            egui::Button::new(
                                RichText::new(crate::ui_text::tx("Apply")).color(Color32::WHITE).strong(),
                            )
                            .fill(Color32::from_rgb(45, 112, 230))
                            .stroke(egui::Stroke::new(1.0, Color32::from_rgb(80, 145, 255))),
                        );
                        anchors::mark(ui, AnchorId::BindingApply, apply.rect);
                        if apply.clicked() {
                            // A cleared selection applied to a control that
                            // HAS a saved binding removes that binding. It used
                            // to fail validation ("a source must be selected"),
                            // so a saved binding could never be removed.
                            let has_saved = form.data_bindings.iter().any(|b| {
                                b.target
                                    .primary_control_id()
                                    .eq_ignore_ascii_case(&editor.target_control_id)
                            });
                            if editor.selected_source.is_none() && has_saved {
                                remove_binding = Some(editor.target_control_id.clone());
                            } else {
                            match editor.validate() {
                                Ok(()) => apply_binding = true,
                                Err(err) => {
                                    // Recorded too: this clears on the next
                                    // edit, so the console is the only lasting
                                    // trace (operator, 2026-08-09).
                                    crate::error_log::record(&err);
                                    editor.validation_error = Some(err);
                                }
                            }
                            }
                        }
                        if ui.button(tr.btn_cancel).clicked() {
                            close_editor = true;
                        }
                    });
                });
            });
        if let Some(w) = &window {
            anchors::mark_window(&ctx, AnchorId::BindingWindow, &w.response);
        }
        if !open {
            close_editor = true;
        }
        if let Some(target) = remove_binding {
            action.remove_data_binding = Some(target);
            self.binding_editor = None;
        } else if apply_binding {
            action.create_data_binding = self
                .binding_editor
                .as_ref()
                .and_then(|editor| editor.to_binding(form));
            self.binding_editor = None;
        } else if close_editor {
            self.binding_editor = None;
        }
    }

    // ── Events section ────────────────────────────────────────────────────────

    fn show_events(ui: &mut Ui, ctrl: &Control, id: &str, action: &mut InspectorAction, tr: &Tr) {
        section_header(ui, tr.sec_events);
        if !search_hides_extras() {
            ui.label(
                RichText::new(tr.hint_click_event)
                    .small()
                    .color(crate::contrast::ink(Color32::GRAY))
                    .italics(),
            );
            ui.add_space(4.0);
        }

        for ev in ctrl.control_type.supported_events() {
            let ev_str = ev.to_string();
            let binding = ctrl.events.iter().find(|e| e.event == ev_str);
            let has_code = binding.map(|e| e.has_code()).unwrap_or(false);
            let lines = binding.map(|e| e.code_line_count()).unwrap_or(0);

            let mut clicked = false;
            let mut double_clicked = false;
            property_row(ui, &ev_str, |ui| {
                let dot_color = if has_code {
                    crate::contrast::ink(Color32::from_rgb(100, 220, 100))
                } else {
                    crate::contrast::ink(Color32::from_rgb(120, 120, 120))
                };
                ui.label(RichText::new(if has_code { "●" } else { "○" }).color(dot_color));
                let lbl = ui
                    .add(
                        egui::Label::new(
                            RichText::new(crate::ui_text::tx("Edit")).color(crate::contrast::ink(Color32::from_rgb(200, 200, 100))),
                        )
                        .sense(egui::Sense::click()),
                    )
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(tr.hint_dblclick_event);
                if has_code {
                    ui.label(
                        RichText::new(format!("({lines} {})", tr.hint_lines))
                            .small()
                            .color(crate::contrast::ink(Color32::GRAY)),
                    );
                } else {
                    ui.label(
                        RichText::new(tr.hint_click_to_add)
                            .small()
                            .color(Color32::from_rgb(100, 100, 100))
                            .italics(),
                    );
                }
                clicked = lbl.clicked();
                double_clicked = lbl.double_clicked();
            });
            if double_clicked {
                action.open_event_in_code = Some((id.to_owned(), ev_str));
            } else if clicked {
                action.open_event_editor = Some((id.to_owned(), ev_str));
            }
        }
        ui.add_space(4.0);
    }

    // ── Animation editor ─────────────────────────────────────────────────────

    fn show_animations(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        section_header(ui, tr.sec_animations);

        ui.label(
            RichText::new(
                crate::ui_text::tx("Each animation is a named effect triggered by an event or from COBOL.\n\
             COBOL: INVOKE ctrl-id 'PlayAnimation' USING BY VALUE 'fly-in'"),
            )
            .small()
            .color(Color32::GRAY)
            .italics(),
        );
        ui.add_space(2.0);

        // List existing animations
        let anim_count = ctrl.animations.len();
        let sel = *self.anim_sel.entry(id.to_owned()).or_insert(0);

        if anim_count == 0 {
            ui.label(
                RichText::new(crate::ui_text::tx("(no animations — add one below)"))
                    .small()
                    .color(Color32::GRAY),
            );
        } else {
            // Selector tabs for each animation
            ui.horizontal_wrapped(|ui| {
                for (i, anim) in ctrl.animations.iter().enumerate() {
                    let active = i == sel;
                    if ui
                        .selectable_label(active, RichText::new(&anim.name).small())
                        .clicked()
                    {
                        *self.anim_sel.entry(id.to_owned()).or_insert(0) = i;
                    }
                }
            });
            ui.add_space(2.0);

            // Edit the selected animation
            if let Some(anim) = ctrl.animations.get(sel) {
                let anim_id = format!("{id}-anim{sel}");

                section_header(ui, tr.sec_animation_edit);
                let cur_name = anim.name.clone();
                let bk = format!("{anim_id}-name");
                let wid = egui::Id::new(&bk);
                let buf = self.text_bufs.entry(bk).or_insert(cur_name.clone());
                if *buf != cur_name && !ui.memory(|m| m.has_focus(wid)) {
                    *buf = cur_name.clone();
                }
                property_row(ui, "Name", |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(buf)
                                .id(wid)
                                .desired_width(ui.available_width()),
                        )
                        .lost_focus()
                    {
                        action.set_props.push((
                            id.to_owned(),
                            format!("Anim{sel}_Name"),
                            PropValue::String(buf.clone()),
                        ));
                    }
                });

                let def_key = format!("{anim_id}-definition");
                let def_buf = self.text_bufs.entry(def_key.clone()).or_insert_with(|| anim.definition.clone());
                if let Some(text) = definition_row(ui, &def_key, def_buf, &anim.definition, tr.lbl_definition_ai, tr.tip_def_ai_animation) {
                    action.set_props.push((id.to_owned(), format!("Anim{sel}_Definition"), PropValue::String(text)));
                }

                let cur_t = anim.trigger.as_str().to_owned();
                property_row(ui, "Trigger", |ui| {
                    // Spec 104 — Trigger, Effect and Repeat: one Task Wizard target.
                    crate::panels::task_wizard::anchors::mark(ui, crate::panels::task_wizard::AnchorId::AnimFields, ui.max_rect());
                    egui::ComboBox::from_id_salt(format!("anim_trigger_{anim_id}"))
                        .selected_text(&cur_t)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for &opt in AnimTrigger::ALL {
                                if ui.selectable_label(cur_t == opt, opt).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        format!("Anim{sel}_Trigger"),
                                        PropValue::String(opt.to_owned()),
                                    ));
                                }
                            }
                        });
                });

                let cur_k = anim.kind.as_str().to_owned();
                property_row(ui, "Effect", |ui| {
                    crate::panels::task_wizard::anchors::mark(ui, crate::panels::task_wizard::AnchorId::AnimFields, ui.max_rect());
                    egui::ComboBox::from_id_salt(format!("anim_kind_{anim_id}"))
                        .selected_text(&cur_k)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for &opt in AnimKind::ALL {
                                if ui.selectable_label(cur_k == opt, opt).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        format!("Anim{sel}_Kind"),
                                        PropValue::String(opt.to_owned()),
                                    ));
                                }
                            }
                        });
                });

                let mut dur = anim.duration_ms as i64;
                property_row(ui, "Duration (ms)", |ui| {
                    if ui
                        .add(DragValue::new(&mut dur).speed(10).range(50..=30_000))
                        .changed()
                    {
                        action.set_props.push((
                            id.to_owned(),
                            format!("Anim{sel}_Duration"),
                            PropValue::Int(dur),
                        ));
                    }
                });

                let mut delay = anim.delay_ms as i64;
                property_row(ui, "Delay (ms)", |ui| {
                    if ui
                        .add(DragValue::new(&mut delay).speed(10).range(0..=10_000))
                        .changed()
                    {
                        action.set_props.push((
                            id.to_owned(),
                            format!("Anim{sel}_Delay"),
                            PropValue::Int(delay),
                        ));
                    }
                });

                let cur_e = anim.easing.as_str().to_owned();
                property_row(ui, "Easing", |ui| {
                    egui::ComboBox::from_id_salt(format!("anim_ease_{anim_id}"))
                        .selected_text(&cur_e)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for &opt in EasingKind::ALL {
                                if ui.selectable_label(cur_e == opt, opt).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        format!("Anim{sel}_Easing"),
                                        PropValue::String(opt.to_owned()),
                                    ));
                                }
                            }
                        });
                });

                let cur_r = anim.repeat.as_str().to_owned();
                property_row(ui, "Repeat", |ui| {
                    crate::panels::task_wizard::anchors::mark(ui, crate::panels::task_wizard::AnchorId::AnimFields, ui.max_rect());
                    egui::ComboBox::from_id_salt(format!("anim_rep_{anim_id}"))
                        .selected_text(&cur_r)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for &opt in AnimRepeat::ALL {
                                if ui.selectable_label(cur_r == opt, opt).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        format!("Anim{sel}_Repeat"),
                                        PropValue::String(opt.to_owned()),
                                    ));
                                }
                            }
                        });
                });

                if let AnimRepeat::Count(n) = anim.repeat {
                    let mut passes = n.max(1) as i64;
                    property_row(ui, "Passes", |ui| {
                        if ui
                            .add(DragValue::new(&mut passes).speed(0.2).range(1..=10_000))
                            .changed()
                        {
                            action.set_props.push((
                                id.to_owned(),
                                format!("Anim{sel}_RepeatCount"),
                                PropValue::Int(passes),
                            ));
                        }
                    });
                }

                if !matches!(anim.repeat, AnimRepeat::Once) {
                    let mut pause = anim.repeat_delay_ms as i64;
                    property_row(ui, "Repeat delay (ms)", |ui| {
                        if ui
                            .add(DragValue::new(&mut pause).speed(10).range(0..=60_000))
                            .changed()
                        {
                            action.set_props.push((
                                id.to_owned(),
                                format!("Anim{sel}_RepeatDelay"),
                                PropValue::Int(pause),
                            ));
                        }
                    });
                }

                if anim.kind.as_str() == "Slide" {
                    let mut sdx = anim.slide_dx as i64;
                    property_row(ui, "Slide DX", |ui| {
                        if ui.add(DragValue::new(&mut sdx).speed(4)).changed() {
                            action.set_props.push((
                                id.to_owned(),
                                format!("Anim{sel}_SlideDX"),
                                PropValue::Int(sdx),
                            ));
                        }
                    });
                    let mut sdy = anim.slide_dy as i64;
                    property_row(ui, "Slide DY", |ui| {
                        if ui.add(DragValue::new(&mut sdy).speed(4)).changed() {
                            action.set_props.push((
                                id.to_owned(),
                                format!("Anim{sel}_SlideDY"),
                                PropValue::Int(sdy),
                            ));
                        }
                    });
                }

                // Preview + Remove buttons
                ui.horizontal(|ui| {
                    let preview = ui.button(crate::ui_text::tx("▶ Preview"));
                    crate::panels::task_wizard::anchors::mark(ui, crate::panels::task_wizard::AnchorId::AnimPreview, preview.rect);
                    if preview.clicked() {
                        action.set_props.push((
                            id.to_owned(),
                            format!("_PreviewAnim{sel}"),
                            PropValue::String(anim.name.clone()),
                        ));
                    }
                    if ui.button(crate::ui_text::tx("🗑 Remove")).clicked() {
                        action.set_props.push((
                            id.to_owned(),
                            format!("_RemoveAnim{sel}"),
                            PropValue::String(anim.name.clone()),
                        ));
                    }
                });
            }
        }

        // Add new animation.
        //
        // The name field is optional now: leave it empty and the animation is
        // called `anim1`, `anim2`, … The name is what a COBOL handler triggers
        // the animation BY, so one added without a name could never be played,
        // and Add simply did nothing while the field was empty — with nothing
        // on screen saying why (operator, 2026-09-03).
        let next_default = cobolt_forms::model::next_animation_name(&ctrl.animations);
        ui.add_space(4.0);
        ui.separator();
        let add_row = ui.horizontal(|ui| {
            ui.label(crate::ui_text::tx("New animation name:"));
            ui.add(
                egui::TextEdit::singleline(&mut self.new_anim_name)
                    // The hint IS the default, so the field shows what leaving
                    // it empty will produce rather than an example of a name.
                    .hint_text(next_default.as_str())
                    .desired_width(120.0),
            );
            if ui.button(crate::ui_text::tx("➕ Add")).clicked() {
                action.set_props.push((
                    id.to_owned(),
                    "_AddAnimation".to_owned(),
                    PropValue::String(std::mem::take(&mut self.new_anim_name)),
                ));
            }
        });
        // Spec 104 — the name and ➕ Add, as one Task Wizard target.
        crate::panels::task_wizard::anchors::mark(
            ui,
            crate::panels::task_wizard::AnchorId::AnimAdd,
            add_row.response.rect,
        );

        ui.add_space(4.0);
    }

    // ── Type-specific sections ────────────────────────────────────────────────

    /// A control's type-specific properties are drawn in TWO passes so its
    /// **Basic** section can sit directly below Geometry — where the operator
    /// looks first — while the rest keeps its place further down, after the
    /// generic Appearance / Shadow / Data-binding sections.
    ///
    /// Each arm declares the pass it belongs to with a match guard, so the
    /// phase is stated where the sections are, not in a table somewhere else
    /// that would drift. Three groups:
    ///
    /// - **`Basic`** — arms whose type-specific block IS the Basic section.
    ///   Also every non-visual control (Timer, AgentObject, …): the inspector
    ///   draws geometry → type-specific → stop for those, so both passes are
    ///   adjacent and splitting them would change nothing on screen.
    /// - **`Rest`** — arms with no Basic section at all (ListBox, ComboBox,
    ///   Slider, DataGrid, ToolBar/StatusBar lead with their own section
    ///   instead). Nothing to promote, so they stay exactly where they were.
    /// - **Both** — the two arms that carry a Basic section AND siblings
    ///   after it; they appear twice, once per phase.
    fn show_type_specific(
        &mut self,
        ui: &mut Ui,
        ctrl: &Control,
        id: &str,
        indexed_files: &[String],
        action: &mut InspectorAction,
        tr: &Tr,
        phase: TypeSection,
    ) {
        match ctrl.control_type {
            // ── Maps ──────────────────────────────────────────────────────────
            // Every colour the map paints that its overlay data does not carry
            // itself. These were literals in the painting code, so a pin was
            // red on a form whose every other colour the developer had chosen
            // (operator, 2026-08-22).
            //
            // Each swatch shows the BUILT-IN until the operator picks something,
            // because the stored value starts empty — the map's own convention
            // for "whatever the painter draws when nobody has chosen", which is
            // what keeps existing maps unchanged.
            ControlType::Maps if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // Where the map OPENS. The runtime and the canvas have read
                // these since the control shipped — `CenterLat`/`CenterLng`
                // place the basemap and `Zoom` scales it — but the pane offered
                // no way to set them, so the only route to a starting location
                // was COBOL at run time or dragging the map by hand every time
                // the designer opened (operator, 2026-08-23). Decimal degrees,
                // the form every mapping tool takes: 40.7128 / -74.0060.
                {
                    let lat = ctrl
                        .get_prop("CenterLat")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "CenterLat",
                        &lat,
                        tr.lbl_map_center_lat,
                        "-90 … 90",
                        action,
                    );
                    let lng = ctrl
                        .get_prop("CenterLng")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "CenterLng",
                        &lng,
                        tr.lbl_map_center_lng,
                        "-180 … 180",
                        action,
                    );
                }
                int_prop_row(
                    ui,
                    id,
                    "Zoom",
                    tr.lbl_map_zoom,
                    ctrl,
                    action,
                    (cobolt_forms::map_tiles::MIN_ZOOM as i64)
                        ..=(cobolt_forms::map_tiles::MAX_ZOOM as i64),
                    None,
                    2,
                );
                // Its colours in their own section, as a MenuBar's are: sorted
                // A–Z in one section with the start rows, "Start latitude" fell
                // between "Route color" and "Tile loading" (spec 104, 2026-10-17).
                section_header(ui, tr.sec_colors);
                color_prop_row_default(
                    ui,
                    id,
                    "MarkerColor",
                    tr.lbl_map_marker_color,
                    ctrl,
                    action,
                    "#C82828",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "MarkerBorderColor",
                    tr.lbl_map_marker_border,
                    ctrl,
                    action,
                    "#FFFFFF",
                );
                // Route and region colours are DEFAULTS: a route drawn by
                // `AddRoute` with its own colour keeps it, and these are what a
                // line naming none falls back to.
                color_prop_row_default(
                    ui,
                    id,
                    "RouteColor",
                    tr.lbl_map_route_color,
                    ctrl,
                    action,
                    "#1E6EDC",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "RouteCasingColor",
                    tr.lbl_map_route_casing,
                    ctrl,
                    action,
                    "#FFFFFFB4",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "RegionFillColor",
                    tr.lbl_map_region_fill,
                    ctrl,
                    action,
                    "#3C78C846",
                );
                // The one whose absence means "no border at all", so its swatch
                // stands for nothing until a colour is chosen.
                color_prop_row_default(
                    ui,
                    id,
                    "RegionBorderColor",
                    tr.lbl_map_region_border,
                    ctrl,
                    action,
                    "#00000000",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "TileBackgroundColor",
                    tr.lbl_map_tile_backdrop,
                    ctrl,
                    action,
                    "#C8C8C8",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "TileLoadingColor",
                    tr.lbl_map_tile_loading,
                    ctrl,
                    action,
                    "#D2D2D2",
                );
                // Spec 104 — the rows the *Set up a map* task points at.
                {
                    use crate::panels::task_wizard::{anchors, AnchorId};
                    if let Some(r) = rows_rect(&["CenterLat", "CenterLng"]) {
                        anchors::mark(ui, AnchorId::MapCenter, r);
                    }
                    if let Some(r) = rows_rect(&["Zoom"]) {
                        anchors::mark(ui, AnchorId::MapZoom, r);
                    }
                    if let Some(r) = rows_rect(&[
                        "MarkerColor",
                        "MarkerBorderColor",
                        "RouteColor",
                        "RouteCasingColor",
                        "RegionFillColor",
                        "RegionBorderColor",
                        "TileBackgroundColor",
                        "TileLoadingColor",
                    ]) {
                        anchors::mark(ui, AnchorId::MapColors, r);
                    }
                }
            }

            // ── Button ────────────────────────────────────────────────────────
            ControlType::Button if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                bool_row_inline(ui, id, "IsDefault", "Default button", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "TextAlignment",
                    ctrl,
                    action,
                    &[
                        "MiddleCenter",
                        "TopLeft",
                        "TopCenter",
                        "TopRight",
                        "MiddleLeft",
                        "MiddleRight",
                        "BottomLeft",
                        "BottomCenter",
                        "BottomRight",
                    ],
                );
                // Icon
                image_browse_row(ui, id, "IconPath", ctrl, action, &mut self.text_bufs);
                combo_row_inline(
                    ui,
                    id,
                    "IconAlignment",
                    ctrl,
                    action,
                    &["Left", "Right", "Top", "Bottom"],
                );
                int_prop_row(
                    ui,
                    id,
                    "IconPadding",
                    "Icon padding",
                    ctrl,
                    action,
                    0..=64,
                    Some("px"),
                    10,
                );
                combo_row_inline(
                    ui,
                    id,
                    "IconSize",
                    ctrl,
                    action,
                    &["16", "32", "48", "64", "80", "96", "128"],
                );
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── Label ─────────────────────────────────────────────────────────
            ControlType::Label if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                combo_row_inline_labeled(
                    ui,
                    id,
                    "TextAlignment",
                    "Horizontal alignment",
                    ctrl,
                    action,
                    &["Left", "Center", "Right", "Justified"],
                    "Left",
                );
                combo_row_inline_labeled(
                    ui,
                    id,
                    "VerticalAlignment",
                    "Vertical alignment",
                    ctrl,
                    action,
                    &["Top", "Middle", "Bottom"],
                    "Middle",
                );
                bool_row_inline(ui, id, "WordWrap", "WordWrap", ctrl, action);
                bool_row_inline(ui, id, "AutoSize", "AutoSize", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "BorderStyle",
                    ctrl,
                    action,
                    &["None", "Single", "Fixed3D", "Glow"],
                );
                glow_color_rows(ui, id, ctrl, action);
                ui.add_space(4.0);
            }

            // ── Authentication (WASM-009) ────────────────────────────────────
            ControlType::Authentication if phase == TypeSection::Basic => {
                use cobolt_forms::authentication as auth;
                section_header(ui, tr.sec_authentication);
                combo_row_inline(ui, id, "Mode", ctrl, action, auth::MODES);
                for key in auth::SCREEN_FLAGS {
                    bool_row_inline(ui, id, key, key, ctrl, action);
                }
                let cur = ctrl.get_prop("RecaptchaSiteKey").map(|v| v.as_str().to_owned()).unwrap_or_default();
                text_row_hint(ui, &mut self.hints, id, "RecaptchaSiteKey", &cur, "RecaptchaSiteKey:", "", action);
                combo_row_inline(ui, id, "RecaptchaConsent", ctrl, action, auth::CONSENTS);
                // R1 — every word the end user reads; an empty field shows its default (in the IDE's
                // language) as the hint, and the application shows it in its own language.
                section_header(ui, tr.sec_authentication_texts);
                let lang = crate::i18n::current_language(ui.ctx()).code();
                for key in auth::TEXT_PROPS {
                    let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
                    let hint = cobolt_forms::auth_texts::default_text(key, lang);
                    text_row_hint(ui, &mut self.hints, id, key, &cur, &format!("{key}:"), hint, action);
                }
                ui.add_space(4.0);
            }

            // ── Canvas2D / Canvas3D (WASM-018) ───────────────────────────────
            ControlType::Canvas2D | ControlType::Canvas3D if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_canvas);
                let text_of = |k: &str| ctrl.get_prop(k).map(|v| v.as_str().to_owned()).unwrap_or_default();
                text_row_hint(ui, &mut self.hints, id, "PixelRatio", &text_of("PixelRatio"), "PixelRatio:", "1", action);
                combo_row_inline(ui, id, "Smoothing", ctrl, action, cobolt_forms::graphics_controls::SMOOTHING);
                int_row_inline(ui, id, "TargetFps", "TargetFps", ctrl, action, 0..=240);
                bool_row_inline(ui, id, "FixedStep", "FixedStep", ctrl, action);
                bool_row_inline(ui, id, "AutoPresent", "AutoPresent", ctrl, action);
                if ctrl.control_type == ControlType::Canvas3D {
                    combo_row_inline(ui, id, "Msaa", ctrl, action, &["1", "4"]);
                    color_prop_row_default(ui, id, "ClearColor", "ClearColor", ctrl, action, "#000000FF");
                }
                ui.add_space(4.0);
            }

            // ── Hyperlink (WASM-006) ─────────────────────────────────────────
            ControlType::Hyperlink if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_link);
                let cur = ctrl.get_prop("Url").map(|v| v.as_str().to_owned()).unwrap_or_default();
                text_row_hint(ui, &mut self.hints, id, "Url", &cur, "Url:", "", action);
                // R7, R14, Q6: what the address becomes, or why it is refused. The stored text is never
                // rewritten here (a refused value loaded from a .cfrm stays as written, D5).
                match hyperlink_url_note(&cur, tr) {
                    UrlNote::Refused(why) => {
                        ui.label(RichText::new(why).small().color(Color32::from_rgb(0xE0, 0x5A, 0x5A)));
                    }
                    UrlNote::Opens(parsed) => {
                        ui.label(RichText::new(parsed).small().weak());
                    }
                    UrlNote::Empty => {}
                }
                combo_row_inline(ui, id, "Target", ctrl, action, cobolt_forms::hyperlink::TARGETS);
                // `AccessibleLabel` is every control's row now, under Advanced (WASM-004 T34).
                for key in ["WindowFeatures", "Rel", "Download", "HrefLang", "MimeType"] {
                    let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
                    text_row_hint(ui, &mut self.hints, id, key, &cur, &format!("{key}:"), "", action);
                }
                combo_row_inline(ui, id, "ReferrerPolicy", ctrl, action, cobolt_forms::hyperlink::REFERRER_POLICIES);
                combo_row_inline(ui, id, "LinkUnderline", ctrl, action, cobolt_forms::hyperlink::UNDERLINES);
                let (link, hover, active, visited) = cobolt_forms::hyperlink::link_colors(true);
                for (key, builtin) in [("LinkColor", link), ("HoverColor", hover), ("ActiveColor", active), ("VisitedColor", visited)] {
                    color_prop_row_default(ui, id, key, key, ctrl, action, builtin);
                }
                section_header(ui, tr.sec_basic);
                combo_row_inline_labeled(
                    ui,
                    id,
                    "TextAlignment",
                    "Horizontal alignment",
                    ctrl,
                    action,
                    &["Left", "Center", "Right", "Justified"],
                    "Left",
                );
                combo_row_inline_labeled(
                    ui,
                    id,
                    "VerticalAlignment",
                    "Vertical alignment",
                    ctrl,
                    action,
                    &["Top", "Middle", "Bottom"],
                    "Middle",
                );
                bool_row_inline(ui, id, "WordWrap", "WordWrap", ctrl, action);
                bool_row_inline(ui, id, "AutoSize", "AutoSize", ctrl, action);
                ui.add_space(4.0);
            }

            // ── TextBox ───────────────────────────────────────────────────────
            ControlType::TextBox if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                {
                    let cur = ctrl
                        .get_prop("HintText")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "HintText",
                        &cur,
                        "Hint text:",
                        "(placeholder)",
                        action,
                    );
                }
                combo_row_inline_labeled(
                    ui,
                    id,
                    "TextAlignment",
                    "Horizontal alignment",
                    ctrl,
                    action,
                    &["Left", "Center", "Right", "Justified"],
                    "Left",
                );
                combo_row_inline_labeled(
                    ui,
                    id,
                    "VerticalAlignment",
                    "Vertical alignment",
                    ctrl,
                    action,
                    &["Top", "Middle", "Bottom"],
                    "Middle",
                );
                int_prop_row(
                    ui,
                    id,
                    "InnerPadding",
                    "Inner padding",
                    ctrl,
                    action,
                    0..=128,
                    Some("px"),
                    3,
                );
                int_prop_row(
                    ui,
                    id,
                    "MaximumLength",
                    "MaxLength",
                    ctrl,
                    action,
                    0..=32767,
                    None,
                    0,
                );
                {
                    // The COBOL PICTURE the box's contents obey. Left empty it
                    // is derived from MaxLength, so the hint shows the picture
                    // actually in force rather than a bare "(none)".
                    let cur = ctrl
                        .get_prop("Picture")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let derived = ctrl.effective_picture().unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "Picture",
                        &cur,
                        tr.prop_picture,
                        &derived,
                        action,
                    );
                }
                // Spec 110: the TextBox's caption. Font and colour follow the box
                // until a value is written; the row says which, and offers the way back.
                if !search_active() {
                    draw_section_header(ui, crate::ui_text::tx("Caption"));
                }
                text_prop_row(ui, id, "CaptionText", "Caption text", ctrl, action, &mut self.text_bufs);
                combo_prop_row(
                    ui, id, "CaptionPosition", "Caption position", ctrl, action,
                    &["Top", "Bottom", "Left", "Right"], "Top",
                );
                let beside = matches!(
                    ctrl.get_prop("CaptionPosition").map(|v| v.as_str().to_ascii_lowercase()).as_deref(),
                    Some("left" | "right")
                );
                ui.add_enabled_ui(!beside, |ui| {
                    combo_prop_row(
                        ui, id, "CaptionAlign", "Caption align", ctrl, action,
                        &["Left", "Center", "Right"], "Left",
                    );
                });
                ui.add_enabled_ui(beside, |ui| {
                    combo_prop_row(
                        ui, id, "CaptionVAlign", "Caption vertical align", ctrl, action,
                        &["Top", "Middle", "Bottom"], "Middle",
                    );
                });
                int_prop_row(ui, id, "CaptionGap", "Caption gap", ctrl, action, 0..=512, Some("px"), 4);
                for (key, label, kind) in [
                    ("CaptionFontName", "Caption font", CaptionAttr::Text),
                    ("CaptionFontSize", "Caption font size", CaptionAttr::Size),
                    ("CaptionFontBold", "Caption bold", CaptionAttr::Flag),
                    ("CaptionFontItalic", "Caption italic", CaptionAttr::Flag),
                    ("CaptionFontUnderline", "Caption underline", CaptionAttr::Flag),
                    ("CaptionForeColor", "Caption colour", CaptionAttr::Color),
                ] {
                    caption_attr_row(ui, id, key, label, kind, ctrl, action, &mut self.text_bufs);
                }
                color_prop_row_default(ui, id, "CaptionBackColor", "Caption background", ctrl, action, "#00000000");
                let any_set = cobolt_forms::caption::INHERITABLE.iter().any(|k| ctrl.get_prop(k).is_some());
                if !search_active() {
                    use cobolt_forms::caption::CaptionWarning as W;
                    for (_, w) in &self.caption_warn {
                        let text = match w {
                            W::OutsideForm => crate::ui_text::tx("The caption reaches outside the form.").to_owned(),
                            W::Overlaps(other) => crate::ui_text::txf("The caption lies over {}.", &[other]),
                            W::RepeatedMnemonic(c) => crate::ui_text::txf("The mnemonic {} is used twice on this form.", &[c]),
                        };
                        ui.label(RichText::new(text).small().color(Color32::from_rgb(230, 160, 40)));
                    }
                }
                ui.add_enabled_ui(any_set && !search_active(), |ui| {
                    if !search_active()
                        && ui.button(crate::ui_text::tx("Restore caption font and colour")).clicked()
                    {
                        for k in cobolt_forms::caption::INHERITABLE {
                            if ctrl.get_prop(k).is_some() {
                                action.set_props.push((
                                    id.to_owned(),
                                    (*k).to_owned(),
                                    PropValue::String(cobolt_forms::caption::INHERIT.to_owned()),
                                ));
                            }
                        }
                    }
                });
                bool_row_inline(ui, id, "Multiline", "Multiline", ctrl, action);
                bool_row_inline(ui, id, "WordWrap", "WordWrap", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "ScrollBars",
                    ctrl,
                    action,
                    &["None", "Horizontal", "Vertical", "Both"],
                );
                bool_row_inline(ui, id, "ReadOnly", "ReadOnly", ctrl, action);
                bool_row_inline(ui, id, "AutoEnter", "AutoEnter", ctrl, action);
                {
                    let buf_key = format!("{id}-PasswordChar");
                    let wid = egui::Id::new(&buf_key);
                    let cur = ctrl
                        .get_prop("PasswordCharacter")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "PwdChar", Some("PasswordCharacter"), |ui| {
                        if ui
                            .add(egui::TextEdit::singleline(buf).id(wid).desired_width(30.0))
                            .lost_focus()
                        {
                            buf.truncate(1);
                            action.set_props.push((
                                id.to_owned(),
                                "PasswordCharacter".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── CheckBox / RadioButton ────────────────────────────────────────
            ControlType::CheckBox | ControlType::RadioButton if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // A RadioButton's state property has been `Selected`, not
                // `Checked`, since 2026-08-31 — this row hard-coded "Checked"
                // for both controls, so ticking it on a RadioButton wrote a
                // property `toggle_state_of` never reads (it checks `Selected`
                // FIRST and only falls back to `Checked` when `Selected` is
                // entirely absent, which it never is — every RadioButton
                // seeds it). The inspector said checked; every host rendered
                // it unchecked (operator, 2026-09-03).
                let state_key = cobolt_forms::model::selection_property(&ctrl.control_type);
                let state_label = if ctrl.control_type == ControlType::RadioButton {
                    "Selected (default)"
                } else {
                    "Checked (default)"
                };
                bool_row_inline(ui, id, state_key, state_label, ctrl, action);
                if matches!(ctrl.control_type, ControlType::RadioButton) {
                    let cur = ctrl
                        .get_prop("GroupName")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "GroupName",
                        &cur,
                        "Group:",
                        "group-name",
                        action,
                    );
                }
                // The BOX's own surface — the tick box, or the radio's circle.
                // Separate from the Appearance pair above, which is the FRAME's:
                // `BackgroundColor` paints the card behind caption and box, and
                // `BorderStyle` rims the whole control. Both start unset, so the
                // swatch opens on the colour the theme is painting right now
                // (resolved through the painter's own rule, so the pane and the
                // canvas cannot disagree).
                ui.add_space(4.0);
                section_header(ui, "Check box");
                // The tick (or dot) and where it sits, then the box that holds it: every
                // `Check…` row together, one after the other.
                combo_row_inline(
                    ui,
                    id,
                    "CheckAlignment",
                    ctrl,
                    action,
                    &["Left", "Center", "Right"],
                );
                int_prop_row(ui, id, "CheckSpacing", tr.lbl_check_spacing, ctrl, action, 0..=64, Some("px"), 6);
                // A CheckBox's tick has a size; a radio's circle is filled whole.
                if matches!(ctrl.control_type, ControlType::CheckBox) {
                    int_prop_row(
                        ui,
                        id,
                        "CheckSize",
                        "Check size",
                        ctrl,
                        action,
                        10..=100,
                        Some("%"),
                        70,
                    );
                }
                color_row(ui, id, "CheckColor", ctrl, action);
                let eff_box = cobolt_forms::paint::checkbox_box_fill(
                    ui.ctx(),
                    ctrl,
                    Color32::from_rgb(240, 240, 240),
                );
                color_row_effective(ui, id, "CheckBoxColor", "Box colour", ctrl, action, eff_box);
                combo_row_inline_labeled(
                    ui,
                    id,
                    "CheckBoxBorderStyle",
                    "Box border",
                    ctrl,
                    action,
                    &["None", "Single", "Fixed3D", "Raised", "Sunken"],
                    "None",
                );
                color_row_labeled(ui, id, "CheckBoxBorderColor", "Box border colour", ctrl, action);
                int_row_inline(
                    ui,
                    id,
                    "CheckBoxBorderWidth",
                    "Box border width",
                    ctrl,
                    action,
                    0..=10,
                );
                ui.add_space(4.0);
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── PictureBox ────────────────────────────────────────────────────
            ControlType::PictureBox if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                image_browse_row(ui, id, "ImagePath", ctrl, action, &mut self.text_bufs);
                combo_row_inline(
                    ui,
                    id,
                    "SizeMode",
                    ctrl,
                    action,
                    &["Normal", "Stretch", "Zoom", "CenterImage", "AutoSize"],
                );
                combo_row_inline(
                    ui,
                    id,
                    "ImageAlignment",
                    ctrl,
                    action,
                    &[
                        "TopLeft",
                        "TopCenter",
                        "TopRight",
                        "MiddleLeft",
                        "MiddleCenter",
                        "MiddleRight",
                        "BottomLeft",
                        "BottomCenter",
                        "BottomRight",
                    ],
                );
                {
                    // Frame toggle — when off, only the image is shown (transparent
                    // PNG areas reveal whatever is behind the control).
                    let mut show = ctrl
                        .get_prop("ShowFrame")
                        .map(|v| v.as_bool())
                        .unwrap_or(true);
                    if search_shows(ui, "Show frame", Some("ShowFrame"))
                        && ui
                            .checkbox(&mut show, crate::ui_text::tx("Show frame (uncheck = image only)"))
                            .changed()
                    {
                        action.set_props.push((
                            id.to_owned(),
                            "ShowFrame".into(),
                            PropValue::Bool(show),
                        ));
                    }
                }
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── Animator ──────────────────────────────────────────────────────
            ControlType::Animator if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                image_browse_row(ui, id, "Source", ctrl, action, &mut self.text_bufs);
                combo_row_inline(
                    ui,
                    id,
                    "SizeMode",
                    ctrl,
                    action,
                    &["Fit", "Fill", "Stretch", "Center"],
                );
                bool_row_inline(ui, id, "AutoPlay", "Auto-play", ctrl, action);
                bool_row_inline(ui, id, "Loop", "Loop", ctrl, action);
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── ListBox ───────────────────────────────────────────────────────
            // No Basic section — these lead with a section of their own, so
            // there is nothing to promote and they stay where they were.
            ControlType::ListBox if phase == TypeSection::Rest => {
                section_header(ui, "ListBox");
                items_multiline(ui, id, ctrl, action, &mut self.text_bufs);
                items_file_row(ui, id, ctrl, action, &mut self.text_bufs, tr);
                bool_row_inline(ui, id, "MultiSelect", "Multi-select", ctrl, action);
                bool_row_inline(ui, id, "ShowCheckBoxes", "Tick boxes", ctrl, action);
                bool_row_inline(ui, id, "Sorted", "Sorted", ctrl, action);
                // The two highlights, opening on the colours the list is
                // drawing rather than on a stored value it may not have: both
                // properties start empty, meaning "the theme's". Resolved
                // through the painter's own rule so the swatch here and the
                // painted row cannot disagree.
                let (eff_active, eff_selected) =
                    cobolt_forms::paint::list_selection_fills(ctrl, ui.visuals().selection.bg_fill);
                color_row_effective(
                    ui,
                    id,
                    "ActiveItemColor",
                    "Active row",
                    ctrl,
                    action,
                    eff_active,
                );
                // The ink on the active row. Its effective value is what the
                // painter would derive when nothing is chosen, so the swatch
                // shows the floor rather than an empty box the developer has to
                // guess at.
                color_row_effective(
                    ui,
                    id,
                    "ActiveItemTextColor",
                    "Active row text",
                    ctrl,
                    action,
                    cobolt_forms::paint::caret_color(
                        eff_active,
                        cobolt_forms::paint::parse_hex(
                            &ctrl
                                .get_prop("ForegroundColor")
                                .map(|v| v.as_str().to_owned())
                                .unwrap_or_default(),
                        )
                        .unwrap_or(egui::Color32::WHITE),
                    ),
                );
                color_row_effective(
                    ui,
                    id,
                    "SelectedItemsColor",
                    "Selected rows",
                    ctrl,
                    action,
                    eff_selected,
                );
                // The three things a list reports, and which is which. Runtime
                // values, like DroppedFiles — shown so the developer knows what
                // to read, not to be typed in.
                ui.add_space(2.0);
                if !search_hides_extras() {
                    ui.label(
                        egui::RichText::new(
                            crate::ui_text::tx("At runtime: Value / SelectedIndex is the ACTIVE row; \
                             SelectedItems is the Ctrl-click (Cmd on a Mac) selection, \
                             drawn dimmed; CheckedItems is the ticked set. All three are \
                             newline-separated where they hold more than one."),
                        )
                        .small()
                        .weak(),
                    );
                }
                ui.add_space(2.0);
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── ComboBox ─────────────────────────────────────────────────────
            ControlType::ComboBox if phase == TypeSection::Rest => {
                section_header(ui, "ComboBox");
                items_multiline(ui, id, ctrl, action, &mut self.text_bufs);
                items_file_row(ui, id, ctrl, action, &mut self.text_bufs, tr);
                bool_row_inline(ui, id, "Sorted", "Sorted", ctrl, action);
                bool_row_inline(ui, id, "Editable", "Editable", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "DropDownStyle",
                    ctrl,
                    action,
                    &["DropDown", "DropDownList", "Simple"],
                );
                int_prop_row(
                    ui,
                    id,
                    "DropDownHeight",
                    "DropDownHeight",
                    ctrl,
                    action,
                    50..=600,
                    None,
                    200,
                );
                // The open dropdown's two highlights, opening on the colours it
                // is drawing rather than on a stored value it may not have —
                // both properties start empty, meaning the popup's own.
                let (eff_selected, eff_hover) = cobolt_forms::paint::combo_popup_fills(ctrl);
                color_row_effective(
                    ui,
                    id,
                    "ActiveItemColor",
                    "Selected item",
                    ctrl,
                    action,
                    eff_selected,
                );
                color_row_effective(
                    ui,
                    id,
                    "HoverItemColor",
                    "Hovered item",
                    ctrl,
                    action,
                    eff_hover,
                );
                // The frame, same as the ListBox above and every other bordered
                // control. A ComboBox has carried `BorderStyle` all along —
                // `Control::new` seeds it `"Single"` and `draw_control_body`
                // paints it — but this arm never drew the rows, so the one
                // control that always has a rim was the one control whose rim
                // could not be turned off or recoloured. The design said one
                // thing and the combo drew another.
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── Slider ───────────────────────────────────────────────────────
            ControlType::Slider if phase == TypeSection::Rest => {
                section_header(ui, "Slider");
                int_prop_row(
                    ui,
                    id,
                    "Minimum",
                    "Min",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Maximum",
                    "Max",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    100,
                );
                int_prop_row(
                    ui,
                    id,
                    "Value",
                    "Value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(ui, id, "Step", "Step", ctrl, action, 1..=9999, None, 10);
                int_prop_row(
                    ui,
                    id,
                    "LargeChange",
                    "Large change",
                    ctrl,
                    action,
                    1..=9999,
                    None,
                    20,
                );
                combo_row_inline(
                    ui,
                    id,
                    "Orientation",
                    ctrl,
                    action,
                    &["Horizontal", "Vertical"],
                );
                int_prop_row(
                    ui,
                    id,
                    "TickFrequency",
                    "Tick frequency",
                    ctrl,
                    action,
                    1..=9999,
                    None,
                    10,
                );
                combo_row_inline(
                    ui,
                    id,
                    "TickStyle",
                    ctrl,
                    action,
                    &["Bottom", "Top", "Both", "None"],
                );
                bool_row_inline(ui, id, "ShowValue", "Show value label", ctrl, action);
                bool_row_inline(ui, id, "ShowRange", "Show minimum and maximum", ctrl, action);
                // The three parts of a rail, each with its own colour. They
                // outrank the Appearance section's Back colour (the rail) and
                // Fore colour (the knob), which still work for anyone who set
                // them. Left at their defaults, the active theme paints.
                ui.add_space(4.0);
                color_row_labeled(ui, id, "FillColor", "Fill (travelled)", ctrl, action);
                color_row_labeled(ui, id, "TrackColor", "Track (remaining)", ctrl, action);
                color_row_labeled(ui, id, "ThumbColor", "Thumb", ctrl, action);
                ui.add_space(4.0);
            }

            // ── Knob (spec 039) ─────────────────────────────────────────────
            // The dial is drawn by the shared painter at the control's own
            // size, so there is no Size preset; Accent is a colour picker.
            ControlType::Knob if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                int_prop_row(
                    ui,
                    id,
                    "Minimum",
                    "Min",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Maximum",
                    "Max",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    100,
                );
                int_prop_row(
                    ui,
                    id,
                    "Value",
                    "Value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(ui, id, "Step", "Step", ctrl, action, 1..=9999, None, 1);
                int_prop_row(
                    ui,
                    id,
                    "DefaultValue",
                    "Default (reset) value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                accent_row(ui, id, ctrl, action, "Accent");
                // Accent paints the arc and the indicator; these three are the
                // dial itself, which used to be the theme's alone.
                color_row_labeled(ui, id, "FaceColor", "Dial face", ctrl, action);
                color_row_labeled(ui, id, "RimColor", "Rim and inner ring", ctrl, action);
                color_row_labeled(ui, id, "TrackColor", "Track (remaining)", ctrl, action);
                bool_row_inline(ui, id, "Bipolar", "Bipolar (fill from centre)", ctrl, action);
                combo_row_inline(ui, id, "IndicatorStyle", ctrl, action, &["Line", "Thumb"]);
                bool_row_inline(ui, id, "ShowValue", "Show value label", ctrl, action);
                {
                    let cur = ctrl
                        .get_prop("Label")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "Label",
                        &cur,
                        "Label:",
                        "",
                        action,
                    );
                }
                ui.add_space(4.0);
            }

            // ── Gauge (spec 039) ────────────────────────────────────────────
            // Read-only (R10) — no interaction properties. GaugeStyle picks
            // the underlying egui-elegance widget (RadialGauge/LinearGauge/
            // ProgressRing); style-specific rows only make sense for their
            // own style, but are shown regardless (harmless when unused —
            // same convention as Slider's Orientation-specific rows above).
            ControlType::Gauge if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                combo_row_inline(
                    ui,
                    id,
                    "GaugeStyle",
                    ctrl,
                    action,
                    &["Radial", "Linear", "Donut"],
                );
                int_prop_row(
                    ui,
                    id,
                    "Minimum",
                    "Min",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Maximum",
                    "Max",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    100,
                );
                int_prop_row(
                    ui,
                    id,
                    "Value",
                    "Value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                // What each zone is PAINTED in. These were literals in the
                // painter until 1.61.154 — a green, an amber and a red nobody
                // could change — on a control whose every other colour is a
                // property. Each swatch shows the built-in until the operator
                // picks something, so an unset colour still tells the truth.
                color_prop_row_default(
                    ui,
                    id,
                    "NormalColor",
                    tr.lbl_gauge_normal_color,
                    ctrl,
                    action,
                    "#2E7D32",
                );
                {
                    let cur = ctrl
                        .get_prop("WarningThreshold")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "WarningThreshold",
                        &cur,
                        "Warning at (0..1):",
                        "e.g. 0.6 — blank disables zones",
                        action,
                    );
                }
                color_prop_row_default(
                    ui,
                    id,
                    "WarningColor",
                    tr.lbl_gauge_warning_color,
                    ctrl,
                    action,
                    "#F57C00",
                );
                {
                    let cur = ctrl
                        .get_prop("CriticalThreshold")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "CriticalThreshold",
                        &cur,
                        "Critical at (0..1):",
                        "e.g. 0.85 — blank disables zones",
                        action,
                    );
                }
                color_prop_row_default(
                    ui,
                    id,
                    "CriticalColor",
                    tr.lbl_gauge_critical_color,
                    ctrl,
                    action,
                    "#C62828",
                );
                {
                    let cur = ctrl
                        .get_prop("Unit")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(ui, &mut self.hints, id, "Unit", &cur, "Unit:", "", action);
                }
                {
                    let cur = ctrl
                        .get_prop("Text")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "Text",
                        &cur,
                        "Text override:",
                        "blank = the widget's own readout",
                        action,
                    );
                }
                ui.add_space(4.0);
                // The needle is not Radial-only: the Donut draws it too, over
                // its full-circle sweep — so the row sits above the per-style
                // groups.
                bool_row_inline(ui, id, "ShowNeedle", "Show needle", ctrl, action);
                // The needle's only owner. Blank = the control's own
                // `ForegroundColor`, else the theme accent.
                color_row(ui, id, "NeedleColor", ctrl, action);

                ui.add_space(4.0);
                if !search_active() {
                    ui.label(egui::RichText::new(crate::ui_text::tx("Radial style")).small().weak());
                }
                bool_row_inline(ui, id, "ShowScale", "Show scale", ctrl, action);
                // Where the value + Unit sit: inside the dial, or under the
                // needle's pivot. Radial only — a Donut reads out in its hole
                // and a Linear under its bar.
                combo_row_inline(ui, id, "ReadoutPosition", ctrl, action, &["Up", "Down"]);
                ui.add_space(4.0);
                if !search_active() {
                    ui.label(egui::RichText::new(crate::ui_text::tx("Linear style")).small().weak());
                }
                int_prop_row(ui, id, "BarHeight", "Bar height", ctrl, action, 6..=200, None, 14);
                bool_row_inline(ui, id, "ShowThumb", "Show thumb", ctrl, action);
                ui.add_space(4.0);
                if !search_active() {
                    ui.label(egui::RichText::new(crate::ui_text::tx("Donut style")).small().weak());
                }
                int_prop_row(
                    ui,
                    id,
                    "StrokeWidth",
                    "Stroke width",
                    ctrl,
                    action,
                    1..=200,
                    None,
                    8,
                );
                ui.add_space(4.0);
                // `Color` is deliberately NOT offered here (operator ruling,
                // 2026-09-03: "Hide Color, always use NeedleColor for the
                // needle"). It duplicated `ForegroundColor` for the meter and
                // competed with `NeedleColor` for the needle — one control,
                // three properties, two of them arguing.
                //
                // The meter is `ForegroundColor`, the track is
                // `BackgroundColor` and the needle is `NeedleColor`: the same
                // three properties every other control uses. A `Color` already
                // stored in a form is left alone and still paints that gauge's
                // meter — the value is the developer's and is never deleted —
                // it is simply no longer offered, and no longer reaches the
                // needle.
            }

            // ── Switch (spec 039) ───────────────────────────────────────────

            ControlType::Switch if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                bool_row_inline(ui, id, "Checked", "Checked", ctrl, action);
                // ANY colour, from the picker that carries the shared colour
                // memory — not the six names this row offered before, which
                // were a palette word from one theme ("Accent") and six of the
                // sixteen million colours the switch can actually paint.
                accent_row(ui, id, ctrl, action, tr.lbl_switch_checked_color);
                // 1.63.35 gave the Switch a BorderStyle "when a developer turns
                // one on", and nothing ever offered the row to turn it on with:
                // this arm showed Checked and the accent colour and stopped
                // (operator, 2026-09-03: "Switch has no border properties
                // (color, style, thickness etc)"). The property existed on the
                // control the whole time, which is how a seeded value could
                // paint a rim that could not be seen or removed from here.
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── FileDropZone (spec 039) ─────────────────────────────────────
            ControlType::FileDropZone if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                {
                    let cur = ctrl
                        .get_prop("Hint")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "Hint",
                        &cur,
                        "Hint:",
                        "e.g. CSV or XLSX, up to 10 MB",
                        action,
                    );
                }
                // What the zone takes, and where it puts it. Blank/0 keeps the
                // zone wide open: any file, any size, left where it lies.
                {
                    let cur = ctrl
                        .get_prop("AllowedExtensions")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "AllowedExtensions",
                        &cur,
                        "Extensions:",
                        "csv, xlsx  (blank = any)",
                        action,
                    );
                }
                int_prop_row(
                    ui,
                    id,
                    "MaximumFileSizeKB",
                    "Maximum size",
                    ctrl,
                    action,
                    0..=1_048_576,
                    Some("KB"),
                    0,
                );
                {
                    let cur = ctrl
                        .get_prop("DestinationFolder")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    folder_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "DestinationFolder",
                        &cur,
                        "Destination:",
                        "folder to copy accepted files into",
                        action,
                    );
                }
                ui.add_space(4.0);
                // Confirm-before-copy, and the list that makes it worth having.
                bool_row_inline(ui, id, "StageOnly", "Confirm before copying", ctrl, action);
                {
                    let cur = ctrl
                        .get_prop("FileListControl")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "FileListControl",
                        &cur,
                        "File list:",
                        "id of the ListBox that reviews the intake",
                        action,
                    );
                }
                ui.add_space(4.0);
                if !search_hides_extras() {
                    ui.label(
                        egui::RichText::new(
                            crate::ui_text::tx("DroppedFiles, RejectedFiles, StagedFiles and CommitSummary are \
                             populated at runtime by a drop or the native file picker — not \
                             design-time properties. A blank Extensions accepts any file; 0 KB \
                             is no size limit; a blank Destination leaves files where they are."),
                        )
                        .small()
                        .weak(),
                    );
                }
                if !search_hides_extras() {
                    ui.label(
                        egui::RichText::new(
                            crate::ui_text::tx("With \"Confirm before copying\" on, a drop copies nothing: the \
                             files are listed with a tick box each, and your COBOL calls \
                             CommitFiles() when the operator is happy. Unticked files are \
                             skipped. The list is an ordinary ListBox — the one created with \
                             this zone, or any other you name here."),
                        )
                        .small()
                        .weak(),
                    );
                }
                ui.add_space(4.0);
            }

            // ── ProgressBar ───────────────────────────────────────────────────
            ControlType::ProgressBar if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                int_prop_row(
                    ui,
                    id,
                    "Minimum",
                    "Min",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Maximum",
                    "Max",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    100,
                );
                int_prop_row(
                    ui,
                    id,
                    "Value",
                    "Value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                combo_row_inline(
                    ui,
                    id,
                    "Orientation",
                    ctrl,
                    action,
                    &["Horizontal", "Vertical"],
                );
                combo_row_inline(ui, id, "Style", ctrl, action, &["Continuous", "Blocks"]);
                // Only Blocks has blocks to size. 0 = automatic, sized from the
                // bar's own thickness.
                if ctrl
                    .get_prop("Style")
                    .is_some_and(|v| v.as_str().eq_ignore_ascii_case("Blocks"))
                {
                    int_prop_row(
                        ui,
                        id,
                        "BlockSize",
                        tr.lbl_block_size,
                        ctrl,
                        action,
                        0..=200,
                        None,
                        0,
                    );
                }
                bool_row_inline(ui, id, "ShowValue", "Show value text", ctrl, action);
                color_row(ui, id, "BarColor", ctrl, action);
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);
            }

            // ── DataGrid ─────────────────────────────────────────────────────
            ControlType::DataGrid if phase == TypeSection::Rest => {
                section_header(ui, tr.dg_section);
                let advanced = DataGridAdvanced::from_control(ctrl);
                if search_shows(ui, "Edit DataGrid settings", Some("Columns")) {
                ui.label(
                    RichText::new(crate::ui_text::txf(
                        "{} columns, {} frozen column(s), {} frozen row(s)",
                        &[&advanced.columns.len(), &advanced.frozen_columns, &advanced.frozen_rows],
                    ))
                    .small()
                    .color(Color32::GRAY),
                );
                let settings = ui.button(crate::ui_text::tx("Edit DataGrid settings..."));
                crate::panels::task_wizard::anchors::mark(
                    ui,
                    crate::panels::task_wizard::AnchorId::GridSettingsButton,
                    settings.rect,
                );
                if settings.clicked() {
                    self.datagrid_editor = Some(id.to_owned());
                }
                }
                ui.add_space(4.0);
            }

            // ── TabControl ────────────────────────────────────────────────────
            ControlType::TabControl if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                {
                    let cur = ctrl
                        .get_prop("Tabs")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let buf_key = format!("{id}-Tabs");
                    let wid = egui::Id::new(&buf_key);
                    let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "Tabs (one per line)", Some("Tabs"), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                .desired_rows(3)
                                .desired_width(ui.available_width()),
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "Tabs".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                combo_row_inline(
                    ui,
                    id,
                    "TabPosition",
                    ctrl,
                    action,
                    &["Top", "Bottom", "Left", "Right"],
                );
                int_row_inline(ui, id, "TabPadding", "Tab padding", ctrl, action, 0..=64);
                color_prop_row_fallback(
                    ui,
                    id,
                    "ActiveTabColor",
                    "Active tab color",
                    ctrl,
                    action,
                    "#2C6FD2FF",
                );
                // An empty colour is derived by the painter; the swatch shows
                // what it derives, so it tells the truth about an unset one.
                let painted = cobolt_forms::paint::tabcontrol_tab_colors(ui.ctx(), ctrl);
                let hex = |c: Color32| color32_to_hex(c);
                for (key, label, derived) in [
                    ("ActiveTabForegroundColor", "Active tab text color", painted.active_ink),
                    ("InactiveTabColor", "Inactive tab color", painted.inactive_fill),
                    ("InactiveTabForegroundColor", "Inactive tab text color", painted.inactive_ink),
                ] {
                    color_prop_row_default(ui, id, key, label, ctrl, action, &hex(derived));
                }
                // Container behaviour (spec 012).
                bool_row_inline(ui, id, "HScroll", "H-Scroll", ctrl, action);
                bool_row_inline(ui, id, "VScroll", "V-Scroll", ctrl, action);
                ui.add_space(4.0);
            }

            // ── Panel / GroupBox ──────────────────────────────────────────────
            ControlType::Panel | ControlType::GroupBox if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // A Splitter's pane is a Panel in every other way, and this is
                // the one thing only it has: what happens to the controls
                // inside it when the division line moves. Set per pane, so the
                // two halves of one splitter can behave differently.
                if ctrl.is_splitter_pane() {
                    combo_row_inline_labeled(
                        ui,
                        id,
                        cobolt_forms::splitter::PANE_RESIZE_PROP,
                        tr.lbl_pane_resize,
                        ctrl,
                        action,
                        &cobolt_forms::splitter::PaneResize::ALL,
                        cobolt_forms::splitter::PaneResize::ALL[0],
                    );
                    ui.add_space(4.0);
                }
                // Auto-scroll overflowing children vs clip them (spec 012).
                bool_row_inline(ui, id, "HScroll", "H-Scroll", ctrl, action);
                bool_row_inline(ui, id, "VScroll", "V-Scroll", ctrl, action);
                // Container visual properties (shared by GroupBox and Panel).
                // Caption props only for GroupBox.
                if matches!(ctrl.control_type, ControlType::GroupBox) {
                    bool_row_inline(ui, id, "HideCaption", "Hide caption", ctrl, action);
                    bool_row_inline(ui, id, "CaptionEnabled", "Caption enabled", ctrl, action);
                    combo_row_inline_labeled(
                        ui, id, "CaptionAlignment", tr.lbl_caption_alignment, ctrl, action,
                        &["Auto", "Left", "Center", "Right"], "Auto",
                    );
                    combo_row_inline_labeled(
                        ui, id, "CaptionSize", tr.lbl_caption_size, ctrl, action,
                        &["Text", "Full", "Inner"], "Text",
                    );
                    combo_row_inline_labeled(
                        ui, id, "CaptionShape", tr.lbl_caption_shape, ctrl, action,
                        &["Rectangle", "Pill", "AngledLeft", "AngledRight"], "Rectangle",
                    );
                    // Caption box: None keeps the classic legend on the border;
                    // Flat / Gradient draw the caption in a shaped box.
                    combo_row_inline_labeled(
                        ui, id, "CaptionBackgroundStyle", tr.lbl_caption_background, ctrl, action,
                        &["None", "Flat", "Gradient"], "None",
                    );
                    match ctrl
                        .get_prop("CaptionBackgroundStyle")
                        .map(|v| v.as_str().to_ascii_lowercase())
                        .as_deref()
                    {
                        Some("flat") => {
                            color_row_labeled(ui, id, "CaptionBackColor", tr.lbl_caption_back_color, ctrl, action);
                        }
                        Some("gradient") => {
                            color_row_labeled(ui, id, "CaptionGradientStart", tr.lbl_caption_gradient_start, ctrl, action);
                            color_row_labeled(ui, id, "CaptionGradientEnd", tr.lbl_caption_gradient_end, ctrl, action);
                            combo_row_inline_labeled(
                                ui, id, "CaptionGradientDirection", tr.lbl_caption_gradient_dir, ctrl, action,
                                &["South", "North", "East", "West", "SouthEast", "SouthWest", "NorthEast", "NorthWest", "Radial"],
                                "South",
                            );
                        }
                        _ => {}
                    }
                    int_row_inline(ui, id, "CaptionPadding", tr.lbl_caption_padding, ctrl, action, 0..=64);
                    layout_text_row(ui, &mut self.text_bufs, id, "CaptionPaddingHorizontal", tr.lbl_caption_padding_h, ctrl, action, Some(tr.caption_padding_follow));
                    layout_text_row(ui, &mut self.text_bufs, id, "CaptionPaddingVertical", tr.lbl_caption_padding_v, ctrl, action, Some(tr.caption_padding_follow));
                }
                bool_row_inline(ui, id, "HideBackground", "Hide background", ctrl, action);
                // Spec 090 — a card that can take the room of its siblings.
                bool_row_inline(ui, id, "Expandable", "Expandable (icon)", ctrl, action);
                bool_row_inline(ui, id, "Expanded", "Expanded", ctrl, action);
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                ui.add_space(4.0);

                // GroupBox repeating-group properties (spec 015).
                if matches!(ctrl.control_type, ControlType::GroupBox) {
                    let is_rep = ctrl
                        .get_prop("IsRepeatingGroup")
                        .map(|v| v.as_bool())
                        .unwrap_or(false);
                    bool_row_inline(
                        ui,
                        id,
                        "IsRepeatingGroup",
                        "Repeating group (array)",
                        ctrl,
                        action,
                    );
                    if is_rep {
                        section_header(ui, tr.sec_repeating_group);
                        let an = ctrl
                            .get_prop("ArrayName")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        text_row_hint(
                            ui,
                            &mut self.hints,
                            id,
                            "ArrayName",
                            &an,
                            "Array name:",
                            id,
                            action,
                        );
                        int_row_inline(
                            ui,
                            id,
                            "ItemCount",
                            "Item count",
                            ctrl,
                            action,
                            0..=100_000,
                        );
                        let ds = ctrl
                            .get_prop("DataSource")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        text_row_hint(
                            ui,
                            &mut self.hints,
                            id,
                            "DataSource",
                            &ds,
                            "Data source:",
                            "(optional)",
                            action,
                        );
                        combo_row_inline(
                            ui,
                            id,
                            "LayoutDirection",
                            ctrl,
                            action,
                            &["Vertical", "Horizontal", "Grid"],
                        );
                        int_row_inline(
                            ui,
                            id,
                            "ItemSpacing",
                            "Item spacing",
                            ctrl,
                            action,
                            0..=400,
                        );
                        int_row_inline(
                            ui,
                            id,
                            "ItemsPerRow",
                            "Items per row",
                            ctrl,
                            action,
                            1..=100,
                        );
                        // How each card appears as its row binds.
                        combo_row_inline(
                            ui,
                            id,
                            "PlacementEffect",
                            ctrl,
                            action,
                            &["None", "Deal", "FadeIn", "ZoomIn", "ZoomOut"],
                        );
                        int_row_inline(
                            ui,
                            id,
                            "CardAppearDuration",
                            "Effect duration (ms)",
                            ctrl,
                            action,
                            0..=5000,
                        );
                        bool_row_inline(ui, id, "CloneEvents", "Clone events", ctrl, action);
                        int_row_inline(
                            ui,
                            id,
                            "PreviewItemCount",
                            "Preview items",
                            ctrl,
                            action,
                            1..=50,
                        );
                    }
                    ui.add_space(4.0);
                }
            }

            // ── Line ─────────────────────────────────────────────────────────
            ControlType::Line if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                combo_row_inline(
                    ui,
                    id,
                    "LineDirection",
                    ctrl,
                    action,
                    &["Horizontal", "Vertical", "Diagonal"],
                );
                let angle_fallback = match ctrl
                    .get_prop("LineDirection")
                    .map(|v| v.as_str().to_owned())
                    .as_deref()
                {
                    Some("Vertical") => 90,
                    Some("Diagonal") => 45,
                    _ => 0,
                };
                int_prop_row(
                    ui,
                    id,
                    "LineAngle",
                    "Angle°",
                    ctrl,
                    action,
                    0..=359,
                    None,
                    angle_fallback,
                );
                // How it is drawn: colour and thickness, the dashes, the ends.
                color_row(ui, id, "LineColor", ctrl, action);
                int_prop_row(
                    ui,
                    id,
                    "LineThickness",
                    "Thickness",
                    ctrl,
                    action,
                    1..=32,
                    None,
                    1,
                );
                combo_row_inline(
                    ui,
                    id,
                    "DashStyle",
                    ctrl,
                    action,
                    &["Solid", "Dash", "Dot", "DashDot"],
                );
                bool_row_inline(ui, id, "RoundedEnds", "Rounded ends", ctrl, action);
                ui.add_space(4.0);
            }

            // ── DateTimePicker ────────────────────────────────────────────────
            ControlType::DateTimePicker if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                {
                    let cur = ctrl
                        .get_prop("Value")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "Value",
                        &cur,
                        "Value:",
                        "YYYY-MM-DD",
                        action,
                    );
                }
                combo_row_inline(
                    ui,
                    id,
                    "Format",
                    ctrl,
                    action,
                    &["Short", "Long", "Time", "Custom"],
                );
                {
                    let cur = ctrl
                        .get_prop("CustomFormat")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "CustomFormat",
                        &cur,
                        "Custom fmt:",
                        "dd/MM/yyyy HH:mm",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("MinimumDate")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "MinimumDate",
                        &cur,
                        "Min date:",
                        "YYYY-MM-DD",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("MaximumDate")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "MaximumDate",
                        &cur,
                        "Max date:",
                        "YYYY-MM-DD",
                        action,
                    );
                }
                bool_row_inline(ui, id, "ShowUpDown", "Show up/down", ctrl, action);
                color_row(ui, id, "BorderColor", ctrl, action);
                ui.add_space(4.0);
            }

            // ── NumericUpDown ─────────────────────────────────────────────────
            ControlType::NumericUpDown if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                int_prop_row(
                    ui,
                    id,
                    "Value",
                    "Value",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Minimum",
                    "Min",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "Maximum",
                    "Max",
                    ctrl,
                    action,
                    i64::MIN..=i64::MAX,
                    None,
                    100,
                );
                int_prop_row(ui, id, "Step", "Step", ctrl, action, 1..=1000, None, 1);
                int_prop_row(
                    ui,
                    id,
                    "DecimalPlaces",
                    "Decimals",
                    ctrl,
                    action,
                    0..=10,
                    None,
                    0,
                );
                bool_row_inline(ui, id, "ThousandsSeparator", "Thousands sep", ctrl, action);
                bool_row_inline(ui, id, "ReadOnly", "ReadOnly", ctrl, action);
                color_row(ui, id, "BorderColor", ctrl, action);
                ui.add_space(4.0);
            }

            // ── TreeView ──────────────────────────────────────────────────────
            ControlType::TreeView if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                {
                    let cur = ctrl
                        .get_prop("Items")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let buf_key = format!("{id}-Items");
                    let wid = egui::Id::new(&buf_key);
                    let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "Nodes (indent = child)", Some("Items"), |ui| {
                        // Capped at twelve lines, and it SCROLLS past that.
                        // `desired_rows` is a floor, not a ceiling, so a real
                        // tree — the operator's had 60-odd nodes — grew the
                        // field until it owned the whole pane and every other
                        // property was pushed off the bottom (operator,
                        // 2026-08-22).
                        //
                        // The height is twelve rows of the font actually in
                        // use, NOT a share of the space available: sizing a
                        // child from available space is the feedback loop that
                        // makes an egui pane inflate a little more every frame.
                        let row_h = ui.text_style_height(&egui::TextStyle::Body);
                        let resp = egui::ScrollArea::vertical()
                            .id_salt(("nodes-box", id))
                            .max_height(row_h * 12.0)
                            .auto_shrink([false, true])
                            .show(ui, |ui| {
                                ui.add(
                                    egui::TextEdit::multiline(buf)
                                        .id(wid)
                                        .desired_rows(5)
                                        .desired_width(ui.available_width()),
                                )
                            })
                            .inner;
                        crate::panels::task_wizard::anchors::mark(
                            ui,
                            crate::panels::task_wizard::AnchorId::TreeItems,
                            resp.rect,
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "Items".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                bool_row_inline(ui, id, "AllowEdit", "Allow rename", ctrl, action);
                bool_row_inline(ui, id, "AllowDrag", "Allow drag", ctrl, action);
                bool_row_inline(ui, id, "Sorted", "Sorted", ctrl, action);
                // The lines the tree draws between its nodes.
                bool_row_inline(ui, id, "ShowLines", "Show lines", ctrl, action);
                bool_row_inline(ui, id, "ShowRootLines", "Root lines", ctrl, action);
                color_row(ui, id, "LineColor", ctrl, action);
                // The row under the pointer, then the selected row and its ink.
                bool_row_inline(ui, id, "HotTracking", "Hot tracking", ctrl, action);
                color_prop_row_default(
                    ui,
                    id,
                    "HotTrackColor",
                    "Hot-track row",
                    ctrl,
                    action,
                    "#FFFFFF12",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "SelectionColor",
                    "Selected row",
                    ctrl,
                    action,
                    "#466EC846",
                );
                bool_row_inline(
                    ui,
                    id,
                    "HighContrastText",
                    "High-contrast text",
                    ctrl,
                    action,
                );
                // ── Icons ──────────────────────────────────────────────────
                // From the platform's own catalogue, the same one the menu and
                // toolbar editors draw from. A node names its own after a TAB
                // in its Items line; these are what the rest fall back to.
                ui.add_space(4.0);
                bool_row_inline(ui, id, "ShowIcons", "Show icons", ctrl, action);
                for (key, label, built_in) in [
                    ("ParentIcon", "Folder icon (shut)", "folder"),
                    ("ParentIconOpen", "Folder icon (open)", "folder-open"),
                    ("LeafIcon", "Leaf icon", "doc-text"),
                ] {
                    let cur = ctrl
                        .get_prop(key)
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    // Preview, …, ✕ and the name ALL in the one labelled cell —
                    // the shape a Button's image row already has. They used to
                    // be split across two lines, which put three unlabelled
                    // controls between one property's label and the next.
                    let buf_key = format!("{id}-{key}");
                    let wid = egui::Id::new(&buf_key);
                    let mut want = super::icon_picker::IconRowAction::None;
                    let mut typed: Option<String> = None;
                    {
                        let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                        if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                            *buf = cur.clone();
                        }
                        property_row_keyed(ui, label, Some(key), |ui| {
                            let (a, committed) =
                                super::icon_picker::name_row(ui, buf, wid, built_in);
                            want = a;
                            if committed {
                                typed = Some(buf.clone());
                            }
                        });
                    }
                    if let Some(name) = typed {
                        action
                            .set_props
                            .push((id.to_owned(), key.into(), PropValue::String(name)));
                    }
                    match want {
                        super::icon_picker::IconRowAction::Pick => self.icon_picker.open(key),
                        // Clearing writes EMPTY, not the built-in name: empty
                        // means "the platform's own", so a tree whose default
                        // changes follows it, and a cleared row does not freeze
                        // today's answer into the .cfrm.
                        super::icon_picker::IconRowAction::Clear => {
                            self.text_bufs.insert(format!("{id}-{key}"), String::new());
                            action.set_props.push((
                                id.to_owned(),
                                key.into(),
                                PropValue::String(String::new()),
                            ));
                        }
                        super::icon_picker::IconRowAction::None => {}
                    }
                }
                if let Some((key, name)) =
                    super::icon_picker::show(ui.ctx(), &mut self.icon_picker)
                {
                    // The field shows the pick immediately. Writing only the
                    // property would leave the row's own buffer holding the old
                    // name until focus moved, so the picker would look as though
                    // it had chosen nothing.
                    self.text_bufs
                        .insert(format!("{id}-{key}"), name.clone());
                    action
                        .set_props
                        .push((id.to_owned(), key, PropValue::String(name)));
                }
                int_prop_row(ui, id, "IconSize", "Icon size", ctrl, action, 6..=64, None, 14);
                color_prop_row_default(
                    ui,
                    id,
                    "IconColor",
                    "Icon color",
                    ctrl,
                    action,
                    "#DCE2FA",
                );
                // ── Metrics ────────────────────────────────────────────────
                ui.add_space(4.0);
                int_prop_row(ui, id, "RowHeight", "Row height", ctrl, action, 8..=200, None, 18);
                int_prop_row(
                    ui,
                    id,
                    "NodeSpacing",
                    "Gap between nodes",
                    ctrl,
                    action,
                    0..=100,
                    None,
                    0,
                );
                int_prop_row(
                    ui,
                    id,
                    "IndentWidth",
                    "Indent per level",
                    ctrl,
                    action,
                    0..=200,
                    None,
                    16,
                );
                color_row(ui, id, "BorderColor", ctrl, action);
                // ── Check box ──────────────────────────────────────────────
                // The SAME five rows a CheckBox shows, reading the same keys.
                // The tick box used to be three numbers nailed into the painter
                // — a black-alpha well, a 1px rim and a tick at 28 % — and the
                // pane offered only its SIZE.
                //
                // "Checkbox size" is the box; "Tick size" is how much of that
                // box the tick fills, the split a CheckBox already makes.
                ui.add_space(4.0);
                section_header(ui, "Check box");
                bool_row_inline(ui, id, "CheckBoxes", "Checkboxes", ctrl, action);
                int_prop_row(
                    ui,
                    id,
                    "CheckBoxSize",
                    "Checkbox size",
                    ctrl,
                    action,
                    6..=64,
                    None,
                    12,
                );
                color_prop_row_default(
                    ui,
                    id,
                    "CheckBoxColor",
                    "Box colour",
                    ctrl,
                    action,
                    "#00000028",
                );
                combo_row_inline_labeled(
                    ui,
                    id,
                    "CheckBoxBorderStyle",
                    "Box border",
                    ctrl,
                    action,
                    &["None", "Single", "Fixed3D", "Raised", "Sunken"],
                    "Single",
                );
                color_prop_row_default(
                    ui,
                    id,
                    "CheckBoxBorderColor",
                    "Box border colour",
                    ctrl,
                    action,
                    "#DCE2FA",
                );
                int_row_inline(
                    ui,
                    id,
                    "CheckBoxBorderWidth",
                    "Box border width",
                    ctrl,
                    action,
                    0..=10,
                );
                color_prop_row_default(
                    ui,
                    id,
                    "CheckColor",
                    "Tick colour",
                    ctrl,
                    action,
                    "#DCE2FA",
                );
                int_prop_row(ui, id, "CheckSize", "Tick size %", ctrl, action, 10..=100, None, 70);
                ui.add_space(4.0);
            }

            // ── Splitter ──────────────────────────────────────────────────────
            ControlType::Splitter if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // Horizontal = the panes sit SIDE BY SIDE (pane 1 left), so the
                // division line runs vertically. That is how a developer reads
                // "a horizontal splitter", and it is the operator's definition.
                combo_row_inline(
                    ui,
                    id,
                    "Orientation",
                    ctrl,
                    action,
                    &["Horizontal", "Vertical"],
                );
                // A PERCENTAGE, not a pixel offset: it survives the splitter
                // being resized, and 0/100 are legal (one pane closed).
                int_prop_row(
                    ui,
                    id,
                    "SplitPosition",
                    "Split position %",
                    ctrl,
                    action,
                    0..=100,
                    None,
                    cobolt_forms::splitter::DEFAULT_SPLIT_PERCENT as i64,
                );
                color_row(ui, id, "LineColor", ctrl, action);
                int_prop_row(
                    ui,
                    id,
                    "LineSize",
                    "Line size",
                    ctrl,
                    action,
                    1..=40,
                    None,
                    cobolt_forms::splitter::DEFAULT_LINE_SIZE as i64,
                );
                combo_row_inline(
                    ui,
                    id,
                    "GripStyle",
                    ctrl,
                    action,
                    &cobolt_forms::splitter::GripStyle::ALL,
                );
                int_prop_row(
                    ui,
                    id,
                    "GripSize",
                    "Grip size",
                    ctrl,
                    action,
                    0..=400,
                    None,
                    cobolt_forms::splitter::DEFAULT_GRIP_SIZE as i64,
                );
                color_row(ui, id, "GripColor", ctrl, action);
                color_row(ui, id, "BorderColor", ctrl, action);
                ui.add_space(4.0);
            }

            // ── Timer ─────────────────────────────────────────────────────────
            // Non-visual: the inspector stops after type-specific, so both
            // passes are adjacent and Basic is the natural home.
            // ── Viewer (spec 058) ─────────────────────────────────────────────
            //
            // R22: every function is settable from COBOL, and every one of
            // them is settable HERE too — a property a developer can only
            // reach from code is half a control. The `View2*` group is shown
            // only when `SplitMode != None`, because until then there is no
            // second view for it to mean anything about.
            ControlType::Viewer if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_viewer_document);
                self.document_picker_row(ui, ctrl, id, "Source", "Source", tr, action);
                insight_source_rows(ui, ctrl, id, "Source", tr, action);
                combo_row_inline(
                    ui, id, "Format", ctrl, action,
                    &["", "Text", "Markdown", "Image", "Pdf", "HtmlSubset", "Insight"],
                );

                section_header(ui, tr.sec_viewer_view);
                combo_row_inline(
                    ui, id, "Layout", ctrl, action,
                    &["Raw", "Web", "Print", "Page", "Streamed"],
                );
                int_prop_row(ui, id, "FontSize", "FontSize", ctrl, action, 4..=72, None, 14);
                int_prop_row(ui, id, "View1Zoom", "Zoom (%)", ctrl, action, 25..=1600, None, 100);
                combo_row_inline(ui, id, "View1ViewMode", ctrl, action, &["Full", "Cards"]);
                int_prop_row(
                    ui, id, "View1CardSize", "CardSize (%)", ctrl, action, 0..=100, None, 55,
                );
                bool_row_inline(ui, id, "View1ShowFilmstrip", "Show filmstrip", ctrl, action);
                bool_row_inline(ui, id, "Fullscreen", "Fullscreen", ctrl, action);
                ui.add_space(4.0);
            }

            ControlType::Viewer if phase == TypeSection::Rest => {
                section_header(ui, tr.sec_viewer_split);
                combo_row_inline(
                    ui, id, "SplitMode", ctrl, action, &["None", "LeftRight", "TopBottom"],
                );
                let split = ctrl
                    .get_prop("SplitMode")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                let split_on = !split.trim().is_empty() && !split.trim().eq_ignore_ascii_case("None");
                if split_on {
                    int_prop_row(
                        ui, id, "SplitPercent", "Divider (%)", ctrl, action, 0..=100, None, 50,
                    );
                    ui.label(egui::RichText::new(tr.viewer_second_view_hint).small().weak());
                    self.document_picker_row(
                        ui, ctrl, id, "View2Source", "View2 Source", tr, action,
                    );
                    insight_source_rows(ui, ctrl, id, "View2Source", tr, action);
                    int_prop_row(
                        ui, id, "View2Zoom", "View2 Zoom (%)", ctrl, action, 25..=1600, None, 100,
                    );
                    combo_row_inline(ui, id, "View2ViewMode", ctrl, action, &["Full", "Cards"]);
                    int_prop_row(
                        ui, id, "View2CardSize", "View2 CardSize (%)", ctrl, action, 0..=100, None, 55,
                    );
                    bool_row_inline(
                        ui, id, "View2ShowFilmstrip", "View2 filmstrip", ctrl, action,
                    );
                }
                ui.add_space(4.0);

                // Spec 117 §11.2: how each view shows an insight, for a view whose source is one.
                for view in [1usize, 2] {
                    let source = ctrl
                        .get_prop(&format!("View{view}Source"))
                        .map(|v| v.as_str().to_owned())
                        .filter(|s| !s.trim().is_empty())
                        .or_else(|| (view == 1).then(|| ctrl.get_prop("Source").map(|v| v.as_str().to_owned())).flatten())
                        .unwrap_or_default();
                    if !cobolt_forms::viewer_insight::is_insight_source(&source) || (view == 2 && !split_on) {
                        continue;
                    }
                    section_header(ui, tr.sec_viewer_insight);
                    if view == 2 {
                        ui.label(egui::RichText::new(tr.viewer_second_view_hint).small().weak());
                    }
                    let key = |name: &str| format!("View{view}{name}");
                    combo_row_inline(ui, id, &key("InsightFormFactor"), ctrl, action, &cobolt_forms::viewer_insight::FORM_FACTORS);
                    combo_row_inline(ui, id, &key("InsightMode"), ctrl, action, &cobolt_forms::viewer_insight::MODES);
                    text_prop_row(ui, id, &key("InsightFilters"), &key("InsightFilters"), ctrl, action, &mut self.text_bufs);
                    text_prop_row(ui, id, &key("InsightAllowExport"), &key("InsightAllowExport"), ctrl, action, &mut self.text_bufs);
                    bool_row_inline(ui, id, &key("InsightAllowShare"), &key("InsightAllowShare"), ctrl, action);
                    bool_row_inline(ui, id, &key("InsightAskBar"), &key("InsightAskBar"), ctrl, action);
                    bool_row_inline(ui, id, &key("InsightAllowNotes"), &key("InsightAllowNotes"), ctrl, action);
                    identity_row(ui, id, view, ctrl, action, &self.cognito_controls);
                    text_prop_row(ui, id, &key("InsightBackendConfig"), &key("InsightBackendConfig"), ctrl, action, &mut self.text_bufs);
                    ui.add_space(4.0);
                }

                section_header(ui, tr.sec_viewer_find);
                bool_row_inline(ui, id, "View1FindOpen", "Find bar open", ctrl, action);
                text_prop_row(
                    ui, id, "View1SearchText", "SearchText", ctrl, action, &mut self.text_bufs,
                );
                bool_row_inline(
                    ui, id, "View1SearchCaseSensitive", "Match case", ctrl, action,
                );
                bool_row_inline(
                    ui, id, "View1SearchHighlightEnabled", "Highlight matches", ctrl, action,
                );
                ui.add_space(4.0);

                section_header(ui, tr.sec_viewer_conversation);
                bool_row_inline(ui, id, "RenderAsHtml", "RenderAsHtml", ctrl, action);
                // The user's bubble — colour, text colour, bold — then the agent's.
                for (key, label, builtin) in [
                    ("UserBubbleColor", "User bubble", cobolt_forms::viewer::USER_BUBBLE_COLOR),
                    ("UserBubbleTextColor", "User bubble text", cobolt_forms::viewer::BUBBLE_TEXT_COLOR),
                ] {
                    color_prop_row_default(ui, id, key, label, ctrl, action, builtin);
                }
                bool_row_inline(ui, id, "UserBubbleBold", "User bubble bold", ctrl, action);
                for (key, label, builtin) in [
                    ("AgentBubbleColor", "Agent bubble", cobolt_forms::viewer::AGENT_BUBBLE_COLOR),
                    ("AgentBubbleTextColor", "Agent bubble text", cobolt_forms::viewer::BUBBLE_TEXT_COLOR),
                ] {
                    color_prop_row_default(ui, id, key, label, ctrl, action, builtin);
                }
                ui.add_space(6.0);
            }

            // ── Snackbar (spec 055) ───────────────────────────────────────────
            // The dropped control is the TEMPLATE (D1/D2): everything here is
            // what the next `Show()` will mint from. The colour rows start empty
            // on purpose — empty means "the Category decides" (R23), so changing
            // Category moves the whole look, and setting one colour overrides
            // that one alone.
            ControlType::Snackbar if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_snackbar_message);
                {
                    let cur = ctrl
                        .get_prop("Text")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let buf_key = format!("{id}-SnackText");
                    let wid = egui::Id::new(&buf_key);
                    let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row(ui, "Text", |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                .desired_rows(2)
                                .desired_width(ui.available_width()),
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "Text".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                combo_row_inline(
                    ui,
                    id,
                    "Category",
                    ctrl,
                    action,
                    &["Info", "Question", "Warning", "Error", "Critical"],
                );
                bool_row_inline(ui, id, "ShowCategoryIcon", "Show category icon", ctrl, action);
                combo_row_inline(ui, id, "Size", ctrl, action, &["Small", "Medium", "Large"]);
                // -1 = "from the Category" (§7); 0 = never expires (R6). Both
                // are inside the range on purpose — the sentinel has to be
                // reachable, or a developer can never get the default back.
                int_prop_row(
                    ui,
                    id,
                    "Timeout",
                    "Timeout (ms, -1 = category, 0 = never)",
                    ctrl,
                    action,
                    -1..=600_000,
                    None,
                    -1,
                );
                bool_row_inline(
                    ui,
                    id,
                    "PauseTimeoutOnHover",
                    "Pause timeout on hover",
                    ctrl,
                    action,
                );
                ui.add_space(4.0);
            }

            ControlType::Snackbar if phase == TypeSection::Rest => {
                section_header(ui, tr.sec_snackbar_stack);
                combo_row_inline(
                    ui,
                    id,
                    "StackAnchor",
                    ctrl,
                    action,
                    &[
                        "TopLeft", "TopCenter", "TopRight",
                        "CenterLeft", "Center", "CenterRight",
                        "BottomLeft", "BottomCenter", "BottomRight",
                    ],
                );
                int_prop_row(ui, id, "Margin", "Margin", ctrl, action, 0..=200, None, 16);
                int_prop_row(
                    ui, id, "StackSpacing", "StackSpacing", ctrl, action, 0..=100, None, 8,
                );
                combo_row_inline(
                    ui, id, "StackOrder", ctrl, action,
                    &["Auto", "NewestFirst", "NewestLast"],
                );
                int_prop_row(
                    ui, id, "MaximumVisible", "MaximumVisible", ctrl, action, 1..=20, None, 5,
                );
                combo_row_inline(
                    ui, id, "OverflowBehavior", ctrl, action,
                    &["Queue", "DiscardOldest", "DiscardNewest"],
                );
                ui.add_space(6.0);

                // The `Buttons` collection — a line per button, the catalogue's
                // established shape for a collection (§6). The FIELD names in
                // the hint stay English in every UI language: they are values
                // COBOL compares against, not labels.
                section_header(ui, tr.sec_items);
                {
                    let cur = ctrl
                        .get_prop("Buttons")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let buf_key = format!("{id}-SnackButtons");
                    let wid = egui::Id::new(&buf_key);
                    let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur.clone();
                    }
                    let label = tr.snackbar_buttons_label;
                    property_row_keyed(ui, label, Some("Buttons"), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                .desired_rows(3)
                                .desired_width(ui.available_width()),
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "Buttons".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                    // Spec Q5 — a designer-time WARNING naming what will not be
                    // shown, decided while the choice is still the developer's.
                    // The same discipline as the 1.62.133 ContentPane warning:
                    // tell them, do not fail a build over a layout preference,
                    // and never truncate in silence.
                    let (_, diag) = cobolt_forms::snackbar::parse_buttons(&cur);
                    if let Some(cobolt_forms::snackbar::ButtonsDiagnostic::TooMany {
                        declared,
                        dropped,
                    }) = diag
                    {
                        ui.colored_label(
                            egui::Color32::from_rgb(0xE0, 0xA0, 0x30),
                            format!(
                                "⚠ {}  ({declared} → {}: {})",
                                tr.warn_snackbar_too_many_buttons,
                                cobolt_forms::snackbar::MAX_BUTTONS,
                                dropped.join(", ")
                            ),
                        );
                    }
                }
                ui.add_space(6.0);

                section_header(ui, tr.sec_appearance);
                // These three are seeded EMPTY, and empty is not "no colour" —
                // it means "the Category decides" (055 R23). `color_row_labeled`
                // cannot express that: for an unset value it shows its own
                // fallback, the literal #F0F0F0, so a Critical template's
                // Background row read #F0F0F0 while the notification painted
                // Critical's #5A0F0F. Worse, the row writes on any change, so
                // opening the picker to see the colour STAMPED the invented one
                // — permanently overriding the category with a value the pane
                // had made up, and leaving no way to take it off again.
                // Reported as a Critical snackbar that was not red, its
                // Background sitting at exactly #F0F0F0 (operator, 2026-09-07).
                //
                // `color_row_effective` shows what the notification will
                // actually paint, labels an unset colour "default", and carries
                // the ↺ that puts an override back.
                let eff_bg = hex_to_color32(&cobolt_forms::snackbar::effective_background(ctrl));
                let eff_fg = hex_to_color32(&cobolt_forms::snackbar::effective_foreground(ctrl));
                color_row_effective(ui, id, "BackgroundColor", "BackgroundColor", ctrl, action, eff_bg);
                color_row_effective(ui, id, "ForegroundColor", "ForegroundColor", ctrl, action, eff_fg);
                int_prop_row(ui, id, "FontSize", "FontSize", ctrl, action, 6..=72, None, 14);
                bool_row_inline(ui, id, "Bold", "Bold", ctrl, action);
                bool_row_inline(ui, id, "TextWrap", "TextWrap", ctrl, action);
                // The icon falls back to the INK, not the background: `paint.rs`
                // uses the effective foreground when this is empty.
                color_row_effective(
                    ui,
                    id,
                    "CategoryIconColor",
                    "CategoryIconColor",
                    ctrl,
                    action,
                    eff_fg,
                );
                int_prop_row(
                    ui, id, "CategoryIconSize", "CategoryIconSize (0 = auto)", ctrl, action,
                    0..=128, None, 0,
                );
                int_prop_row(
                    ui, id, "CornerRadius", "CornerRadius", ctrl, action, 0..=64, None, 12,
                );
                combo_row_inline(
                    ui, id, "BorderStyle", ctrl, action,
                    &["None", "Solid", "Dash", "Dot", "DashDot"],
                );
                int_prop_row(ui, id, "BorderWidth", "BorderWidth", ctrl, action, 0..=16, None, 1);
                color_row_labeled(ui, id, "BorderColor", "BorderColor", ctrl, action);
                bool_row_inline(ui, id, "ShadowEnabled", "ShadowEnabled", ctrl, action);
                int_prop_row(
                    ui, id, "ShadowOpacity", "ShadowOpacity (%)", ctrl, action, 0..=100, None, 25,
                );
                int_prop_row(ui, id, "ShadowBlur", "ShadowBlur", ctrl, action, 0..=64, None, 12);
                int_prop_row(
                    ui, id, "ShadowDirection", "ShadowDirection (°)", ctrl, action,
                    0..=359, None, 270,
                );
                int_prop_row(
                    ui, id, "ShadowDistance", "ShadowDistance", ctrl, action, 0..=64, None, 4,
                );
                ui.add_space(4.0);
            }

            ControlType::Timer if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                int_prop_row(
                    ui,
                    id,
                    "Interval",
                    "Interval (ms)",
                    ctrl,
                    action,
                    1..=3_600_000,
                    None,
                    1000,
                );
                bool_row_inline(ui, id, "Enabled", "Enabled at start", ctrl, action);
                ui.add_space(4.0);
            }

            // ── Shape ─────────────────────────────────────────────────────────
            ControlType::Shape if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                combo_row_inline(
                    ui,
                    id,
                    "ShapeType",
                    ctrl,
                    action,
                    &["Rectangle", "Circle", "Triangle"],
                );
                bool_row_inline(ui, id, "FormStyle", "Form style (glass)", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "FillStyle",
                    ctrl,
                    action,
                    &["Solid", "None", "Hatched"],
                );
                color_row(ui, id, "FillColor", ctrl, action);
                combo_row_inline(
                    ui,
                    id,
                    "LineStyle",
                    ctrl,
                    action,
                    &["None", "Solid", "Dash", "Dot", "DashDot"],
                );
                int_prop_row(
                    ui,
                    id,
                    "LineThickness",
                    "LineThickness",
                    ctrl,
                    action,
                    1..=32,
                    None,
                    1,
                );
                color_row(ui, id, "LineColor", ctrl, action);
                ui.add_space(4.0);
            }

            // ── MenuBar / SideMenu ───────────────────────────────────────────
            // Both edit their structure in the SAME menu editor: the
            // definition is keyed by control id, so the editor never needed to
            // know which control opened it. Only the layout property below
            // separates them — a MenuBar is a horizontal strip.
            ControlType::MenuBar | ControlType::SideMenu if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                if search_shows(ui, tr.menu_edit_btn, Some("Items")) {
                    let edit = ui.button(tr.menu_edit_btn);
                    crate::panels::task_wizard::anchors::mark(
                        ui,
                        crate::panels::task_wizard::AnchorId::MenuEditButton,
                        edit.rect,
                    );
                    if edit.clicked() {
                        action.open_menu_editor = Some(id.to_owned());
                    }
                }
                if ctrl.control_type == ControlType::MenuBar {
                    // The bar's own axis, the mirror of the sidebar's
                    // FullHeight: Free keeps the width it was drawn at,
                    // Responsive runs the form's whole width and follows a
                    // resize. Free is the default so no existing form moves.
                    combo_row_inline(
                        ui,
                        id,
                        "MenuBarStyle",
                        ctrl,
                        action,
                        &cobolt_forms::model::MENU_BAR_STYLES,
                    );
                }
                if ctrl.control_type == ControlType::SideMenu {
                    bool_row_inline(ui, id, "FullHeight", tr.prop_full_height, ctrl, action);
                    bool_row_inline(ui, id, "Collapsed", tr.prop_collapsed, ctrl, action);
                    // The collapsed icon rail's width, on every surface
                    // (operator, 2026-08-23). Floor 24: below it an icon row
                    // has nothing to fit in.
                    int_row_inline(
                        ui,
                        id,
                        "CollapsedWidth",
                        tr.prop_collapsed_width,
                        ctrl,
                        action,
                        24..=200,
                    );
                    combo_row_inline(
                        ui,
                        id,
                        "IconEffect",
                        ctrl,
                        action,
                        &["None", "Shadow", "Neumorphic"],
                    );
                    // One size per rail state: an icon beside a label and an
                    // icon that IS the row are two different pictures.
                    int_row_inline(ui, id, "IconSize", tr.prop_icon_size_open, ctrl, action, 8..=64);
                    int_row_inline(
                        ui,
                        id,
                        "IconSizeCollapsed",
                        tr.prop_icon_size_collapsed,
                        ctrl,
                        action,
                        8..=64,
                    );
                    // The breadcrumb frame the rail owns. Its width is not a
                    // property: it always runs from the rail's right edge to
                    // the window's. An empty background follows the content
                    // pane, which is what it always did.
                    int_row_inline(
                        ui,
                        id,
                        "BreadcrumbHeight",
                        tr.prop_crumb_height,
                        ctrl,
                        action,
                        16..=200,
                    );
                    color_row_labeled(
                        ui,
                        id,
                        "BreadcrumbBackgroundColor",
                        tr.prop_crumb_bg,
                        ctrl,
                        action,
                    );
                    // The height owes nothing to the font, so a frame taller
                    // than its text has room — this says where the chain goes
                    // in it.
                    combo_row_labeled(
                        ui,
                        id,
                        "BreadcrumbTextAlign",
                        tr.prop_crumb_align,
                        ctrl,
                        action,
                        &["Top", "Middle", "Bottom"],
                    );
                    // The chain's own text and toggle sizes. Both default to 0
                    // = "as before", because the frame's height and the rail's
                    // FontSize used to decide these and a saved form must not
                    // change appearance. Non-zero is the developer taking one
                    // over without disturbing the other.
                    int_row_inline(
                        ui,
                        id,
                        "BreadcrumbFontSize",
                        tr.prop_crumb_font_size,
                        ctrl,
                        action,
                        0..=200,
                    );
                    int_row_inline(
                        ui,
                        id,
                        "BreadcrumbIconSize",
                        tr.prop_crumb_icon_size,
                        ctrl,
                        action,
                        0..=200,
                    );
                    // The sidebar's four menu colours live in Basic instead of
                    // a section of their own: they are the rail's ICON
                    // colours, and four rows did not earn a separate header.
                    // Only the LABELS say "Icon" — the stored keys are
                    // unchanged, so no saved colour is disturbed.
                    color_row_labeled(
                        ui, id, "HighlightBgColor", "Icon HighlightBgColor", ctrl, action,
                    );
                    color_row_labeled(
                        ui, id, "HighlightFgColor", "Icon HighlightFgColor", ctrl, action,
                    );
                    color_row_labeled(
                        ui, id, "SelectedBgColor", "Icon SelectedBgColor", ctrl, action,
                    );
                    color_row_labeled(
                        ui, id, "SelectedFgColor", "Icon SelectedFgColor", ctrl, action,
                    );
                }
                ui.add_space(4.0);
            }

            // A MenuBar keeps its own Colors section: its colours are not the
            // sidebar's, and it is not the control that was asked about.
            ControlType::MenuBar => {
                section_header(ui, tr.sec_colors);
                color_row(ui, id, "HighlightBgColor", ctrl, action);
                color_row(ui, id, "HighlightFgColor", ctrl, action);
                color_row(ui, id, "SelectedBgColor", ctrl, action);
                color_row(ui, id, "SelectedFgColor", ctrl, action);
                ui.add_space(4.0);
            }

            // ── ToolBar / StatusBar ──────────────────────────────────────────
            // A ToolBar is groups of buttons, and all of it — the frames, the
            // icons, the colours, the actions — is set in its own modal. Far too
            // many knobs for this pane, and a toolbar is a thing you arrange
            // while looking at it (operator decision, 2026-08-16).
            ControlType::ToolBar if phase == TypeSection::Rest => {
                section_header(ui, tr.sec_items);
                if search_shows(ui, tr.toolbar_edit, Some("Buttons")) {
                if ui.button(tr.toolbar_edit).clicked() {
                    action.open_toolbar_editor = Some(id.to_owned());
                }
                let def = cobolt_forms::toolbar::ToolbarDef::from_control(ctrl);
                ui.label(
                    egui::RichText::new(if def.is_empty() {
                        crate::ui_text::tx("No groups yet.").to_owned()
                    } else {
                        crate::ui_text::txf(
                            "{} group(s), {} button(s), {}px wide",
                            &[&def.groups.len(), &def.buttons().count(), &def.layout_width()],
                        )
                    })
                    .small()
                    .weak(),
                );
                // A toolbar wider than the control it sits on loses whole groups
                // off the end — worth saying here, where the width is editable.
                if !def.is_empty() && def.layout_width() > ctrl.rect.w as i64 {
                    ui.label(
                        egui::RichText::new(crate::ui_text::txf(
                            "⚠ Needs {}px but the control is {}px — the last group(s) will not be drawn.",
                            &[&def.layout_width(), &ctrl.rect.w],
                        ))
                        .small()
                        .color(egui::Color32::from_rgb(220, 160, 60)),
                    );
                }
                // The bar's OWN frame. It had none of this — the strip drew a
                // hard-wired card nobody could change (operator, 2026-08-17).
                // Defaults: radius 10, no border, fully transparent.
                ui.add_space(4.0);
                section_header(ui, tr.sec_appearance);
                combo_row_inline(
                    ui,
                    id,
                    "BorderStyle",
                    ctrl,
                    action,
                    &["None", "Single", "Fixed3D", "Glow"],
                );
                glow_color_rows(ui, id, ctrl, action);
                color_row(ui, id, "BorderColor", ctrl, action);
                int_prop_row(ui, id, "BorderWidth", "Border width", ctrl, action, 0..=40, None, 1);
                int_prop_row(
                    ui,
                    id,
                    "CornerRadius",
                    "Corner radius",
                    ctrl,
                    action,
                    0..=60,
                    None,
                    10,
                );
                int_prop_row(
                    ui,
                    id,
                    "Transparency",
                    "Transparency",
                    ctrl,
                    action,
                    0..=100,
                    Some("%"),
                    100,
                );
                color_row(ui, id, "BackgroundColor", ctrl, action);
                ui.add_space(4.0);
                }
            }

            ControlType::StatusBar if phase == TypeSection::Rest => {
                section_header(ui, tr.sec_items);
                let cur = ctrl
                    .get_prop("Items")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                let buf_key = format!("{id}-Items");
                let wid = egui::Id::new(&buf_key);
                let buf = self.text_bufs.entry(buf_key).or_insert(cur.clone());
                if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                    *buf = cur;
                }
                property_row_keyed(ui, "Items (one per line)", Some("Items"), |ui| {
                    let resp = ui.add(
                        egui::TextEdit::multiline(buf)
                            .id(wid)
                            .desired_rows(4)
                            .desired_width(ui.available_width()),
                    );
                    if resp.lost_focus() {
                        action.set_props.push((
                            id.to_owned(),
                            "Items".into(),
                            PropValue::String(buf.clone()),
                        ));
                    }
                });
                ui.add_space(4.0);
            }

            // ── Agent Object ──────────────────────────────────────────────────
            // Spec 068 — the application Knowledge Base.
            // ── AWS controls (spec 078) ─────────────────────────────────────
            //
            // `Connection` holds the connection's NAME — what the property's
            // documentation promises and what a program writes with a MOVE —
            // and an empty one means the project's only connection.
            cobolt_forms::aws_pattern!() if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                let conns = self.aws_connections.clone();
                let cur = ctrl
                    .get_prop("Connection")
                    .map(|v| v.as_str().trim().to_owned())
                    .unwrap_or_default();
                let bound = conns
                    .iter()
                    .find(|c| c.name.eq_ignore_ascii_case(&cur) || (!cur.is_empty() && c.id == cur));
                let selected_text = match (cur.is_empty(), bound, conns.len()) {
                    (true, _, 1) => format!("{} ({})", conns[0].name, tr.aws_conn_only),
                    (true, _, _) => "—".to_owned(),
                    (false, Some(c), _) => c.name.clone(),
                    (false, None, _) => format!("⚠ {cur}"),
                };
                property_row_keyed(ui, "Connection:", Some("Connection"), |ui| {
                    egui::ComboBox::from_id_salt(format!("cb_{id}_AwsConnection"))
                        .selected_text(selected_text)
                        .width(ui.available_width().min(200.0))
                        .show_ui(ui, |ui| {
                            for c in &conns {
                                let on = bound.is_some_and(|b| b.id == c.id);
                                if ui.selectable_label(on, &c.name).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        "Connection".into(),
                                        PropValue::String(c.name.clone()),
                                    ));
                                }
                            }
                        });
                });
                let note = if !cur.is_empty() && bound.is_none() {
                    Some(tr.aws_conn_missing)
                } else if cur.is_empty() && conns.len() != 1 {
                    Some(tr.aws_conn_none)
                } else {
                    None
                };
                // The note belongs to the Connection row: a search that hides
                // the row hides it too.
                if let Some(note) = note.filter(|_| !search_hides_extras()) {
                    ui.label(RichText::new(note).small().color(Color32::from_rgb(220, 120, 90)));
                }
                combo_prop_row(ui, id, "Mode", "Mode", ctrl, action, &["Async", "Sync"], "Async");
                // The control's own inputs, as the AWS catalogue lists them.
                use cobolt_forms::aws_catalog::{self, Seed};
                for (name, seed) in aws_catalog::get(&ctrl.control_type).map_or(&[][..], |c| c.seeds) {
                    match *seed {
                        Seed::Str(_) => text_prop_row(ui, id, name, name, ctrl, action, &mut self.text_bufs),
                        Seed::Int(d) => int_prop_row(ui, id, name, name, ctrl, action, 1..=1000, None, d),
                        Seed::Bool(_) => bool_prop_row(ui, id, name, name, ctrl, action),
                    }
                }
                int_prop_row(ui, id, "TimeoutMs", "TimeoutMs", ctrl, action, 1..=3_600_000, Some(" ms"), 30_000);
                int_prop_row(
                    ui, id, "StartTimeoutMs", "StartTimeoutMs", ctrl, action,
                    1..=3_600_000, Some(" ms"), 120_000,
                );
                bool_prop_row(ui, id, "AllowWrite", "AllowWrite", ctrl, action);
                bool_prop_row(ui, id, "Verbose", "Verbose", ctrl, action);
            }
            ControlType::KnowledgeBase if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                text_prop_row(ui, id, "Location", "Location", ctrl, action, &mut self.text_bufs);
                text_prop_row(ui, id, "Collection", "Collection", ctrl, action, &mut self.text_bufs);
                combo_prop_row(
                    ui, id, "Embedder", "Embedder", ctrl, action,
                    &["Lexical", "Endpoint", "Builtin"], "Lexical",
                );
                let embedder = ctrl
                    .get_prop("Embedder")
                    .map(|v| v.as_str().trim().to_ascii_lowercase())
                    .unwrap_or_default();
                if embedder == "endpoint" {
                    // The same Model Providers an AgentObject binds to; the key
                    // stays in the manager and never reaches the form.
                    let conns = self.agent_connections.clone();
                    let cur_id = ctrl
                        .get_prop(cobolt_forms::connections::CONFIGURATION_PROP)
                        .map(|v| v.as_str().trim().to_owned())
                        .unwrap_or_default();
                    let selected = if cur_id.is_empty() {
                        LOCAL_CONFIG_LABEL.to_owned()
                    } else {
                        conns
                            .iter()
                            .find(|c| c.id == cur_id)
                            .map(|c| c.name.clone())
                            .unwrap_or_else(|| format!("⚠ {cur_id}"))
                    };
                    // Spec 076 — or a model-list entry, named at run time.
                    text_prop_row(ui, id, "ModelEntry", "ModelEntry", ctrl, action, &mut self.text_bufs);
                    property_row(ui, "Configuration:", |ui| {
                        egui::ComboBox::from_id_salt(format!("cb_{id}_KbConfiguration"))
                            .selected_text(selected)
                            .width(ui.available_width().min(200.0))
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(cur_id.is_empty(), LOCAL_CONFIG_LABEL).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                        PropValue::String(String::new()),
                                    ));
                                }
                                for c in &conns {
                                    if ui.selectable_label(c.id == cur_id, &c.name).clicked() {
                                        action.set_props.push((
                                            id.to_owned(),
                                            cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                            PropValue::String(c.id.clone()),
                                        ));
                                    }
                                }
                            });
                    });
                    if cur_id.is_empty() {
                        combo_prop_row(
                            ui, id, "EmbeddingAPI", "EmbeddingAPI", ctrl, action,
                            &["Ollama", "OpenAI", "LMStudio", "Custom"], "Ollama",
                        );
                        text_prop_row(ui, id, "EmbeddingURL", "EmbeddingURL", ctrl, action, &mut self.text_bufs);
                    }
                    text_prop_row(ui, id, "EmbeddingModel", "EmbeddingModel", ctrl, action, &mut self.text_bufs);
                } else if embedder == "builtin" {
                    ui.label(RichText::new(tr.kb_builtin_hint).small().color(Color32::GRAY).italics());
                }
                int_prop_row(ui, id, "MaximumResults", "MaximumResults", ctrl, action, 1..=50, None, 5);
                int_prop_row(
                    ui, id, "WriteWaitMilliseconds", "WriteWait", ctrl, action,
                    0..=600_000, Some(" ms"), 5000,
                );
                int_prop_row(
                    ui, id, "ArchiveMaximumMegabytes", "ArchiveMaximumMegabytes", ctrl, action,
                    1..=100_000, Some(" MB"), 500,
                );
                int_prop_row(
                    ui, id, "ArchiveMaximumFiles", "ArchiveMaximumFiles", ctrl, action,
                    1..=1_000_000, None, 10_000,
                );
                int_prop_row(
                    ui, id, "ArchiveMaximumDepth", "ArchiveMaximumDepth", ctrl, action,
                    1..=10, None, 3,
                );
            }
            ControlType::AgentObject if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // Spec 076 — a model-list entry the program hands over at run
                // time; when set it wins over the Configuration below.
                text_prop_row(ui, id, "ModelEntry", "ModelEntry", ctrl, action, &mut self.text_bufs);
                // ── Which model provider this agent talks to ────────────────
                //
                // Reuses the Model Providers Manager's own records (spec 048)
                // rather than a catalogue of its own: a provider is configured
                // once, its key entered once, and a form never holds either.
                // The binding is machine-scoped as a result — a provider not
                // configured here is reported as exactly that, not as a broken
                // project (operator's choice, 2026-09-08).
                let agent_conns = self.agent_connections.clone();
                let cur_id = ctrl
                    .get_prop(cobolt_forms::connections::CONFIGURATION_PROP)
                    .map(|v| v.as_str().trim().to_owned())
                    .unwrap_or_default();
                let bound = agent_conns.iter().find(|c| c.id == cur_id);
                let missing = !cur_id.is_empty() && bound.is_none();
                let show_local = bound.is_none();
                let selected_text = if cur_id.is_empty() {
                    LOCAL_CONFIG_LABEL.to_owned()
                } else {
                    match bound {
                        Some(c) => c.name.clone(),
                        None => crate::ui_text::txf("⚠ not configured ({})", &[&cur_id]),
                    }
                };
                property_row(ui, "Configuration:", |ui| {
                    egui::ComboBox::from_id_salt(format!("cb_{id}_AgentConfiguration"))
                        .selected_text(selected_text)
                        .width(ui.available_width().min(200.0))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(cur_id.is_empty(), LOCAL_CONFIG_LABEL)
                                .clicked()
                            {
                                action.set_props.push((
                                    id.to_owned(),
                                    cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                    PropValue::String(String::new()),
                                ));
                            }
                            for c in &agent_conns {
                                if ui.selectable_label(c.id == cur_id, &c.name).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                        PropValue::String(c.id.clone()),
                                    ));
                                }
                            }
                        });
                });
                if missing {
                    ui.label(
                        RichText::new(
                            crate::ui_text::tx("This machine has no such model provider configured. Add it \
                             in the Model Providers Manager, or choose (Local) to use \
                             the settings below."),
                        )
                        .small()
                        .color(Color32::from_rgb(220, 120, 90)),
                    );
                } else if let Some(c) = bound {
                    ui.label(
                        RichText::new(crate::ui_text::txf(
                            "Using the model provider “{}” ({}). Its API key stays in the Model Providers Manager and never reaches this form. The model and the tuning below are still this control's own.",
                            &[&c.name, &if c.endpoint.is_empty() { crate::ui_text::tx("default endpoint") } else { &c.endpoint }],
                        ))
                        .small()
                        .color(Color32::GRAY)
                        .italics(),
                    );
                }
                ui.add_space(2.0);

                combo_row_inline(
                    ui,
                    id,
                    "AgentAPI",
                    ctrl,
                    action,
                    &["Ollama", "LMStudio", "OpenAI", "Anthropic", "Custom"],
                );
                {
                    let cur = ctrl
                        .get_prop("AgentURL")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "AgentURL",
                        &cur,
                        "URL:",
                        "http://localhost:11434",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("AgentModel")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "AgentModel",
                        &cur,
                        "Model:",
                        "llama3.2",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("AgentEndpoint")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "AgentEndpoint",
                        &cur,
                        "Endpoint:",
                        "/api/chat (override)",
                        action,
                    );
                }
                // Hidden entirely for a bound control: its key is the
                // provider's, held by the Model Providers Manager, and a box
                // here would invite a second copy on the form — which is the
                // proliferation this whole change exists to stop.
                if show_local {
                    {
                        let cur = ctrl
                            .get_prop("AgentAPIKey")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        // The key is not on the control any more, so an empty box
                        // means nothing on its own. Say which empty it is.
                        let on_file = self.stored_credentials.contains(id);
                        let bk = format!("{id}-AgentAPIKey");
                        let wid = egui::Id::new(&bk);
                        let buf = self.text_bufs.entry(bk).or_insert(cur.clone());
                        if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                            *buf = cur;
                        }
                        property_row_keyed(ui, "API Key:", Some("AgentAPIKey"), |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(buf)
                                        .id(wid)
                                        .password(true)
                                        .hint_text(cred_hint(on_file))
                                        .desired_width(ui.available_width()),
                                )
                                .lost_focus()
                            {
                                // To the machine-local store, NOT onto the control:
                                // a control is what gets written to the `.cfrm`,
                                // and a form file never carries a credential (R31).
                                action.set_credentials.push((
                                    id.to_owned(),
                                    "AgentAPIKey".into(),
                                    buf.clone(),
                                ));
                            }
                        });
                    }
                }

                section_header(ui, tr.sec_behaviour);
                {
                    let cur = ctrl
                        .get_prop("SystemPrompt")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let bk = format!("{id}-SystemPrompt");
                    let wid = egui::Id::new(&bk);
                    let buf = self.text_bufs.entry(bk).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "System prompt:", Some("SystemPrompt"), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                .desired_rows(3)
                                .desired_width(ui.available_width()),
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "SystemPrompt".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                int_prop_row(
                    ui,
                    id,
                    "Temperature",
                    "Temperature (0-100)",
                    ctrl,
                    action,
                    0..=100,
                    Some("%"),
                    70,
                );
                int_prop_row(
                    ui,
                    id,
                    "MaximumTokens",
                    "Max tokens",
                    ctrl,
                    action,
                    1..=128000,
                    None,
                    1024,
                );
                // An answer cut off by MaximumTokens is continued this often.
                int_prop_row(
                    ui,
                    id,
                    "MaximumContinuations",
                    "Max continuations",
                    ctrl,
                    action,
                    0..=20,
                    None,
                    4,
                );
                int_prop_row(
                    ui,
                    id,
                    "TimeoutSeconds",
                    "Timeout (s)",
                    ctrl,
                    action,
                    1..=300,
                    None,
                    30,
                );
                // Show the reply while it arrives (`PartialReply`,
                // `onPartialReply`); `onResponse` still ends every Ask.
                bool_row_inline(ui, id, "StreamReply", tr.lbl_stream_reply, ctrl, action);
                // The debugging switch. An Ask that yields nothing looks exactly
                // like an Ask that never ran, and this is what tells them apart.
                bool_row_inline(ui, id, "Verbose", "Verbose log", ctrl, action);
                // Spec 072 — tool calling.
                combo_row_labeled(
                    ui,
                    id,
                    "ToolProtocol",
                    "Tool protocol:",
                    ctrl,
                    action,
                    &["Native", "Fenced", "None"],
                );
                int_prop_row(
                    ui,
                    id,
                    "MaximumToolRounds",
                    "Max tool rounds",
                    ctrl,
                    action,
                    1..=50,
                    None,
                    8,
                );

                section_header(ui, tr.sec_cobol_integration);
                {
                    let cur = ctrl
                        .get_prop("ResponseDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "ResponseDataItem",
                        &cur,
                        "Response data item:",
                        "WS-AGENT-RESPONSE",
                        action,
                    );
                }
                ui.add_space(4.0);
            }

            // ── REST Client ───────────────────────────────────────────────────
            ControlType::RestClient if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);

                // ── Where this control's connection comes from ───────────────
                //
                // The combo shows connection NAMES but stores the connection
                // ID, so renaming one in Settings does not orphan the forms
                // using it. A stored id the project no longer has is shown as
                // missing rather than silently reading as "(Local)" — the
                // control was told to ignore its own settings, and quietly
                // going back to them would send requests to an address the
                // developer had already overridden.
                let conns = self.rest_connections.clone();
                let cur_id = ctrl
                    .get_prop(cobolt_forms::connections::CONFIGURATION_PROP)
                    .map(|v| v.as_str().trim().to_owned())
                    .unwrap_or_default();
                let bound = conns.iter().find(|c| c.id == cur_id);
                let missing = !cur_id.is_empty() && bound.is_none();
                let selected_text = if cur_id.is_empty() {
                    LOCAL_CONFIG_LABEL.to_owned()
                } else {
                    match bound {
                        Some(c) => c.name.clone(),
                        None => format!("⚠ missing ({cur_id})"),
                    }
                };
                property_row(ui, "Configuration:", |ui| {
                    egui::ComboBox::from_id_salt(format!("cb_{id}_Configuration"))
                        .selected_text(selected_text)
                        .width(ui.available_width().min(200.0))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(cur_id.is_empty(), LOCAL_CONFIG_LABEL)
                                .clicked()
                            {
                                action.set_props.push((
                                    id.to_owned(),
                                    cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                    PropValue::String(String::new()),
                                ));
                            }
                            for c in &conns {
                                if ui.selectable_label(c.id == cur_id, &c.name).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                        PropValue::String(c.id.clone()),
                                    ));
                                }
                            }
                        });
                });
                if missing {
                    ui.label(
                        RichText::new(
                            crate::ui_text::tx("This control names a project connection that no longer exists. \
                             Pick another, or (Local) to use the settings below."),
                        )
                        .small()
                        .color(Color32::from_rgb(220, 120, 90)),
                    );
                } else if let Some(c) = bound {
                    ui.label(
                        RichText::new(crate::ui_text::txf(
                            "Using the project connection “{}”: {} {}, auth {}, {} s timeout.\nThe settings below are this control's own and are not in use while a connection is selected — they are kept, and apply again if you switch back to {}.",
                            &[
                                &c.name,
                                &c.default_method,
                                &if c.base_url.is_empty() { crate::ui_text::tx("(no base URL)") } else { &c.base_url },
                                &c.auth_type,
                                &c.timeout_seconds,
                                &LOCAL_CONFIG_LABEL,
                            ],
                        ))
                        .small()
                        .color(Color32::GRAY)
                        .italics(),
                    );
                }
                ui.add_space(2.0);

                {
                    let cur = ctrl
                        .get_prop("BaseURL")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "BaseURL",
                        &cur,
                        "Base URL:",
                        "https://api.example.com",
                        action,
                    );
                }
                combo_row_inline(
                    ui,
                    id,
                    "DefaultMethod",
                    ctrl,
                    action,
                    &["GET", "POST", "PUT", "PATCH", "DELETE", "HEAD", "OPTIONS"],
                );
                {
                    let cur = ctrl
                        .get_prop("DefaultHeaders")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    let bk = format!("{id}-DefaultHeaders");
                    let wid = egui::Id::new(&bk);
                    let buf = self.text_bufs.entry(bk).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "Default headers (Key: Value, one per line):", Some("DefaultHeaders"), |ui| {
                        let resp = ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                .desired_rows(3)
                                .desired_width(ui.available_width()),
                        );
                        if resp.lost_focus() {
                            action.set_props.push((
                                id.to_owned(),
                                "DefaultHeaders".into(),
                                PropValue::String(buf.clone()),
                            ));
                        }
                    });
                }
                combo_row_inline(
                    ui,
                    id,
                    "AuthType",
                    ctrl,
                    action,
                    &["None", "Bearer", "Basic", "APIKey"],
                );
                {
                    let cur = ctrl
                        .get_prop("AuthToken")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    // The key is not on the control any more, so an empty box
                    // means nothing on its own. Say which empty it is.
                    let on_file = self.stored_credentials.contains(id);
                    let bk = format!("{id}-AuthToken");
                    let wid = egui::Id::new(&bk);
                    let buf = self.text_bufs.entry(bk).or_insert(cur.clone());
                    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = cur;
                    }
                    property_row_keyed(ui, "Auth token:", Some("AuthToken"), |ui| {
                        if ui
                            .add(
                                egui::TextEdit::singleline(buf)
                                    .id(wid)
                                    .password(true)
                                    .hint_text(cred_hint(on_file))
                                    .desired_width(ui.available_width()),
                            )
                            .lost_focus()
                        {
                            // To the machine-local store, NOT onto the control:
                            // a control is what gets written to the `.cfrm`,
                            // and a form file never carries a credential (R31).
                            action.set_credentials.push((
                                id.to_owned(),
                                "AuthToken".into(),
                                buf.clone(),
                            ));
                        }
                    });
                }
                int_prop_row(
                    ui,
                    id,
                    "TimeoutSeconds",
                    "Timeout (s)",
                    ctrl,
                    action,
                    1..=300,
                    None,
                    30,
                );
                bool_row_inline(ui, id, "FollowRedirects", "Follow redirects", ctrl, action);
                bool_row_inline(ui, id, "VerifyTLS", "Verify TLS cert", ctrl, action);

                section_header(ui, tr.sec_cobol_integration);
                {
                    let cur = ctrl
                        .get_prop("RequestDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "RequestDataItem",
                        &cur,
                        "Request body item:",
                        "WS-REQUEST-JSON",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("ResponseDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "ResponseDataItem",
                        &cur,
                        "Response item:",
                        "WS-RESPONSE-JSON",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("StatusDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "StatusDataItem",
                        &cur,
                        "HTTP status item:",
                        "WS-HTTP-STATUS",
                        action,
                    );
                }
                // ── Async I/O (spec 032) ──
                section_header(ui, tr.sec_async);
                combo_row_labeled(ui, id, "Mode", "Mode:", ctrl, action, &["Async", "Sync"]);
                int_row_inline(
                    ui,
                    id,
                    "TimeoutMs",
                    "Timeout (ms):",
                    ctrl,
                    action,
                    0..=600_000,
                );
                busy_row_readonly(ui, ctrl);
                ui.add_space(4.0);
            }

            // ── SQL Database ──────────────────────────────────────────────────
            ControlType::SqlDatabase if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                combo_prop_row(
                    ui,
                    id,
                    "Driver",
                    "Driver:",
                    ctrl,
                    action,
                    // No SQL Server backend exists: `mssql` was offered and led
                    // nowhere.
                    &["sqlite", "postgres", "mysql"],
                    "sqlite",
                );
                {
                    let cur_cs = ctrl
                        .get_prop("ConnectionString")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "ConnectionString",
                        &cur_cs,
                        "Connection string:",
                        "sqlite::memory:",
                        action,
                    );
                }
                // ── Spec 087 R40: one of the project's SQL connections ───────
                // Stored by NAME (the project's key for it); set, it wins over
                // the connection string. A name the project no longer defines
                // is shown as missing — Check reports it too — rather than
                // quietly falling back to the connection string.
                {
                    let names = self.sql_connections.clone();
                    let cur = ctrl
                        .get_prop("SqlConnection")
                        .map(|v| v.as_str().trim().to_owned())
                        .unwrap_or_default();
                    let known = names.iter().any(|n| n.eq_ignore_ascii_case(&cur));
                    let missing = !cur.is_empty() && !known;
                    let selected_text = if cur.is_empty() {
                        tr.sql_connection_none.to_owned()
                    } else if missing {
                        format!("⚠ {cur}")
                    } else {
                        cur.clone()
                    };
                    property_row_keyed(ui, tr.prop_sql_connection, Some("SqlConnection"), |ui| {
                        egui::ComboBox::from_id_salt(format!("cb_{id}_SqlConnection"))
                            .selected_text(selected_text)
                            .width(ui.available_width().min(200.0))
                            .show_ui(ui, |ui| {
                                if ui.selectable_label(cur.is_empty(), tr.sql_connection_none).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        "SqlConnection".into(),
                                        PropValue::String(String::new()),
                                    ));
                                }
                                for n in &names {
                                    if ui.selectable_label(n.eq_ignore_ascii_case(&cur), n).clicked() {
                                        action.set_props.push((
                                            id.to_owned(),
                                            "SqlConnection".into(),
                                            PropValue::String(n.clone()),
                                        ));
                                    }
                                }
                            });
                    });
                    if missing {
                        ui.label(
                            RichText::new(tr.sql_connection_missing)
                                .small()
                                .color(Color32::from_rgb(220, 120, 90)),
                        );
                    }
                }
                bool_row_inline(ui, id, "AutoConnect", "Auto-connect:", ctrl, action);

                section_header(ui, tr.sec_cobol_integration);
                {
                    let cur = ctrl
                        .get_prop("ConnectionDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "ConnectionDataItem",
                        &cur,
                        "Connection item:",
                        "conn1",
                        action,
                    );
                }
                {
                    let cur = ctrl
                        .get_prop("ResultSetDataItem")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "ResultSetDataItem",
                        &cur,
                        "Result set item:",
                        "resultset1",
                        action,
                    );
                }
                // ── Async I/O (spec 032) — Sync by default; opt into Async ──
                // Query / Execute run on a worker and report through the same
                // onQueryComplete / onQueryError a synchronous call raises.
                section_header(ui, tr.sec_async);
                combo_row_labeled(ui, id, "Mode", "Mode:", ctrl, action, &["Sync", "Async"]);
                int_row_inline(
                    ui,
                    id,
                    "TimeoutMs",
                    "Timeout (ms):",
                    ctrl,
                    action,
                    0..=600_000,
                );
                busy_row_readonly(ui, ctrl);
                ui.add_space(4.0);
            }

            // ── Indexed File ─────────────────────────────────────────────────
            ControlType::IndexedFile if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_indexed_file);
                let current_file = ctrl
                    .get_prop("IndexedFile")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                property_row_keyed(ui, "Indexed file:", Some("IndexedFile"), |ui| {
                    let selected = if current_file.trim().is_empty() {
                        crate::ui_text::tx("Select indexed file")
                    } else {
                        current_file.as_str()
                    };
                    egui::ComboBox::from_id_salt(format!("pg_{id}_IndexedFile"))
                        .selected_text(selected)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            if indexed_files.is_empty() {
                                ui.add_enabled(
                                    false,
                                    egui::Label::new(crate::ui_text::tx("No indexed files in project")),
                                );
                            } else {
                                for file in indexed_files {
                                    if ui
                                        .selectable_label(current_file == *file, file.as_str())
                                        .clicked()
                                    {
                                        action.set_props.push((
                                            id.to_owned(),
                                            "IndexedFile".into(),
                                            PropValue::String(file.clone()),
                                        ));
                                    }
                                }
                            }
                        });
                });
                combo_prop_row(
                    ui,
                    id,
                    "OpenMode",
                    "Open mode:",
                    ctrl,
                    action,
                    &["INPUT", "I-O"],
                    "INPUT",
                );
                bool_row_inline(ui, id, "AutoOpen", "Open with form:", ctrl, action);

                section_header(ui, tr.sec_cobol_integration);
                for (key, label, hint) in [
                    ("RecordName", "Record name:", "CUSTOMER-RECORD"),
                    ("KeyName", "Default key:", "CUSTOMER-ID"),
                    ("CurrentKeyDataItem", "Current key item:", "CUSTOMER-ID"),
                    (
                        "CurrentRecordDataItem",
                        "Current record item:",
                        "CUSTOMER-RECORD",
                    ),
                    ("StatusDataItem", "Status item:", "WS-CUSTOMER-FILE-STATUS"),
                    ("OperatorName", "Operator name:", "optional audit/user item"),
                ] {
                    let cur = ctrl
                        .get_prop(key)
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(ui, &mut self.hints, id, key, &cur, label, hint, action);
                }
                ui.add_space(4.0);
            }

            // ── WebSearch ────────────────────────────────────────────────────
            //
            // This control had NO arm at all until the provider work: it fell
            // through to `_ => {}`, so `SearchEngineId` — the one setting
            // without which it cannot search — could not be set from the pane
            // at all. A `Provider` you cannot choose would have been the same
            // defect again, so the pane comes with it.
            //
            // The rows shown follow the chosen provider, because the settings
            // are not interchangeable: only Google reads SearchEngineId, only
            // SearXNG reads Endpoint, and SearXNG is the one that takes no key.
            ControlType::WebSearch if phase == TypeSection::Basic => {
                section_header(ui, tr.sec_basic);
                // ── Where this control's search settings come from ──────────
                //
                // Same contract as the RestClient's: names shown, id stored,
                // and a connection that no longer exists is called out rather
                // than read as (Local).
                let conns = self.search_connections.clone();
                let cur_id = ctrl
                    .get_prop(cobolt_forms::connections::CONFIGURATION_PROP)
                    .map(|v| v.as_str().trim().to_owned())
                    .unwrap_or_default();
                let bound = conns.iter().find(|c| c.id == cur_id);
                let missing = !cur_id.is_empty() && bound.is_none();
                let show_local = bound.is_none();
                let selected_text = if cur_id.is_empty() {
                    LOCAL_CONFIG_LABEL.to_owned()
                } else {
                    match bound {
                        Some(c) => c.name.clone(),
                        None => format!("⚠ missing ({cur_id})"),
                    }
                };
                property_row(ui, "Configuration:", |ui| {
                    egui::ComboBox::from_id_salt(format!("cb_{id}_SearchConfiguration"))
                        .selected_text(selected_text)
                        .width(ui.available_width().min(200.0))
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_label(cur_id.is_empty(), LOCAL_CONFIG_LABEL)
                                .clicked()
                            {
                                action.set_props.push((
                                    id.to_owned(),
                                    cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                    PropValue::String(String::new()),
                                ));
                            }
                            for c in &conns {
                                if ui.selectable_label(c.id == cur_id, &c.name).clicked() {
                                    action.set_props.push((
                                        id.to_owned(),
                                        cobolt_forms::connections::CONFIGURATION_PROP.into(),
                                        PropValue::String(c.id.clone()),
                                    ));
                                }
                            }
                        });
                });
                if missing {
                    ui.label(
                        RichText::new(
                            crate::ui_text::tx("This control names a search connection that no longer \
                             exists. Pick another, or (Local) to use the settings below."),
                        )
                        .small()
                        .color(Color32::from_rgb(220, 120, 90)),
                    );
                } else if let Some(c) = bound {
                    // The rows are hidden rather than shown inert: unlike the
                    // RestClient's, every one of these is dictated by the
                    // connection, so leaving them visible would be six boxes
                    // that do nothing.
                    ui.label(
                        RichText::new(crate::ui_text::txf(
                            "Using the project search connection “{}”: {}{}.\nIts API key is stored with the connection, not on this form. Results and safe search stay this control's own.",
                            &[
                                &c.name,
                                &c.provider,
                                &if c.provider.eq_ignore_ascii_case("searxng") && !c.endpoint.is_empty() {
                                    format!(" {}", crate::ui_text::txf("at {}", &[&c.endpoint]))
                                } else if c.provider.eq_ignore_ascii_case("google") && !c.search_engine_id.is_empty() {
                                    format!(" ({})", crate::ui_text::txf("engine {}", &[&c.search_engine_id]))
                                } else {
                                    String::new()
                                },
                            ],
                        ))
                        .small()
                        .color(Color32::GRAY)
                        .italics(),
                    );
                }
                ui.add_space(2.0);

                if show_local {
                    combo_row_labeled(
                        ui,
                        id,
                        "Provider",
                        "Provider:",
                        ctrl,
                        action,
                        &cobolt_runtime::search_runtime::PROVIDER_NAMES,
                    );
                    let provider = cobolt_runtime::search_runtime::Provider::parse(
                        &ctrl
                            .get_prop("Provider")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default(),
                    );

                    if matches!(provider, cobolt_runtime::search_runtime::Provider::Google) {
                        let cur = ctrl
                            .get_prop("SearchEngineId")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        text_row_hint(
                            ui,
                            &mut self.hints,
                            id,
                            "SearchEngineId",
                            &cur,
                            "Engine id (cx):",
                            "a1b2c3d4e5f6g7h8i",
                            action,
                        );
                    }
                    if provider.needs_endpoint() {
                        let cur = ctrl
                            .get_prop("Endpoint")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        text_row_hint(
                            ui,
                            &mut self.hints,
                            id,
                            "Endpoint",
                            &cur,
                            "Instance URL:",
                            "https://search.example.com",
                            action,
                        );
                    }
                    if provider.needs_api_key() {
                        // Masked like the RestClient's auth token: a key typed
                        // here is a secret, and the .cfrm it lands in is a file
                        // people commit.
                        let cur = ctrl
                            .get_prop("ApiKey")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        // The key is not on the control any more, so an empty box
                        // means nothing on its own. Say which empty it is.
                        let on_file = self.stored_credentials.contains(id);
                        let bk = format!("{id}-ApiKey");
                        let wid = egui::Id::new(&bk);
                        let buf = self.text_bufs.entry(bk).or_insert(cur.clone());
                        if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
                            *buf = cur;
                        }
                        property_row_keyed(ui, "API key:", Some("ApiKey"), |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(buf)
                                        .id(wid)
                                        .password(true)
                                        .hint_text(cred_hint(on_file))
                                        .desired_width(ui.available_width()),
                                )
                                .lost_focus()
                            {
                                // To the machine-local store, NOT onto the control:
                                // a control is what gets written to the `.cfrm`,
                                // and a form file never carries a credential (R31).
                                action.set_credentials.push((
                                    id.to_owned(),
                                    "ApiKey".into(),
                                    buf.clone(),
                                ));
                            }
                        });
                    }
                    {
                        let cur = ctrl
                            .get_prop("Query")
                            .map(|v| v.as_str().to_owned())
                            .unwrap_or_default();
                        text_row_hint(
                            ui,
                            &mut self.hints,
                            id,
                            "Query",
                            &cur,
                            "Query:",
                            "set from COBOL before Search()",
                            action,
                        );
                    }
                    int_row_inline(
                        ui,
                        id,
                        "NumResults",
                        "Results:",
                        ctrl,
                        action,
                        1..=provider.max_results() as i64,
                    );
                    if provider.honours_safe_search() {
                        combo_row_labeled(
                            ui,
                            id,
                            "SafeSearch",
                            "Safe search:",
                            ctrl,
                            action,
                            &["Off", "Medium", "High"],
                        );
                    } else {
                        // Said plainly rather than shown as a control that does
                        // nothing: this provider has no filter to set.
                        ui.label(
                            RichText::new(crate::ui_text::txf("{} has no SafeSearch setting.", &[&provider.as_str()]))
                            .small()
                            .color(Color32::GRAY)
                            .italics(),
                        );
                    }

                    // ── Async I/O (spec 032) ──
                }
                section_header(ui, tr.sec_async);
                combo_row_labeled(ui, id, "Mode", "Mode:", ctrl, action, &["Async", "Sync"]);
                int_row_inline(
                    ui,
                    id,
                    "TimeoutMs",
                    "Timeout (ms):",
                    ctrl,
                    action,
                    0..=600_000,
                );
                busy_row_readonly(ui, ctrl);
                // Outside the (Local)/connection gate: a debugging switch is
                // about this control's behaviour, not its connection, and it is
                // most needed exactly when a bound search appears to do nothing.
                bool_row_inline(ui, id, "Verbose", "Verbose log", ctrl, action);
                ui.add_space(4.0);
            }

            // ── Charts ───────────────────────────────────────────────────────
            ControlType::BarChart
            | ControlType::LineChart
            | ControlType::PieChart
            | ControlType::AreaChart
            | ControlType::ScatterChart
            | ControlType::DonutChart
            | ControlType::RadarChart
                if phase == TypeSection::Basic =>
            {
                section_header(ui, tr.sec_basic);

                // ── Frame border ──────────────────────────────────────────────
                // Style / width / colour like every other control, plus the
                // chart-only gradient and blur (operator, 2026-09-19).
                border_rows(ui, id, ctrl, action, &mut self.text_bufs);
                bool_prop_row(ui, id, "BorderGradientEnabled", tr.lbl_border_gradient, ctrl, action);
                let border_gradient_on = ctrl
                    .get_prop("BorderGradientEnabled")
                    .map(|v| v.as_bool())
                    .unwrap_or(false);
                if border_gradient_on {
                    color_prop_row(
                        ui,
                        id,
                        "BorderGradientStartColor",
                        tr.lbl_border_gradient_start,
                        ctrl,
                        action,
                        "#3C50A0FF",
                    );
                    color_prop_row(
                        ui,
                        id,
                        "BorderGradientEndColor",
                        tr.lbl_border_gradient_end,
                        ctrl,
                        action,
                        "#8FB4FFFF",
                    );
                    combo_prop_row(
                        ui,
                        id,
                        "BorderGradientDirection",
                        tr.lbl_border_gradient_direction,
                        ctrl,
                        action,
                        &[
                            "North",
                            "NorthEast",
                            "East",
                            "SouthEast",
                            "South",
                            "SouthWest",
                            "West",
                            "NorthWest",
                        ],
                        "South",
                    );
                }
                int_prop_row(ui, id, "BorderBlur", tr.lbl_border_blur, ctrl, action, 0..=40, None, 1);
                int_prop_row(
                    ui,
                    id,
                    "BorderTransparency",
                    tr.lbl_border_transparency,
                    ctrl,
                    action,
                    0..=100,
                    None,
                    1,
                );
                ui.add_space(4.0);

                // ── Visual ────────────────────────────────────────────────────
                let cur_title = ctrl
                    .get_prop("Title")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "Title",
                    &cur_title,
                    "Title:",
                    "Sales by Region",
                    action,
                );
                // The title's own type and colour, beneath the title itself.
                // Both carry a "follow the chart" default so a chart nobody has
                // touched here is drawn exactly as it was: 0 means the size
                // comes from the chart's own FontSize, and no colour means the
                // title keeps picking one that reads on the face it sits on.
                int_prop_row(
                    ui,
                    id,
                    "TitleFontSize",
                    "Title font size",
                    ctrl,
                    action,
                    0..=200,
                    None,
                    0,
                );
                color_row_labeled(ui, id, "TitleColor", "Title colour", ctrl, action);
                bool_row_inline(ui, id, "ShowLegend", "Show legend", ctrl, action);
                bool_row_inline(ui, id, "ShowTooltips", "Show tooltips", ctrl, action);
                // The axes together: the grid, then each axis line with its own label
                // (a pie, a donut or a radar has no X/Y axes to show, hide or name).
                bool_row_inline(ui, id, "ShowGridLines", "Show grid lines", ctrl, action);
                if !matches!(
                    ctrl.control_type,
                    ControlType::PieChart | ControlType::DonutChart | ControlType::RadarChart
                ) {
                    bool_row_inline(ui, id, "ShowXAxis", "Show X axis line", ctrl, action);
                    let cx = ctrl
                        .get_prop("XAxisLabel")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "XAxisLabel",
                        &cx,
                        "X-axis label:",
                        "Month",
                        action,
                    );
                    bool_row_inline(ui, id, "ShowYAxis", "Show Y axis line", ctrl, action);
                    let cy = ctrl
                        .get_prop("YAxisLabel")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "YAxisLabel",
                        &cy,
                        "Y-axis label:",
                        "Amount",
                        action,
                    );
                }
                bool_row_inline(ui, id, "AnimateOnLoad", "Animate on load", ctrl, action);
                // Value animation, and its duration BENEATH it — the operator
                // asked for the duration to appear only once the animation is
                // on (2026-09-02). A number that governs nothing is a number
                // somebody will set and then wonder about.
                bool_row_inline(ui, id, "AnimateValues", "Animate value changes", ctrl, action);
                if ctrl
                    .get_prop("AnimateValues")
                    .map(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    int_prop_row(
                        ui,
                        id,
                        "AnimationDuration",
                        "Animation duration (ms)",
                        ctrl,
                        action,
                        // The floor is the renderer's, not the pane's: a form
                        // written by hand or by an older build can still carry
                        // a smaller number, and `chart::value_anim_ms` raises
                        // it either way.
                        cobolt_forms::chart::MIN_ANIM_MS..=10_000,
                        None,
                        cobolt_forms::chart::DEFAULT_ANIM_MS,
                    );
                }
                bool_row_inline(ui, id, "HideBackground", "Hide background", ctrl, action);
                bool_row_inline(ui, id, "Monochrome", "Monochrome", ctrl, action);

                // ── Monochrome base colour (spec 013) ─────────────────────────
                // When Monochrome is on: a Gradient toggle + a compact 16×16
                // swatch grid (1px pure-white internal lines, no external border,
                // no padding) to pick the base colour from the fixed 256 set.
                if ctrl
                    .get_prop("Monochrome")
                    .map(|v| v.as_bool())
                    .unwrap_or(false)
                {
                    let cur = ctrl
                        .get_prop("MonochromeColor")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_else(|| "#3F6FB5".into());
                    let parse = |h: &str| -> (u8, u8, u8) {
                        let h = h.trim_start_matches('#');
                        (
                            u8::from_str_radix(h.get(0..2).unwrap_or("3F"), 16).unwrap_or(0x3F),
                            u8::from_str_radix(h.get(2..4).unwrap_or("6F"), 16).unwrap_or(0x6F),
                            u8::from_str_radix(h.get(4..6).unwrap_or("B5"), 16).unwrap_or(0xB5),
                        )
                    };
                    bool_row_inline(
                        ui,
                        id,
                        "MonochromeGradient",
                        "Gradient (light→dark)",
                        ctrl,
                        action,
                    );
                    property_row_keyed(ui, "Base color:", Some("MonochromeColor"), |ui| {
                        let (cr, cg, cb) = parse(&cur);
                        let (rect, _) =
                            ui.allocate_exact_size(egui::vec2(20.0, 14.0), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(rect, 2.0, Color32::from_rgb(cr, cg, cb));
                        ui.monospace(&cur);
                    });
                    let pal = cobolt_forms::paint::chart_palette_256();
                    let cell = 11.0_f32;
                    let n = 16usize;
                    let (grid_rect, resp) = ui.allocate_exact_size(
                        egui::vec2(cell * n as f32, cell * n as f32),
                        egui::Sense::click(),
                    );
                    let p = ui.painter_at(grid_rect);
                    let cur_rgb = parse(&cur);
                    // Solid colour cells (butted together, no rounding/padding).
                    for (i, c) in pal.iter().enumerate() {
                        let cx = (i % n) as f32;
                        let cy = (i / n) as f32;
                        let cell_rect = egui::Rect::from_min_size(
                            grid_rect.min + egui::vec2(cx * cell, cy * cell),
                            egui::vec2(cell, cell),
                        );
                        p.rect_filled(cell_rect, 0.0, *c);
                        if (c.r(), c.g(), c.b()) == cur_rgb {
                            p.rect_stroke(
                                cell_rect.shrink(1.5),
                                0.0,
                                egui::Stroke::new(2.0, Color32::BLACK),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                    // Internal 1px pure-white grid lines only (no outer border).
                    for k in 1..n {
                        let x = grid_rect.min.x + k as f32 * cell;
                        p.line_segment(
                            [
                                egui::pos2(x, grid_rect.min.y),
                                egui::pos2(x, grid_rect.max.y),
                            ],
                            egui::Stroke::new(1.0, Color32::WHITE),
                        );
                        let y = grid_rect.min.y + k as f32 * cell;
                        p.line_segment(
                            [
                                egui::pos2(grid_rect.min.x, y),
                                egui::pos2(grid_rect.max.x, y),
                            ],
                            egui::Stroke::new(1.0, Color32::WHITE),
                        );
                    }
                    if resp.clicked() {
                        if let Some(pos) = resp.interact_pointer_pos() {
                            let rel = pos - grid_rect.min;
                            let cx = (rel.x / cell).floor().clamp(0.0, (n - 1) as f32) as usize;
                            let cy = (rel.y / cell).floor().clamp(0.0, (n - 1) as f32) as usize;
                            if let Some(c) = pal.get(cy * n + cx) {
                                let hex = format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
                                action.set_props.push((
                                    id.to_owned(),
                                    "MonochromeColor".into(),
                                    PropValue::String(hex),
                                ));
                            }
                        }
                    }
                    ui.add_space(4.0);
                }

            }

            ControlType::BarChart
            | ControlType::LineChart
            | ControlType::PieChart
            | ControlType::AreaChart
            | ControlType::ScatterChart
            | ControlType::DonutChart
            | ControlType::RadarChart => {
                // ── Data Binding ──────────────────────────────────────────────
                section_header(ui, tr.sec_data_binding_table);
                // `text_row_hint` is a self-contained full-width row (label +
                // stretch field); it must NOT be wrapped in an egui::Grid, or every
                // field packs onto one line and forces horizontal scrolling.
                // DataSource: COBOL working-storage table item name
                let ds = ctrl
                    .get_prop("DataSource")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "DataSource",
                    &ds,
                    "Table item:",
                    "WS-SALES-TABLE",
                    action,
                );
                // Row count
                let dc = ctrl
                    .get_prop("DataCount")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "DataCount",
                    &dc,
                    "Row count item:",
                    "WS-SALES-COUNT",
                    action,
                );
                // Field for X labels
                let lf = ctrl
                    .get_prop("LabelField")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "LabelField",
                    &lf,
                    "Label field:",
                    "SALES-MONTH",
                    action,
                );
                // Y series fields (comma-separated)
                let vf = ctrl
                    .get_prop("ValueFields")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "ValueFields",
                    &vf,
                    "Value field(s):",
                    "SALES-AMOUNT,SALES-BUDGET",
                    action,
                );
                // Series display labels
                let sl = ctrl
                    .get_prop("SeriesLabels")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "SeriesLabels",
                    &sl,
                    "Series labels:",
                    "Actual,Budget",
                    action,
                );
                // Series colours (comma-separated): seeded on every chart and
                // offered nowhere until the property audit (2026-09-26).
                let sc = ctrl
                    .get_prop("SeriesColors")
                    .map(|v| v.as_str().to_owned())
                    .unwrap_or_default();
                text_row_hint(
                    ui,
                    &mut self.hints,
                    id,
                    "SeriesColors",
                    &sc,
                    "Series colours:",
                    "#4C9BE8,#E87A4C",
                    action,
                );

                // ── Type-specific ─────────────────────────────────────────────
                if matches!(ctrl.control_type, ControlType::BarChart) {
                    section_header(ui, tr.sec_bar_options);
                    bool_row_inline(ui, id, "Horizontal", "Horizontal bars", ctrl, action);
                    int_prop_row(
                        ui,
                        id,
                        "BarCornerRadius",
                        "Corner radius",
                        ctrl,
                        action,
                        0..=20,
                        None,
                        3,
                    );
                }
                if matches!(
                    ctrl.control_type,
                    ControlType::LineChart | ControlType::AreaChart
                ) {
                    section_header(ui, tr.sec_line_area_options);
                    bool_row_inline(ui, id, "Smooth", "Smooth curve", ctrl, action);
                    bool_row_inline(ui, id, "ShowPoints", "Show points", ctrl, action);
                    int_prop_row(
                        ui,
                        id,
                        "PointRadius",
                        "Point radius",
                        ctrl,
                        action,
                        0..=20,
                        None,
                        4,
                    );
                    if matches!(ctrl.control_type, ControlType::AreaChart) {
                        int_prop_row(
                            ui,
                            id,
                            "FillAlpha",
                            "Fill alpha (%)",
                            ctrl,
                            action,
                            0..=100,
                            Some("%"),
                            40,
                        );
                    }
                }
                if matches!(
                    ctrl.control_type,
                    ControlType::PieChart | ControlType::DonutChart
                ) {
                    section_header(ui, tr.sec_pie_options);
                    bool_row_inline(ui, id, "ShowLabels", "Show labels", ctrl, action);
                    combo_prop_row(
                        ui,
                        id,
                        "LabelFormat",
                        "Label format:",
                        ctrl,
                        action,
                        &["percent", "value", "label"],
                        "percent",
                    );
                    if matches!(ctrl.control_type, ControlType::DonutChart) {
                        int_prop_row(
                            ui,
                            id,
                            "InnerRadius",
                            "Inner radius (%)",
                            ctrl,
                            action,
                            10..=80,
                            Some("%"),
                            40,
                        );
                    }
                }
                if matches!(ctrl.control_type, ControlType::RadarChart) {
                    section_header(ui, tr.sec_radar_options);
                    int_prop_row(ui, id, "GridLevels", "Grid rings", ctrl, action, 1..=10, None, 5);
                    // The scale shared by every axis. Text rows, not integer
                    // ones: a scale of 0 to 1.5 is as likely as 0 to 100.
                    let min_v = ctrl
                        .get_prop("MinValue")
                        .map(|v| v.to_xml_string())
                        .unwrap_or_default();
                    text_row_hint(ui, &mut self.hints, id, "MinValue", &min_v, "Scale minimum:", "0", action);
                    let max_v = ctrl
                        .get_prop("MaxValue")
                        .map(|v| v.to_xml_string())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "MaxValue",
                        &max_v,
                        "Scale maximum (0 = auto):",
                        "100",
                        action,
                    );
                    bool_row_inline(ui, id, "ShowAxisValues", "Show ring values", ctrl, action);
                    // How the series itself is drawn: its fill, then its points.
                    int_prop_row(
                        ui,
                        id,
                        "FillOpacity",
                        "Fill opacity (%)",
                        ctrl,
                        action,
                        0..=100,
                        Some("%"),
                        35,
                    );
                    bool_row_inline(ui, id, "ShowPoints", "Show points", ctrl, action);
                    int_prop_row(ui, id, "PointRadius", "Point radius", ctrl, action, 0..=20, None, 3);
                }
                if matches!(ctrl.control_type, ControlType::ScatterChart) {
                    section_header(ui, tr.sec_scatter_options);
                    // Full-width row — outside the grid (see Data Binding note).
                    let bb = ctrl
                        .get_prop("BubbleField")
                        .map(|v| v.as_str().to_owned())
                        .unwrap_or_default();
                    text_row_hint(
                        ui,
                        &mut self.hints,
                        id,
                        "BubbleField",
                        &bb,
                        "Bubble size field:",
                        "SALES-VOLUME",
                        action,
                    );
                    int_prop_row(
                        ui,
                        id,
                        "BubbleScale",
                        "Max bubble (px)",
                        ctrl,
                        action,
                        4..=60,
                        None,
                        20,
                    );
                }

                ui.add_space(4.0);
                if !search_hides_extras() {
                    ui.label(RichText::new(
                        "Table binding:\n  INVOKE CHART1 SET-TABLE\n    USING WS-SALES-TABLE WS-SALES-COUNT\n\
                         \nDirect point:\n  INVOKE CHART1 ADD-POINT\n    USING 'January' WS-VALUE\n\
                         \n  INVOKE CHART1 CLEAR\n  INVOKE CHART1 REFRESH")
                        .small().color(Color32::GRAY).italics());
                }
                ui.add_space(4.0);
            }

            _ => {}
        }
    }

    // ── Form inspector ────────────────────────────────────────────────────────



    /// The Form's own Geometry section — position, size, and where the window
    /// opens. First section, mirroring `show_geometry_grid` for a control
    /// (operator, 2026-07-31): "as usual" a new section leads.
    ///
    /// `X`/`Y` are design-time coordinates; they are only ever APPLIED at
    /// launch when Start Position is `Custom`. Every other Start Position
    /// still shows them (a developer may want to stage a coordinate ahead of
    /// switching to Custom) but launch ignores them.
    fn show_form_geometry(&mut self, ui: &mut Ui, form: &Form, action: &mut InspectorAction, tr: &Tr) {
        section_header(ui, tr.sec_geometry);
        let mut x = form.x;
        property_row_keyed(ui, "X", Some("X"), |ui| {
            if ui.add(DragValue::new(&mut x).speed(1)).changed() {
                action.form_props.push(("X".into(), x.to_string()));
            }
        });
        let mut y = form.y;
        property_row_keyed(ui, "Y", Some("Y"), |ui| {
            if ui.add(DragValue::new(&mut y).speed(1)).changed() {
                action.form_props.push(("Y".into(), y.to_string()));
            }
        });
        let size_locked = self.form_size_locked;
        let mut w = form.width as i64;
        property_row_keyed(ui, tr.lbl_width, Some("Width"), |ui| {
            if ui
                .add_enabled(
                    !size_locked,
                    DragValue::new(&mut w).speed(1).range(64..=i64::from(cobolt_forms::model::FORM_MAX_SIZE)),
                )
                .changed()
            {
                action.form_props.push(("Width".into(), w.to_string()));
            }
        });
        let mut h = form.height as i64;
        property_row_keyed(ui, tr.lbl_height, Some("Height"), |ui| {
            if ui
                .add_enabled(
                    !size_locked,
                    DragValue::new(&mut h).speed(1).range(64..=i64::from(cobolt_forms::model::FORM_MAX_SIZE)),
                )
                .changed()
            {
                action.form_props.push(("Height".into(), h.to_string()));
            }
        });
        property_row_keyed(ui, tr.lbl_start_position, Some("StartPosition"), |ui| {
            let cur = form.start_position;
            egui::ComboBox::from_id_salt("form_start_position")
                .selected_text(start_position_label(cur, tr))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for opt in cobolt_forms::model::FormStartPosition::ALL {
                        if ui
                            .selectable_label(cur == opt, start_position_label(opt, tr))
                            .clicked()
                        {
                            action
                                .form_props
                                .push(("StartPosition".into(), opt.as_str().to_string()));
                        }
                    }
                });
        });
        if form.start_position != cobolt_forms::model::FormStartPosition::Custom {
            if !search_hides_extras() {
                ui.label(
                    RichText::new(tr.hint_start_position_ignores_xy)
                        .small()
                        .color(Color32::GRAY)
                        .italics(),
                );
            }
        }
        // The window's shape sits with its size. Its corners are the OS's
        // while it has a title bar, so the radius is offered only without one
        // (operator, 2026-10-03); the value is kept either way.
        if !form.title_visible {
            let mut r = form.corner_radius as i64;
            property_row_keyed(ui, tr.lbl_corner_radius, Some("CornerRadius"), |ui| {
                if ui
                    .add(DragValue::new(&mut r).speed(1).range(0..=255).suffix("px"))
                    .changed()
                {
                    action.form_props.push(("CornerRadius".into(), r.to_string()));
                }
            });
        }
        // How the window is sized and where it sits (operator, 2026-10-04).
        property_row_keyed(ui, tr.lbl_resizable, Some("Resizable"), |ui| {
            let mut v = form.resizable;
            if ui.checkbox(&mut v, "").changed() {
                action.form_props.push(("Resizable".into(), v.to_string()));
            }
        });
        let mut fill = form.screen_fill as i64;
        property_row_keyed(ui, tr.lbl_screen_fill, Some("ScreenFill"), |ui| {
            if ui.add(DragValue::new(&mut fill).speed(1).range(0..=100).suffix("%")).changed() {
                action.form_props.push(("ScreenFill".into(), fill.to_string()));
            }
        });
        property_row_keyed(ui, tr.lbl_dock_to_opener, Some("DockToOpener"), |ui| {
            let cur = form.dock_to_opener;
            egui::ComboBox::from_id_salt("form_dock_to_opener")
                .selected_text(cur.as_str())
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for opt in cobolt_forms::model::DockEdge::ALL {
                        if ui.selectable_label(cur == opt, opt.as_str()).clicked() {
                            action.form_props.push(("DockToOpener".into(), opt.as_str().to_string()));
                        }
                    }
                });
        });
        if form.dock_to_opener != cobolt_forms::model::DockEdge::None {
            let mut gap = form.dock_gap as i64;
            property_row_keyed(ui, tr.lbl_dock_gap, Some("DockGap"), |ui| {
                if ui.add(DragValue::new(&mut gap).speed(1).range(0..=400).suffix("px")).changed() {
                    action.form_props.push(("DockGap".into(), gap.to_string()));
                }
            });
            let mut len = form.dock_length as i64;
            property_row_keyed(ui, tr.lbl_dock_length, Some("DockLength"), |ui| {
                if ui.add(DragValue::new(&mut len).speed(1).range(0..=100).suffix("%")).changed() {
                    action.form_props.push(("DockLength".into(), len.to_string()));
                }
            });
        }
        // WASM-017 R2 — how many copies of the form a browser module holds.
        // The row shows the default it would get while unset; a stored value
        // out of range is shown as it is, with the Build's refusal beside it.
        if self.web_project {
            let range = cobolt_forms::model::INSTANCES_RANGE;
            let mut n = i64::from(form.effective_instances(form.main_form));
            property_row_keyed(ui, tr.lbl_instances, Some("Instances"), |ui| {
                if ui
                    .add(DragValue::new(&mut n).speed(1).range(i64::from(*range.start())..=i64::from(*range.end())))
                    .changed()
                {
                    action.form_props.push(("Instances".into(), n.to_string()));
                }
            });
            let bad = form.instances_problem().is_some();
            if bad || !search_hides_extras() {
                let hint = if bad {
                    tr.msg_instances_out_of_range.replacen("{}", &form.name, 1)
                } else {
                    tr.lbl_instances_hint.to_owned()
                };
                ui.label(RichText::new(hint).small().color(Color32::GRAY).italics());
            }
        }
    }

    /// WASM-005 R14, R16 — on a web or mobile form a control that works through the backend
    /// names its backend configuration and who may call it. A desktop form never shows (or
    /// writes) these rows, so a `.cfrm` is saved exactly as before.
    /// WASM-007 R2, R14: the control's CSS class names and its inline CSS, on a web or mobile form
    /// only. The inline CSS is checked as a declaration list as it is typed; its findings show under it.
    /// An empty value removes the property (`designer::apply_structural_prop`).
    fn show_css_section(&mut self, ui: &mut Ui, ctrl: &Control, id: &str, action: &mut InspectorAction, tr: &Tr) {
        if !self.web_project {
            return;
        }
        section_header(ui, tr.sec_css);
        let class = ctrl.get_prop("CssClass").map(|v| v.as_str().to_owned()).unwrap_or_default();
        text_row_hint(ui, &mut self.hints, id, "CssClass", &class, tr.lbl_css_class, "", action);
        let style = ctrl.get_prop("CssStyle").map(|v| v.as_str().to_owned()).unwrap_or_default();
        let buf_key = format!("{id}-CssStyle");
        let wid = egui::Id::new(&buf_key);
        let buf = self.text_bufs.entry(buf_key).or_insert_with(|| style.clone());
        if *buf != style && !ui.memory(|m| m.has_focus(wid)) {
            *buf = style.clone();
        }
        property_row_keyed(ui, tr.lbl_css_style, Some("CssStyle"), |ui| {
            let resp = ui.add(
                egui::TextEdit::multiline(buf)
                    .id(wid)
                    .desired_rows(3)
                    .font(egui::TextStyle::Monospace)
                    .desired_width(ui.available_width()),
            );
            if resp.lost_focus() && *buf != style {
                action.set_props.push((id.to_owned(), "CssStyle".to_owned(), PropValue::String(buf.clone())));
            }
        });
        let findings = cobolt_forms::stylesheet_lint::lint_declarations(buf, &cobolt_forms::stylesheet_lint::Options::default());
        for d in &findings {
            let color = match d.severity() {
                cobolt_forms::stylesheet_lint::Severity::Error => Color32::from_rgb(0xE5, 0x48, 0x4D),
                cobolt_forms::stylesheet_lint::Severity::Warning => Color32::from_rgb(0xD9, 0x9A, 0x2B),
            };
            ui.label(RichText::new(super::stylesheet_modal::lint_line(tr, d)).small().color(color));
        }
        ui.add_space(4.0);
    }

    fn show_backend_section(&mut self, ui: &mut Ui, ctrl: &Control, id: &str, action: &mut InspectorAction, tr: &Tr) {
        use cobolt_forms::web_class::{backend_config, uses_backend, BACKEND_CONFIG, BACKEND_ROLES, DEFAULT_BACKEND_ROLES};
        if !self.web_project || !uses_backend(&ctrl.control_type) {
            return;
        }
        section_header(ui, tr.sec_backend);
        let config = backend_config(ctrl);
        text_row_hint(ui, &mut self.hints, id, BACKEND_CONFIG, &config, tr.lbl_backend_config, "", action);
        let roles = ctrl.get_prop(BACKEND_ROLES).map(|v| v.as_str().to_owned()).unwrap_or_default();
        text_row_hint(ui, &mut self.hints, id, BACKEND_ROLES, &roles, tr.lbl_backend_roles, DEFAULT_BACKEND_ROLES, action);
        if !search_hides_extras() {
            for hint in [tr.lbl_backend_config_hint, tr.lbl_backend_roles_hint] {
                ui.label(RichText::new(hint).small().color(Color32::GRAY).italics());
            }
        }
        // WASM-005 T12: what a Viewer's upload slot takes. Written only when set here,
        // so a Viewer on a desktop form never carries them.
        if ctrl.control_type == ControlType::Viewer {
            use cobolt_forms::web_class::{ALLOWED_EXTENSIONS, MAXIMUM_FILE_SIZE_KB};
            let exts = ctrl.get_prop(ALLOWED_EXTENSIONS).map(|v| v.as_str().to_owned()).unwrap_or_default();
            let placeholder = cobolt_forms::viewer::RENDERED_EXTENSIONS;
            text_row_hint(ui, &mut self.hints, id, ALLOWED_EXTENSIONS, &exts, tr.lbl_viewer_open_extensions, placeholder, action);
            let default_kb = cobolt_forms::viewer::DEFAULT_MAXIMUM_FILE_SIZE_KB;
            int_prop_row(ui, id, MAXIMUM_FILE_SIZE_KB, tr.lbl_viewer_open_max_size, ctrl, action, 1..=1_048_576, Some(" KB"), default_kb);
            if !search_hides_extras() {
                ui.label(RichText::new(tr.lbl_viewer_open_hint).small().color(Color32::GRAY).italics());
            }
        }
        ui.add_space(4.0);
    }

    /// The inspector of a layer (spec 091 R15, R16, R24): its `Name` and the
    /// form's own background properties, with the same meaning and ranges — and
    /// nothing else. No `CornerRadius` and no window property (R16), no `Visible`
    /// (a state of the running program and a design aid, never saved — R35), and no
    /// events or procedures (Q9).
    fn show_layer(&mut self, ui: &mut Ui, layer: &cobolt_forms::Layer, action: &mut InspectorAction, tr: &Tr) {
        self.property_split = self.property_split.clamp(72.0, ui.available_width().max(72.0));
        ui.data_mut(|d| d.insert_temp(property_split_id(), self.property_split));
        let b = &layer.backdrop;
        section_header(ui, tr.sec_layer);

        // Name: renamed throughout the form on commit, so every reference follows.
        let name_key = "layer-Name".to_owned();
        let name_wid = egui::Id::new(&name_key);
        let buf = self.form_bufs.entry(name_key).or_insert(layer.name.clone());
        if *buf != layer.name && !ui.memory(|m| m.has_focus(name_wid)) {
            *buf = layer.name.clone();
        }
        property_row_keyed(ui, tr.lbl_name, Some("Name"), |ui| {
            if ui
                .add(egui::TextEdit::singleline(buf).id(name_wid).desired_width(ui.available_width()))
                .lost_focus()
                && *buf != layer.name
            {
                action.rename_layer = Some(buf.clone());
            }
        });

        // "Definition for AI": what this layer is for and when it is shown.
        {
            let salt = format!("layer-{}-Definition", layer.name);
            let buf = self.form_bufs.entry(salt.clone()).or_insert_with(|| layer.definition.clone());
            if let Some(text) = definition_row(ui, &salt, buf, &layer.definition, tr.lbl_definition_ai, tr.tip_def_ai_layer) {
                action.layer_props.push(("Definition".into(), text));
            }
        }

        section_header(ui, tr.sec_appearance);
        property_row_keyed(ui, tr.lbl_back_color, Some("BackgroundColor"), |ui| {
            let mut color = hex_to_color32(&b.color);
            if color_edit_button_closing(ui, &mut color).changed() {
                action.layer_props.push(("BackgroundColor".into(), color32_to_hex(color)));
            }
            ui.label(RichText::new(color32_to_hex(color)).monospace().small().color(Color32::GRAY));
        });
        property_row_keyed(ui, tr.lbl_gradient, Some("BackgroundGradientEnabled"), |ui| {
            let mut enabled = b.gradient_enabled;
            if ui.checkbox(&mut enabled, "").changed() {
                action.layer_props.push(("BackgroundGradientEnabled".into(), enabled.to_string()));
            }
        });
        if b.gradient_enabled {
            for (label, key, current) in [
                (tr.lbl_gradient_start, "BackgroundGradientStartColor", &b.gradient_start_color),
                (tr.lbl_gradient_end, "BackgroundGradientEndColor", &b.gradient_end_color),
            ] {
                property_row_keyed(ui, label, Some(key), |ui| {
                    let mut color = hex_to_color32(current);
                    if color_edit_button_closing(ui, &mut color).changed() {
                        action.layer_props.push((key.into(), color32_to_hex(color)));
                    }
                    ui.label(RichText::new(color32_to_hex(color)).monospace().small().color(Color32::GRAY));
                });
            }
            property_row_keyed(ui, tr.lbl_gradient_direction, Some("BackgroundGradientDirection"), |ui| {
                let current = b.gradient_direction.as_str();
                egui::ComboBox::from_id_salt("layer_background_gradient_direction")
                    .selected_text(current)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for direction in ["North", "NorthEast", "East", "SouthEast", "South", "SouthWest", "West", "NorthWest"] {
                            if ui.selectable_label(current == direction, direction).clicked() {
                                action.layer_props.push(("BackgroundGradientDirection".into(), direction.into()));
                            }
                        }
                    });
            });
        }
        property_row_keyed(ui, tr.lbl_transparency, Some("Transparency"), |ui| {
            let mut trans = b.transparency as i64;
            if ui.add(DragValue::new(&mut trans).speed(1).range(0..=100).suffix("%")).changed() {
                action.layer_props.push(("Transparency".into(), trans.to_string()));
            }
        });

        // Background image: a path, and a button to browse for one.
        {
            let vp = ui.ctx().viewport_id();
            let buf_key = format!("layer-BgImage:{vp:?}");
            let wid = egui::Id::new(&buf_key);
            let buf = self.form_bufs.entry(buf_key).or_insert(b.image.clone());
            if *buf != b.image && !ui.memory(|m| m.has_focus(wid)) {
                *buf = b.image.clone();
            }
            property_row_keyed(ui, tr.lbl_image_path, Some("BackgroundImage"), |ui| {
                let pick_k = format!("layer-BgImage-pick:{vp:?}");
                if ui.button("📂").on_hover_text(tr.tip_browse_image).clicked() {
                    crate::file_dialog::open_file(
                        ui.ctx(),
                        &pick_k,
                        "Images",
                        &["png", "jpg", "jpeg", "bmp", "gif", "ico", "webp", "svg"],
                    );
                }
                if crate::file_dialog::is_open(&pick_k) {
                    ui.ctx().request_repaint();
                }
                if let Some(Some(p)) = crate::file_dialog::take(&pick_k) {
                    let path_str = store_image_path(&p);
                    *buf = path_str.clone();
                    action.layer_props.push(("BackgroundImage".into(), path_str));
                }
                if ui
                    .add(egui::TextEdit::singleline(buf).id(wid).hint_text("/path/to/image.png").desired_width(ui.available_width()))
                    .lost_focus()
                    && *buf != b.image
                {
                    action.layer_props.push(("BackgroundImage".into(), buf.clone()));
                }
            });
        }
        property_row_keyed(ui, tr.lbl_img_mode, Some("BackgroundImageMode"), |ui| {
            let cur_mode = b.image_mode.as_str();
            egui::ComboBox::from_id_salt("layer_bgimage_mode")
                .selected_text(cur_mode)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for &opt in BgImageMode::all() {
                        if ui.selectable_label(cur_mode == opt, opt).clicked() {
                            action.layer_props.push(("BackgroundImageMode".into(), opt.to_owned()));
                        }
                    }
                });
        });
        if !search_hides_extras() {
            ui.label(
                RichText::new(tr.hint_layer_runtime.replacen("{}", &layer.name, 1))
                    .small()
                    .color(crate::contrast::ink(Color32::GRAY))
                    .italics(),
            );
        }
    }

    fn show_form(&mut self, ui: &mut Ui, form: &Form, action: &mut InspectorAction, tr: &Tr) {
        // The rows that change the form's size — Width and Height (below, in the
        // geometry section), the target device and the orientation — are read only
        // while a layer or `Non-Visuals` is the active tab (spec 091 R30, R57).
        let size_locked = self.form_size_locked;
        self.property_split = self
            .property_split
            .clamp(72.0, ui.available_width().max(72.0));
        ui.data_mut(|d| d.insert_temp(property_split_id(), self.property_split));

        match self.active_tab {
            InspectorTab::Visuals => {
                // Geometry is first, as it is for a control's own inspector
                // (`show_geometry_grid`) — the position/size facts a
                // developer reaches for before anything else.
                self.show_form_geometry(ui, form, action, tr);
                section_header(ui, tr.sec_form_props);
                property_row_keyed(ui, tr.lbl_name, Some("Name"), |ui| {
                    ui.label(&form.name);
                });
                property_row_keyed(ui, tr.lbl_size, Some("Size"), |ui| {
                    ui.label(format!("{} × {}", form.width, form.height));
                });

                // "Definition for AI": what this form is for, written for an AI agent.
                {
                    let buf = self.form_bufs.entry("form-Definition".to_owned()).or_insert_with(|| form.definition.clone());
                    if let Some(text) = definition_row(ui, "form-Definition", buf, &form.definition, tr.lbl_definition_ai, tr.tip_def_ai_form) {
                        action.form_props.push(("Definition".into(), text));
                    }
                }

                // ── Layout (spec 056) ─────────────────────────────────────────────────
                self.show_form_layout(ui, form, action, tr);

                // ── COBOL Structure (spec 005) ────────────────────────────────────────
                // List of sections + user procedures; clicking a row opens the popup
                // editor for that single block.
                section_header(ui, tr.sec_cobol_structure);
                use super::cobol_structure::{section_text, SECTIONS};
                for t in SECTIONS {
                    let kw = t.section_keyword().unwrap_or("");
                    let filled = section_text(form, t)
                        .map(|s| !s.trim().is_empty())
                        .unwrap_or(false);
                    let dot = if filled { "● " } else { "○ " };
                    property_row_keyed(ui, kw, Some(kw), |ui| {
                        if ui
                            .selectable_label(false, egui::RichText::new(dot).monospace())
                            .clicked()
                        {
                            action.cs_open = Some(t);
                        }
                    });
                }
                if !search_hides_extras() {
                    ui.label(egui::RichText::new(tr.cs_hint).weak().italics());
                }

                // ── WASM-009 R11: a web or mobile form may require sign-in ──────────
                if self.web_project {
                    let mut on = form.requires_sign_in;
                    property_row_keyed(ui, tr.form_requires_sign_in, Some("RequiresSignIn"), |ui| {
                        if ui.checkbox(&mut on, "").changed() {
                            action.form_props.push(("RequiresSignIn".into(), on.to_string()));
                        }
                    });
                }

                // ── CSS (WASM-007 R5): a web or mobile form's own stylesheet ─────────
                if self.web_project {
                    section_header(ui, tr.sec_css);
                    property_row_keyed(ui, tr.sec_css, Some("Stylesheet"), |ui| {
                        if ui.button(tr.btn_stylesheet).clicked() {
                            action.open_stylesheet = true;
                        }
                    });
                }

                // ── Target device ─────────────────────────────────────────────────────
                section_header(ui, tr.sec_target);
                property_row_keyed(ui, tr.lbl_target_label, Some("Target"), |ui| {
                    use super::designer::TARGET_PRESETS;
                    if size_locked {
                        ui.disable();
                    }

                    let cur = form.target.as_str();
                    // Show current selection + dimensions hint
                    let display = if cur == "Custom" {
                        crate::ui_text::txf("Custom ({}×{})", &[&form.width, &form.height])
                    } else {
                        // Find preset dims
                        TARGET_PRESETS
                            .iter()
                            .find(|(l, ..)| *l == cur)
                            .map(|(l, w, h)| format!("{l}  ({w}×{h})"))
                            .unwrap_or_else(|| cur.to_owned())
                    };
                    egui::ComboBox::from_id_salt("form_target_combo")
                        .selected_text(&display)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            // Group headers — rendered as disabled labels between items
                            let groups: &[(&str, &[&str])] = &[
                                ("— Custom —", &["Custom"]),
                                (
                                    "— Apple iPhone —",
                                    &[
                                        "iPhone 16 Pro Max",
                                        "iPhone 16 / 15 Pro",
                                        "iPhone 15 / 14",
                                        "iPhone SE (3rd gen)",
                                    ],
                                ),
                                (
                                    "— Apple iPad —",
                                    &[
                                        "iPad Pro 13\" (M4)",
                                        "iPad Pro 11\" (M4)",
                                        "iPad Air 13\" (M2)",
                                        "iPad (10th gen)",
                                        "iPad mini (7th gen)",
                                    ],
                                ),
                                (
                                    "— Apple Watch —",
                                    &[
                                        "Apple Watch Ultra 2 (49mm)",
                                        "Apple Watch Series 10 (46mm)",
                                        "Apple Watch Series 10 (42mm)",
                                    ],
                                ),
                                (
                                    "— Android Phone —",
                                    &[
                                        "Samsung Galaxy S24 Ultra",
                                        "Samsung Galaxy S24",
                                        "Google Pixel 9 Pro",
                                        "Android Phone (generic 1080p)",
                                    ],
                                ),
                                (
                                    "— Android Tablet —",
                                    &[
                                        "Samsung Galaxy Tab S9 Ultra",
                                        "Samsung Galaxy Tab S9",
                                        "Lenovo Tab P12",
                                        "Android Tablet (generic)",
                                    ],
                                ),
                                (
                                    "— Android SmartWatch —",
                                    &[
                                        "Samsung Galaxy Watch 7 (44mm)",
                                        "Samsung Galaxy Watch 7 (40mm)",
                                        "Wear OS (generic round)",
                                        "Wear OS (generic square)",
                                    ],
                                ),
                            ];
                            for (header, items) in groups {
                                ui.add_enabled(
                                    false,
                                    egui::Label::new(
                                        RichText::new(*header)
                                            .small()
                                            .color(Color32::from_rgb(140, 160, 200)),
                                    ),
                                );
                                for &item in *items {
                                    let dims = TARGET_PRESETS
                                        .iter()
                                        .find(|(l, ..)| *l == item)
                                        .map(|(_, w, h)| format!("  {w}×{h}"))
                                        .unwrap_or_default();
                                    let label = format!("{item}{dims}");
                                    if ui.selectable_label(cur == item, &label).clicked() {
                                        action.form_props.push(("Target".into(), item.to_owned()));
                                    }
                                }
                            }
                        });
                });
                property_row_keyed(ui, tr.lbl_orientation, Some("Orientation"), |ui| {
                    if size_locked {
                        ui.disable();
                    }
                    let portrait = form.width <= form.height;
                    ui.horizontal(|ui| {
                        // Icons, not words — a tall and a wide device outline;
                        // the words are the tooltips (operator, 2026-09-30).
                        let words = |t: &str| t.trim_start_matches(|c: char| !c.is_alphanumeric()).trim().to_owned();
                        if orientation_icon(ui, true, portrait).on_hover_text(words(tr.lbl_portrait)).clicked() && !portrait {
                            action
                                .form_props
                                .push(("Width".into(), form.height.to_string()));
                            action
                                .form_props
                                .push(("Height".into(), form.width.to_string()));
                        }
                        if orientation_icon(ui, false, !portrait).on_hover_text(words(tr.lbl_landscape)).clicked() && portrait {
                            action
                                .form_props
                                .push(("Width".into(), form.height.to_string()));
                            action
                                .form_props
                                .push(("Height".into(), form.width.to_string()));
                        }
                    });
                });

                // ── Window (spec 037) ────────────────────────────────────────────────
                section_header(ui, tr.sec_window);
                property_row_keyed(ui, tr.lbl_main_form, Some("MainForm"), |ui| {
                    let mut main = form.main_form;
                    // R3: the holder's checkbox is read-only — the role moves
                    // by checking MainForm on ANOTHER form, never by leaving
                    // the project without one.
                    let resp = ui.add_enabled(!form.main_form, egui::Checkbox::new(&mut main, ""));
                    if form.main_form {
                        resp.on_disabled_hover_text(tr.tip_main_form_locked);
                    } else if main {
                        action.form_props.push(("MainForm".into(), "true".into()));
                    }
                });
                if form.main_form {
                    // R9 — only the main form carries the taskbar icon.
                    const TB_ICON_KEY: &str = "form-TaskbarIcon";
                    let tb_wid = egui::Id::new(TB_ICON_KEY);
                    let tb_buf = self
                        .form_bufs
                        .entry(TB_ICON_KEY.into())
                        .or_insert(form.taskbar_icon.clone());
                    if *tb_buf != form.taskbar_icon && !ui.memory(|m| m.has_focus(tb_wid)) {
                        *tb_buf = form.taskbar_icon.clone();
                    }
                    property_row_keyed(ui, tr.lbl_taskbar_icon, Some("TaskbarIcon"), |ui| {
                        // Picked like the background image, and stored the
                        // same way, so a project-relative icon travels with
                        // the project. It was a bare text box.
                        let vp = ui.ctx().viewport_id();
                        let pick_k = format!("form-TaskbarIcon-pick:{vp:?}");
                        if ui.button("📂").on_hover_text(tr.tip_browse_icon).clicked() {
                            crate::file_dialog::open_file(
                                ui.ctx(),
                                &pick_k,
                                "Icons",
                                &["png", "ico", "jpg", "jpeg", "bmp"],
                            );
                        }
                        if crate::file_dialog::is_open(&pick_k) {
                            ui.ctx().request_repaint();
                        }
                        if let Some(Some(p)) = crate::file_dialog::take(&pick_k) {
                            let path_str = store_image_path(&p);
                            *tb_buf = path_str.clone();
                            action.form_props.push(("TaskbarIcon".into(), path_str));
                        }
                        if ui
                            .add(
                                egui::TextEdit::singleline(tb_buf)
                                    .id(tb_wid)
                                    .desired_width(ui.available_width()),
                            )
                            .lost_focus()
                        {
                            action
                                .form_props
                                .push(("TaskbarIcon".into(), tb_buf.clone()));
                        }
                    });

                    // ── 049 R39 — the shell MenuPane's background (Q7: it
                    // lives on the main form, the shell's owner). ─────────────
                    // Only a main form with a SideMenu has a shell, so only
                    // there do these rows paint anything.
                    if form.has_side_menu() {
                    property_row_keyed(ui, tr.lbl_menu_pane_bg, Some("MenuPaneCustom"), |ui| {
                        let mut custom = form.menu_pane_background.is_some();
                        if ui
                            .checkbox(&mut custom, "")
                            .on_hover_text(tr.tip_menu_pane_bg)
                            .changed()
                        {
                            action
                                .form_props
                                .push(("MenuPaneCustom".into(), custom.to_string()));
                        }
                    });
                    if let Some(mp) = &form.menu_pane_background {
                        property_row_keyed(ui, tr.lbl_back_color, Some("MenuPaneColor"), |ui| {
                            let mut color = hex_to_color32(&mp.color);
                            if color_edit_button_closing(ui, &mut color).changed() {
                                action
                                    .form_props
                                    .push(("MenuPaneColor".into(), color32_to_hex(color)));
                            }
                            ui.label(
                                RichText::new(color32_to_hex(color))
                                    .monospace()
                                    .small()
                                    .color(Color32::GRAY),
                            );
                        });
                        property_row_keyed(ui, tr.lbl_gradient, Some("MenuPaneGradientEnabled"), |ui| {
                            let mut enabled = mp.gradient_enabled;
                            if ui.checkbox(&mut enabled, "").changed() {
                                action.form_props.push((
                                    "MenuPaneGradientEnabled".into(),
                                    enabled.to_string(),
                                ));
                            }
                        });
                        if mp.gradient_enabled {
                            property_row_keyed(ui, tr.lbl_gradient_start, Some("MenuPaneGradientStartColor"), |ui| {
                                let mut color = hex_to_color32(&mp.gradient_start_color);
                                if color_edit_button_closing(ui, &mut color).changed() {
                                    action.form_props.push((
                                        "MenuPaneGradientStartColor".into(),
                                        color32_to_hex(color),
                                    ));
                                }
                            });
                            property_row_keyed(ui, tr.lbl_gradient_end, Some("MenuPaneGradientEndColor"), |ui| {
                                let mut color = hex_to_color32(&mp.gradient_end_color);
                                if color_edit_button_closing(ui, &mut color).changed() {
                                    action.form_props.push((
                                        "MenuPaneGradientEndColor".into(),
                                        color32_to_hex(color),
                                    ));
                                }
                            });
                            property_row_keyed(ui, tr.lbl_gradient_direction, Some("MenuPaneGradientDirection"), |ui| {
                                let current = mp.gradient_direction.as_str();
                                egui::ComboBox::from_id_salt("menu-pane-grad-dir")
                                    .selected_text(current)
                                    .width(ui.available_width())
                                    .show_ui(ui, |ui| {
                                        for direction in [
                                            "North",
                                            "NorthEast",
                                            "East",
                                            "SouthEast",
                                            "South",
                                            "SouthWest",
                                            "West",
                                            "NorthWest",
                                        ] {
                                            if ui
                                                .selectable_label(
                                                    current == direction,
                                                    direction,
                                                )
                                                .clicked()
                                            {
                                                action.form_props.push((
                                                    "MenuPaneGradientDirection".into(),
                                                    direction.into(),
                                                ));
                                            }
                                        }
                                    });
                            });
                        }
                        property_row_keyed(ui, tr.lbl_transparency, Some("MenuPaneTransparency"), |ui| {
                            let mut trans = mp.transparency as i64;
                            if ui
                                .add(
                                    DragValue::new(&mut trans)
                                        .speed(1)
                                        .range(0..=100)
                                        .suffix("%"),
                                )
                                .changed()
                            {
                                action
                                    .form_props
                                    .push(("MenuPaneTransparency".into(), trans.to_string()));
                            }
                        });
                        const MP_IMG_KEY: &str = "form-MenuPaneImage";
                        let mp_wid = egui::Id::new(MP_IMG_KEY);
                        let mp_buf = self
                            .form_bufs
                            .entry(MP_IMG_KEY.into())
                            .or_insert(mp.image.clone());
                        if *mp_buf != mp.image && !ui.memory(|m| m.has_focus(mp_wid)) {
                            *mp_buf = mp.image.clone();
                        }
                        property_row_keyed(ui, tr.lbl_image_path, Some("MenuPaneImage"), |ui| {
                            if ui
                                .add(
                                    egui::TextEdit::singleline(mp_buf)
                                        .id(mp_wid)
                                        .hint_text("/path/to/image.png")
                                        .desired_width(ui.available_width()),
                                )
                                .lost_focus()
                            {
                                action
                                    .form_props
                                    .push(("MenuPaneImage".into(), mp_buf.clone()));
                            }
                        });
                        property_row_keyed(ui, tr.lbl_img_mode, Some("MenuPaneImageMode"), |ui| {
                            let cur_mode = mp.image_mode.as_str();
                            egui::ComboBox::from_id_salt("menu-pane-img-mode")
                                .selected_text(cur_mode)
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for &opt in BgImageMode::all() {
                                        if ui.selectable_label(cur_mode == opt, opt).clicked() {
                                            action
                                                .form_props
                                                .push(("MenuPaneImageMode".into(), opt.to_owned()));
                                        }
                                    }
                                });
                        });
                    }
                    } // has_side_menu
                }

                // ── 049 R1/R5 — how the form may be loaded. The main form owns
                // the window, so its format is pinned to Standalone. ─────────
                property_row_keyed(ui, tr.lbl_form_format, Some("FormFormat"), |ui| {
                    if form.main_form {
                        ui.add_enabled(
                            false,
                            egui::Button::new(
                                cobolt_forms::model::FormFormat::Standalone.as_str(),
                            ),
                        )
                        .on_disabled_hover_text(tr.tip_form_format_main);
                    } else {
                        let cur = form.form_format.as_str();
                        egui::ComboBox::from_id_salt("form-format")
                            .selected_text(cur)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for opt in ["Standalone", "Embedded", "Both"] {
                                    if ui.selectable_label(cur == opt, opt).clicked() && cur != opt
                                    {
                                        action
                                            .form_props
                                            .push(("FormFormat".into(), opt.to_owned()));
                                    }
                                }
                            });
                    }
                });

                // ── 049 R36 — window-only rows are inapplicable while the form
                // is Embedded (the TaskbarIcon main-only treatment, extended).
                let win_rows_enabled =
                    form.form_format != cobolt_forms::model::FormFormat::Embedded;
                if !win_rows_enabled {
                    ui.label(
                        RichText::new(tr.tip_embedded_inapplicable)
                            .small()
                            .italics()
                            .color(Color32::GRAY),
                    );
                }
                rows_enabled(ui, win_rows_enabled, |ui| {
                    property_row_keyed(ui, tr.lbl_can_minimize, Some("CanMinimize"), |ui| {
                        let mut v = form.can_minimize;
                        if ui.checkbox(&mut v, "").changed() {
                            action
                                .form_props
                                .push(("CanMinimize".into(), v.to_string()));
                        }
                    });
                    property_row_keyed(ui, tr.lbl_can_maximize, Some("CanMaximize"), |ui| {
                        let mut v = form.can_maximize;
                        if ui.checkbox(&mut v, "").changed() {
                            action
                                .form_props
                                .push(("CanMaximize".into(), v.to_string()));
                        }
                    });
                    property_row_keyed(ui, tr.lbl_window_state, Some("WindowState"), |ui| {
                        let cur = form.window_state.as_str();
                        egui::ComboBox::from_id_salt("form-window-state")
                            .selected_text(cur)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for opt in ["Normal", "Minimized", "Maximized"] {
                                    if ui.selectable_label(cur == opt, opt).clicked() && cur != opt
                                    {
                                        action
                                            .form_props
                                            .push(("WindowState".into(), opt.to_owned()));
                                    }
                                }
                            });
                    });
                    property_row_keyed(ui, tr.lbl_full_screen, Some("FullScreen"), |ui| {
                        let mut v = form.full_screen;
                        if ui.checkbox(&mut v, "").changed() {
                            action
                                .form_props
                                .push(("FullScreen".into(), v.to_string()));
                        }
                    });
                    property_row_keyed(ui, tr.lbl_title_visible, Some("TitleVisible"), |ui| {
                        let mut v = form.title_visible;
                        if ui.checkbox(&mut v, "").changed() {
                            action
                                .form_props
                                .push(("TitleVisible".into(), v.to_string()));
                        }
                    });
                });
                // 051 R19/R28 — how this form's own face looks while a Sync
                // (modal) child of its own blocks it. Applies regardless of
                // FormFormat: a ContentPane occupant has no window of its own
                // but can still open a modal child, and it is exactly that
                // form's own appearance that must dim underneath it.
                property_row_keyed(ui, tr.lbl_modal_overlay_style, Some("ModalOverlayStyle"), |ui| {
                    let cur = form.modal_overlay_style.as_str();
                    // The STORED value (.cfrm attribute, COBOL-visible
                    // me::/super:: property) stays the English enum spelling
                    // in every language — only the label shown here is
                    // translated, same discipline as every other in-app
                    // string.
                    let opts = [
                        ("None", tr.val_modal_overlay_none),
                        ("SemiTransparent", tr.val_modal_overlay_semi_transparent),
                        ("Greyed", tr.val_modal_overlay_greyed),
                    ];
                    let cur_label = opts
                        .iter()
                        .find(|(v, _)| *v == cur)
                        .map(|(_, l)| *l)
                        .unwrap_or(cur);
                    egui::ComboBox::from_id_salt("modal-overlay-style")
                        .selected_text(cur_label)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for (opt, label) in opts {
                                if ui.selectable_label(cur == opt, label).clicked() && cur != opt {
                                    action
                                        .form_props
                                        .push(("ModalOverlayStyle".into(), opt.to_owned()));
                                }
                            }
                        });
                });
                // 038 R3 — play the PROJECT's window effects, or open/close
                // instantly. Forms never choose effects, only this on/off.
                property_row_keyed(ui, tr.lbl_window_effects, Some("WindowEffects"), |ui| {
                    let mut v = form.window_effects;
                    if ui.checkbox(&mut v, "").changed() {
                        action
                            .form_props
                            .push(("WindowEffects".into(), v.to_string()));
                    }
                });

                // ── Appearance ────────────────────────────────────────────────────────
                section_header(ui, tr.sec_appearance);
                const TITLE_KEY: &str = "form-Title";
                let title_wid = egui::Id::new(TITLE_KEY);
                let title_buf = self
                    .form_bufs
                    .entry(TITLE_KEY.into())
                    .or_insert(form.title.clone());
                if *title_buf != form.title && !ui.memory(|m| m.has_focus(title_wid)) {
                    *title_buf = form.title.clone();
                }
                property_row_keyed(ui, tr.lbl_title, Some("Title"), |ui| {
                    if ui
                        .add(
                            egui::TextEdit::singleline(title_buf)
                                .id(title_wid)
                                .desired_width(ui.available_width()),
                        )
                        .lost_focus()
                    {
                        action.form_props.push(("Title".into(), title_buf.clone()));
                    }
                });
                property_row_keyed(ui, tr.lbl_back_color, Some("BackgroundColor"), |ui| {
                    let hex = format!("#{}", form.background_color.trim_start_matches('#'));
                    let mut color = hex_to_color32(&hex);
                    if color_edit_button_closing(ui, &mut color).changed() {
                        action
                            .form_props
                            .push(("BackgroundColor".into(), color32_to_hex(color)));
                    }
                    ui.label(
                        RichText::new(color32_to_hex(color))
                            .monospace()
                            .small()
                            .color(Color32::GRAY),
                    );
                });
                property_row_keyed(ui, "Background gradient", Some("BackgroundGradientEnabled"), |ui| {
                    let mut enabled = form.background_gradient_enabled;
                    if ui.checkbox(&mut enabled, "").changed() {
                        action
                            .form_props
                            .push(("BackgroundGradientEnabled".into(), enabled.to_string()));
                    }
                });
                if form.background_gradient_enabled {
                    property_row_keyed(ui, "Gradient start", Some("BackgroundGradientStartColor"), |ui| {
                        let mut color = hex_to_color32(&form.background_gradient_start_color);
                        if color_edit_button_closing(ui, &mut color).changed() {
                            action.form_props.push((
                                "BackgroundGradientStartColor".into(),
                                color32_to_hex(color),
                            ));
                        }
                        ui.label(
                            RichText::new(color32_to_hex(color))
                                .monospace()
                                .small()
                                .color(Color32::GRAY),
                        );
                    });
                    property_row_keyed(ui, "Gradient end", Some("BackgroundGradientEndColor"), |ui| {
                        let mut color = hex_to_color32(&form.background_gradient_end_color);
                        if color_edit_button_closing(ui, &mut color).changed() {
                            action
                                .form_props
                                .push(("BackgroundGradientEndColor".into(), color32_to_hex(color)));
                        }
                        ui.label(
                            RichText::new(color32_to_hex(color))
                                .monospace()
                                .small()
                                .color(Color32::GRAY),
                        );
                    });
                    property_row_keyed(ui, "Gradient direction", Some("BackgroundGradientDirection"), |ui| {
                        let current = form.background_gradient_direction.as_str();
                        egui::ComboBox::from_id_salt("form_background_gradient_direction")
                            .selected_text(current)
                            .width(ui.available_width())
                            .show_ui(ui, |ui| {
                                for direction in [
                                    "North",
                                    "NorthEast",
                                    "East",
                                    "SouthEast",
                                    "South",
                                    "SouthWest",
                                    "West",
                                    "NorthWest",
                                ] {
                                    if ui
                                        .selectable_label(current == direction, direction)
                                        .clicked()
                                    {
                                        action.form_props.push((
                                            "BackgroundGradientDirection".into(),
                                            direction.into(),
                                        ));
                                    }
                                }
                            });
                    });
                }
                property_row_keyed(ui, tr.lbl_transparency, Some("Transparency"), |ui| {
                    let mut trans = form.transparency as i64;
                    if ui
                        .add(
                            DragValue::new(&mut trans)
                                .speed(1)
                                .range(0..=100)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        action
                            .form_props
                            .push(("Transparency".into(), trans.to_string()));
                    }
                });
                property_row_keyed(ui, tr.lbl_grid_size, Some("GridSize"), |ui| {
                    let mut gs = form.grid_size as i64;
                    if ui
                        .add(DragValue::new(&mut gs).speed(1).range(4..=64).suffix("px"))
                        .changed()
                    {
                        action.form_props.push(("GridSize".into(), gs.to_string()));
                    }
                });
                property_row_keyed(ui, tr.lbl_snap_to_grid, Some("SnapToGrid"), |ui| {
                    let mut snapping = form.snap_to_grid;
                    if ui.checkbox(&mut snapping, "").changed() {
                        action.form_props.push((
                            "SnapToGrid".into(),
                            if snapping { "true" } else { "false" }.to_string(),
                        ));
                    }
                });
                // The FORM THEME, from the published catalog (spec 007/047):
                // Liquid Glass, Elegance, then any discovered asset pack. This
                // row used to offer the four GLASS STYLES under the name
                // "Theme" and clear the theme id on every pick — so Elegance,
                // though built and shipped, could not be selected at all.
                // 050 R19 — resolved against the PROJECT default, so a form with
                // no override of its own shows the theme it actually renders
                // with. This passed `None`, so a form inheriting a themed
                // project reported Liquid Glass while painting as something
                // else.
                let project_default = crate::theme_ui::project_default(ui.ctx());
                let cur_id = cobolt_forms::theme::resolve_theme_id(
                    form.theme.as_deref(),
                    project_default.as_deref(),
                );
                let inherited = form.theme.as_deref().unwrap_or("").trim().is_empty()
                    && project_default.is_some();
                let self_contained = crate::theme_ui::is_self_contained(ui.ctx(), &cur_id);
                property_row_keyed(ui, tr.lbl_theme, Some("Theme"), |ui| {
                    let choices = crate::theme_ui::choices(ui.ctx());
                    let cur_name = choices
                        .iter()
                        .find(|c| c.id == cur_id)
                        .map(|c| c.display_name.clone())
                        .unwrap_or_else(|| cur_id.clone());
                    let shown = if inherited {
                        format!("{cur_name} {}", tr.theme_inherited)
                    } else {
                        cur_name
                    };
                    egui::ComboBox::from_id_salt("form_theme")
                        .selected_text(shown)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for c in &choices {
                                if ui.selectable_label(cur_id == c.id, &c.display_name).clicked() {
                                    // Liquid Glass is the default, and an empty
                                    // id IS the default — so it stays empty
                                    // rather than writing a redundant override.
                                    let write = if c.id == cobolt_forms::theme::LIQUID_GLASS {
                                        String::new()
                                    } else {
                                        c.id.clone()
                                    };
                                    action.form_props.push(("Theme".into(), write));
                                }
                            }
                        });
                });
                // `UseThemeBackground`: honoured by the designer and every host,
                // and settable from COBOL, but the pane had no row for it, so a
                // developer could not turn it on here (property audit,
                // 2026-09-26).
                property_row_keyed(ui, tr.lbl_use_theme_background, Some("UseThemeBackground"), |ui| {
                    let mut on = form.use_theme_background;
                    if ui
                        .checkbox(&mut on, "")
                        .on_hover_text(tr.tip_use_theme_background)
                        .changed()
                    {
                        action.form_props.push(("UseThemeBackground".into(), on.to_string()));
                    }
                });
                // The glass STYLE is its own choice and no longer cleared by
                // picking a theme — the two were one control, so setting either
                // silently discarded the other.
                //
                // 050 R17 — and it is DISABLED under a theme that owns the whole
                // look, with a hint saying why. Offering four options that
                // change nothing on screen is how the leak stayed invisible: the
                // developer picked Neumorphic, saw no relief, and had no way to
                // tell whether the theme was ignoring it or the IDE was broken.
                property_row_keyed(ui, tr.lbl_glass_style, Some("GlassStyle"), |ui| {
                    let cur = form.glass_style.as_str();
                    let resp = ui
                        .add_enabled_ui(!self_contained, |ui| {
                            egui::ComboBox::from_id_salt("form_glass_style")
                                .selected_text(cur)
                                .width(ui.available_width())
                                .show_ui(ui, |ui| {
                                    for opt in &[
                                        "Classic",
                                        "Enhanced",
                                        "Neumorphic Light",
                                        "Neumorphic Dark",
                                    ] {
                                        if ui.selectable_label(cur == *opt, *opt).clicked() {
                                            action
                                                .form_props
                                                .push(("GlassStyle".into(), opt.to_string()));
                                        }
                                    }
                                });
                        })
                        .response;
                    if self_contained {
                        resp.on_hover_text(tr.hint_theme_owns_look);
                    }
                });

                // ── Background image (continues the Appearance section) ───────────────
                {
                    // Namespace the buffer, widget id, and file-dialog key by viewport
                    // so the in-window inspector and a detached Designer window (each a
                    // separate egui viewport) don't share state — otherwise whichever
                    // renders first in the frame steals the picker's result and the
                    // path never lands on the window the user clicked in.
                    let vp = ui.ctx().viewport_id();
                    let buf_key = format!("form-BgImage:{vp:?}");
                    let wid = egui::Id::new(&buf_key);
                    let buf = self
                        .form_bufs
                        .entry(buf_key)
                        .or_insert(form.background_image.clone());
                    if *buf != form.background_image && !ui.memory(|m| m.has_focus(wid)) {
                        *buf = form.background_image.clone();
                    }
                    property_row_keyed(ui, tr.lbl_image_path, Some("BackgroundImage"), |ui| {
                        let pick_k = format!("form-BgImage-pick:{vp:?}");
                        if ui.button("📂").on_hover_text(tr.tip_browse_image).clicked() {
                            crate::file_dialog::open_file(
                                ui.ctx(),
                                &pick_k,
                                "Images",
                                &["png", "jpg", "jpeg", "bmp", "gif", "ico", "webp", "svg"],
                            );
                        }
                        if crate::file_dialog::is_open(&pick_k) {
                            ui.ctx().request_repaint();
                        }
                        if let Some(Some(p)) = crate::file_dialog::take(&pick_k) {
                            let path_str = store_image_path(&p);
                            *buf = path_str.clone();
                            action.form_props.push(("BackgroundImage".into(), path_str));
                        }
                        if ui
                            .add(
                                egui::TextEdit::singleline(buf)
                                    .id(wid)
                                    .hint_text("/path/to/image.png")
                                    .desired_width(ui.available_width()),
                            )
                            .lost_focus()
                        {
                            action
                                .form_props
                                .push(("BackgroundImage".into(), buf.clone()));
                        }
                    });
                }
                property_row_keyed(ui, tr.lbl_img_mode, Some("BgImageMode"), |ui| {
                    let cur_mode = form.bg_image_mode.as_str();
                    egui::ComboBox::from_id_salt("form_bgimage_mode")
                        .selected_text(cur_mode)
                        .width(ui.available_width())
                        .show_ui(ui, |ui| {
                            for &opt in BgImageMode::all() {
                                if ui.selectable_label(cur_mode == opt, opt).clicked() {
                                    action
                                        .form_props
                                        .push(("BgImageMode".into(), opt.to_owned()));
                                }
                            }
                        });
                });
                if !search_hides_extras() {
                    ui.label(
                        RichText::new(tr.hint_img_modes)
                        .small()
                        .color(Color32::GRAY)
                        .italics(),
                    );
                }

                // Width/Height now live in the Geometry section at the top
                // of this tab (`show_form_geometry`), alongside X/Y and Start
                // Position — moved there, not duplicated (operator,
                // 2026-07-31).
            }
            InspectorTab::Events => {
                // ── Form-level Events ─────────────────────────────────────────────────
                section_header(ui, tr.sec_form_events);
                if !search_hides_extras() {
                    ui.label(
                        RichText::new(tr.hint_click_event)
                            .small()
                            .color(crate::contrast::ink(Color32::GRAY))
                            .italics(),
                    );
                    ui.add_space(4.0);
                }

                // All supported form events, grouped by category (collapsible). A group
                // that has any handler-with-code starts expanded; others collapsed.
                for &(group, events) in cobolt_forms::model::FORM_EVENT_GROUPS {
                    // How many of the group's events carry code: shown beside its name,
                    // "Lifecycle (1)", so a closed group still says what is inside it
                    // (operator, 2026-10-18).
                    let with_code = events
                        .iter()
                        .filter(|ev| form.form_events.iter().any(|e| e.event == **ev && e.has_code()))
                        .count();
                    let any_code = with_code > 0;
                    // The rows of one group. While a search is in force they
                    // are drawn flat — a collapsed group would hide the very
                    // event being looked for — and the group's name is
                    // searched with them; otherwise inside the group's header.
                    let mut rows = |ui: &mut Ui| {
                        for &ev_name in events {
                            let binding = form.form_events.iter().find(|e| e.event == ev_name);
                            let has_code = binding.map(|e| e.has_code()).unwrap_or(false);
                            let lines = binding.map(|e| e.code_line_count()).unwrap_or(0);

                            property_row(ui, ev_name, |ui| {
                                let dot_color = if has_code {
                                    crate::contrast::ink(Color32::from_rgb(100, 220, 100))
                                } else {
                                    crate::contrast::ink(Color32::from_rgb(120, 120, 120))
                                };
                                ui.label(
                                    RichText::new(if has_code { "●" } else { "○" })
                                        .color(dot_color),
                                );
                                let lbl = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(crate::ui_text::tx("Edit"))
                                                .color(crate::contrast::ink(Color32::from_rgb(200, 200, 100))),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                    .on_hover_text(tr.hint_dblclick_event);
                                if has_code {
                                    ui.label(
                                        RichText::new(format!("({lines} {})", tr.hint_lines))
                                            .small()
                                            .color(crate::contrast::ink(Color32::GRAY)),
                                    );
                                }

                                // ctrl_id = "" signals form-level event to the designer.
                                if lbl.double_clicked() {
                                    action.open_event_in_code =
                                        Some((String::new(), ev_name.to_string()));
                                } else if lbl.clicked() {
                                    action.open_event_editor =
                                        Some((String::new(), ev_name.to_string()));
                                }
                            });
                        }
                    };
                    if search_active() {
                        search_subsection(group);
                        rows(ui);
                    } else {
                        // The id is the group's, not its title's: the count changes, the
                        // group stays open or closed as the user left it.
                        egui::CollapsingHeader::new(
                            RichText::new(format!("{} ({})", crate::ui_text::tx(group), with_code))
                                .strong()
                                .color(crate::contrast::ink(Color32::from_gray(170))),
                        )
                        .id_salt(format!("form-evgrp-{group}"))
                        .default_open(any_code)
                        .show(ui, |ui| rows(ui));
                    }
                }

                // ── Retired events that STILL CARRY CODE ────────────────────
                //
                // The catalogue above is what the designer offers today, and
                // events leave it: nine were retired on 2026-09-06 because
                // nothing could ever fire them. A form saved earlier may hold a
                // handler for one, and listing only the catalogue would leave
                // that code in the `.cfrm`, still generated, and INVISIBLE to
                // the person who wrote it — undeletable because unreachable.
                //
                // So anything bound but no longer offered is listed here, with
                // its code, and can still be opened and edited. Nothing is
                // removed on the developer's behalf.
                let retired: Vec<&cobolt_forms::model::EventBinding> = form
                    .form_events
                    .iter()
                    .filter(|e| {
                        e.has_code()
                            && !cobolt_forms::model::form_supported_events()
                                .any(|ev| ev == e.event)
                    })
                    .collect();
                if !retired.is_empty() {
                    egui::CollapsingHeader::new(
                        RichText::new(format!("{} ({})", crate::ui_text::tx("Retired (no longer fired)"), retired.len()))
                            .strong()
                            .color(crate::contrast::ink(Color32::from_rgb(210, 170, 100))),
                    )
                    .id_salt("form-evgrp-retired")
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.label(
                            RichText::new(
                                crate::ui_text::tx("These events are no longer raised. Your code is kept and \
                                 still compiles — move it to an event that fires, then \
                                 delete it here."),
                            )
                            .small()
                            .color(crate::contrast::ink(Color32::GRAY)),
                        );
                        for binding in retired {
                            let ev_name = binding.event.clone();
                            let lines = binding.code_line_count();
                            property_row(ui, &ev_name, |ui| {
                                ui.label(
                                    RichText::new("●").color(crate::contrast::ink(Color32::from_rgb(210, 170, 100))),
                                );
                                let lbl = ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(crate::ui_text::tx("Edit"))
                                                .color(crate::contrast::ink(Color32::from_rgb(200, 200, 100))),
                                        )
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_cursor(egui::CursorIcon::PointingHand);
                                ui.label(
                                    RichText::new(format!("({lines} {})", tr.hint_lines))
                                        .small()
                                        .color(crate::contrast::ink(Color32::GRAY)),
                                );
                                if lbl.double_clicked() {
                                    action.open_event_in_code =
                                        Some((String::new(), ev_name.clone()));
                                } else if lbl.clicked() {
                                    action.open_event_editor =
                                        Some((String::new(), ev_name.clone()));
                                }
                            });
                        }
                    });
                }
            }
            InspectorTab::Procedures => {
                self.show_user_procedures(ui, form, action, tr);
            }
            InspectorTab::Animations => {
                section_header(ui, tr.sec_animations);
                property_row(ui, "Form animations", |ui| {
                    ui.label(
                        RichText::new(crate::ui_text::tx("No form-level animation properties")).color(crate::contrast::ink(Color32::GRAY)),
                    );
                });
            }
        }

        ui.add_space(8.0);
        if !search_hides_extras() {
            ui.label(
                RichText::new(tr.hint_click_control)
                    .italics()
                    .color(crate::contrast::ink(Color32::GRAY)),
            );
        }
    }
}

// ── Helpers ───────────────────────────────────────────────────────────────────

fn property_split_id() -> egui::Id {
    egui::Id::new("properties_panel_column_split")
}

fn current_property_split(ui: &Ui) -> f32 {
    ui.data(|d| d.get_temp::<f32>(property_split_id()))
        .unwrap_or(150.0)
}

fn paint_property_grid_dashed_line(
    painter: &egui::Painter,
    start: egui::Pos2,
    end: egui::Pos2,
    stroke: egui::Stroke,
) {
    let delta = end - start;
    let length = delta.length();
    if length <= 0.0 {
        return;
    }

    let direction = delta / length;
    let dash = 4.0;
    let gap = 3.0;
    let mut offset = 0.0;
    while offset < length {
        let dash_end = (offset + dash).min(length);
        painter.line_segment(
            [start + direction * offset, start + direction * dash_end],
            stroke,
        );
        offset += dash + gap;
    }
}

/// The header a multi-selection gets, so it is never a mystery which controls an
/// edit is about to change.
fn multi_selection_banner(ui: &mut Ui, m: &MultiSelection, tr: &Tr) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(format!("{} {}", m.count, tr.props_multi_selected))
                .strong()
                .color(crate::theme::active().accent),
        );
    });
    ui.label(
        RichText::new(if m.uniform {
            tr.props_multi_same_type
        } else {
            tr.props_multi_mixed_types
        })
        .small()
        .color(Color32::GRAY),
    );
    ui.separator();
}

impl PropertiesPanel {
    /// The properties a MIXED-type selection has in common, and nothing else.
    ///
    /// A uniform selection gets the ordinary pane — every row it draws for one
    /// Button is true of five Buttons. Mixed types cannot: most of the pane is
    /// built per control type, and a row only some of the selection carries
    /// would look like it worked and change nothing on the rest. So this draws
    /// exactly the intersection, typed from the primary's current value.
    fn show_shared_properties(
        &mut self,
        ui: &mut Ui,
        primary: &Control,
        m: &MultiSelection,
        action: &mut InspectorAction,
        tr: &Tr,
    ) {
        let id = primary.id.clone();
        // Size, but never position: X and Y are common to everything, and
        // setting them across a selection stacks every control on one spot.
        // Alignment is what the toolbar's align/distribute commands are for.
        for key in ["Width", "Height"] {
            int_prop_row(ui, &id, key, key, primary, action, 1..=10_000, None, 100);
        }
        let mut drawn = 0usize;
        for key in &m.common_keys {
            if matches!(key.as_str(), "X" | "Y" | "Width" | "Height") {
                continue;
            }
            // Typed from what the primary is holding — the property map is the
            // only description of a property's kind this pane has.
            let Some(current) = primary.get_prop(key) else {
                continue;
            };
            match current {
                PropValue::Bool(_) => bool_prop_row(ui, &id, key, key, primary, action),
                PropValue::Int(_) => {
                    int_prop_row(ui, &id, key, key, primary, action, -10_000..=10_000, None, 0)
                }
                PropValue::String(_) if key.ends_with("Color") => {
                    color_prop_row(ui, &id, key, key, primary, action, "#000000")
                }
                // Free text is deliberately left out: the shared vocabulary of
                // unlike controls is appearance, and writing one caption onto
                // five different controls is not something a developer asks for
                // by selecting them together.
                PropValue::String(_) => continue,
            }
            drawn += 1;
        }
        if drawn == 0 {
            ui.label(
                RichText::new(tr.props_multi_nothing_shared)
                    .small()
                    .color(Color32::GRAY),
            );
        }
    }
}

thread_local! {
    /// The control type (`ComboBox`, …) or `Form` whose properties are being
    /// drawn — what a property's hover text is looked up against.
    static HELP_TYPE: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

fn set_help_type(ty: &str) {
    HELP_TYPE.with(|t| *t.borrow_mut() = ty.to_owned());
}

thread_local! {
    /// Every `(type, label)` whose row found no explanation to show on hover,
    /// so a test can hold the pane to "every label explains itself".
    static HELP_MISSES: std::cell::RefCell<std::collections::BTreeSet<(String, String)>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

fn record_help_miss(label: &str) {
    let ty = HELP_TYPE.with(|t| t.borrow().clone());
    HELP_MISSES.with(|m| m.borrow_mut().insert((ty, label.to_owned())));
}

/// The rows drawn since the last call that had nothing to show on hover.
#[cfg(test)]
pub(crate) fn take_help_misses() -> Vec<(String, String)> {
    HELP_MISSES.with(|m| std::mem::take(&mut *m.borrow_mut()).into_iter().collect())
}

/// The explanation of property `key` for the control being inspected, in the
/// interface language (`crate::prop_help`).
fn prop_help_text(ui: &Ui, key: &str) -> Option<&'static str> {
    let ty = HELP_TYPE.with(|t| t.borrow().clone());
    crate::prop_help::lookup(crate::i18n::current_language(ui.ctx()), &ty, key)
}

/// A property's name, explained on hover.
fn help_label(ui: &mut Ui, text: impl Into<egui::WidgetText>, key: &str) -> egui::Response {
    let r = ui.label(text);
    match prop_help_text(ui, key) {
        Some(t) => r.on_hover_text(t),
        None => r,
    }
}

/// The Properties / Events search in force while a tab's rows are drawn
/// (operator, 2026-10-04): which rows show, and which section headers are
/// still to be drawn. `None` — no search — shows everything, exactly as
/// before.
struct RowSearch {
    query: crate::prop_search::Query,
    lang: crate::i18n::Language,
    /// The section being drawn, and whether its own name answers the search
    /// (then every row in it shows).
    section: String,
    section_hit: bool,
    /// The section's header, drawn just before its first shown row.
    header_pending: Option<String>,
    /// How many rows were shown, so an empty result can say so.
    shown: usize,
}

thread_local! {
    static SEARCH: std::cell::RefCell<Option<RowSearch>> = const { std::cell::RefCell::new(None) };
}

fn search_active() -> bool {
    SEARCH.with(|s| s.borrow().is_some())
}

/// Whether a section's own content other than rows — an explanatory line, a
/// button, an editor — is hidden: a search is in force and the section's name
/// does not answer it. Rows decide for themselves.
fn search_hides_extras() -> bool {
    SEARCH.with(|s| s.borrow().as_ref().is_some_and(|st| !st.section_hit))
}

/// Start narrowing rows to `query` (nothing happens for an empty one).
fn begin_row_search(query: &str, lang: crate::i18n::Language) {
    let query = crate::prop_search::Query::parse(query);
    SEARCH.with(|s| {
        *s.borrow_mut() = (!query.is_empty()).then(|| RowSearch {
            query,
            lang,
            section: String::new(),
            section_hit: false,
            header_pending: None,
            shown: 0,
        })
    });
}

/// Stop narrowing; `Some(rows shown)` when a search was in force.
fn end_row_search() -> Option<usize> {
    SEARCH.with(|s| s.borrow_mut().take().map(|st| st.shown))
}

#[cfg(test)]
thread_local! {
    /// Every section header and property row drawn since the last
    /// [`take_row_log`], in the order the pane drew them — what a test reads to
    /// hold the pane's ORDER to account (properties that go together sit together).
    static ROW_LOG: std::cell::RefCell<Vec<RowLogEntry>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum RowLogEntry {
    Section(String),
    /// A property row: the label it is drawn with, and its property name when it has one.
    Row { label: String, key: Option<String> },
}

#[cfg(test)]
pub(crate) fn take_row_log() -> Vec<RowLogEntry> {
    ROW_LOG.with(|l| std::mem::take(&mut *l.borrow_mut()))
}

enum RowAdmission {
    Hidden,
    /// Shown, and the first of its section: draw the section's header first.
    FirstInSection(String),
    Shown,
}

/// Whether the search lets a row through: its label or property name, a word
/// in its explanation (in the IDE's language and in English), the section it
/// sits in, or its purpose (`prop_search`).
fn search_admits(label: &str, key: Option<&str>) -> RowAdmission {
    #[cfg(test)]
    ROW_LOG.with(|l| {
        l.borrow_mut().push(RowLogEntry::Row { label: label.to_owned(), key: key.map(str::to_owned) })
    });
    SEARCH.with(|s| {
        let mut b = s.borrow_mut();
        let Some(st) = b.as_mut() else { return RowAdmission::Shown };
        let prop = key.unwrap_or(label);
        // A row is found by the wording it is drawn with and by its English one.
        let shown = crate::ui_text::tx(label);
        let ty = HELP_TYPE.with(|t| t.borrow().clone());
        let help = crate::prop_help::lookup(st.lang, &ty, prop).unwrap_or("");
        let help_en = crate::prop_help::lookup(crate::i18n::Language::English, &ty, prop).unwrap_or("");
        let ok = st.section_hit || st.query.matches(&[label, shown, prop], &[&st.section, help, help_en]);
        if !ok {
            return RowAdmission::Hidden;
        }
        st.shown += 1;
        match st.header_pending.take() {
            Some(title) => RowAdmission::FirstInSection(title),
            None => RowAdmission::Shown,
        }
    })
}

/// A named group inside the current section (the form's event categories):
/// its rows are searched by its name too.
fn search_subsection(name: &str) {
    SEARCH.with(|s| {
        if let Some(st) = s.borrow_mut().as_mut() {
            let base = st.section.split(" › ").next().unwrap_or("").to_owned();
            st.section = format!("{base} › {name}");
            st.section_hit = st.query.matches_section(&base) || st.query.matches_section(name);
        }
    });
}

/// For a property drawn in a layout of its own rather than through
/// [`property_row_keyed`]: whether the search lets it through, drawing its
/// section's header first when it is the section's first. Always true with no
/// search in force.
fn search_shows(ui: &mut Ui, label: &str, key: Option<&str>) -> bool {
    match search_admits(label, key) {
        RowAdmission::Hidden => false,
        RowAdmission::FirstInSection(title) => {
            draw_section_header(ui, &title);
            true
        }
        RowAdmission::Shown => true,
    }
}

/// A search box with a ✕ that clears it, shown while it holds text.
fn search_box(ui: &mut Ui, text: &mut String, hint: &str, clear_tip: &str) {
    // Laid out from the width the pane HAS, never wider: the ✕ is placed first,
    // from the right, and the box takes exactly what is left. Guessing the ✕'s
    // width (26 points; it took more) overflowed the row, the pane grew to hold
    // it, and the next frame filled the grown width again — the pane crept.
    let h = ui.spacing().interact_size.y;
    let width = ui.available_width();
    ui.allocate_ui_with_layout(
        egui::vec2(width, h),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            if !text.is_empty() && ui.small_button("✕").on_hover_text(clear_tip).clicked() {
                text.clear();
            }
            // Its own id: the ✕ comes and goes BEFORE it, and an automatic id
            // would change with it, so the first letter typed lost the focus.
            let left = ui.available_width().max(0.0);
            ui.add_sized(
                [left, h],
                egui::TextEdit::singleline(text).hint_text(hint).id_salt(("search_box", hint)),
            );
        },
    );
}

fn property_row(ui: &mut Ui, label: &str, value: impl FnOnce(&mut Ui)) {
    property_row_keyed(ui, label, None, value)
}

thread_local! {
    /// Where each property row was drawn this frame, by property key — cleared as the pane
    /// begins a frame. The Task Wizard points at rows with it (spec 104: a map's centre,
    /// zoom and colours), since a section's rows are placed A–Z and need not be adjacent.
    static ROW_RECTS: std::cell::RefCell<Vec<(String, Rect)>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The rows of `keys` drawn so far this frame, as one rect; `None` when none was drawn.
fn rows_rect(keys: &[&str]) -> Option<Rect> {
    ROW_RECTS.with(|r| {
        r.borrow()
            .iter()
            .filter(|(k, _)| keys.contains(&k.as_str()))
            .map(|(_, rect)| *rect)
            .reduce(|a, b| a.union(b))
    })
}

/// [`property_row`] for property `key` (when the label is not simply the
/// property's name): hovering the name explains the property.
fn property_row_keyed(ui: &mut Ui, label: &str, key: Option<&str>, value: impl FnOnce(&mut Ui)) {
    // WASM-004 R6 (Q3): on a web or mobile form a property with no use in a browser is not drawn; its value is
    // left as it is, so the form file keeps it.
    if web_fidelity(&row_key(label, key)).is_some_and(|f| f.fidelity == cobolt_forms::web_class::Fidelity::NotOnWeb) {
        return;
    }
    match search_admits(label, key) {
        RowAdmission::Hidden => return,
        RowAdmission::FirstInSection(title) => {
            draw_section_header(ui, &title);
        }
        RowAdmission::Shown => {}
    }
    // The wording the row is drawn with (the key, below, comes from the English one).
    let shown = crate::ui_text::tx(label);
    // Its A–Z place in the section, when the section is sorted.
    if !search_active() {
        sort_place(ui, shown);
    }
    let enabled = ROWS_ENABLED.with(|e| e.get());
    let css_unknown = CSS_UNKNOWN.with(|m| m.borrow().get(&row_key(label, key).to_ascii_lowercase()).cloned());
    // Rows sit flush against one another so the only separators are the dashed grid
    // lines. The default inter-widget gap left a darker, unfilled strip below each
    // line that read as a drop shadow — zeroing the vertical spacing removes it.
    ui.spacing_mut().item_spacing.y = 0.0;
    let full = ui.available_width().max(1.0);
    let max_split = (full - 48.0).max(72.0);
    let split = current_property_split(ui).clamp(72.0, max_split);
    // Vertical breathing room above and below the value editor so it stays centred
    // and never touches the dashed line at the top or bottom of the row.
    const V_PAD: f32 = 5.0;
    let base_height = ui
        .spacing()
        .interact_size
        .y
        .max(ui.text_style_height(&egui::TextStyle::Body) + 10.0);
    // The label is ONE line, cut with "…" where the column ends (see `row_cell`),
    // so the row's height no longer depends on how long its label is.
    let content_height = base_height;
    // A row taller than one line (the Definition for AI text area) keeps its content whole.
    let content_height = TALL_ROW.with(|t| t.get()).map_or(content_height, |h| content_height.max(h));
    let row_height = content_height + 2.0 * V_PAD;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(full, row_height), Sense::hover());
    if let Some(key) = key.filter(|_| crate::panels::task_wizard::anchors::is_open()) {
        ROW_RECTS.with(|r| r.borrow_mut().push((key.to_owned(), rect)));
    }
    let theme = crate::theme::active();
    let fill = if theme.dark {
        Color32::from_rgba_unmultiplied(255, 255, 255, 4)
    } else {
        Color32::from_rgba_unmultiplied(0, 0, 0, 4)
    };
    ui.painter().rect_filled(rect, 0.0, fill);
    paint_property_grid_dashed_line(
        ui.painter(),
        rect.left_bottom(),
        rect.right_bottom(),
        egui::Stroke::new(1.0, theme.panel_border()),
    );

    let sep_x = rect.left() + split;
    let sep_rect = Rect::from_min_max(
        egui::pos2(sep_x - 4.0, rect.top()),
        egui::pos2(sep_x + 4.0, rect.bottom()),
    );
    // The grip's id must not depend on WHERE the row is. It used to hash
    // `rect.top()`: the first frame of a drag re-wraps the labels above,
    // their rows change height, this row moves, the id changes under the
    // pointer and egui drops the drag — so the split moved a pixel and
    // stopped, which read as "cannot resize" (operator, 2026-09-19). The
    // auto id advanced by this row's own allocation is stable across frames
    // for as long as the rows keep their order, which is all a drag needs.
    let sep_id = ui.next_auto_id().with("property_grid_separator");
    let sep_response = ui
        .interact(sep_rect, sep_id, Sense::drag())
        .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    if sep_response.dragged() {
        let new_split = (split + sep_response.drag_delta().x).clamp(72.0, max_split);
        ui.data_mut(|d| d.insert_temp(property_split_id(), new_split));
        ui.ctx().request_repaint();
    }
    let sep_color = if sep_response.hovered() || sep_response.dragged() {
        theme.accent
    } else {
        theme.panel_border()
    };
    paint_property_grid_dashed_line(
        ui.painter(),
        egui::pos2(sep_x, rect.top()),
        egui::pos2(sep_x, rect.bottom()),
        egui::Stroke::new(1.0, sep_color),
    );

    let left_rect = Rect::from_min_max(rect.min, egui::pos2(sep_x, rect.bottom()));
    let right_rect = Rect::from_min_max(egui::pos2(sep_x, rect.top()), rect.max);
    row_cell(ui, left_rect, enabled, |ui| {
        let key = row_key(label, key);
        // 056 R65 — overridden for the viewed breakpoint: a marker, and
        // the way back to the base design.
        if OVERRIDDEN.with(|o| o.borrow().contains(&key.to_ascii_lowercase())) {
            let tip = RESET_LABEL.with(|l| l.borrow().clone());
            if ui
                .add(egui::Button::new(RichText::new("↺").color(crate::theme::active().accent)).frame(false))
                .on_hover_text(tip)
                .clicked()
            {
                RESET_REQUEST.with(|r| *r.borrow_mut() = Some(key.clone()));
            }
        }
        // WASM-007 R12 — a stylesheet or the control's Style (CSS) wins over this value.
        if let Some(tip) = CSS_MARKS.with(|m| m.borrow().get(&key.to_ascii_lowercase()).cloned()) {
            let lk = key.to_ascii_lowercase();
            let src = CSS_SOURCES.with(|m| m.borrow().get(&lk).cloned());
            let mark = ui
                .add(egui::Label::new(RichText::new("CSS").small().strong().color(crate::theme::active().accent)).sense(egui::Sense::click()))
                .on_hover_text(tip);
            // The two actions of a CSS row: only a mark that has a declaration of its own.
            if let Some(sheet) = src {
                mark.capped_context_menu(|ui| {
                    let (go, rm) = CSS_ROW_LABELS.with(|l| l.borrow().clone());
                    if sheet.is_some() && ui.button(go).clicked() {
                        CSS_ROW_REQUEST.with(|r| *r.borrow_mut() = Some((true, key.clone())));
                        ui.close();
                    }
                    if ui.button(rm).clicked() {
                        CSS_ROW_REQUEST.with(|r| *r.borrow_mut() = Some((false, key.clone())));
                        ui.close();
                    }
                });
            }
        }
        // One line, cut with "…" when the column is narrower than the
        // label; hovering a cut label shows it whole.
        let r = ui.add(egui::Label::new(shown).truncate());
        // A row may carry its own tooltip (the Definition for AI rows: it depends on what is selected).
        let help = ROW_TIP.with(|t| t.get()).or_else(|| prop_help_text(ui, &key));
        if help.is_none() {
            record_help_miss(label);
        }
        // WASM-004 R6 — approximate in a browser: still edited here, and its tooltip says how.
        match (approximate_tip(&key), help) {
            (Some(approx), Some(t)) => {
                r.on_hover_text(format!("{approx}\n\n{t}"));
            }
            (Some(approx), None) => {
                r.on_hover_text(approx);
            }
            (None, Some(t)) => {
                r.on_hover_text(t);
            }
            (None, None) => {}
        }
    });
    row_cell(ui, right_rect, enabled, |ui| {
        // WASM-036 R5: a value the page gives in CSS the canvas cannot read is shown as written, read-only.
        match css_unknown {
                    Some(text) => {
                        ui.label(RichText::new(text).monospace().weak());
                    }
                    None => value(ui),
                }
    });
}

/// One cell of a property row, laid out left to right inside `cell`, and
/// NEVER wider than it.
///
/// The cell is a child that takes no space in the row: what it holds cannot
/// widen the row, so it cannot widen the pane. A label or a hint longer than
/// the cell is cut with "…", and anything else that does not fit (a value
/// editor wider than the column) is clipped at the cell's edge. The rows used
/// to hand their width back to the pane: a long label or hint grew the row,
/// the drawer stored the grown width, and the pane widened itself and slid its
/// rows past its own left edge (operator, 2026-12-10). The pane's width is the
/// user's grip's alone (GOLDEN RULE — a window may never resize itself).
fn row_cell<R>(ui: &mut Ui, cell: Rect, enabled: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let mut cell_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(cell.shrink2(egui::vec2(3.0, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    cell_ui.set_clip_rect(cell_ui.clip_rect().intersect(cell));
    cell_ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
    if !enabled {
        cell_ui.disable();
    }
    add(&mut cell_ui)
}

/// A property row taller than one line, with its own tooltip on the label: `content_h` is the height of what
/// the value cell holds. Used by the Definition for AI rows, whose text area is 5 lines high.
fn property_row_tall(ui: &mut Ui, label: &str, tip: &'static str, content_h: f32, value: impl FnOnce(&mut Ui)) {
    TALL_ROW.with(|t| t.set(Some(content_h)));
    ROW_TIP.with(|t| t.set(Some(tip)));
    property_row_keyed(ui, label, None, value);
    TALL_ROW.with(|t| t.set(None));
    ROW_TIP.with(|t| t.set(None));
}

/// The Definition for AI row of a form, layer or control: the text area, kept in `buf` while it is edited.
/// Returns the text to commit — once, when the area loses the focus with something new in it.
fn definition_row(ui: &mut Ui, salt: &str, buf: &mut String, current: &str, label: &str, tip: &'static str) -> Option<String> {
    let wid = egui::Id::new(("definition-for-ai", salt));
    if buf.as_str() != current && !ui.memory(|m| m.has_focus(wid)) {
        *buf = current.to_owned();
    }
    let height = super::definition_box::comment_box_size(ui).y;
    let mut committed = None;
    property_row_tall(ui, label, tip, height, |ui| {
        let out = super::definition_box::comment_editor_out(ui, buf, Some(wid));
        if out.lost_focus && buf.as_str() != current {
            committed = Some(buf.clone());
        }
    });
    committed
}

/// The pane's text is this many points smaller than the IDE's.
const PANE_FONT_STEP: f32 = 2.0;
const PANE_FONT_MIN: f32 = 8.0;
/// The share of the pane's width the labels take before the grip is moved.
const PANE_LABEL_SHARE: f32 = 0.53;
/// The perforation's cell, in pixels: one hole per cell.
const PERFORATION_CELL: usize = 4;

/// The section headers' perforation: a lighter hole in the corner of a clear
/// cell, tiled.
fn perforation_texture(ctx: &egui::Context) -> egui::TextureHandle {
    let id = egui::Id::new("properties_perforation");
    if let Some(t) = ctx.data(|d| d.get_temp::<egui::TextureHandle>(id)) {
        return t;
    }
    let n = PERFORATION_CELL;
    let mut pixels = vec![Color32::TRANSPARENT; n * n];
    // A 2 × 2 hole in each cell.
    for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
        pixels[y * n + x] = Color32::from_white_alpha(38);
    }
    let image = egui::ColorImage { size: [n, n], pixels, source_size: egui::vec2(n as f32, n as f32) };
    let options = egui::TextureOptions {
        wrap_mode: egui::TextureWrapMode::Repeat,
        ..egui::TextureOptions::NEAREST
    };
    let t = ctx.load_texture("properties_perforation", image, options);
    ctx.data_mut(|d| d.insert_temp(id, t.clone()));
    t
}

thread_local! {
    /// Spec 056 R65 — the keys the viewed breakpoint overrides, while the rows
    /// are drawn; the reset button's tooltip; a reset clicked this frame.
    static OVERRIDDEN: std::cell::RefCell<std::collections::HashSet<String>> = std::cell::RefCell::new(Default::default());
    static RESET_LABEL: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
    static RESET_REQUEST: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// WASM-007 R12 — per lower-case property key, the "overridden by CSS" text of its mark.
    static CSS_MARKS: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(Default::default());
    /// Per CSS-marked row: where the winning declaration is (`None` sheet = the control's `CssStyle`).
    static CSS_SOURCES: std::cell::RefCell<std::collections::HashMap<String, Option<String>>> = std::cell::RefCell::new(Default::default());
    /// `(go_to, property)` asked from a CSS mark's menu this frame.
    static CSS_ROW_LABELS: std::cell::RefCell<(&'static str, &'static str)> = const { std::cell::RefCell::new(("", "")) };
    static CSS_ROW_REQUEST: std::cell::RefCell<Option<(bool, String)>> = const { std::cell::RefCell::new(None) };
    /// WASM-036 R5 — per lower-case property key, the CSS the page gives it that the canvas cannot read.
    static CSS_UNKNOWN: std::cell::RefCell<std::collections::HashMap<String, String>> = std::cell::RefCell::new(Default::default());
    /// WASM-004 R6 — while a web or mobile form is inspected, the start of an approximate property's tooltip;
    /// `None` on a desktop form, where every row is drawn as before.
    static WEB_FORM: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
    /// The row being drawn is taller than one line: its content height. And its own tooltip, if it has one.
    static TALL_ROW: std::cell::Cell<Option<f32>> = const { std::cell::Cell::new(None) };
    static ROW_TIP: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// The property a row edits: its key, else its English label without spaces or a trailing colon.
fn row_key(label: &str, key: Option<&str>) -> String {
    key.map(str::to_owned).unwrap_or_else(|| label.replace(' ', "").trim_end_matches(':').to_owned())
}

/// The web fidelity row of `key` while a web or mobile form is inspected (`cobolt_forms::web_class::FIDELITY`).
fn web_fidelity(key: &str) -> Option<&'static cobolt_forms::web_class::PropertyFidelity> {
    WEB_FORM.with(|w| w.borrow().is_some()).then(|| cobolt_forms::web_class::fidelity_of(key)).flatten()
}

/// The tooltip line of a property the browser draws only approximately, on a web or mobile form.
fn approximate_tip(key: &str) -> Option<String> {
    let f = web_fidelity(key).filter(|f| f.fidelity == cobolt_forms::web_class::Fidelity::Approximate)?;
    let prefix = WEB_FORM.with(|w| w.borrow().clone()).unwrap_or_default();
    Some(format!("{prefix} {}", f.note))
}

thread_local! {
    /// Whether the rows being drawn are editable: `rows_enabled` greys a run
    /// of rows without moving them into a child `Ui`, which would take them
    /// out of their section's A–Z order.
    static ROWS_ENABLED: std::cell::Cell<bool> = const { std::cell::Cell::new(true) };
}

/// Draw `add`'s rows greyed out when `enabled` is false — `add_enabled_ui`
/// for property rows.
fn rows_enabled<R>(ui: &mut Ui, enabled: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let was = ROWS_ENABLED.with(|e| e.replace(e.get() && enabled));
    let r = add(ui);
    ROWS_ENABLED.with(|e| e.set(was));
    r
}

// ── Rows in A–Z order within each section (operator, 2026-09-30) ──────────
//
// A row is drawn where the code draws it, so to order a section the pane
// moves its layout cursor instead: each row — with anything drawn under it
// before the next row, such as a hint — is a GROUP; the section remembers how
// tall each group was last frame, and on this frame puts every group at the
// place its label takes in A–Z order. Clicks land where the row is drawn,
// because the row really is laid out there. A section drawn for the first
// time (or whose rows changed) is drawn in code order once and repainted.

/// One section being drawn.
struct SortSection {
    /// The egui pass it belongs to: a section a caller never ended is dropped
    /// on the next pass instead of being ended at a stale position.
    pass: u64,
    ui_id: egui::Id,
    key: egui::Id,
    /// Where the first row starts.
    base: Option<f32>,
    /// Last frame's groups, in A–Z order, with their heights.
    known: Vec<(String, f32)>,
    /// This frame's groups, as drawn.
    now: Vec<(String, f32)>,
    /// The group being drawn: its label and top.
    open: Option<(String, f32)>,
    /// Height of groups last frame did not know, placed after the rest.
    extra: f32,
}

thread_local! {
    static SORTING: std::cell::RefCell<Option<SortSection>> = const { std::cell::RefCell::new(None) };
    /// How many sections of each (type, title) this pass has begun, so two
    /// sections with one title (a split Viewer's two views) are measured apart.
    static SORT_SEEN: std::cell::RefCell<(u64, std::collections::HashMap<(String, String), usize>)> =
        std::cell::RefCell::new((u64::MAX, std::collections::HashMap::new()));
}

/// The section being drawn, if it belongs to this pass and this `Ui`.
fn live_section(s: &mut Option<SortSection>, ui: &Ui) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    if s.as_ref().is_some_and(|sec| sec.pass != pass) {
        *s = None;
    }
    s.as_ref().is_some_and(|sec| sec.ui_id == ui.id())
}

fn sort_label_key(label: &str) -> String {
    label.trim().trim_end_matches(':').to_lowercase()
}

fn sort_begin(ui: &mut Ui, title: &str) {
    let ty = HELP_TYPE.with(|t| t.borrow().clone());
    let pass = ui.ctx().cumulative_pass_nr();
    let n = SORT_SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if seen.0 != pass {
            *seen = (pass, Default::default());
        }
        let slot = seen.1.entry((ty.clone(), title.to_owned())).or_insert(0);
        *slot += 1;
        *slot
    });
    let key = egui::Id::new(("properties_sort", ty, title.to_owned(), n));
    let known: Vec<(String, f32)> = ui.data(|d| d.get_temp::<Vec<(String, f32)>>(key)).unwrap_or_default();
    let mut known = known;
    known.sort_by(|a, b| sort_label_key(&a.0).cmp(&sort_label_key(&b.0)));
    SORTING.with(|s| {
        *s.borrow_mut() = Some(SortSection {
            pass,
            ui_id: ui.id(),
            key,
            base: None,
            known,
            now: Vec::new(),
            open: None,
            extra: 0.0,
        })
    });
}

/// Move the cursor to where `label`'s group goes.
fn sort_place(ui: &mut Ui, label: &str) {
    let here = ui.cursor().min.y;
    let target = SORTING.with(|s| {
        let mut s = s.borrow_mut();
        if !live_section(&mut s, ui) {
            return None;
        }
        let sec = s.as_mut()?;
        if let Some((prev, top)) = sec.open.take() {
            let h = (here - top).max(0.0);
            if !sec.known.iter().any(|(l, _)| *l == prev) {
                sec.extra += h;
            }
            sec.now.push((prev, h));
        }
        let base = *sec.base.get_or_insert(here);
        // A label twice in one section keeps both rows apart.
        let n = sec.now.iter().filter(|(l, _)| l.split('\u{1}').next() == Some(label)).count();
        let id = if n == 0 { label.to_owned() } else { format!("{label}\u{1}{n}") };
        let y = if sec.known.is_empty() {
            here
        } else if let Some(pos) = sec.known.iter().position(|(l, _)| *l == id) {
            base + sec.known[..pos].iter().map(|(_, h)| h).sum::<f32>()
        } else {
            base + sec.known.iter().map(|(_, h)| h).sum::<f32>() + sec.extra
        };
        sec.open = Some((id, y));
        Some(y)
    });
    if let Some(y) = target {
        if (y - here).abs() > 0.5 {
            let x = ui.cursor().min.x;
            let spacing = ui.spacing().item_spacing.y;
            ui.advance_cursor_after_rect(Rect::from_min_max(
                egui::pos2(x, y - spacing),
                egui::pos2(x, y - spacing),
            ));
        }
    }
}

/// The section is done: close its last group, put the cursor under the whole
/// section, and remember the groups for the next frame.
fn sort_end(ui: &mut Ui) {
    let here = ui.cursor().min.y;
    let done = SORTING.with(|s| {
        let mut s = s.borrow_mut();
        if !live_section(&mut s, ui) {
            return None;
        }
        s.take()
    });
    let Some(mut sec) = done else { return };
    if let Some((prev, top)) = sec.open.take() {
        sec.now.push((prev, (here - top).max(0.0)));
    }
    let Some(base) = sec.base else { return };
    let total: f32 = sec.now.iter().map(|(_, h)| h).sum();
    let bottom = base + total;
    if (bottom - here).abs() > 0.5 {
        let x = ui.cursor().min.x;
        let spacing = ui.spacing().item_spacing.y;
        ui.advance_cursor_after_rect(Rect::from_min_max(
            egui::pos2(x, bottom - spacing),
            egui::pos2(x, bottom - spacing),
        ));
    }
    let mut now_sorted = sec.now.clone();
    now_sorted.sort_by(|a, b| sort_label_key(&a.0).cmp(&sort_label_key(&b.0)));
    let changed = now_sorted.len() != sec.known.len()
        || now_sorted.iter().zip(&sec.known).any(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 0.5);
    ui.data_mut(|d| d.insert_temp(sec.key, sec.now));
    if changed {
        ui.ctx().request_repaint();
    }
}

fn bool_prop_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
) {
    let mut value = ctrl.get_prop(key).map(|p| p.as_bool()).unwrap_or(false);
    property_row_keyed(ui, label, Some(key), |ui| {
        if ui.checkbox(&mut value, "").changed() {
            action
                .set_props
                .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Bool(value)));
        }
    });
}

/// How a caption attribute that follows the TextBox until set is edited.
#[derive(Clone, Copy)]
enum CaptionAttr {
    Text,
    Size,
    Flag,
    Color,
}

/// One caption attribute (spec 110): shown with the value in force. Inherited, it reads grey with
/// "(inherited)" and the value of the TextBox; set, it is the control's own and a button puts it back.
#[allow(clippy::too_many_arguments)]
fn caption_attr_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    kind: CaptionAttr,
    ctrl: &Control,
    action: &mut InspectorAction,
    bufs: &mut std::collections::HashMap<String, String>,
) {
    let own = ctrl.get_prop(key);
    let is_set = own.is_some();
    let host_key = cobolt_forms::caption::host_property(key).unwrap_or("");
    let shown = own.or_else(|| ctrl.get_prop(host_key));
    let text = shown.map(|v| v.as_str().to_owned()).unwrap_or_default();
    let push = |action: &mut InspectorAction, v: PropValue| {
        action.set_props.push((ctrl_id.to_owned(), key.to_owned(), v));
    };
    property_row_keyed(ui, label, Some(key), |ui| {
        if !is_set {
            ui.visuals_mut().override_text_color = Some(Color32::GRAY);
        }
        match kind {
            CaptionAttr::Text => {
                let buf_key = format!("{ctrl_id}-{key}");
                let wid = egui::Id::new(&buf_key);
                let focused = ui.memory(|m| m.has_focus(wid));
                let buf = bufs.entry(buf_key).or_insert_with(|| text.clone());
                if *buf != text && !focused {
                    *buf = text.clone();
                }
                let resp = ui.add(egui::TextEdit::singleline(buf).id(wid).desired_width(ui.available_width() - 90.0));
                if resp.lost_focus() && *buf != text {
                    push(action, PropValue::String(buf.clone()));
                }
            }
            CaptionAttr::Size => {
                let mut v = shown.map(|p| p.as_i64()).unwrap_or(14);
                if ui.add(DragValue::new(&mut v).speed(1).range(1..=200)).changed() {
                    push(action, PropValue::Int(v));
                }
            }
            CaptionAttr::Flag => {
                let mut v = shown.map(|p| p.as_bool()).unwrap_or(false);
                if ui.checkbox(&mut v, "").changed() {
                    push(action, PropValue::Bool(v));
                }
            }
            CaptionAttr::Color => {
                let mut c = hex_to_color32(&text);
                if color_edit_button_closing(ui, &mut c).changed() {
                    push(action, PropValue::String(color32_to_hex(c)));
                }
            }
        }
        if is_set {
            if ui
                .small_button(RichText::new(crate::ui_text::tx("Restore default")).strong())
                .clicked()
            {
                push(action, PropValue::String(cobolt_forms::caption::INHERIT.to_owned()));
            }
        } else {
            ui.label(RichText::new(crate::ui_text::tx("(inherited)")).small());
        }
    });
}

fn int_prop_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    range: std::ops::RangeInclusive<i64>,
    suffix: Option<&str>,
    fallback: i64,
) {
    let mut value = ctrl.get_prop(key).map(|p| p.as_i64()).unwrap_or(fallback);
    property_row_keyed(ui, label, Some(key), |ui| {
        let mut editor = DragValue::new(&mut value).speed(1).range(range);
        if let Some(suffix) = suffix {
            editor = editor.suffix(suffix);
        }
        if ui.add(editor).changed() {
            action
                .set_props
                .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Int(value)));
        }
    });
}

fn combo_prop_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    opts: &[&str],
    fallback: &str,
) {
    let current = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| fallback.to_owned());
    property_row_keyed(ui, label, Some(key), |ui| {
        egui::ComboBox::from_id_salt(format!("pg_{ctrl_id}_{key}"))
            .selected_text(&current)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for &opt in opts {
                    if ui.selectable_label(current == opt, opt).clicked() {
                        action.set_props.push((
                            ctrl_id.to_owned(),
                            key.to_owned(),
                            PropValue::String(opt.to_owned()),
                        ));
                    }
                }
            });
    });
}

fn color_prop_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    fallback: &str,
) {
    if ctrl.get_prop(key).is_none() {
        return;
    }
    color_prop_row_inner(ui, ctrl_id, key, label, ctrl, action, fallback);
}

fn color_prop_row_fallback(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    fallback: &str,
) {
    color_prop_row_inner(ui, ctrl_id, key, label, ctrl, action, fallback);
}

/// A colour row whose property is seeded EMPTY, meaning "whatever the painter
/// draws when nobody has chosen" — the Maps colours, and the same convention
/// the map's Info colours already follow.
///
/// The plain row falls back only when the property is ABSENT, so an empty one
/// showed a black swatch for a pin that is actually red. Here the built-in is
/// what the operator sees until they pick something, which is the only way the
/// swatch can tell the truth about an unset colour.
fn color_prop_row_default(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    builtin: &str,
) {
    let stored = ctrl
        .get_prop(key)
        .map(|v| v.as_str().trim().to_owned())
        .unwrap_or_default();
    let hex = if stored.is_empty() {
        builtin.to_owned()
    } else {
        stored
    };
    let mut color = hex_to_color32(&hex);
    property_row_keyed(ui, label, Some(key), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(color32_to_hex(color)),
            ));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .monospace()
                .small()
                .color(Color32::GRAY),
        );
    });
}

fn color_prop_row_inner(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    fallback: &str,
) {
    let hex = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| fallback.to_owned());
    let mut color = hex_to_color32(&hex);
    property_row_keyed(ui, label, Some(key), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(color32_to_hex(color)),
            ));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .monospace()
                .small()
                .color(Color32::GRAY),
        );
    });
}

/// Under `BorderStyle = Glow`, its four corner colours (spec 083): ordinary
/// colour rows, named after their properties like every other colour row,
/// shown only while the style is Glow so the inspector stays short.
fn glow_color_rows(ui: &mut Ui, ctrl_id: &str, ctrl: &Control, action: &mut InspectorAction) {
    let glowing = ctrl
        .get_prop("BorderStyle")
        .is_some_and(|v| v.as_str().trim().eq_ignore_ascii_case("glow"));
    if !glowing {
        return;
    }
    for (prop, default) in cobolt_forms::paint::GLOW_PROPS
        .iter()
        .zip(cobolt_forms::paint::GLOW_DEFAULTS)
    {
        color_prop_row_default(ui, ctrl_id, prop, prop, ctrl, action, default);
    }
}

/// Where the band was drawn: `None` while a search defers it to the section's first
/// shown row.
fn section_header(ui: &mut Ui, title: &str) -> Option<Rect> {
    #[cfg(test)]
    ROW_LOG.with(|l| l.borrow_mut().push(RowLogEntry::Section(title.to_owned())));
    // The section before this one ends here: its rows go to their A–Z places.
    sort_end(ui);
    // While a search narrows the rows, a section is announced only when its
    // first row is shown — a section with nothing to show has no header.
    let deferred = SEARCH.with(|s| match s.borrow_mut().as_mut() {
        Some(st) => {
            st.section = title.to_owned();
            st.section_hit = st.query.matches_section(title);
            st.header_pending = Some(title.to_owned());
            true
        }
        None => false,
    });
    (!deferred).then(|| draw_section_header(ui, title))
}

/// Draw a section's header band; answers where.
fn draw_section_header(ui: &mut Ui, title: &str) -> Rect {
    // Property rows zero their vertical spacing, so add an explicit gap here to keep
    // sections visually separated.
    ui.add_space(6.0);
    let theme = crate::theme::active();
    let width = ui.available_width().max(1.0);
    let height = ui.text_style_height(&egui::TextStyle::Button) + 10.0;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, height), egui::Sense::hover());
    if let Some(pal) = crate::aurora::palette() {
        // A band fading out to the right, the title in dark capitals.
        let band = pal.band;
        let mut mesh = egui::epaint::Mesh::default();
        mesh.colored_vertex(rect.left_top(), band);
        mesh.colored_vertex(rect.right_top(), Color32::TRANSPARENT);
        mesh.colored_vertex(rect.left_bottom(), band);
        mesh.colored_vertex(rect.right_bottom(), Color32::TRANSPARENT);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(1, 3, 2);
        ui.painter().add(egui::Shape::mesh(mesh));
        ui.painter().text(
            rect.left_center() + egui::vec2(8.0, 0.0),
            egui::Align2::LEFT_CENTER,
            crate::ui_text::tx(title).to_uppercase(),
            egui::FontId::proportional(13.0),
            pal.band_ink,
        );
        if !search_active() {
            sort_begin(ui, title);
        }
        return rect;
    }
    // Derived from the pane the header sits on, not a fixed colour: the old
    // dark constant was so near black that it read as a hole punched through
    // every theme. Half the panel's own channels keeps the header a shade OF
    // the pane, so it follows a theme change instead of fighting it. Alpha is
    // preserved — bg_panel is translucent in several themes.
    let fill = crate::theme::darken(theme.bg_panel, 0.5);
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::ZERO, fill);
    // A dense, even perforation over the fill (operator, 2026-09-30): one
    // tiled texture, a hole every few pixels, so a header costs one quad.
    let tex = perforation_texture(ui.ctx());
    let cell = PERFORATION_CELL as f32;
    ui.painter().image(
        tex.id(),
        rect,
        Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(rect.width() / cell, rect.height() / cell)),
        Color32::WHITE,
    );
    ui.painter().text(
        rect.left_center() + egui::vec2(3.0, 0.0),
        egui::Align2::LEFT_CENTER,
        crate::ui_text::tx(title),
        egui::TextStyle::Button.resolve(ui.style()),
        Color32::WHITE,
    );
    // A search lists its matches in the order they are found: the A–Z
    // placement measures whole sections, and a narrowed one is not whole.
    if !search_active() {
        sort_begin(ui, title);
    }
    rect
}

/// A small button showing a device outline — tall for portrait, wide for
/// landscape — filled with the accent when `selected`.
fn orientation_icon(ui: &mut Ui, portrait: bool, selected: bool) -> egui::Response {
    let size = egui::vec2(26.0, 22.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let theme = crate::theme::active();
    let text = ui.visuals().text_color();
    if selected {
        ui.painter().rect_filled(rect, 4.0, theme.accent.gamma_multiply(0.6));
    } else if resp.hovered() {
        ui.painter().rect_filled(rect, 4.0, theme.accent.gamma_multiply(0.25));
    }
    let device = if portrait { egui::vec2(9.0, 14.0) } else { egui::vec2(14.0, 9.0) };
    let body = Rect::from_center_size(rect.center(), device);
    let ink = if selected { Color32::WHITE } else { text };
    ui.painter().rect_stroke(body, 1.5, egui::Stroke::new(1.5, ink), egui::StrokeKind::Middle);
    // The home button marks which way is "down" — below a tall device, to the
    // right of a wide one.
    let dot = if portrait {
        egui::pos2(body.center().x, body.bottom() - 2.5)
    } else {
        egui::pos2(body.right() - 2.5, body.center().y)
    };
    ui.painter().circle_filled(dot, 1.0, ink);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Human label for one `FormStartPosition` in the Start Position dropdown.
/// The wire spelling (`FormStartPosition::as_str`, e.g. `"TopLeft"`) is what
/// is persisted and what Grace/specialists see; this is display-only.
fn start_position_label(pos: cobolt_forms::model::FormStartPosition, tr: &Tr) -> &'static str {
    use cobolt_forms::model::FormStartPosition as SP;
    match pos {
        SP::System => tr.sp_system,
        SP::Custom => tr.sp_custom,
        SP::TopLeft => tr.sp_top_left,
        SP::TopCenter => tr.sp_top_center,
        SP::TopRight => tr.sp_top_right,
        SP::MiddleLeft => tr.sp_middle_left,
        SP::Center => tr.sp_center,
        SP::MiddleRight => tr.sp_middle_right,
        SP::BottomLeft => tr.sp_bottom_left,
        SP::BottomCenter => tr.sp_bottom_center,
        SP::BottomRight => tr.sp_bottom_right,
    }
}

/// A colour row whose visible label differs from the stored property key.
/// The key is what lives in the `.cfrm`, so relabelling a row never touches a
/// developer's saved colours.
fn color_row_labeled(
    ui: &mut Ui,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
) {
    let hex = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| "#F0F0F0".to_owned());
    let mut color = hex_to_color32(&hex);
    property_row_keyed(ui, label, Some(key), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            let new_hex = color32_to_hex(color);
            action
                .set_props
                .push((id.to_owned(), key.to_owned(), PropValue::String(new_hex)));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .color(Color32::GRAY)
                .small(),
        );
    });
}

/// A colour row for a property that may be EMPTY, meaning "the developer has
/// not chosen one".
///
/// The swatch opens on `effective` — the colour the control is drawing right
/// now — so an unnamed colour shows what the form shows instead of a
/// placeholder it never draws. Picking one writes hex and PINS it; a pinned row
/// grows a reset, because a property whose default is computed rather than
/// stored is otherwise a door that only shuts.
///
/// What "default" means is the caller's business — the palette's selection
/// colour for a ListBox, the popup's own constant for a ComboBox — so the row
/// says "default" and never names one of them.
fn color_row_effective(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    effective: Color32,
) {
    let stored = ctrl
        .get_prop(key)
        .map(|v| v.as_str().trim().to_owned())
        .unwrap_or_default();
    let named = !stored.is_empty();
    let mut color = if named {
        hex_to_color32(&stored)
    } else {
        effective
    };
    property_row_keyed(ui, label, Some(key), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(color32_to_hex(color)),
            ));
        }
        if named
            && ui
                .small_button("↺")
                .on_hover_text(crate::ui_text::tx("Back to the default colour"))
                .clicked()
        {
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(String::new()),
            ));
        }
        ui.label(
            RichText::new(if named {
                color32_to_hex(color)
            } else {
                crate::ui_text::tx("default").to_owned()
            })
            .monospace()
            .small()
            .color(Color32::GRAY),
        );
    });
}

/// The `Accent` row — any colour, straight from the picker (with the shared
/// colour memory), under whatever name that control calls it.
///
/// The property was limited to six names before it grew this row, and forms
/// saved back then still hold one, so the swatch resolves whatever is stored
/// through the painter's own table: it opens showing the colour the control
/// actually draws. Picking one writes it back as hex.
///
/// `label` is the row's caption, NOT the property key: a Switch calls this
/// colour "Checked color", because that is what it does there, while "Accent"
/// is a palette word from one theme and told the operator nothing (operator,
/// 2026-08-22). The stored key stays `Accent` on every control — renaming it
/// would silently drop the colour out of every form already saved.
fn accent_row(ui: &mut Ui, id: &str, ctrl: &Control, action: &mut InspectorAction, label: &str) {
    let stored = ctrl
        .get_prop("Accent")
        .map(|v| v.as_str().to_owned())
        .unwrap_or_default();
    let mut color = cobolt_forms::paint::knob_accent(&stored);
    property_row_keyed(ui, label, Some("Accent"), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            action.set_props.push((
                id.to_owned(),
                "Accent".to_owned(),
                PropValue::String(color32_to_hex(color)),
            ));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .monospace()
                .small()
                .color(Color32::GRAY),
        );
    });
}

fn color_row(ui: &mut Ui, id: &str, key: &str, ctrl: &Control, action: &mut InspectorAction) {
    let hex = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| "#F0F0F0".to_owned());
    let mut color = hex_to_color32(&hex);
    property_row_keyed(ui, key, Some(key), |ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            let new_hex = color32_to_hex(color);
            action
                .set_props
                .push((id.to_owned(), key.to_owned(), PropValue::String(new_hex)));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .monospace()
                .small()
                .color(Color32::GRAY),
        );
    });
}

/// Draw the icon a name resolves to, small, above the field that names it.
///
/// The catalogue is 660+ icons and no combo can hold it, so the name is typed —
/// and a typed name is exactly the thing that silently resolves to nothing. The
/// preview is how a typo shows up while the developer is still looking at it,
/// instead of as a blank column when the form runs.
fn icon_preview(ui: &mut Ui, current: &str, built_in: &str) {
    let name = {
        let n = current.trim();
        if n.is_empty() {
            built_in
        } else {
            n
        }
    };
    let known = cobolt_forms::icons::menu_icon_names().any(|n| n == name);
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 20.0), egui::Sense::hover());
    let box_rect = egui::Rect::from_min_size(rect.min + egui::vec2(4.0, 2.0), egui::Vec2::splat(16.0));
    if known {
        cobolt_forms::icons::draw_menu_icon(
            ui.painter(),
            box_rect,
            name,
            ui.visuals().text_color(),
        );
    }
    ui.painter().text(
        egui::pos2(box_rect.max.x + 8.0, rect.center().y),
        egui::Align2::LEFT_CENTER,
        if known {
            name.to_owned()
        } else {
            crate::ui_text::txf("{} — not in the catalogue", &[&name])
        },
        egui::FontId::proportional(10.0),
        if known {
            Color32::GRAY
        } else {
            Color32::from_rgb(200, 120, 120)
        },
    );
}

fn text_row_hint(
    ui: &mut Ui,
    hints: &mut HintState,
    ctrl_id: &str,
    prop_key: &str,
    cur: &str,
    label: &str,
    hint: &str,
    action: &mut InspectorAction,
) {
    let buf_key = format!("{ctrl_id}-{prop_key}");
    let widget_id = egui::Id::new(&buf_key);
    // Drawn this build — so `flush_orphaned_text_edits` leaves it alone.
    hints.seen.insert(buf_key.clone());
    let buf = hints
        .bufs
        .entry(buf_key)
        .or_insert_with(|| HintBuf {
            ctrl_id: ctrl_id.to_owned(),
            prop_key: prop_key.to_owned(),
            text: cur.to_owned(),
            base: cur.to_owned(),
        });
    // Take a value that changed elsewhere (undo, another editor) — but never
    // over the top of an edit in progress.
    if !buf.dirty() && buf.base != cur && !ui.memory(|m| m.has_focus(widget_id)) {
        buf.text = cur.to_owned();
        buf.base = cur.to_owned();
    }
    property_row_keyed(ui, label, Some(prop_key), |ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(&mut buf.text)
                .id(widget_id)
                .hint_text(crate::ui_text::tx(hint))
                .desired_width(ui.available_width()),
        );
        if resp.lost_focus() {
            buf.base = buf.text.clone();
            action.set_props.push((
                ctrl_id.to_owned(),
                prop_key.to_owned(),
                PropValue::String(buf.text.clone()),
            ));
        }
    });
}

/// Which directory the folder picker should open in, given whatever is
/// currently typed in the field.
///
/// Reopen where the developer already pointed when that folder still exists; if
/// the path names something that has since been moved or deleted, fall back to
/// its parent so they land nearby rather than at the OS default. Anything else
/// — blank, or a path whose parent is gone too — returns `None` and lets the OS
/// decide, which is better than starting somewhere arbitrary.
fn folder_dialog_start_dir(typed: &str) -> Option<std::path::PathBuf> {
    let typed = typed.trim();
    if typed.is_empty() {
        return None;
    }
    let start = std::path::Path::new(typed);
    if start.is_dir() {
        return Some(start.to_path_buf());
    }
    start
        .parent()
        .filter(|p| !p.as_os_str().is_empty() && p.is_dir())
        .map(|p| p.to_path_buf())
}

/// A folder-valued property: the text field of [`text_row_hint`], plus a browse
/// button that opens the OS folder picker and an `✕` that clears the choice.
///
/// The chosen path is stored ABSOLUTE, as the folder picked. A relative path,
/// typed on purpose, starts at the application's folder when the program runs
/// (`dropzone::destination_dir`) — the anchor a KnowledgeBase `Location` uses —
/// and at the working directory only where no host set one.
fn folder_row_hint(
    ui: &mut Ui,
    hints: &mut HintState,
    ctrl_id: &str,
    prop_key: &str,
    cur: &str,
    label: &str,
    hint: &str,
    action: &mut InspectorAction,
) {
    let buf_key = format!("{ctrl_id}-{prop_key}");
    let widget_id = egui::Id::new(&buf_key);
    // Drawn this build — so `flush_orphaned_text_edits` leaves it alone.
    hints.seen.insert(buf_key.clone());
    let buf = hints.bufs.entry(buf_key).or_insert_with(|| HintBuf {
        ctrl_id: ctrl_id.to_owned(),
        prop_key: prop_key.to_owned(),
        text: cur.to_owned(),
        base: cur.to_owned(),
    });
    // Take a value that changed elsewhere (undo, another editor) — but never
    // over the top of an edit in progress.
    if !buf.dirty() && buf.base != cur && !ui.memory(|m| m.has_focus(widget_id)) {
        buf.text = cur.to_owned();
        buf.base = cur.to_owned();
    }
    // Namespace the dialog by viewport, so the in-window inspector and a
    // detached Designer window never collect each other's result — the same
    // reason `image_browse_row` does it.
    let vp = ui.ctx().viewport_id();
    let pick_key = format!("dirpick:{ctrl_id}:{prop_key}:{vp:?}");
    let mut commit: Option<String> = None;
    property_row_keyed(ui, label, Some(prop_key), |ui| {
        // Buttons first, then the field takes what is left. That is the order
        // `image_browse_row` already uses in this panel, and it needs no width
        // arithmetic — nothing here can be squeezed out of the cell.
        if ui
            .button("📂")
            .on_hover_text(crate::ui_text::tx("Choose the destination folder…"))
            .clicked()
        {
            // Asynchronous, like every other picker here: a synchronous dialog
            // nests the OS event loop and aborts winit 0.30.
            let mut spec = crate::file_dialog::DialogSpec::folder();
            if let Some(dir) = folder_dialog_start_dir(&buf.text) {
                spec = spec.directory(dir);
            }
            crate::file_dialog::begin(ui.ctx(), &pick_key, spec);
        }
        // Keep repainting while the dialog is open so the result is collected.
        if crate::file_dialog::is_open(&pick_key) {
            ui.ctx().request_repaint();
        }
        if let Some(Some(p)) = crate::file_dialog::take(&pick_key) {
            commit = Some(p.display().to_string());
        }
        // Clear. Disabled when there is nothing to clear, so the button never
        // pretends to do something.
        let has_value = !buf.text.trim().is_empty();
        if ui
            .add_enabled(has_value, egui::Button::new("✕"))
            .on_hover_text(crate::ui_text::tx("Clear the destination folder"))
            .clicked()
        {
            commit = Some(String::new());
        }
        let resp = ui.add(
            egui::TextEdit::singleline(&mut buf.text)
                .id(widget_id)
                .hint_text(crate::ui_text::tx(hint))
                .desired_width(f32::INFINITY),
        );
        if resp.lost_focus() {
            buf.base = buf.text.clone();
            action.set_props.push((
                ctrl_id.to_owned(),
                prop_key.to_owned(),
                PropValue::String(buf.text.clone()),
            ));
        }
    });
    // A button wrote the value: mirror it into the buffer so the field shows it
    // at once, and record it as the new baseline so the sync above does not
    // read it back as someone else's change.
    if let Some(value) = commit {
        buf_set(hints, ctrl_id, prop_key, &value);
        action.set_props.push((
            ctrl_id.to_owned(),
            prop_key.to_owned(),
            PropValue::String(value),
        ));
    }
}

/// Force a hint buffer to `value`, baseline included.
fn buf_set(hints: &mut HintState, ctrl_id: &str, prop_key: &str, value: &str) {
    if let Some(b) = hints.bufs.get_mut(&format!("{ctrl_id}-{prop_key}")) {
        b.text = value.to_owned();
        b.base = value.to_owned();
    }
}

fn datagrid_color_modal_row(
    ui: &mut Ui,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    fallback: &str,
) {
    help_label(ui, crate::ui_text::tx(label), key);
    // An EMPTY value means "unset — the form theme decides", which is not the
    // same as absent and must not fall through to `hex_to_color32`'s generic
    // grey: the swatch would claim #F0F0F0 for a field the renderer actually
    // draws from the palette. Show the renderer's own fallback instead.
    let hex = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| fallback.to_owned());
    let mut color = hex_to_color32(&hex);
    ui.horizontal(|ui| {
        if color_edit_button_closing(ui, &mut color).changed() {
            action.set_props.push((
                id.to_owned(),
                key.to_owned(),
                PropValue::String(color32_to_hex(color)),
            ));
        }
        ui.label(
            RichText::new(color32_to_hex(color))
                .monospace()
                .small()
                .color(Color32::GRAY),
        );
    });
}

/// The icon picker's key for a Button column's icon, before the column's id.
const DG_BUTTON_ICON_KEY: &str = "dg-button-icon:";

/// Spec 106 R8, R9, R17 — the top of a column's details: its **Content** (Data or
/// Button), its title, and then a Button column's caption and icon, or the name a Data
/// column has in DATAGRID-ROW-CONTENT — with, under it, every reason that name cannot be
/// used, worded as Check words it. `true` when the column changed.
fn datagrid_column_content(
    ui: &mut Ui,
    grid_id: &str,
    index: usize,
    column: &mut cobolt_forms::model::DataGridColumn,
    problems: &[cobolt_forms::row_content::Problem],
    st: &mut super::datagrid_settings::SettingsState,
    tr: &Tr,
) -> bool {
    use super::icon_picker::IconRowAction;
    let mut changed = false;
    let warn = ui.visuals().warn_fg_color;
    egui::Grid::new(format!("dg_column_content_{grid_id}_{index}"))
        .num_columns(2)
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label(tr.dg_col_content);
            ui.horizontal(|ui| {
                let button = column.is_button();
                if ui.selectable_label(!button, tr.dg_col_content_data).clicked() && button {
                    super::datagrid_settings::set_button_content(column, false);
                    changed = true;
                }
                if ui.selectable_label(button, tr.dg_col_content_button).clicked() && !button {
                    super::datagrid_settings::set_button_content(column, true);
                    changed = true;
                }
            });
            ui.end_row();
            ui.label("Title");
            changed |= ui.add(egui::TextEdit::singleline(&mut column.title).desired_width(180.0)).changed();
            ui.end_row();
            if column.is_button() {
                ui.label(tr.dg_col_button_caption);
                changed |= ui
                    .add(egui::TextEdit::singleline(&mut column.button_caption).desired_width(180.0))
                    .changed();
                ui.end_row();
                ui.label(tr.dg_col_button_icon);
                let before = column.button_icon.clone();
                let wid = egui::Id::new(("dg_button_icon", grid_id, index));
                let (want, _) = super::icon_picker::name_row(ui, &mut column.button_icon, wid, "");
                match want {
                    IconRowAction::Pick => st.icon_picker.open(format!("{DG_BUTTON_ICON_KEY}{}", column.id)),
                    IconRowAction::Clear => column.button_icon.clear(),
                    IconRowAction::None => {}
                }
                changed |= before != column.button_icon;
                ui.end_row();
                // A Grid does not wrap a label on its own; these are sentences.
                if !column.has_own_button() {
                    ui.label("");
                    ui.add(egui::Label::new(RichText::new(tr.dg_col_button_needs_face).small().color(warn)).wrap());
                    ui.end_row();
                }
                ui.label("");
                ui.add(egui::Label::new(RichText::new(tr.dg_col_button_hint).small().weak()).wrap());
                ui.end_row();
            } else {
                ui.label(tr.dg_col_cobol_name);
                ui.label(RichText::new(cobolt_forms::row_content::column_name(column)).monospace());
                ui.end_row();
            }
            for p in problems.iter().filter(|p| p.column == index) {
                use cobolt_forms::row_content::ProblemKind as K;
                let text = match p.kind {
                    // Said above, beside the caption and icon.
                    K::SilentButton => continue,
                    K::NotAWord => tr.dg_col_warn_not_a_word,
                    K::TooLong => tr.dg_col_warn_too_long,
                    K::Reserved => tr.dg_col_warn_reserved,
                    K::GroupName => tr.dg_col_warn_group_name,
                    K::ClashesWithForm => tr.dg_col_warn_clash,
                    K::Duplicate => tr.dg_col_warn_duplicate,
                    K::ButtonNameTooLong => tr.dg_col_warn_button_too_long,
                };
                ui.label("");
                ui.add(egui::Label::new(RichText::new(format!("⚠ {}", text.replace("{}", &p.name))).small().color(warn)).wrap());
                ui.end_row();
            }
        });
    ui.add_space(4.0);
    changed
}

fn datagrid_text_modal_row(
    ui: &mut Ui,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    fallback: &str,
) {
    help_label(ui, crate::ui_text::tx(label), key);
    let mut value = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| fallback.to_owned());
    if ui
        .add(egui::TextEdit::singleline(&mut value).desired_width(180.0))
        .changed()
    {
        action
            .set_props
            .push((id.to_owned(), key.to_owned(), PropValue::String(value)));
    }
}

fn datagrid_int_modal_row(
    ui: &mut Ui,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    range: std::ops::RangeInclusive<i64>,
    fallback: i64,
) {
    help_label(ui, crate::ui_text::tx(label), key);
    let mut value = ctrl.get_prop(key).map(|v| v.as_i64()).unwrap_or(fallback);
    if ui
        .add(DragValue::new(&mut value).speed(1).range(range))
        .changed()
    {
        action
            .set_props
            .push((id.to_owned(), key.to_owned(), PropValue::Int(value)));
    }
}

fn datagrid_advanced_int_modal_row(
    ui: &mut Ui,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    range: std::ops::RangeInclusive<i64>,
    fallback: i64,
) {
    help_label(ui, crate::ui_text::tx(label), key);
    let advanced = DataGridAdvanced::from_control(ctrl);
    let mut value = match key {
        "RowHeight" => advanced.row_height as i64,
        "FrozenColumns" => advanced.frozen_columns as i64,
        "FrozenRows" => advanced.frozen_rows as i64,
        _ => ctrl.get_prop(key).map(|v| v.as_i64()).unwrap_or(fallback),
    };
    if ui
        .add(DragValue::new(&mut value).speed(1).range(range))
        .changed()
    {
        action
            .set_props
            .push((id.to_owned(), key.to_owned(), PropValue::Int(value)));
        let mut updated = DataGridAdvanced::from_control(ctrl);
        match key {
            "RowHeight" => updated.row_height = value.max(1).min(u16::MAX as i64) as u16,
            "FrozenColumns" => updated.frozen_columns = value.max(0) as usize,
            "FrozenRows" => updated.frozen_rows = value.max(0) as usize,
            _ => {}
        }
        if let Ok(json) = updated.to_json() {
            action.set_props.push((
                id.to_owned(),
                DATAGRID_ADVANCED_PROP.to_owned(),
                PropValue::String(json),
            ));
        }
    }
}

fn datagrid_grid_line_style_modal_row(
    ui: &mut Ui,
    id: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
) {
    ui.label(crate::ui_text::tx("Grid line style"));
    let current = DataGridAdvanced::from_control(ctrl).grid_line_style;
    egui::ComboBox::from_id_salt(format!("cb_{id}_GridLineStyle"))
        .selected_text(current.as_str())
        .width(140.0)
        .show_ui(ui, |ui| {
            for opt in ["Solid", "Dash", "Dots", "DashDot", "None"] {
                if ui.selectable_label(current.as_str() == opt, opt).clicked() {
                    action.set_props.push((
                        id.to_owned(),
                        "GridLineStyle".to_owned(),
                        PropValue::String(opt.to_owned()),
                    ));
                    let mut updated = DataGridAdvanced::from_control(ctrl);
                    updated.grid_line_style = DataGridGridLineStyle::from_str(opt);
                    if let Ok(json) = updated.to_json() {
                        action.set_props.push((
                            id.to_owned(),
                            DATAGRID_ADVANCED_PROP.to_owned(),
                            PropValue::String(json),
                        ));
                    }
                }
            }
        });
}

/// Bool property — grid cell style (label in left col, checkbox in right).
fn bool_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
) {
    help_label(ui, crate::ui_text::tx(label), key);
    let mut v = ctrl.get_prop(key).map(|p| p.as_bool()).unwrap_or(false);
    if ui.checkbox(&mut v, "").changed() {
        action
            .set_props
            .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Bool(v)));
    }
}

/// Bool property — inline horizontal style.
/// Read-only display of a control's runtime `Busy` flag (spec 032). `Busy` is
/// set by the async engine while an operation is in flight and is not
/// user-editable, so it is shown as a plain indicator rather than a checkbox.
fn busy_row_readonly(ui: &mut Ui, ctrl: &Control) {
    let busy = ctrl.get_prop("Busy").map(|p| p.as_bool()).unwrap_or(false);
    property_row(ui, "Busy:", |ui| {
        ui.add_enabled_ui(false, |ui| {
            ui.label(if busy { crate::ui_text::tx("running") } else { crate::ui_text::tx("idle") });
        });
    });
}

/// A single-line text property row (spec 058 T28).
///
/// The buffer lives in the panel's own `text_bufs` so typing is not lost to
/// a repaint, and the write lands on `lost_focus` — the same shape the
/// Snackbar's `Text` row already uses, lifted out so three Viewer rows do
/// not each repeat it.
/// Spec 117 T49 — the *Insight* and *Start page* rows under a Viewer's source (`Source`, or `View2Source` when the
/// Viewer is split): two pickers that write the `insight:` reference, so nobody types it. *Insight* lists the
/// project's insights with their state; *Start page* appears once the source is an insight and lists its pages (of the
/// pinned version when the reference pins one, else of the draft). `Source` stays the one place the choice is kept:
/// code that sets it, and the text row above, change what these rows show.
fn insight_source_rows(ui: &mut Ui, ctrl: &Control, id: &str, key: &str, tr: &crate::i18n::Tr, action: &mut InspectorAction) {
    use cobolt_forms::viewer_insight::{insight_reference, source_for_insight, source_with_page};
    let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
    let parsed = insight_reference(&cur);
    let insights = cached(&format!("insights:{}", project_path("insights").display()), project_insights);
    let view2 = key == "View2Source";
    let (label, help, page_label, page_help) = if view2 {
        ("View2 Insight", "View2Insight", "View2 Start page", "View2InsightStartPage")
    } else {
        ("Insight", "Insight", "Start page", "InsightStartPage")
    };
    let set = |action: &mut InspectorAction, value: String| action.set_props.push((id.to_owned(), key.to_owned(), PropValue::String(value)));
    property_row_keyed(ui, label, Some(help), |ui| {
        let none = crate::ui_text::tx("(none)");
        let shown = match &parsed {
            Some(Ok(r)) => insights.iter().find(|i| i.0 == r.name).map(|i| i.1.clone()).unwrap_or_else(|| format!("{} ⚠", r.name)),
            Some(Err(_)) => format!("{} ⚠", cur.trim()),
            None => none.to_owned(),
        };
        egui::ComboBox::from_id_salt(format!("insrc_{id}_{key}"))
            .selected_text(shown)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if ui.selectable_label(parsed.is_none(), none).clicked() && parsed.is_some() {
                    set(action, String::new());
                }
                if insights.is_empty() {
                    ui.label(egui::RichText::new(tr.prop_viewer_no_insights).weak());
                }
                for (insight_id, name, state) in insights.iter() {
                    let on = matches!(&parsed, Some(Ok(r)) if &r.name == insight_id);
                    let text = format!("{name}  ·  {state}");
                    if ui.selectable_label(on, text).on_hover_text(format!("insight:{insight_id}")).clicked() && !on {
                        set(action, source_for_insight(&cur, insight_id));
                    }
                }
            })
            .response
            .on_hover_text(tr.prop_viewer_insight_pick);
    });
    let Some(Ok(reference)) = parsed else { return };
    let file = match reference.pin {
        cobolt_forms::viewer_insight::InsightPin::Version(n) => format!("{}/insight.cins", reference.version_folder(n)),
        cobolt_forms::viewer_insight::InsightPin::Live => reference.draft_file(),
    };
    let path = project_path(&file);
    let pages = cached(&format!("pages:{}", path.display()), || insight_pages(&path));
    property_row_keyed(ui, page_label, Some(page_help), |ui| {
        let first = crate::ui_text::tx("First page");
        let shown = match &reference.page {
            None => first.to_owned(),
            Some(p) => pages.iter().find(|(pid, _)| pid == p).map(|(_, n)| n.clone()).unwrap_or_else(|| format!("{p} ⚠")),
        };
        egui::ComboBox::from_id_salt(format!("inspage_{id}_{key}"))
            .selected_text(shown)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                if ui.selectable_label(reference.page.is_none(), first).clicked() && reference.page.is_some() {
                    if let Some(s) = source_with_page(&cur, None) {
                        set(action, s);
                    }
                }
                for (page_id, name) in pages.iter() {
                    let on = reference.page.as_deref() == Some(page_id.as_str());
                    let text = name.clone();
                    if ui.selectable_label(on, text).on_hover_text(format!("#{page_id}")).clicked() && !on {
                        if let Some(s) = source_with_page(&cur, Some(page_id)) {
                            set(action, s);
                        }
                    }
                }
            });
    });
}

#[cfg(test)]
thread_local! {
    /// The project a test draws the insight rows against, without moving the process-wide asset anchor.
    static TEST_PROJECT: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
}

/// `rel`, a path in the open project (the asset anchor; a test's own project in tests).
fn project_path(rel: &str) -> std::path::PathBuf {
    #[cfg(test)]
    if let Some(root) = TEST_PROJECT.with(|t| t.borrow().clone()) {
        return root.join(rel);
    }
    cobolt_forms::assets::resolve(rel)
}

/// The pages of the insight definition at `path`, as their id and name, in their order; none when it does not read.
fn insight_pages(path: &std::path::Path) -> Vec<(String, String)> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|t| cobolt_insight::model::insight::Insight::from_json(&t).ok())
        .map(|i| i.pages.into_iter().map(|p| (p.id, p.name)).collect())
        .unwrap_or_default()
}

/// `read()`'s answer for `key`, read again at most every two seconds: the Properties pane is drawn each frame, and the
/// insight rows need not read the project's files that often (T49).
fn cached<T: Clone + 'static>(key: &str, read: impl FnOnce() -> T) -> T {
    use std::any::Any;
    thread_local! {
        static CACHE: std::cell::RefCell<std::collections::HashMap<String, (std::time::Instant, Box<dyn Any>)>> =
            std::cell::RefCell::new(std::collections::HashMap::new());
    }
    let fresh = CACHE.with(|c| {
        c.borrow()
            .get(key)
            .filter(|(at, _)| at.elapsed() < std::time::Duration::from_secs(2))
            .and_then(|(_, v)| v.downcast_ref::<T>().cloned())
    });
    if let Some(v) = fresh {
        return v;
    }
    let v = read();
    CACHE.with(|c| c.borrow_mut().insert(key.to_owned(), (std::time::Instant::now(), Box::new(v.clone()))));
    v
}

/// The project's insights for the Viewer's *Insight* row (spec 117 §11.2, T49): each folder under
/// `insights/` that holds an `insight.cins`, as its id, its name and its state, in name order.
fn project_insights() -> Vec<(String, String, String)> {
    let root = project_path("insights");
    let Ok(entries) = std::fs::read_dir(&root) else { return Vec::new() };
    let mut out = Vec::new();
    for e in entries.flatten() {
        let dir = e.path();
        let Some(id) = dir.file_name().and_then(|n| n.to_str()).map(str::to_owned) else { continue };
        let Ok(text) = std::fs::read_to_string(dir.join("insight.cins")) else { continue };
        if !cobolt_insight::state::is_insight_id(&id) {
            continue;
        }
        let name = cobolt_insight::model::insight::Insight::from_json(&text).map(|i| i.name).unwrap_or_else(|_| id.clone());
        let state = std::fs::read_to_string(dir.join("state.toml"))
            .ok()
            .and_then(|t| cobolt_insight::state::StateFile::from_toml(&t).ok())
            .map(|r| r.file.state.word())
            .unwrap_or("Created");
        out.push((id, name, state.to_owned()));
    }
    out.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    out
}

/// Spec 117 T66 — a Viewer's `InsightIdentity`: the application's own identity, or one of the form's
/// AwsCognito controls. A name that is none of them (a control since renamed or deleted) stays shown,
/// marked, so it is seen and changed rather than lost. View 1 shows what runs, the unprefixed alias
/// included, and a choice there clears the alias so that it cannot outlive the choice.
fn identity_row(ui: &mut Ui, ctrl_id: &str, view: usize, ctrl: &Control, action: &mut InspectorAction, cognito: &[String]) {
    let key = format!("View{view}InsightIdentity");
    let key = key.as_str();
    let application = crate::ui_text::tx("(the application)").to_owned();
    let alias = ctrl.get_prop("InsightIdentity").map(|v| v.as_str().trim().to_owned()).unwrap_or_default();
    let current = cobolt_forms::viewer_insight::view_setting(ctrl, "InsightIdentity", if view == 1 { 0 } else { view });
    let known = current.is_empty() || cognito.iter().any(|c| c.eq_ignore_ascii_case(&current));
    let shown = match (current.is_empty(), known) {
        (true, _) => application.clone(),
        (false, true) => current.clone(),
        (false, false) => crate::ui_text::txf("{} (not an AwsCognito control of this form)", &[&current]),
    };
    property_row_keyed(ui, key, Some(key), |ui| {
        let combo = egui::ComboBox::from_id_salt(format!("pg_{ctrl_id}_{key}"))
            .selected_text(shown)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                let options = std::iter::once((String::new(), application.clone())).chain(cognito.iter().map(|c| (c.clone(), c.clone())));
                for (value, label) in options {
                    if ui.selectable_label(value.eq_ignore_ascii_case(&current), label).clicked() && !value.eq_ignore_ascii_case(&current) {
                        action.set_props.push((ctrl_id.to_owned(), key.to_owned(), PropValue::String(value)));
                        if view == 1 && !alias.is_empty() {
                            action.set_props.push((ctrl_id.to_owned(), "InsightIdentity".to_owned(), PropValue::String(String::new())));
                        }
                    }
                }
            });
        if current.is_empty() {
            combo.response.on_hover_text(APPLICATION_IDENTITY_WARNING);
        }
    });
}

/// Spec 117 T66 (operator 2026-12-18, in English): what an empty `InsightIdentity` lends the computer's user.
pub const APPLICATION_IDENTITY_WARNING: &str = "Warning: with (the application), the insight's data calls carry the application's own token, or none. \
A local Backend with auth.local_os_user = true answers a call that carries none as this computer's user, with its groups, \
and any program on this computer can call that Backend as that user. Name an AwsCognito control here when the insight's \
row or column policies must know who is reading.";

/// The ids of the AwsCognito controls among `controls` and their children (spec 117 T66).
pub fn cognito_control_ids(controls: &[Control]) -> Vec<String> {
    let mut out = Vec::new();
    for c in controls {
        if c.control_type == ControlType::AwsCognito {
            out.push(c.id.clone());
        }
        out.extend(cognito_control_ids(&c.children));
    }
    out
}

fn text_prop_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    bufs: &mut std::collections::HashMap<String, String>,
) {
    let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
    let buf_key = format!("{ctrl_id}-{key}");
    let wid = egui::Id::new(&buf_key);
    let focused = ui.memory(|m| m.has_focus(wid));
    let buf = bufs.entry(buf_key).or_insert_with(|| cur.clone());
    if *buf != cur && !focused {
        *buf = cur;
    }
    property_row_keyed(ui, label, Some(key), |ui| {
        let resp = ui.add(
            egui::TextEdit::singleline(buf).id(wid).desired_width(ui.available_width()),
        );
        if resp.lost_focus() {
            action.set_props.push((ctrl_id.to_owned(), key.into(), PropValue::String(buf.clone())));
        }
    });
}

fn bool_row_inline(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
) {
    let mut v = ctrl.get_prop(key).map(|p| p.as_bool()).unwrap_or(false);
    property_row_keyed(ui, label, Some(key), |ui| {
        if ui.checkbox(&mut v, "").changed() {
            action
                .set_props
                .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Bool(v)));
        }
    });
}

/// Inline integer editor (label + DragValue), clamped to `range`.
fn int_row_inline(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    range: std::ops::RangeInclusive<i64>,
) {
    // A form saved before this property existed carries no value. Showing 0
    // would read as "off" while the renderer is using the type's real default,
    // so fall back to that default instead.
    let mut v = ctrl
        .get_prop(key)
        .map(|p| p.as_i64())
        .or_else(|| Control::default_prop(ctrl.control_type.clone(), key).map(|p| p.as_i64()))
        .unwrap_or(0);
    property_row_keyed(ui, label, Some(key), |ui| {
        if ui
            .add(DragValue::new(&mut v).speed(1).range(range))
            .changed()
        {
            action
                .set_props
                .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Int(v)));
        }
    });
}

fn combo_row_labeled(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    opts: &[&str],
) {
    if !search_shows(ui, label, Some(key)) {
        return;
    }
    let cur = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| opts[0].to_owned());
    help_label(ui, crate::ui_text::tx(label), key);
    egui::ComboBox::from_id_salt(format!("cb_{ctrl_id}_{key}"))
        .selected_text(&cur)
        .width(140.0)
        .show_ui(ui, |ui| {
            for &opt in opts {
                if ui.selectable_label(cur == opt, opt).clicked() {
                    action.set_props.push((
                        ctrl_id.to_owned(),
                        key.to_owned(),
                        PropValue::String(opt.to_owned()),
                    ));
                }
            }
        });
}

/// Combo row — inline style with a display label distinct from the stored
/// property key (e.g. "Horizontal alignment" editing `TextAlignment`).
/// `fallback` is shown when the control predates the property — it must match
/// what the renderer actually does for a missing value (e.g. "Middle", which
/// is NOT the first list entry).
fn combo_row_inline_labeled(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    opts: &[&str],
    fallback: &str,
) {
    let cur = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| fallback.to_owned());
    property_row_keyed(ui, label, Some(key), |ui| {
        egui::ComboBox::from_id_salt(format!("cbi_{ctrl_id}_{key}"))
            .selected_text(&cur)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for &opt in opts {
                    if ui.selectable_label(cur == opt, opt).clicked() {
                        action.set_props.push((
                            ctrl_id.to_owned(),
                            key.to_owned(),
                            PropValue::String(opt.to_owned()),
                        ));
                    }
                }
            });
    });
}

/// Spec 056 R27 — a control whose position another control owns: a
/// Splitter's pane, a SideMenu's footer, anything inside a Splitter or a
/// SideMenu, and everything inside a repeating group's template.
fn layout_owner_positioned(form: &Form, ctrl: &Control) -> bool {
    if ctrl.is_splitter_pane() || ctrl.is_side_menu_footer() || ctrl.is_side_menu_header() {
        return true;
    }
    let mut cur = ctrl.parent.as_deref().and_then(|p| form.find_control(p));
    let mut first = true;
    while let Some(p) = cur {
        let repeating = p.control_type == ControlType::GroupBox
            && p.get_prop("IsRepeatingGroup").is_some_and(|v| v.as_bool());
        if repeating || (first && !p.is_container()) {
            return true;
        }
        first = false;
        cur = p.parent.as_deref().and_then(|q| form.find_control(q));
    }
    false
}

/// `Anchor` as four edge checkboxes (spec 056 R32), written back as the
/// canonical edge text.
fn layout_edges_row(ui: &mut Ui, id: &str, ctrl: &Control, action: &mut InspectorAction, tr: &Tr) {
    let mut e = cobolt_forms::layout::props::anchor(ctrl);
    property_row_keyed(ui, tr.lbl_anchor, Some("Anchor"), |ui| {
        let before = e;
        ui.checkbox(&mut e.top, tr.lbl_edge_top);
        ui.checkbox(&mut e.bottom, tr.lbl_edge_bottom);
        ui.checkbox(&mut e.left, tr.lbl_edge_left);
        ui.checkbox(&mut e.right, tr.lbl_edge_right);
        if e != before {
            action
                .set_props
                .push((id.to_owned(), "Anchor".into(), PropValue::String(e.to_text())));
        }
    });
}

/// A free-text layout value (a decimal, a track list, an optional side
/// padding), committed when the field loses focus.
#[allow(clippy::too_many_arguments)]
fn layout_text_row(
    ui: &mut Ui,
    bufs: &mut std::collections::HashMap<String, String>,
    id: &str,
    key: &str,
    label: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    hint: Option<&str>,
) {
    let cur = ctrl
        .get_prop(key)
        .map(|v| v.to_xml_string())
        .or_else(|| cobolt_forms::layout::defaults::control_default(&ctrl.control_type, key).map(|v| v.to_xml_string()))
        .unwrap_or_default();
    let vp = ui.ctx().viewport_id();
    let buf_key = format!("{id}-{key}:{vp:?}");
    let wid = egui::Id::new(&buf_key);
    let focused = ui.memory(|m| m.has_focus(wid));
    let buf = bufs.entry(buf_key).or_insert_with(|| cur.clone());
    if *buf != cur && !focused {
        *buf = cur.clone();
    }
    property_row_keyed(ui, label, Some(key), |ui| {
        let mut edit = egui::TextEdit::singleline(buf).id(wid).desired_width(120.0);
        if let Some(h) = hint {
            edit = edit.hint_text(h);
        }
        let resp = ui.add(edit);
        if resp.lost_focus() && buf.trim() != cur {
            action
                .set_props
                .push((id.to_owned(), key.to_owned(), PropValue::String(buf.trim().to_owned())));
        }
    });
}

/// One row of a layout container's properties (spec 056 R52, R55, R57),
/// described once and drawn for a control ([`layout_container_rows`]) or for
/// the form ([`form_layout_rows`]).
#[derive(Clone, Copy)]
enum LayoutRowKind {
    Combo(&'static [&'static str], &'static str),
    Int(i64, i64),
    Text(&'static str),
    Bool,
}

/// The container rows for `mode`, in display order.
fn container_row_specs(
    mode: cobolt_forms::layout::LayoutMode,
    tr: &Tr,
) -> Vec<(&'static str, &'static str, LayoutRowKind)> {
    use cobolt_forms::layout::{defaults as d, LayoutMode};
    use LayoutRowKind::*;
    const ALIGN: &[&str] = &["Stretch", "Start", "Center", "End"];
    let mut rows = match mode {
        LayoutMode::Absolute => vec![],
        LayoutMode::Flex => vec![
            ("FlexDirection", tr.lbl_flex_direction, Combo(&["Row", "Column", "RowReverse", "ColumnReverse"], d::FLEX_DIRECTION)),
            ("FlexWrap", tr.lbl_flex_wrap, Combo(&["NoWrap", "Wrap", "WrapReverse"], d::FLEX_WRAP)),
            ("JustifyContent", tr.lbl_justify_content, Combo(&["Start", "Center", "End", "SpaceBetween", "SpaceAround", "SpaceEvenly"], d::JUSTIFY_CONTENT)),
            ("AlignItems", tr.lbl_align_items, Combo(ALIGN, d::ALIGN_ITEMS)),
            ("AlignContent", tr.lbl_align_content, Combo(&["Stretch", "Start", "Center", "End", "SpaceBetween", "SpaceAround"], d::ALIGN_CONTENT)),
        ],
        LayoutMode::Grid => vec![
            ("GridColumns", tr.lbl_grid_columns, Text("1fr 1fr")),
            ("GridRows", tr.lbl_grid_rows, Text("Auto")),
            ("GridMerges", tr.lbl_grid_merges, Text("R1C1:R1C2")),
            ("JustifyItems", tr.lbl_justify_items, Combo(ALIGN, d::JUSTIFY_ITEMS)),
            ("AlignItems", tr.lbl_align_items, Combo(ALIGN, d::ALIGN_ITEMS)),
        ],
        LayoutMode::Flow => vec![
            ("FlowDirection", tr.lbl_flow_direction, Combo(&["LeftToRight", "TopDown", "RightToLeft", "BottomUp"], d::FLOW_DIRECTION)),
            ("WrapContents", tr.lbl_wrap_contents, Bool),
        ],
    };
    if mode != LayoutMode::Absolute {
        rows.push(("Gap", tr.lbl_gap, Int(0, 500)));
        if mode != LayoutMode::Flow {
            rows.push(("RowGap", tr.lbl_row_gap, Text("Gap")));
            rows.push(("ColumnGap", tr.lbl_column_gap, Text("Gap")));
        }
    }
    rows
}

/// A container control's own layout rows.
fn layout_container_rows(
    ui: &mut Ui,
    bufs: &mut std::collections::HashMap<String, String>,
    id: &str,
    mode: cobolt_forms::layout::LayoutMode,
    ctrl: &Control,
    action: &mut InspectorAction,
    tr: &Tr,
) {
    for (key, label, kind) in container_row_specs(mode, tr) {
        match kind {
            LayoutRowKind::Combo(opts, fallback) => combo_row_inline_labeled(ui, id, key, label, ctrl, action, opts, fallback),
            LayoutRowKind::Int(lo, hi) => int_row_inline(ui, id, key, label, ctrl, action, lo..=hi),
            LayoutRowKind::Text(hint) => layout_text_row(ui, bufs, id, key, label, ctrl, action, Some(hint)),
            LayoutRowKind::Bool => bool_row_inline(ui, id, key, label, ctrl, action),
        }
    }
}

/// One form-level layout row: the value is read from the form's layout bag
/// (defaults included) and a change goes out as a form property.
fn form_layout_row(
    ui: &mut Ui,
    bufs: &mut std::collections::HashMap<String, String>,
    form: &Form,
    key: &str,
    label: &str,
    kind: LayoutRowKind,
    action: &mut InspectorAction,
) {
    use cobolt_forms::layout::props::{FormBag, PropSource};
    let bag = FormBag(&form.layout);
    let cur = bag.text(key);
    match kind {
        LayoutRowKind::Combo(opts, _) => {
            property_row_keyed(ui, label, Some(key), |ui| {
                egui::ComboBox::from_id_salt(format!("form_layout_{key}"))
                    .selected_text(&cur)
                    .width(ui.available_width())
                    .show_ui(ui, |ui| {
                        for &opt in opts {
                            if ui.selectable_label(cur == opt, opt).clicked() {
                                action.form_props.push((key.to_owned(), opt.to_owned()));
                            }
                        }
                    });
            });
        }
        LayoutRowKind::Int(lo, hi) => {
            let mut v = bag.number(key) as i64;
            property_row_keyed(ui, label, Some(key), |ui| {
                if ui.add(DragValue::new(&mut v).speed(1).range(lo..=hi)).changed() {
                    action.form_props.push((key.to_owned(), v.to_string()));
                }
            });
        }
        LayoutRowKind::Bool => {
            let mut v = bag.flag(key);
            property_row_keyed(ui, label, Some(key), |ui| {
                if ui.checkbox(&mut v, "").changed() {
                    action.form_props.push((key.to_owned(), v.to_string()));
                }
            });
        }
        LayoutRowKind::Text(hint) => {
            let vp = ui.ctx().viewport_id();
            let buf_key = format!("form-{key}:{vp:?}");
            let wid = egui::Id::new(&buf_key);
            let focused = ui.memory(|m| m.has_focus(wid));
            let buf = bufs.entry(buf_key).or_insert_with(|| cur.clone());
            if *buf != cur && !focused {
                *buf = cur.clone();
            }
            property_row_keyed(ui, label, Some(key), |ui| {
                let resp = ui.add(egui::TextEdit::singleline(buf).id(wid).desired_width(120.0).hint_text(hint));
                if resp.lost_focus() && buf.trim() != cur {
                    action.form_props.push((key.to_owned(), buf.trim().to_owned()));
                }
            });
        }
    }
}

/// The form's own container rows for `mode`.
fn form_layout_rows(
    ui: &mut Ui,
    bufs: &mut std::collections::HashMap<String, String>,
    form: &Form,
    mode: cobolt_forms::layout::LayoutMode,
    action: &mut InspectorAction,
    tr: &Tr,
) {
    for (key, label, kind) in container_row_specs(mode, tr) {
        form_layout_row(ui, bufs, form, key, label, kind, action);
    }
}

/// Combo row — inline horizontal style.
fn combo_row_inline(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    opts: &[&str],
) {
    let cur = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_else(|| opts[0].to_owned());
    property_row_keyed(ui, key, Some(key), |ui| {
        egui::ComboBox::from_id_salt(format!("cbi_{ctrl_id}_{key}"))
            .selected_text(&cur)
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for &opt in opts {
                    if ui.selectable_label(cur == opt, opt).clicked() {
                        action.set_props.push((
                            ctrl_id.to_owned(),
                            key.to_owned(),
                            PropValue::String(opt.to_owned()),
                        ));
                    }
                }
            });
    });
}

fn user_control_child_controls<'a>(form: &'a Form, root_id: &str) -> Vec<&'a Control> {
    fn collect<'a>(form: &'a Form, parent_id: &str, out: &mut Vec<&'a Control>) {
        let mut children: Vec<&Control> = form
            .controls
            .iter()
            .filter(|ctrl| {
                ctrl.parent
                    .as_deref()
                    .map(|parent| parent.eq_ignore_ascii_case(parent_id))
                    .unwrap_or(false)
            })
            .collect();
        children.sort_by(|a, b| a.z_order.cmp(&b.z_order).then_with(|| a.id.cmp(&b.id)));

        for child in children {
            out.push(child);
            collect(form, &child.id, out);
        }
    }

    let mut children = Vec::new();
    collect(form, root_id, &mut children);
    children
}

fn child_prop_row(
    ui: &mut Ui,
    bufs: &mut std::collections::HashMap<String, String>,
    ctrl_id: &str,
    key: &str,
    value: &PropValue,
    action: &mut InspectorAction,
) {
    let label = format!("{ctrl_id}.{key}");
    property_row_keyed(ui, &label, Some(key), |ui| match value {
        PropValue::Bool(current) => {
            let mut v = *current;
            if ui.checkbox(&mut v, "").changed() {
                action
                    .set_props
                    .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Bool(v)));
            }
        }
        PropValue::Int(current) => {
            let mut v = *current;
            if ui.add(DragValue::new(&mut v).speed(1)).changed() {
                action
                    .set_props
                    .push((ctrl_id.to_owned(), key.to_owned(), PropValue::Int(v)));
            }
        }
        PropValue::String(current) => {
            let buf_key = format!("uc-child:{ctrl_id}:{key}");
            let widget_id = egui::Id::new(&buf_key);
            let buf = bufs.entry(buf_key).or_insert_with(|| current.clone());
            if *buf != *current && !ui.memory(|m| m.has_focus(widget_id)) {
                *buf = current.clone();
            }
            if ui
                .add(
                    egui::TextEdit::singleline(buf)
                        .id(widget_id)
                        .desired_width(ui.available_width()),
                )
                .lost_focus()
            {
                action.set_props.push((
                    ctrl_id.to_owned(),
                    key.to_owned(),
                    PropValue::String(buf.clone()),
                ));
            }
        }
    });
}

/// Border colour + style rows.
fn border_rows(
    ui: &mut Ui,
    ctrl_id: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    _bufs: &mut std::collections::HashMap<String, String>,
) {
    if ctrl.get_prop("BorderColor").is_some() {
        color_row(ui, ctrl_id, "BorderColor", ctrl, action);
    }
    if ctrl.get_prop("BorderStyle").is_some() {
        combo_row_inline(
            ui,
            ctrl_id,
            "BorderStyle",
            ctrl,
            action,
            &["None", "Single", "Fixed3D", "Raised", "Sunken", "Glow"],
        );
        glow_color_rows(ui, ctrl_id, ctrl, action);
    }
    if ctrl.get_prop("BorderWidth").is_some() {
        int_row_inline(
            ui,
            ctrl_id,
            "BorderWidth",
            "Border width",
            ctrl,
            action,
            0..=10,
        );
    }
}

/// Browse button + text field for an image path property.
fn image_browse_row(
    ui: &mut Ui,
    ctrl_id: &str,
    key: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    bufs: &mut std::collections::HashMap<String, String>,
) {
    if !search_shows(ui, key, Some(key)) {
        return;
    }
    let cur = ctrl
        .get_prop(key)
        .map(|v| v.as_str().to_owned())
        .unwrap_or_default();
    // Namespace by viewport so the in-window inspector and a detached Designer
    // window don't share buffer/dialog state for the same control (see the form
    // background picker for the rationale).
    let vp = ui.ctx().viewport_id();
    let buf_key = format!("{ctrl_id}-{key}:{vp:?}");
    let wid = egui::Id::new(&buf_key);
    let buf = bufs.entry(buf_key).or_insert(cur.clone());
    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
        *buf = cur;
    }
    let pick_key = format!("imgpick:{ctrl_id}:{key}:{vp:?}");
    ui.horizontal(|ui| {
        help_label(ui, key, key);
        // Open the native picker asynchronously — a synchronous dialog nests the
        // OS event loop and aborts winit 0.30.
        if ui
            .button("📂")
            .on_hover_text(crate::i18n::current_tr(ui.ctx()).tip_browse_image)
            .clicked()
        {
            crate::file_dialog::open_file(
                ui.ctx(),
                &pick_key,
                "Images",
                &["png", "jpg", "jpeg", "bmp", "gif", "ico", "webp", "svg"],
            );
        }
        // Keep repainting while the dialog is open so the result is collected.
        if crate::file_dialog::is_open(&pick_key) {
            ui.ctx().request_repaint();
        }
        if let Some(Some(p)) = crate::file_dialog::take(&pick_key) {
            let path_str = store_image_path(&p);
            *buf = path_str.clone();
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(path_str),
            ));
        }
        if ui
            .add(
                egui::TextEdit::singleline(buf)
                    .id(wid)
                    .hint_text(crate::ui_text::tx("(none)"))
                    .desired_width(f32::INFINITY),
            )
            .lost_focus()
        {
            action.set_props.push((
                ctrl_id.to_owned(),
                key.to_owned(),
                PropValue::String(buf.clone()),
            ));
        }
    });
}

/// ComboBox / ListBox: the text file its items are read from as the form
/// opens (`ItemsFile`). 📂 picks a `.txt`; ✕ clears the path AND the items,
/// so nothing designed is left behind to show in its place.
fn items_file_row(
    ui: &mut Ui,
    ctrl_id: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    bufs: &mut std::collections::HashMap<String, String>,
    tr: &crate::i18n::Tr,
) {
    let key = cobolt_forms::items_file::ITEMS_FILE;
    let cur = ctrl.get_prop(key).map(|v| v.as_str().to_owned()).unwrap_or_default();
    let vp = ui.ctx().viewport_id();
    let buf_key = format!("{ctrl_id}-{key}:{vp:?}");
    let wid = egui::Id::new(&buf_key);
    let buf = bufs.entry(buf_key).or_insert(cur.clone());
    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
        *buf = cur.clone();
    }
    let pick_key = format!("itemsfile:{ctrl_id}:{vp:?}");
    if !search_shows(ui, tr.items_file_label, Some(key)) {
        return;
    }
    ui.horizontal(|ui| {
        help_label(ui, tr.items_file_label, key);
        // Asynchronous, like every picker here: a synchronous dialog nests the
        // OS event loop and aborts winit 0.30.
        if ui.button("📂").on_hover_text(tr.items_file_browse).clicked() {
            crate::file_dialog::open_file(ui.ctx(), &pick_key, "Text", &["txt"]);
        }
        if crate::file_dialog::is_open(&pick_key) {
            ui.ctx().request_repaint();
        }
        if let Some(Some(p)) = crate::file_dialog::take(&pick_key) {
            let path_str = store_asset_path(&p);
            *buf = path_str.clone();
            action.set_props.push((ctrl_id.to_owned(), key.to_owned(), PropValue::String(path_str)));
        }
        if ui
            .add_enabled(!cur.is_empty(), egui::Button::new("✕"))
            .on_hover_text(tr.items_file_clear)
            .clicked()
        {
            buf.clear();
            action.set_props.push((ctrl_id.to_owned(), key.to_owned(), PropValue::String(String::new())));
            action.set_props.push((ctrl_id.to_owned(), "Items".to_owned(), PropValue::String(String::new())));
        }
        if ui
            .add(
                egui::TextEdit::singleline(buf)
                    .id(wid)
                    .hint_text(crate::ui_text::tx("(none)"))
                    .desired_width(f32::INFINITY),
            )
            .on_hover_text(tr.items_file_browse)
            .lost_focus()
        {
            action.set_props.push((ctrl_id.to_owned(), key.to_owned(), PropValue::String(buf.clone())));
        }
    });
}

/// How many lines the list-item editor shows before it scrolls (operator,
/// 2026-08-17). Five, and never a sixth: the box is a fixed window on the
/// list, not a panel that grows a line every time one is typed.
const ITEM_EDITOR_ROWS: usize = 5;

/// The air between the border and the text — the margin a `TextEdit` keeps for
/// itself (`Margin::symmetric(4, 2)`): 2 above and 2 below, 4 either side.
const ITEM_EDITOR_MARGIN_Y: f32 = 4.0;
const ITEM_EDITOR_MARGIN_X: f32 = 8.0;

/// The scrolling part: rows × line height, and nothing else.
///
/// It comes from the row COUNT and the font, never from how many items the
/// developer has typed — there is no path by which the content can size the
/// box it lives in.
fn item_editor_text_height(ui: &Ui, rows: usize) -> f32 {
    ui.text_style_height(&egui::TextStyle::Body) * rows as f32
}

/// The whole box: the text area plus the air around it.
fn item_editor_height(ui: &Ui, rows: usize) -> f32 {
    item_editor_text_height(ui, rows) + ITEM_EDITOR_MARGIN_Y
}

/// What the bounded editor drew, for the caller and for the tests that prove
/// the box stays put however long the list gets.
struct BoundedEditor {
    response: egui::Response,
    #[cfg(test)]
    viewport_h: f32,
    #[cfg(test)]
    content_h: f32,
    /// The border's rect — the thing that must not move or be cut.
    #[cfg(test)]
    frame_rect: egui::Rect,
}

/// A bounded multiline editor: [`ITEM_EDITOR_ROWS`] lines of text and no more,
/// with the rest reachable by scrolling. Shared by every long-text row in the
/// pane — the ListBox/ComboBox item list and a TextBox's wrapped `Text`.
///
/// A bare `TextEdit::multiline` grows a line every time one is typed, which is
/// what the inspector used to do — ten items made a ten-line box and pushed
/// everything under it off the pane. The box is now sized from the row count
/// alone; the text inside it scrolls.
///
/// The BORDER is drawn here, around the box, and not by the `TextEdit`: a text
/// edit's own frame is part of the thing that scrolls, so as soon as the list
/// was longer than the box its top and bottom edges scrolled out of the
/// viewport and the border read as cut open (operator, 2026-08-17). Drawn by
/// the container it is a fixed window on the list, whole at any scroll offset.
fn bounded_multiline_editor(ui: &mut Ui, wid: egui::Id, buf: &mut String) -> BoundedEditor {
    let text_h = item_editor_text_height(ui, ITEM_EDITOR_ROWS);
    let box_h = text_h + ITEM_EDITOR_MARGIN_Y;
    let box_w = ui.available_width();
    ui.allocate_ui(egui::vec2(box_w, box_h), |ui| {
        ui.set_min_size(egui::vec2(box_w, box_h));
        ui.set_max_size(egui::vec2(box_w, box_h));
        let bounds = ui.max_rect();

        // The same fill, stroke and radius a `TextEdit` would have chosen for
        // itself, so nothing about the box looks different from every other
        // field in the inspector — only where it is painted from has changed.
        let focused = ui.memory(|m| m.has_focus(wid));
        let hovered = ui.rect_contains_pointer(bounds);
        let (fill, stroke, corner) = {
            let visuals = ui.visuals();
            let w = if focused {
                &visuals.widgets.active
            } else if hovered {
                &visuals.widgets.hovered
            } else {
                &visuals.widgets.inactive
            };
            let stroke = if focused {
                visuals.selection.stroke
            } else {
                w.bg_stroke
            };
            (visuals.text_edit_bg_color(), stroke, w.corner_radius)
        };
        ui.painter()
            .rect(bounds, corner, fill, stroke, egui::StrokeKind::Inside);

        // Bounding the LAYOUT is not bounding the PAINT: a ScrollArea floors
        // its own clip at LAST frame's measured content, so the first frame a
        // sixth line exists can paint past the box before that bookkeeping
        // catches up. This clip is computed fresh from `box_h`, so it has no
        // previous frame to lag behind.
        ui.shrink_clip_rect(bounds);

        // The text scrolls INSIDE the border's margin, so it never paints over
        // the border and the scrollbar rides just within it.
        let inner = bounds.shrink2(egui::vec2(
            ITEM_EDITOR_MARGIN_X * 0.5,
            ITEM_EDITOR_MARGIN_Y * 0.5,
        ));
        let scroll = ui
            .scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(wid.with("items-scroll"))
                    .auto_shrink([false, false])
                    .min_scrolled_height(inner.height())
                    .max_height(inner.height())
                    .show(ui, |ui| {
                        ui.add(
                            egui::TextEdit::multiline(buf)
                                .id(wid)
                                // The MINIMUM is the whole box, so an empty
                                // list shows five lines rather than one.
                                .desired_rows(ITEM_EDITOR_ROWS)
                                .desired_width(f32::INFINITY)
                                // No frame and no margin of its own: the box
                                // around it is both.
                                .margin(egui::Margin::ZERO)
                                .frame(egui::Frame::NONE),
                        )
                    })
            })
            .inner;
        BoundedEditor {
            response: scroll.inner,
            #[cfg(test)]
            viewport_h: scroll.inner_rect.height(),
            #[cfg(test)]
            content_h: scroll.content_size.y,
            #[cfg(test)]
            frame_rect: bounds,
        }
    })
    .inner
}

/// Multiline text field for list items.
fn items_multiline(
    ui: &mut Ui,
    ctrl_id: &str,
    ctrl: &Control,
    action: &mut InspectorAction,
    bufs: &mut std::collections::HashMap<String, String>,
) {
    if !search_shows(ui, "Items", Some("Items")) {
        return;
    }
    let cur = ctrl
        .get_prop("Items")
        .map(|v| v.as_str().to_owned())
        .unwrap_or_default();
    let buf_key = format!("{ctrl_id}-Items");
    let wid = egui::Id::new(&buf_key);
    let buf = bufs.entry(buf_key).or_insert(cur.clone());
    if *buf != cur && !ui.memory(|m| m.has_focus(wid)) {
        *buf = cur;
    }
    ui.label(crate::ui_text::tx("Items (one per line):"));
    let resp = bounded_multiline_editor(ui, wid, buf).response;
    if resp.lost_focus() {
        action.set_props.push((
            ctrl_id.to_owned(),
            "Items".into(),
            PropValue::String(buf.clone()),
        ));
    }
}

/// Parse an RGB or RGBA hex colour string (`#RRGGBB` or `#RRGGBBAA`).
/// The alpha component is stored as straight alpha (0 = transparent, FF = opaque).
pub fn hex_to_color32(s: &str) -> Color32 {
    let s = s.trim_start_matches('#');
    // 8-char: RRGGBBAA — straight alpha
    if s.len() == 8 {
        if let (Ok(r), Ok(g), Ok(b), Ok(a)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
            u8::from_str_radix(&s[6..8], 16),
        ) {
            return Color32::from_rgba_unmultiplied(r, g, b, a);
        }
    }
    // 6-char: RRGGBB — fully opaque
    if s.len() == 6 {
        if let (Ok(r), Ok(g), Ok(b)) = (
            u8::from_str_radix(&s[0..2], 16),
            u8::from_str_radix(&s[2..4], 16),
            u8::from_str_radix(&s[4..6], 16),
        ) {
            return Color32::from_rgb(r, g, b);
        }
    }
    Color32::from_rgb(240, 240, 240)
}

/// Serialise a colour to `#RRGGBBAA` (always includes the alpha channel so
/// transparency round-trips correctly through the properties panel).
pub fn color32_to_hex(c: Color32) -> String {
    // Color32 stores premultiplied alpha; unmultiply to get straight-alpha RGB.
    let a = c.a();
    let (r, g, b) = if a == 0 {
        (0u8, 0u8, 0u8)
    } else if a == 255 {
        (c.r(), c.g(), c.b())
    } else {
        let af = a as f32 / 255.0;
        (
            (c.r() as f32 / af).round().clamp(0.0, 255.0) as u8,
            (c.g() as f32 / af).round().clamp(0.0, 255.0) as u8,
            (c.b() as f32 / af).round().clamp(0.0, 255.0) as u8,
        )
    };
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

#[cfg(test)]
mod procedure_list_tests {
    use super::procedure_rows;
    use cobolt_forms::model::UserProcedure;

    fn procs(names: &[&str]) -> Vec<UserProcedure> {
        names
            .iter()
            .map(|n| UserProcedure { name: (*n).to_string(), ..Default::default() })
            .collect()
    }

    /// The list reads A–Z whatever order the procedures were added in, and a
    /// search narrows it — while each row still points at the procedure's own
    /// slot, which is the order the generated program keeps (operator,
    /// 2026-09-29).
    #[test]
    fn procedures_are_listed_a_to_z_and_searchable() {
        let p = procs(&["VALIDATE-CUSTOMER", "calc-total", "", "Add-Item", "PRINT-REPORT"]);
        let all = procedure_rows(&p, "");
        assert_eq!(
            all,
            vec![(3, "Add-Item"), (1, "calc-total"), (4, "PRINT-REPORT"), (0, "VALIDATE-CUSTOMER"), (2, "")],
            "A–Z ignoring case, the unnamed one last, each with its own index"
        );
        assert_eq!(procedure_rows(&p, "  CUST "), vec![(0, "VALIDATE-CUSTOMER")], "search ignores case and spaces");
        assert_eq!(procedure_rows(&p, "t"), vec![(3, "Add-Item"), (1, "calc-total"), (4, "PRINT-REPORT"), (0, "VALIDATE-CUSTOMER")]);
        assert!(procedure_rows(&p, "zzz").is_empty());
        println!("5 procedures: listed A–Z with the unnamed last; 'cust' → 1, 't' → 4, 'zzz' → 0");
    }
}

#[cfg(test)]
mod tests {

    /// **A TextBox's wrapped `Text` row is a five-line window, not a panel that
    /// grows.**
    ///
    /// `desired_rows` is a floor: a paragraph in `Text` stretched the row until
    /// it owned the whole inspector and pushed every property under it off the
    /// bottom (operator, 2026-08-23, with a screen of Lorem ipsum). Measured
    /// the only way that means anything — the row's height must not change when
    /// the value goes from three lines to three hundred.
    #[test]
    fn a_wrapped_text_row_stays_five_lines_however_long_the_value() {
        let form = Form::new("F", "F", 800, 600);
        let tr = &crate::i18n::Language::English.tr();

        // Where the row AFTER the editor lands. If the Text box grows with its
        // content, everything under it is pushed down — which is precisely the
        // damage the operator reported, and the only measurement that shows it.
        // (Measuring the pane's own height does not: it saturates at the
        // viewport and the test passes with the bug still in.)
        let tooltip_y_for = |lines: usize| -> f32 {
            let mut tb = Control::new("TB-1", ControlType::TextBox, 10, 10);
            tb.set_prop("Multiline", PropValue::Bool(true));
            tb.set_prop("WordWrap", PropValue::Bool(true));
            tb.set_prop(
                "Text",
                PropValue::String(
                    (0..lines)
                        .map(|n| format!("Lorem ipsum dolor sit amet line {n}"))
                        .collect::<Vec<_>>()
                        .join("\n"),
                ),
            );
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            let mut found: Option<f32> = None;
            // Two passes: the buffer seeds on the first, the box is laid out
            // from it on the second.
            for _ in 0..2 {
                let mut full = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(420.0, 8000.0),
                        )),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show_inside(ui, |ui| {
                            let _ = panel.show(ui, &form, Some(&tb), &[], tr);
                        });
                    },
                );
                fn walk(shape: &egui::Shape, needle: &str, out: &mut Option<f32>) {
                    match shape {
                        egui::Shape::Text(t) if t.galley.text().contains(needle) => {
                            let y = t.visual_bounding_rect().top();
                            *out = Some(out.map_or(y, |p: f32| p.min(y)));
                        }
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, needle, out)),
                        _ => {}
                    }
                }
                found = None;
                for cs in &full.shapes {
                    walk(&cs.shape, tr.lbl_tooltip_lbl.trim_end_matches(':'), &mut found);
                }
                full.textures_delta.clear();
            }
            found.expect("the Tooltip row is drawn under the Text row")
        };

        let short = tooltip_y_for(3);
        let long = tooltip_y_for(300);
        assert!(
            (long - short).abs() < 2.0,
            "the row under the editor must not move: it sits at y={short:.0} with a \
             3-line Text and y={long:.0} with 300 — the Text row is growing with its \
             content instead of scrolling inside a {ITEM_EDITOR_ROWS}-line window"
        );
        println!(
            "\n  Inspector — a TextBox `Text` of 3 lines and of 300 both leave the \
             next row at y={short:.0} ({ITEM_EDITOR_ROWS}-line window, the rest scrolls)\n"
        );
    }

    /// **A property the runtime reads must be settable in the pane.**
    ///
    /// The Maps control has carried `CenterLat`, `CenterLng` and `Zoom` since
    /// it shipped — the running form places the basemap from them and the
    /// canvas paints its preview from them — but the inspector offered rows for
    /// its colours only. So the one thing every map needs first, where it
    /// opens, could be set from COBOL or by dragging the map, and nowhere else
    /// (operator, 2026-08-23: "where is the initial coordinate location
    /// property?").
    #[test]
    fn the_maps_pane_offers_the_starting_location() {
        let form = Form::new("F", "F", 800, 600);
        let mut map = Control::new("Maps-1", ControlType::Maps, 10, 10);
        map.set_prop("CenterLat", PropValue::String("40.7128".into()));
        map.set_prop("CenterLng", PropValue::String("-74.0060".into()));
        map.set_prop("Zoom", PropValue::Int(12));

        let tr = &crate::i18n::Language::English.tr();
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let mut labels: Vec<String> = Vec::new();
        let mut values: Vec<String> = Vec::new();
        // Two frames: a text row seeds its buffer on the first and shows the
        // value on the second.
        for _ in 0..2 {
            labels.clear();
            values.clear();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420.0, 1400.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, &form, Some(&map), &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut labels);
            }
            values = labels.clone();
            full.textures_delta.clear();
        }
        let shown = |needle: &str| values.iter().any(|t| t.contains(needle));

        for label in [tr.lbl_map_center_lat, tr.lbl_map_center_lng, tr.lbl_map_zoom] {
            assert!(
                shown(label.trim_end_matches([':', ' '])),
                "the Maps pane must offer `{label}`; it showed {values:?}"
            );
        }
        // …carrying the control's real values, not a blank row.
        assert!(shown("40.7128"), "the latitude row shows the map's latitude");
        assert!(shown("-74.0060"), "and the longitude row its longitude");
        assert!(shown("12"), "and the zoom row its zoom");

        println!(
            "\n  Maps — the pane now opens with Start latitude / Start longitude / \
             Start zoom, showing 40.7128, -74.0060, 12\n"
        );
    }

    /// Spec 104 — the *Set up a map* task rings the rows it names, and only those: where the
    /// map opens, its zoom, and its colours. The pane sorts each section A–Z, so in one
    /// section with the colours the start rows sorted between them and a ring around the
    /// colours took them in too. Every language, because each sorts its own labels.
    #[test]
    fn the_map_task_rings_exactly_the_rows_it_names() {
        use crate::panels::task_wizard::{anchors, AnchorId};
        let form = Form::new("F", "F", 800, 600);
        let map = Control::new("Maps-1", ControlType::Maps, 10, 10);
        for &lang in crate::i18n::Language::ALL.iter() {
            let tr = &lang.tr();
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            let mut texts: Vec<(String, egui::Rect)> = Vec::new();
            let mut marks = anchors::Marks::default();
            // The pane learns each section's A–Z order on one frame and places it on the next.
            for _ in 0..3 {
                texts.clear();
                anchors::install(None);
                let mut full = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 2400.0))),
                        ..Default::default()
                    },
                    |ui| {
                        egui::CentralPanel::default().show_inside(ui, |ui| {
                            let _ = panel.show(ui, &form, Some(&map), &[], tr);
                        });
                    },
                );
                marks = anchors::take();
                fn walk(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
                    match shape {
                        egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.galley.rect.translate(t.pos.to_vec2()))),
                        egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                        _ => {}
                    }
                }
                for cs in &full.shapes {
                    walk(&cs.shape, &mut texts);
                }
                full.textures_delta.clear();
            }
            let label_at = |label: &str| {
                let want = label.trim_end_matches([':', ' ', '：']);
                texts
                    .iter()
                    .find(|(t, _)| t.trim_end_matches([':', ' ', '：']) == want)
                    .map(|(_, r)| r.center())
                    .unwrap_or_else(|| panic!("{lang:?}: no `{label}` painted"))
            };
            let start = [tr.lbl_map_center_lat, tr.lbl_map_center_lng];
            let zoom = [tr.lbl_map_zoom];
            let colours = [
                tr.lbl_map_marker_color,
                tr.lbl_map_marker_border,
                tr.lbl_map_route_color,
                tr.lbl_map_route_casing,
                tr.lbl_map_region_fill,
                tr.lbl_map_region_border,
                tr.lbl_map_tile_backdrop,
                tr.lbl_map_tile_loading,
            ];
            for (id, inside) in [
                (AnchorId::MapCenter, &start[..]),
                (AnchorId::MapZoom, &zoom[..]),
                (AnchorId::MapColors, &colours[..]),
            ] {
                let ring = marks.find(id, None).unwrap_or_else(|| panic!("{lang:?}: {id:?} not marked")).rect;
                for label in start.iter().chain(&zoom).chain(&colours) {
                    let p = label_at(label);
                    assert_eq!(
                        ring.contains(p),
                        inside.contains(label),
                        "{lang:?}: the {id:?} ring {ring:?} and the `{label}` row at {p:?}"
                    );
                }
            }
        }
    }

    /// The Basic-properties "default state" row hard-coded the property key
    /// `"Checked"` for BOTH CheckBox and RadioButton — correct for a CheckBox
    /// (its own state property), wrong for a RadioButton, whose state has
    /// been `Selected` since 2026-08-31. Ticking the row on a RadioButton
    /// wrote `Checked=true`, which `toggle_state_of` never reads once
    /// `Selected` is present (every RadioButton seeds it) — so the inspector
    /// showed the box ticked while every rendering host (Preview, Run Form,
    /// the compiled binary) showed it unchecked (operator, 2026-09-03).
    ///
    /// Asserted through the row's own LABEL rather than reading a private
    /// local variable: `state_key` and `state_label` are chosen together by
    /// the same `if`, so a correct label is exactly as strong a guarantee as
    /// reading the key directly, and it is what the fix's own diff branches
    /// on — the same shape-walk `the_maps_pane_offers_the_starting_location`
    /// above already uses for this panel.
    /// Spec 056 AC40 (controls) — the Layout section shows the rows each
    /// placement needs, and only on a responsive form.
    #[test]
    fn the_layout_section_offers_the_rows_each_placement_needs_056() {
        fn labels(form: &Form, ctrl: &Control, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, Some(ctrl), &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }
        let tr = &crate::i18n::Language::English.tr();
        let has = |l: &[String], s: &str| l.iter().any(|t| t == s || t.starts_with(s));

        let mut form = Form::new("F", "F", 800, 600);
        let btn = Control::new("BTN", ControlType::Button, 10, 10);
        form.controls.push(btn.clone());

        // Not responsive: only the hint.
        let off = labels(&form, &btn, tr);
        assert!(has(&off, tr.layout_off_hint), "the off hint is shown");
        assert!(!has(&off, tr.lbl_dock), "no Dock row on a non-responsive form");

        form.responsive = true;
        // An Absolute child: the anchor edges and Dock, limits and font rows.
        let abs = labels(&form, &btn, tr);
        for want in [tr.lbl_anchor, tr.lbl_edge_top, tr.lbl_edge_right, tr.lbl_dock, tr.lbl_min_width,
                     tr.lbl_max_height, tr.lbl_scale_font, tr.lbl_max_font_size] {
            assert!(has(&abs, want), "absolute child shows {want:?}");
        }
        assert!(!has(&abs, tr.lbl_flex_grow), "no flex rows in an Absolute parent");

        // A Flex container and its child.
        let mut panel = Control::new("PNL", ControlType::Panel, 0, 0);
        panel.set_prop("LayoutMode", PropValue::String("Flex".into()));
        let mut kid = Control::new("KID", ControlType::Button, 0, 0);
        kid.parent = Some("PNL".into());
        form.controls.push(panel.clone());
        form.controls.push(kid.clone());
        let item = labels(&form, &kid, tr);
        for want in [tr.lbl_flex_grow, tr.lbl_flex_shrink, tr.lbl_flex_basis, tr.lbl_align_self, tr.lbl_order] {
            assert!(has(&item, want), "flex item shows {want:?}");
        }
        assert!(!has(&item, tr.lbl_dock), "a flex item has no Dock row");
        let cont = labels(&form, &panel, tr);
        for want in [tr.lbl_layout_mode, tr.lbl_flex_direction, tr.lbl_flex_wrap, tr.lbl_justify_content,
                     tr.lbl_align_items, tr.lbl_align_content, tr.lbl_gap, tr.lbl_row_gap, tr.lbl_padding,
                     tr.lbl_padding_left] {
            assert!(has(&cont, want), "flex container shows {want:?}");
        }

        // Grid and Flow parents switch the item rows.
        form.controls[1].set_prop("LayoutMode", PropValue::String("Grid".into()));
        let grid_item = labels(&form, &kid, tr);
        for want in [tr.lbl_grid_column, tr.lbl_grid_row, tr.lbl_column_span, tr.lbl_row_span, tr.lbl_justify_self] {
            assert!(has(&grid_item, want), "grid item shows {want:?}");
        }
        form.controls[1].set_prop("LayoutMode", PropValue::String("Flow".into()));
        assert!(has(&labels(&form, &kid, tr), tr.lbl_flow_break));

        // A Splitter pane is placed by its splitter (R27).
        let mut sp = Control::new("SPL", ControlType::Splitter, 0, 0);
        sp.rect = cobolt_forms::model::Rect::new(0, 0, 400, 300);
        form.controls.push(sp);
        let mut pane = Control::new("PANE", ControlType::Panel, 0, 0);
        pane.parent = Some("SPL".into());
        form.controls.push(pane.clone());
        let owned = labels(&form, &pane, tr);
        assert!(has(&owned, tr.layout_owner_hint), "a Splitter's child shows the owner hint");
        assert!(!has(&owned, tr.lbl_dock));
        println!("056 AC40 (controls): off hint, Absolute, Flex item + container, Grid item, Flow item and owner-positioned rows all as specified");
    }

    /// Spec 056 AC40 (form) — the form inspector's Layout section: the switch
    /// always, the rest and the breakpoint editor only when it is on.
    #[test]
    fn the_form_inspector_shows_responsive_design_and_its_breakpoints_056() {
        fn labels(form: &Form, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, None, &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }
        let tr = &crate::i18n::Language::English.tr();
        let has = |l: &[String], s: &str| l.iter().any(|t| t == s || t.starts_with(s));
        let mut form = Form::new("F", "F", 800, 600);
        let off = labels(&form, tr);
        assert!(has(&off, tr.lbl_responsive));
        assert!(!has(&off, tr.lbl_breakpoints), "no breakpoint editor while off");
        form.responsive = true;
        let on = labels(&form, tr);
        for want in [tr.lbl_layout_mode, tr.lbl_padding, tr.lbl_font_scaling, tr.lbl_min_font_scale,
                     tr.lbl_min_form_width, tr.lbl_breakpoints, tr.bp_col_name, tr.bp_add] {
            assert!(has(&on, want), "form layout shows {want:?}");
        }
        form.layout.insert("LayoutMode".into(), PropValue::String("Flex".into()));
        assert!(has(&labels(&form, tr), tr.lbl_flex_direction), "the form's own flex rows follow its LayoutMode");
        println!("056 AC40 (form inspector): Responsive switch always; layout, font scaling, minimum size and the breakpoint editor when on");
    }

    /// WASM-017 T4 — the form inspector lists `Instances` for a Web or Mobile
    /// project only; setting it marks the form dirty and saves `instances`.
    #[test]
    fn the_form_inspector_shows_instances_for_a_web_project_only_017() {
        fn labels(form: &Form, web: bool, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            panel.web_project = web;
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, None, &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }
        let tr = &crate::i18n::Language::English.tr();
        let has = |l: &[String], s: &str| l.iter().any(|t| t == s || t.starts_with(s));
        let mut form = Form::new("F", "F", 800, 600);
        let web = labels(&form, true, tr);
        assert!(has(&web, tr.lbl_instances), "a Web project lists Instances");
        assert!(!has(&web, tr.msg_instances_out_of_range));
        assert!(!has(&labels(&form, false, tr), tr.lbl_instances), "a Desktop project does not");
        form.instances = Some(0);
        let said = tr.msg_instances_out_of_range.replacen("{}", "F", 1);
        assert!(has(&labels(&form, true, tr), &said), "out of range is said, the form named");

        let mut d = crate::panels::designer::DesignerPanel::new(Form::new("CHILD", "Child", 400, 300));
        assert!(!d.dirty);
        assert_eq!(d.get_form_prop("Instances").as_deref(), Some("4"), "unset: the default for a form that is not main");
        d.set_form_prop("Instances", "7".into());
        assert!(d.dirty, "setting Instances marks the form dirty");
        let path = std::env::temp_dir().join(format!("prc-instances-017-{}.cfrm", std::process::id()));
        cobolt_forms::xml::save_form(&d.form, &path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(saved.contains("instances=\"7\""), "saved: {saved}");
        println!("WASM-017 T4: Instances row in a Web project, absent in a Desktop one; out-of-range message shown; set 7 → dirty, saved instances=\"7\"");
    }

    /// WASM-004 T27 (R6) — on a web or mobile form a `NotOnWeb` row is not drawn (its value never
    /// reaches an editor) and an `Approximate` row is drawn with the approximation in its tooltip;
    /// on a desktop form both are drawn as before.
    #[test]
    fn properties_a_web_form_hides_what_a_browser_cannot_draw_and_marks_what_it_draws_approximately() {
        use cobolt_forms::web_class::{Fidelity, FIDELITY};
        let tr = &crate::i18n::Language::English.tr();
        let not_on_web: Vec<&str> = FIDELITY.iter().filter(|f| f.fidelity == Fidelity::NotOnWeb).map(|f| f.property).collect();
        let approximate: Vec<&str> = FIDELITY.iter().filter(|f| f.fidelity == Fidelity::Approximate).map(|f| f.property).collect();
        println!("not on the web (hidden): {not_on_web:?}\napproximate (marked): {approximate:?}");
        assert!(not_on_web.contains(&"OsBlur") && approximate.contains(&"RotateX"));
        // The row itself: drawn or not, with a value editor that would see the value.
        let drawn = |web: bool, key: &str| {
            let ctx = egui::Context::default();
            let mut editor_ran = false;
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                WEB_FORM.with(|w| *w.borrow_mut() = web.then(|| tr.prop_web_approximate.to_owned()));
                property_row_keyed(ui, key, Some(key), |_| editor_ran = true);
            });
            out.textures_delta.clear();
            WEB_FORM.with(|w| *w.borrow_mut() = None);
            editor_ran
        };
        for key in &not_on_web {
            assert!(!drawn(true, key), "{key} is drawn on a web form");
            assert!(drawn(false, key), "{key} is not drawn on a desktop form");
        }
        for key in &approximate {
            assert!(drawn(true, key), "{key}: an approximate row stays editable");
        }
        WEB_FORM.with(|w| *w.borrow_mut() = Some(tr.prop_web_approximate.to_owned()));
        let tip = approximate_tip("RotateX").expect("RotateX is marked");
        assert!(approximate_tip("BackgroundColor").is_none(), "an exact row is not marked");
        WEB_FORM.with(|w| *w.borrow_mut() = None);
        assert!(approximate_tip("RotateX").is_none(), "a desktop form marks nothing");
        println!("RotateX tooltip on a web form: {tip}");
        assert!(tip.starts_with(tr.prop_web_approximate) && tip.contains("the desktop's camera"), "{tip}");

        // The whole pane, a chart (it has the 3D tilt rows) on a web form: RotateX drawn, nothing set by drawing it.
        let mut form = Form::new("F", "F", 800, 600);
        form.controls.push(Control::new("CH-1", ControlType::BarChart, 0, 0));
        for web in [true, false] {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            panel.web_project = web;
            let _ = take_row_log();
            let mut action = None;
            let mut out = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 9000.0))), ..Default::default() },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        action = Some(panel.show(ui, &form, form.find_control("CH-1"), &[], tr));
                    });
                },
            );
            out.textures_delta.clear();
            let keys: Vec<String> = take_row_log().into_iter().filter_map(|e| if let RowLogEntry::Row { key, .. } = e { key } else { None }).collect();
            assert!(keys.iter().any(|k| k == "RotateX"), "web {web}: RotateX drawn");
            assert!(!keys.iter().any(|k| not_on_web.contains(&k.as_str())), "web {web}: {keys:?}");
            assert!(action.unwrap().set_props.is_empty(), "drawing the pane changes no value");
        }
    }

    /// WASM-004 AC5 — a desktop form carrying every property, the hidden and the approximate ones included,
    /// saved and reloaded as a web form (`.wcfrm`) keeps every value, property by property.
    #[test]
    fn properties_ac5_a_desktop_form_saved_as_a_web_form_keeps_every_value() {
        use cobolt_forms::web_class::FIDELITY;
        let mut form = Form::new("ROUND", "Round", 800, 600);
        for (i, ct) in ControlType::ALL.iter().enumerate() {
            let mut c = Control::new(&format!("C-{i}"), ct.clone(), 0, (i * 30) as i32);
            for (k, f) in FIDELITY.iter().enumerate() {
                if !c.properties.contains_key(f.property) {
                    c.properties.insert(f.property.to_owned(), PropValue::String(format!("v{k}")));
                }
            }
            c.properties.insert("OsBlur".into(), PropValue::String(format!("blur-{i}")));
            c.properties.insert("RotateX".into(), PropValue::Int(7 + i as i64 % 50));
            form.controls.push(c);
        }
        let dir = std::env::temp_dir().join(format!("prc-ac5-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let desktop = dir.join("round.cfrm");
        cobolt_forms::xml::save_form(&form, &desktop).unwrap();
        let loaded = cobolt_forms::xml::load_form(&desktop).unwrap();
        let web = dir.join("round.wcfrm");
        cobolt_forms::xml::save_form(&loaded, &web).unwrap();
        let back = cobolt_forms::xml::load_form(&web).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let text = |v: &PropValue| match v {
            PropValue::String(s) => s.clone(),
            PropValue::Int(n) => n.to_string(),
            PropValue::Bool(b) => b.to_string(),
        };
        let (mut compared, mut differ) = (0usize, Vec::new());
        for c in &form.controls {
            let r = back.find_control(&c.id).unwrap_or_else(|| panic!("{} lost", c.id));
            for (k, v) in &c.properties {
                compared += 1;
                if r.properties.get(k).map(text) != Some(text(v)) {
                    differ.push(format!("{}.{k}: {:?} -> {:?}", c.id, v, r.properties.get(k)));
                }
            }
        }
        println!("AC5: {} controls, {compared} property values compared after .cfrm -> .wcfrm -> reload, {} differ", form.controls.len(), differ.len());
        assert!(differ.is_empty(), "{differ:#?}");
    }

    /// WASM-005 T8 — a control that works through the backend shows `BackendConfig` and
    /// `BackendRoles` on a web or mobile form only; a Button never does.
    #[test]
    fn the_backend_rows_show_on_a_web_form_only_005() {
        fn labels(form: &Form, id: &str, web: bool, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            panel.web_project = web;
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 6000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, form.find_control(id), &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }
        let has = |l: &[String], s: &str| l.iter().any(|t| t == s || t.starts_with(s));
        let mut form = Form::new("F", "F", 800, 600);
        form.controls.push(Control::new("DB-1", ControlType::SqlDatabase, 0, 0));
        form.controls.push(Control::new("BTN-1", ControlType::Button, 0, 40));
        for lang in crate::i18n::Language::ALL {
            let tr = &lang.tr();
            for s in [tr.sec_backend, tr.lbl_backend_config, tr.lbl_backend_roles, tr.lbl_backend_config_hint, tr.lbl_backend_roles_hint] {
                assert!(!s.trim().is_empty(), "{lang:?}: an empty backend string");
            }
        }
        let tr = &crate::i18n::Language::English.tr();
        let web = labels(&form, "DB-1", true, tr);
        assert!(has(&web, tr.lbl_backend_config) && has(&web, tr.lbl_backend_roles), "a web form lists both rows");
        let desktop = labels(&form, "DB-1", false, tr);
        assert!(!has(&desktop, tr.lbl_backend_config), "a desktop form does not");
        assert!(!has(&labels(&form, "BTN-1", true, tr), tr.lbl_backend_config), "a Button never works through the backend");
        // WASM-005 T12: a Viewer's upload slot rows, on a web form only.
        form.controls.push(Control::new("VWR-1", ControlType::Viewer, 0, 80));
        for lang in crate::i18n::Language::ALL {
            let tr = &lang.tr();
            for s in [tr.lbl_viewer_open_extensions, tr.lbl_viewer_open_max_size, tr.lbl_viewer_open_hint] {
                assert!(!s.trim().is_empty(), "{lang:?}: an empty Viewer slot string");
            }
        }
        let web = labels(&form, "VWR-1", true, tr);
        assert!(has(&web, tr.lbl_viewer_open_extensions) && has(&web, tr.lbl_viewer_open_max_size), "a web Viewer lists its slot rows");
        assert!(!has(&labels(&form, "VWR-1", false, tr), tr.lbl_viewer_open_extensions), "a desktop Viewer does not");
        assert!(!has(&labels(&form, "DB-1", true, tr), tr.lbl_viewer_open_extensions), "only a Viewer has them");
        println!("WASM-005 T8: Backend rows on a web SqlDatabase, none on a desktop one or on a web Button");
    }

    /// WASM-007 T20 (R2, R14): `CssClass` and "Style (CSS)" on a web or mobile form only; the inline
    /// CSS's findings show under it; the rows set the properties, an empty value removes one, and a
    /// desktop form saved carries neither key.
    /// WASM-007 R12 / T22: a stylesheet rule that matches the control marks the property its CSS
    /// overrides, with file and line; a rule under `@media` "may"; the inline style says so.
    #[test]
    fn a_property_a_stylesheet_overrides_is_marked_with_its_file_and_line() {
        let tr = &crate::i18n::Language::English.tr();
        let mut form = Form::new("F", "F", 800, 600);
        let mut btn = Control::new("BTN-1", ControlType::Button, 0, 40);
        btn.set_prop("CssClass", "wide");
        btn.set_prop("CssStyle", "cursor: wait");
        form.controls.push(btn);
        let mut panel = PropertiesPanel::new();
        panel.web_project = true;
        panel.css_sheets = vec![
            ("webforms/application.css".into(), "\n.wide { color: blue }\n".into()),
            ("webforms/F.css".into(), "#BTN-1 { background-color: red }\n@container (min-width: 10px) {\n  .wide { padding: 2px }\n}\n".into()),
        ];
        let c = form.find_control("BTN-1").unwrap().clone();
        let marks = panel.css_marks_for(&form, &c, tr);
        assert!(marks.get("backgroundcolor").is_some_and(|t| t.starts_with("Overridden by CSS (webforms/F.css:1)")), "{marks:?}");
        assert!(marks.get("foregroundcolor").is_some_and(|t| t.starts_with("Overridden by CSS (webforms/application.css:2)")), "{marks:?}");
        assert!(marks.get("paddingleft").is_some_and(|t| t.starts_with("May be overridden by CSS (webforms/F.css:3)")), "{marks:?}");
        assert!(marks.get("cursor").is_some_and(|t| t.starts_with(tr.css_overridden_by_style)), "{marks:?}");
        assert!(!marks.contains_key("bold"));

        // The mark is drawn on the row (the word CSS beside the name) on a web form only.
        let mut shown = |web: bool| {
            let ctx = egui::Context::default();
            panel.web_project = web;
            let mut full = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 9000.0))), ..Default::default() },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, &form, form.find_control("BTN-1"), &[], tr);
                    });
                },
            );
            full.textures_delta.clear();
            fn count(shape: &egui::Shape) -> usize {
                match shape {
                    egui::Shape::Text(t) => usize::from(t.galley.text() == "CSS"),
                    egui::Shape::Vec(v) => v.iter().map(count).sum(),
                    _ => 0,
                }
            }
            full.shapes.iter().map(|c| count(&c.shape)).sum::<usize>()
        };
        assert!(shown(true) >= 2, "the marked rows");
        assert_eq!(shown(false), 0, "a desktop form has no marks");
    }

    #[test]
    fn the_css_rows_show_on_a_web_form_only_and_an_empty_value_removes_the_property() {
        fn labels(form: &Form, id: &str, web: bool, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            panel.web_project = web;
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 6000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, form.find_control(id), &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }
        let has = |l: &[String], s: &str| l.iter().any(|t| t == s || t.starts_with(s));
        let tr = &crate::i18n::Language::English.tr();
        let mut form = Form::new("F", "F", 800, 600);
        let mut btn = Control::new("BTN-1", ControlType::Button, 0, 40);
        btn.set_prop("CssStyle", "colr: red;\nbackground: url(https://evil.example/x.png)");
        form.controls.push(btn);
        let web = labels(&form, "BTN-1", true, tr);
        assert!(has(&web, tr.lbl_css_class) && has(&web, tr.lbl_css_style), "a web form lists both rows");
        assert!(has(&web, "line 1: `colr` is not a CSS property"), "{web:?}");
        assert!(web.iter().any(|t| t.starts_with("line 2: the stylesheet loads `https://evil.example/x.png`")), "{web:?}");
        let desktop = labels(&form, "BTN-1", false, tr);
        assert!(!has(&desktop, tr.lbl_css_class) && !has(&desktop, tr.lbl_css_style), "a desktop form does not");
        // The form's own sheet opens from its Stylesheet… button, on a web form only (R5).
        assert!(has(&labels(&form, "", true, tr), tr.btn_stylesheet), "the web form offers its stylesheet");
        assert!(!has(&labels(&form, "", false, tr), tr.btn_stylesheet), "a desktop form does not");

        let mut d = crate::panels::designer::DesignerPanel::new(Form::new("F", "F", 400, 300));
        d.form.controls.push(Control::new("BTN-1", ControlType::Button, 0, 0));
        d.set_property("BTN-1", "CssClass", PropValue::String("card wide".into()));
        d.set_property("BTN-1", "CssStyle", PropValue::String("color: red".into()));
        let c = d.form.find_control("BTN-1").unwrap();
        assert_eq!(c.get_prop("CssClass").map(|v| v.as_str().to_owned()).as_deref(), Some("card wide"));
        assert_eq!(c.get_prop("CssStyle").map(|v| v.as_str().to_owned()).as_deref(), Some("color: red"));
        d.set_property("BTN-1", "CssClass", PropValue::String("  ".into()));
        assert!(d.form.find_control("BTN-1").unwrap().get_prop("CssClass").is_none(), "empty removes it");
        d.undo();
        assert!(d.form.find_control("BTN-1").unwrap().get_prop("CssClass").is_some(), "and the removal undoes");

        let path = std::env::temp_dir().join(format!("prc-css-rows-{}.cfrm", std::process::id()));
        let mut desktop_form = Form::new("D", "D", 400, 300);
        desktop_form.controls.push(Control::new("BTN-1", ControlType::Button, 0, 0));
        cobolt_forms::xml::save_form(&desktop_form, &path).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!(!saved.contains("CssClass") && !saved.contains("CssStyle"), "a desktop form carries neither: {saved}");
        println!("WASM-007 T20: CSS rows on a web Button, none on a desktop one; 2 findings shown; empty removes CssClass (undoable)");
    }

    /// **The control's type is readable beside its name.** The Identity header
    /// drew `[GroupBox]` in a hardcoded mid-grey; on a glass theme that is the
    /// colour of the blurred backdrop, so the tag was there and could not be
    /// seen (operator, 2026-10-08: "the type of the control was supposed to
    /// appear next to its name"). It is now drawn in the pane's own ink — the
    /// colour the theme gives every label — so it follows the theme, light or
    /// dark, instead of fighting it.
    #[test]
    fn the_type_beside_the_control_name_is_drawn_in_the_panes_own_ink() {
        let form = Form::new("F", "F", 800, 600);
        let tr = &crate::i18n::Language::English.tr();
        let ink = egui::Color32::from_rgb(241, 236, 224);
        let ctx = egui::Context::default();
        let mut visuals = egui::Visuals::dark();
        visuals.widgets.noninteractive.fg_stroke.color = ink;
        ctx.set_visuals(visuals);
        let mut panel = PropertiesPanel::new();
        let group = Control::new("HEAD", ControlType::GroupBox, 10, 10);
        let mut full = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 2000.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let _ = panel.show(ui, &form, Some(&group), &[], tr);
                });
            },
        );
        // The colour a text shape is actually painted in: the override when
        // the shape carries one, else the section's own, else the fallback.
        fn painted(shape: &egui::Shape, needle: &str, out: &mut Vec<egui::Color32>) {
            match shape {
                egui::Shape::Text(t) if t.galley.text() == needle => {
                    let own = t.galley.job.sections[0].format.color;
                    let own = if own == egui::Color32::PLACEHOLDER { t.fallback_color } else { own };
                    out.push(t.override_text_color.unwrap_or(own));
                }
                egui::Shape::Vec(v) => v.iter().for_each(|s| painted(s, needle, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for cs in &full.shapes {
            painted(&cs.shape, "[GroupBox]", &mut found);
        }
        full.textures_delta.clear();
        assert_eq!(found.len(), 1, "the type tag is drawn once beside the name: {found:?}");
        assert_eq!(found[0], ink, "the tag takes the theme's label ink, not a fixed grey");
        assert_ne!(found[0], egui::Color32::GRAY);
    }

    #[test]
    fn a_radio_buttons_default_state_row_says_selected_not_checked() {
        let form = Form::new("F", "F", 800, 600);
        let radio = Control::new("Rdo-1", ControlType::RadioButton, 10, 10);
        let checkbox = Control::new("Chk-1", ControlType::CheckBox, 10, 10);

        fn labels_shown(form: &Form, ctrl: &Control, tr: &Tr) -> Vec<String> {
            let ctx = egui::Context::default();
            let mut panel = PropertiesPanel::new();
            let mut out = Vec::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(420.0, 1400.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, Some(ctrl), &[], tr);
                    });
                },
            );
            fn walk(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| walk(s, out)),
                    _ => {}
                }
            }
            for cs in &full.shapes {
                walk(&cs.shape, &mut out);
            }
            full.textures_delta.clear();
            out
        }

        let tr = &crate::i18n::Language::English.tr();
        let radio_labels = labels_shown(&form, &radio, tr);
        let checkbox_labels = labels_shown(&form, &checkbox, tr);
        let shown = |labels: &[String], needle: &str| labels.iter().any(|t| t.contains(needle));

        assert!(
            shown(&radio_labels, "Selected (default)"),
            "a RadioButton's default-state row must read 'Selected (default)', \
             got {radio_labels:?}"
        );
        assert!(
            !shown(&radio_labels, "Checked (default)"),
            "a RadioButton must not ALSO offer a 'Checked (default)' row — \
             there is only one state property and one row for it"
        );
        assert!(
            shown(&checkbox_labels, "Checked (default)"),
            "a CheckBox's own row must be untouched — still 'Checked (default)', \
             got {checkbox_labels:?}"
        );

        // The property the row's own key must resolve to for each type —
        // the same function the fix calls, exercised directly so a future
        // change to `selection_property` itself is caught here too.
        assert_eq!(
            cobolt_forms::model::selection_property(&ControlType::RadioButton),
            "Selected"
        );
        assert_eq!(
            cobolt_forms::model::selection_property(&ControlType::CheckBox),
            "Checked"
        );
    }

    use super::*;

    /// The list-item editor is a FIXED five-line window on the list (operator,
    /// 2026-08-17).
    ///
    /// It used to be a bare `TextEdit::multiline`, which grows a line every
    /// time one is typed: ten items made a ten-line box and pushed everything
    /// under it off the pane. Five items and fifty must give the same box, and
    /// the fifty must be reachable by scrolling.
    #[test]
    fn the_items_editor_shows_five_lines_and_then_scrolls() {
        struct Measured {
            viewport_h: f32,
            content_h: f32,
            frame_rect: egui::Rect,
            five_rows: f32,
            /// Every bordered rectangle painted, with the clip it was painted
            /// under — what the operator can actually see of the box's edges.
            borders: Vec<(egui::Rect, egui::Rect)>,
        }
        let measure = |text: &str, scroll: f32| -> Measured {
            let ctx = egui::Context::default();
            // The IDE's themes all give an input a visible rim; bare egui's
            // `inactive` widget has none, and a border that is not drawn cannot
            // be measured.
            ctx.all_styles_mut(|s| {
                s.visuals.widgets.inactive.bg_stroke =
                    egui::Stroke::new(1.0, egui::Color32::from_gray(120));
            });
            let mut buf = text.to_owned();
            let mut out = Measured {
                viewport_h: 0.0,
                content_h: 0.0,
                frame_rect: egui::Rect::NOTHING,
                five_rows: 0.0,
                borders: Vec::new(),
            };
            // Several frames: a ScrollArea's own clip floors at last frame's
            // content, so a one-frame measurement would miss exactly the case
            // this guards.
            for frame in 0..5 {
                let mut input = egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(320.0, 600.0),
                    )),
                    time: Some(frame as f64 / 60.0),
                    ..Default::default()
                };
                // A wheel over the box on the third frame, so the last frames
                // are measured with the text scrolled.
                if frame == 2 && scroll != 0.0 {
                    input.events.push(egui::Event::PointerMoved(egui::pos2(80.0, 40.0)));
                    input.events.push(egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: egui::vec2(0.0, -scroll),
                        modifiers: egui::Modifiers::default(),
                        phase: egui::TouchPhase::Move,
                    });
                }
                let full = ctx.run_ui(input, |ui| {
                    out.five_rows = item_editor_text_height(ui, ITEM_EDITOR_ROWS);
                    let drawn = bounded_multiline_editor(
                        ui,
                        ui.make_persistent_id("items_editor_height_test"),
                        &mut buf,
                    );
                    out.viewport_h = drawn.viewport_h;
                    out.content_h = drawn.content_h;
                    out.frame_rect = drawn.frame_rect;
                });
                fn collect(
                    shape: &egui::Shape,
                    clip: egui::Rect,
                    out: &mut Vec<(egui::Rect, egui::Rect)>,
                ) {
                    match shape {
                        egui::Shape::Rect(r) if r.stroke.width > 0.0 => {
                            out.push((r.rect, clip))
                        }
                        egui::Shape::Vec(v) => v.iter().for_each(|s| collect(s, clip, out)),
                        _ => {}
                    }
                }
                out.borders.clear();
                for cs in &full.shapes {
                    collect(&cs.shape, cs.clip_rect, &mut out.borders);
                }
                let mut full = full;
                full.textures_delta.clear();
            }
            out
        };

        let items = |n: usize| (1..=n).map(|i| i.to_string()).collect::<Vec<_>>().join("\n");

        // Empty, five, and fifty: one box, five lines tall, every time.
        let empty = measure("", 0.0);
        let exact = measure(&items(5), 0.0);
        let long = measure(&items(50), 0.0);
        let five_rows = empty.five_rows;
        for (label, m) in [("empty", &empty), ("five items", &exact), ("fifty items", &long)] {
            assert!(
                (m.viewport_h - five_rows).abs() < 1.0,
                "{label} gave a {}px text area; five lines is {five_rows}px",
                m.viewport_h
            );
        }

        // …and the fifty are reachable rather than lost.
        assert!(
            long.content_h > long.viewport_h + 1.0,
            "a fifty-item list must scroll inside the box: {}px of content in {}px",
            long.content_h,
            long.viewport_h
        );
        assert!(
            exact.content_h <= exact.viewport_h + 1.0,
            "five items must fit without scrolling: {}px in {}px",
            exact.content_h,
            exact.viewport_h
        );

        // The BORDER is whole at any scroll offset (operator, 2026-08-17). It
        // used to be the TextEdit's own frame, which scrolls with the text, so
        // the top and bottom edges were clipped away the moment the list was
        // longer than the box.
        let scrolled = measure(&items(50), 120.0);
        for (label, m) in [("at rest", &long), ("scrolled", &scrolled)] {
            let whole = m.borders.iter().any(|(rect, clip)| {
                (rect.height() - m.frame_rect.height()).abs() < 0.5
                    && (rect.top() - m.frame_rect.top()).abs() < 0.5
                    // …and nothing cuts it: the clip it is painted under holds
                    // the whole border, top edge and bottom edge alike.
                    && clip.contains_rect(*rect)
            });
            assert!(
                whole,
                "{label}: no unclipped border the height of the box ({:?}); painted {:?}",
                m.frame_rect, m.borders
            );
        }

        println!(
            "\n  Items editor — empty, 5 items and 50 items all give a {five_rows:.0}px text \
             area ({ITEM_EDITOR_ROWS} lines); 50 items scroll inside it ({:.0}px of content), \
             5 fit exactly ({:.0}px); and the {:.0}px border is painted whole and unclipped \
             both at rest and scrolled\n",
            long.content_h,
            exact.content_h,
            long.frame_rect.height()
        );
    }

    /// No picker marker may leave the rect its own widget allocated — that is
    /// what put the saturation/value disc on top of the hue bar below it.
    #[test]
    fn the_picker_markers_stay_inside_their_own_widgets() {
        let square = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::Vec2::splat(206.0));
        let area = square_gradient_rect(square);
        for (s, v) in [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0), (0.5, 0.5)] {
            let marker = Rect::from_center_size(
                square_marker_center(area, s, v),
                egui::Vec2::splat(MARKER_R * 2.0),
            );
            assert!(
                square.contains_rect(marker),
                "s={s} v={v}: marker {marker:?} escaped the square {square:?}"
            );
        }

        let bar = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(206.0, 30.0));
        let area = bar_gradient_rect(bar);
        for t in [0.0, 0.5, 1.0] {
            let marker = bar_marker_rect(area, t);
            assert!(
                bar.contains_rect(marker),
                "t={t}: marker {marker:?} escaped the bar {bar:?}"
            );
        }

        println!(
            "\n  picker markers — square 206x206 and bar 206x30, marker radius {MARKER_R}: \
             every extreme value stays inside its own widget\n"
        );
    }

    /// Keeping the marker inside the widget must not put a colour out of reach:
    /// the gradient's corners ARE the extremes, and the padding around it clamps
    /// into them, so absolute black is still one click away.
    #[test]
    fn the_picker_can_still_reach_the_absolute_corner_colours() {
        use egui::ecolor::HsvaGamma;

        let square = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::Vec2::splat(206.0));
        let area = square_gradient_rect(square);

        // The gradient's own bottom-left corner: saturation 0, value 0 — black.
        assert_eq!(square_value_at(area, area.left_bottom()), (0.0, 0.0));
        assert_eq!(square_value_at(area, area.right_top()), (1.0, 1.0));
        let black: Color32 = HsvaGamma {
            h: 0.5,
            s: 0.0,
            v: 0.0,
            a: 1.0,
        }
        .into();
        assert_eq!(black, Color32::BLACK, "the corner is absolute black");

        // …and the padding, plus anywhere the pointer wanders off the widget,
        // clamps into that same corner rather than stopping short of it.
        assert_eq!(square_value_at(area, square.left_bottom()), (0.0, 0.0));
        assert_eq!(
            square_value_at(area, egui::pos2(-500.0, 500.0)),
            (0.0, 0.0),
            "dragging out past the corner still picks black"
        );
        assert_eq!(square_value_at(area, square.right_top()), (1.0, 1.0));

        let bar = Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(206.0, 30.0));
        let area = bar_gradient_rect(bar);
        assert_eq!(bar_value_at(area, bar.left()), 0.0, "hue 0 / alpha 0");
        assert_eq!(bar_value_at(area, bar.right()), 1.0, "hue 1 / alpha 1");

        println!(
            "\n  picker range — the {MARKER_R}px inset is padding, not a clamp: \
             both corners of the square and both ends of every bar remain selectable\n"
        );
    }

    /// A text row commits when it loses focus — but clicking another control on
    /// the canvas rebuilds the panel for the NEW selection, so the row holding
    /// the edit is gone and that frame never arrives. Typing a `GroupName` into
    /// a RadioButton and then clicking the next radio lost it every time, which
    /// is exactly when a group name gets typed: without it there is no way to
    /// make a group of radios exclusive.
    #[test]
    fn an_edit_survives_the_row_disappearing() {
        let mut panel = PropertiesPanel::new();
        let key = "RadioButton-1-GroupName".to_owned();
        let typed = HintBuf {
            ctrl_id: "RadioButton-1".to_owned(),
            prop_key: "GroupName".to_owned(),
            text: "options".to_owned(),
            base: String::new(),
        };
        panel.hints.bufs.insert(key.clone(), typed.clone());

        // The build that just finished did not draw that row (the selection
        // moved to RadioButton-2).
        panel.hints.seen.clear();
        let mut action = InspectorAction::default();
        panel.flush_orphaned_text_edits(&mut action);
        assert_eq!(
            action
                .set_props
                .iter()
                .map(|(c, k, v)| (c.as_str(), k.as_str(), v.as_str().to_owned()))
                .collect::<Vec<_>>(),
            vec![("RadioButton-1", "GroupName", "options".to_owned())],
            "the typed group name must reach the control"
        );
        assert!(
            !panel.hints.bufs.contains_key(&key),
            "and the buffer is spent, so it cannot be committed twice"
        );

        // A row still on screen is left alone — it commits on losing focus, as
        // it always has.
        panel.hints.bufs.insert(key.clone(), typed.clone());
        panel.hints.seen.insert(key.clone());
        let mut action = InspectorAction::default();
        panel.flush_orphaned_text_edits(&mut action);
        assert!(action.set_props.is_empty(), "a visible row is not flushed");

        // An untouched buffer writes nothing, so merely selecting controls does
        // not stamp properties.
        panel.hints.bufs.insert(
            key.clone(),
            HintBuf {
                base: "options".to_owned(),
                ..typed
            },
        );
        panel.hints.seen.clear();
        let mut action = InspectorAction::default();
        panel.flush_orphaned_text_edits(&mut action);
        assert!(
            action.set_props.is_empty(),
            "an unedited box must not write anything"
        );

        println!(
            "\n  inspector text rows — an edit whose row disappears is committed once; \
             a visible row and an untouched box write nothing\n"
        );
    }

    /// The swatch grid is 6x8, the theme's colours come first, and whatever is
    /// left over is the operator's custom-colour memory.
    #[test]
    fn the_swatch_grid_gives_the_theme_first_and_the_rest_to_memory() {
        let ctx = egui::Context::default();
        let theme = cobolt_forms::surface_theme::elegance().swatches();

        assert_eq!(SWATCH_COLS * SWATCH_ROWS, 48, "6 columns by 8 rows");
        assert_eq!(theme.len(), 24, "Elegance offers 24");
        let capacity = SWATCH_SLOTS - theme.len();
        assert_eq!(capacity, 24, "…leaving 24 for the operator");

        // The exact colours, in the order they fill the grid.
        let hex = |c: Color32| format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b());
        assert_eq!(hex(theme[0]), "#2563EB", "first basic");
        assert_eq!(hex(theme[5]), "#38BDF8", "last basic");
        assert_eq!(hex(theme[6]), "#21438A", "first disabled variant");
        assert_eq!(hex(theme[12]), "#1D4ED8", "first hover variant");
        assert_eq!(hex(theme[18]), "#E2E8F0", "first neutral");
        assert_eq!(hex(theme[23]), "#1E293B", "last neutral");

        // A theme colour is never duplicated into memory.
        remember_custom_color(&ctx, &theme, theme[0]);
        assert!(
            custom_color_memory(&ctx).is_empty(),
            "a colour the theme already offers is not 'custom'"
        );

        // Nor is one already remembered.
        let mine = Color32::from_rgb(1, 2, 3);
        remember_custom_color(&ctx, &theme, mine);
        remember_custom_color(&ctx, &theme, mine);
        assert_eq!(custom_color_memory(&ctx).len(), 1, "remembered once");

        println!(
            "\n  swatch grid — {}x{} = {} slots; theme {} + memory {}\n",
            SWATCH_COLS,
            SWATCH_ROWS,
            SWATCH_SLOTS,
            theme.len(),
            capacity
        );
    }

    /// Filling the memory CLEARS it and starts again from the first slot.
    ///
    /// The operator's rule, and deliberately not a ring buffer: dropping the
    /// oldest one at a time would leave 23 stale colours and one new one, which
    /// reads as nothing having happened.
    #[test]
    fn a_full_color_memory_clears_before_it_cycles() {
        let ctx = egui::Context::default();
        let theme = cobolt_forms::surface_theme::elegance().swatches();
        let capacity = SWATCH_SLOTS - theme.len();

        for i in 0..capacity {
            remember_custom_color(&ctx, &theme, Color32::from_rgb(i as u8, 0, 0));
        }
        assert_eq!(custom_color_memory(&ctx).len(), capacity, "memory is full");

        // One more: the memory clears and the newcomer is the first again.
        let next = Color32::from_rgb(200, 100, 50);
        remember_custom_color(&ctx, &theme, next);
        let mem = custom_color_memory(&ctx);
        assert_eq!(mem.len(), 1, "cleared, not shuffled");
        assert_eq!(mem[0], next, "the new colour is the first");

        println!(
            "  colour memory — filled {capacity}, then one more ⇒ cleared and \
             restarted at slot 1\n"
        );
    }

    /// A theme that offers no swatches gives the whole grid to the operator;
    /// one that fills it leaves no memory at all, and must not panic.
    #[test]
    fn the_memory_takes_whatever_the_theme_leaves() {
        let ctx = egui::Context::default();

        // Liquid Glass offers none — all 48 are the operator's.
        let none: Vec<Color32> = cobolt_forms::surface_theme::liquid_glass().swatches();
        assert!(none.is_empty(), "Liquid Glass offers no swatches");
        remember_custom_color(&ctx, &none, Color32::from_rgb(9, 9, 9));
        assert_eq!(custom_color_memory(&ctx).len(), 1);

        // A theme filling every slot leaves nowhere to remember.
        let ctx2 = egui::Context::default();
        let full: Vec<Color32> = (0..SWATCH_SLOTS as u32)
            .map(|i| Color32::from_rgb(i as u8, 1, 1))
            .collect();
        remember_custom_color(&ctx2, &full, Color32::from_rgb(7, 7, 7));
        assert!(
            custom_color_memory(&ctx2).is_empty(),
            "no capacity ⇒ nothing remembered, and no panic"
        );
    }

    fn form_with_cobol_binding_table() -> (Form, Control) {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        form.user_ws_source = "\
01 WS-CUSTOMER-TABLE GLOBAL.
   05 WS-CUSTOMER-ROW OCCURS 100 TIMES.
      10 CUSTOMER-ID   PIC 9(06).
      10 CUSTOMER-NAME PIC X(40).
      10 BALANCE       PIC S9(9)V99.
      10 ACTIVE        PIC X.
      10 CATEGORY-ID   PIC 9(04).
      10 REGION-ID     PIC 9(04).
01 WS-SCALAR GLOBAL PIC X(10).
"
        .to_owned();
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        (form, grid)
    }

    fn select_customer_cobol_table(editor: &mut BindingEditorState) {
        editor.selected_cobol_table = "WS-CUSTOMER-TABLE".to_owned();
        editor.rows = editor.rows_for_selected_cobol_table(&[]);
    }

    /// A real `.cidx` on disk — the reference sample: `CUSTOMER-RECORD` with `CUST-ID`
    /// (9(8), the primary key), `CUST-NAME` (X(40)) and `CUST-BALANCE` (9(6)V99) — written
    /// once per test process. The editor reads it as it reads any definition of a project.
    fn sample_cidx() -> String {
        static PATH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
        PATH.get_or_init(|| {
            let dir = std::env::temp_dir().join(format!("prc-binding-editor-{}", std::process::id()));
            std::fs::create_dir_all(&dir).expect("a temp folder for the sample .cidx");
            let path = dir.join("customers.cidx");
            std::fs::write(&path, cobolt_project_tools::reference::sample_cidx_xml())
                .expect("the sample .cidx is written");
            path.to_string_lossy().into_owned()
        })
        .clone()
    }

    // ── Spec 108 (T25): the PartiQL source of the binding editor ──

    /// A project folder with the reference `.cidx` (as `CUSTOMERS`, its data file
    /// beside it) holding `n` customers `00000001`.., named `CUSTOMER 1`..
    fn partiql_project(n: usize) -> (tempfile::TempDir, String) {
        use cobolt_runtime::indexed::{IndexedStore, OpenMode};
        let dir = tempfile::tempdir().expect("a temp folder");
        let data = dir.path().join("customers.idx");
        let xml = cobolt_project_tools::reference::sample_cidx_xml()
            .replace("data/customers.idx", &data.to_string_lossy());
        let cidx = dir.path().join("customers.cidx");
        std::fs::write(&cidx, xml).expect("the .cidx is written");
        let def = cobolt_indexed::load_indexed(&cidx).expect("the .cidx loads");
        cobolt_runtime::indexed_ide::create_empty_from_definition(&def, &data).expect("the data file is made");
        let (primary, alts) = cobolt_runtime::indexed_ide::key_specs_from_def(&def);
        let mut file = cobolt_runtime::indexed_disk::DiskIndexedFile::new(&data, 56, primary, alts);
        assert_eq!(file.open(OpenMode::Io), "00");
        for id in 1..=n {
            let rec = format!("{id:08}{:<40}{:08}", format!("CUSTOMER {id}"), id * 100);
            assert_eq!(rec.len(), 56);
            assert_eq!(file.write(rec.as_bytes()), "00", "write {id}");
        }
        file.close();
        (dir, cidx.to_string_lossy().into_owned())
    }

    /// A form with two `IndexedFile` controls over `cidx`, a Label and a DataGrid.
    fn partiql_form(cidx: &str) -> (Form, Control) {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        for id in ["IXF-CUST", "IXF-ORD"] {
            let mut control = Control::new(id, ControlType::IndexedFile, 0, 0);
            control.set_prop("IndexedFile", cidx);
            form.controls.push(control);
        }
        form.controls.push(Control::new("LBL-1", ControlType::Label, 0, 0));
        form.user_ws_source = "01 WS-FROM GLOBAL PIC 9(8).\n01 WS-TO GLOBAL PIC 9(8).\n".to_owned();
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        (form, grid)
    }

    #[test]
    fn partiql_editor_lists_the_forms_indexed_file_controls_and_no_stand_in() {
        let (_dir, cidx) = partiql_project(3);
        let (form, grid) = partiql_form(&cidx);
        let editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        let ids: Vec<&str> = editor.partiql.controls.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(ids, ["IXF-CUST", "IXF-ORD"], "the form's two IndexedFile controls, in form order");
        assert_eq!(editor.partiql.selected, "IXF-CUST");
        assert_eq!(editor.partiql.cidx(), cidx);
        // The parameters can name the form's data items.
        assert!(editor.partiql.choices.iter().any(|c| c == "WS-FROM"), "{:?}", editor.partiql.choices);
        // A form with no such control offers none - not a made-up id.
        let (bare, bare_grid) = form_with_cobol_binding_table();
        let bare_editor =
            BindingEditorState::new(&bare, &bare_grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        assert!(bare_editor.partiql.controls.is_empty());
        assert!(bare_editor.partiql.selected.is_empty());
    }

    #[test]
    fn partiql_fields_carry_the_pictures_of_the_cidx() {
        let (_dir, cidx) = partiql_project(3);
        let (form, grid) = partiql_form(&cidx);
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        // An empty query follows the control: every leaf of the record.
        let all: Vec<(&str, &str)> = editor.rows.iter().map(|r| (r.source_field.as_str(), r.picture.as_str())).collect();
        assert_eq!(all, [("CUST-ID", "9(8)"), ("CUST-NAME", "X(40)"), ("CUST-BALANCE", "9(6)V99")]);
        // A projection: two columns, the key flagged, the real PICTURE as the mask.
        editor.partiql.query = "SELECT CUST-NAME, CUST-ID FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        let rows: Vec<(&str, &str, &str, bool)> =
            editor.rows.iter().map(|r| (r.source_field.as_str(), r.picture.as_str(), r.cobol_mask.as_str(), r.key)).collect();
        assert_eq!(rows, [("CUST-NAME", "X(40)", "X(40)", false), ("CUST-ID", "9(8)", "9(8)", true)]);
        assert!(editor.partiql.note.is_none());
        // `*` expands to the record's columns.
        editor.partiql.query = "SELECT * FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        assert_eq!(editor.rows.len(), 3);
        // A query the grammar refuses leaves the rows and says why (the engine's own English text).
        editor.partiql.query = "SELECT NO-SUCH-FIELD FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        assert_eq!(editor.rows.len(), 3);
        assert!(editor.partiql.note.as_deref().is_some_and(|n| n.contains("NO-SUCH-FIELD")), "{:?}", editor.partiql.note);
        // A row the developer had edited keeps its settings across a reseed.
        editor.partiql.query = "SELECT CUST-ID FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        editor.rows[0].friendly_name = "Customer number".to_owned();
        editor.reseed_partiql();
        assert_eq!(editor.rows[0].friendly_name, "Customer number");
    }

    #[test]
    fn a_writable_partiql_binding_names_the_record_key_it_is_missing() {
        let (_dir, cidx) = partiql_project(3);
        let (form, grid) = partiql_form(&cidx);
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        assert!(editor.partiql_missing_key_parts().is_empty(), "the whole record holds the key");
        editor.partiql.query = "SELECT CUST-NAME FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        assert_eq!(editor.partiql_missing_key_parts(), ["CUST-ID"]);
        editor.mode = BindingMode::Writable;
        assert!(writable_needs(&editor, &grid).contains(&WritableNeed::RecordKey));
        editor.partiql.query = "SELECT CUST-ID, CUST-NAME FROM CUSTOMERS".to_owned();
        editor.reseed_partiql();
        assert!(!writable_needs(&editor, &grid).contains(&WritableNeed::RecordKey));
    }

    #[test]
    fn partiql_editor_round_trips_through_the_binding() {
        let (_dir, cidx) = partiql_project(3);
        let (mut form, grid) = partiql_form(&cidx);
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        editor.partiql.selected = "IXF-ORD".to_owned();
        editor.partiql.query = "SELECT CUST-ID, CUST-NAME FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?".to_owned();
        editor.partiql.parameters = vec!["WS-FROM".to_owned(), "WS-TO".to_owned()];
        editor.reseed_partiql();
        editor.mode = BindingMode::Writable;
        assert_eq!(editor.validate(), Ok(()));
        let binding = editor.to_binding(&form).expect("a binding");
        assert_eq!(binding.mode, BindingMode::Writable);
        match &binding.source {
            cobolt_forms::BindingSourceDescriptor::PartiQl { source_control_id, query, parameters, fields, key_fields, writable } => {
                assert_eq!(source_control_id, "IXF-ORD");
                assert!(query.ends_with("BETWEEN ? AND ?"));
                assert_eq!(parameters, &["WS-FROM", "WS-TO"]);
                assert_eq!(fields.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["CUST-ID", "CUST-NAME"]);
                assert_eq!(key_fields, &["CUST-ID"]);
                assert!(*writable);
            }
            other => panic!("not a PartiQL source: {other:?}"),
        }
        // Reopened from the saved binding, the editor holds what it was given.
        form.data_bindings.push(binding.clone());
        let again = BindingEditorState::from_existing(&form, &grid, &binding, &[]).expect("reopens");
        assert_eq!(again.selected_source, Some(BindingEditorSourceKind::PartiQl));
        assert_eq!(again.partiql.selected, "IXF-ORD");
        assert_eq!(again.partiql.parameters, ["WS-FROM", "WS-TO"]);
        assert_eq!(again.partiql.key_parts, ["CUST-ID"]);
        assert_eq!(again.rows.len(), 2);
        assert_eq!(again.mode, BindingMode::Writable);
    }

    #[test]
    fn partiql_editor_refuses_a_query_whose_parameters_do_not_match() {
        let (_dir, cidx) = partiql_project(3);
        let (form, grid) = partiql_form(&cidx);
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::PartiQl, &[]).expect("opens");
        editor.partiql.query = "SELECT * FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?".to_owned();
        editor.partiql.parameters = vec!["WS-FROM".to_owned()];
        assert!(editor.validate().is_err_and(|m| m.contains('2') && m.contains('1')));
        editor.partiql.parameters.push(String::new());
        assert!(editor.validate().is_err(), "a blank parameter names nothing");
        editor.partiql.parameters[1] = "WS-TO".to_owned();
        assert_eq!(editor.validate(), Ok(()));
        editor.partiql.query = "DELETE FROM CUSTOMERS".to_owned();
        assert!(editor.validate().is_err(), "only a SELECT binds");
        editor.partiql.query.clear();
        editor.partiql.parameters.clear();
        editor.partiql.selected = "NO-SUCH".to_owned();
        assert!(editor.validate().is_err(), "the source must be one of the form's controls");
    }

    #[test]
    fn test_query_runs_read_only_and_shows_the_read_class_and_at_most_fifty_items() {
        let (_dir, cidx) = partiql_project(120);
        let ids = |lo: &str, hi: &str| vec![lo.to_owned(), hi.to_owned()];
        // A range on the key: the class, every item counted, 50 shown.
        let range = partiql_test_query(
            &cidx,
            "SELECT CUST-ID, CUST-NAME FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?",
            &ids("1", "120"),
        );
        assert_eq!(range.error, None);
        assert_eq!(range.class, Some("range"));
        assert_eq!(range.count, 120);
        assert_eq!(range.lines.len(), PARTIQL_TEST_SHOWN);
        assert_eq!(range.lines[0], "CUST-ID = 00000001 | CUST-NAME = CUSTOMER 1");
        // A narrow range lists them all.
        let few = partiql_test_query(
            &cidx,
            "SELECT CUST-ID FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?",
            &ids("10", "14"),
        );
        assert_eq!((few.class, few.count, few.lines.len()), (Some("range"), 5, 5));
        // One key: keyed. A field that is no key: a scan.
        let keyed = partiql_test_query(&cidx, "SELECT CUST-NAME FROM CUSTOMERS WHERE CUST-ID = ?", &["7".to_owned()]);
        assert_eq!((keyed.class, keyed.count), (Some("keyed"), 1));
        let scan = partiql_test_query(&cidx, "SELECT CUST-ID FROM CUSTOMERS WHERE CUST-BALANCE > ?", &["11900".to_owned()]);
        assert_eq!(scan.class, Some("scan"));
        assert_eq!(scan.error, None);
        // Nothing matched, and the statements that write never run.
        let none = partiql_test_query(&cidx, "SELECT CUST-ID FROM CUSTOMERS WHERE CUST-ID = ?", &["99999".to_owned()]);
        assert_eq!((none.count, none.lines.len(), none.error), (0, 0, None));
        let write = partiql_test_query(&cidx, "DELETE FROM CUSTOMERS WHERE CUST-ID = ?", &["1".to_owned()]);
        assert!(write.error.is_some());
        let after = partiql_test_query(&cidx, "SELECT CUST-ID FROM CUSTOMERS WHERE CUST-ID = ?", &["1".to_owned()]);
        assert_eq!(after.count, 1, "the file is as it was");
        // Errors: the engine's text, a query that is empty, a wrong value count.
        let bad = partiql_test_query(&cidx, "SELECT NO-SUCH-FIELD FROM CUSTOMERS", &[]);
        assert!(bad.error.is_some_and(|e| e.contains("NO-SUCH-FIELD")));
        assert!(partiql_test_query(&cidx, "", &[]).error.is_some());
        assert!(partiql_test_query(&cidx, "SELECT CUST-ID FROM CUSTOMERS WHERE CUST-ID = ?", &[]).error.is_some());
    }

    #[test]
    fn test_query_says_so_when_the_data_file_is_not_there() {
        let (dir, cidx) = partiql_project(2);
        std::fs::remove_file(dir.path().join("customers.idx")).expect("the data file goes");
        let outcome = partiql_test_query(&cidx, "SELECT CUST-ID FROM CUSTOMERS", &[]);
        assert!(outcome.error.is_some_and(|e| e.contains("customers.idx")));
        assert!(partiql_test_query("", "SELECT CUST-ID FROM CUSTOMERS", &[]).error.is_some());
    }

    /// One SQL column, typed as a developer types it in the grid (a SQL source starts
    /// with no rows: its columns are the SELECT's).
    fn sql_row() -> BindingFieldRow {
        let mut row = BindingFieldRow::new(
            "CUSTOMER_ID",
            "9(9)",
            BindingDataType::Integer,
            "Customer ID",
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        );
        row.key = true;
        row
    }

    /// Every refusal of the binding editor — all 25 messages it can answer Apply with — reads in
    /// the language of the IDE, with the name of the field it is about filled in; none is the
    /// English one outside English. (The message is made when Apply is pressed, in the language
    /// the pane is drawn in.)
    #[test]
    fn every_refusal_of_the_binding_editor_is_in_the_language_of_the_ide() {
        use BindingEditorSourceKind as K;
        let (form, grid) = form_with_cobol_binding_table();
        let files = vec![sample_cidx()];
        let make = |kind: K| {
            let mut e = BindingEditorState::new(&form, &grid, kind, &files).expect("the editor opens");
            if kind == K::Sql {
                // As a developer leaves the SQL section: a control picked, a column typed.
                e.selected_sql_control = "DB-1".to_owned();
                e.rows.push(sql_row());
            }
            e
        };
        let cobol = || {
            let mut e = make(K::CobolTable);
            select_customer_cobol_table(&mut e);
            e
        };
        // A dropdown column whose only fault is the one named by the case.
        let dropdown = |fault: &dyn Fn(&mut DropdownConfig)| {
            let mut e = cobol();
            e.rows[0].edit_control = BindingEditControl::Dropdown;
            e.rows[0].dropdown = DropdownConfig {
                origin: Some(DropdownOrigin::IndexedFile),
                source_ref: "CITY-MASTER (CITYMAST)".to_owned(),
                display_field: "CITY-NAME (X(30))".to_owned(),
                value_field: "CITY-ID (9(04))".to_owned(),
                line_limit: 1000,
                static_options: String::new(),
            };
            fault(&mut e.rows[0].dropdown);
            e
        };
        type Case<'a> = (&'a str, bool, Box<dyn Fn() -> BindingEditorState + 'a>);
        let cases: Vec<Case> = vec![
            ("A binding source must be selected.", false, Box::new(|| { let mut e = make(K::Sql); e.selected_source = None; e })),
            ("Indexed file must be selected.", false, Box::new(|| { let mut e = make(K::IndexedFile); e.selected_indexed_file.clear(); e })),
            ("SQL control must be selected.", false, Box::new(|| { let mut e = make(K::Sql); e.selected_sql_control.clear(); e })),
            ("At least one source field must remain visible.", false, Box::new(|| { let mut e = make(K::Sql); e.rows.clear(); e })),
            ("At least one source field must be visible.", false, Box::new(|| { let mut e = make(K::Sql); e.rows.iter_mut().for_each(|r| r.visible = false); e })),
            ("{} needs a friendly name.", true, Box::new(|| { let mut e = make(K::Sql); e.rows[0].friendly_name.clear(); e })),
            ("Every REST source field needs a JSONPath expression.", false, Box::new(|| { let mut e = make(K::RestApi); e.rows[0].source_field.clear(); e })),
            ("{} is not a valid JSONPath expression.", true, Box::new(|| { let mut e = make(K::RestApi); e.rows[0].source_field = "price".to_owned(); e })),
            ("{} needs a COBOL mask.", true, Box::new(|| { let mut e = make(K::Sql); e.rows[0].data_type = BindingDataType::Text; e.rows[0].cobol_mask.clear(); e })),
            ("Every SQL source field needs a column name.", false, Box::new(|| { let mut e = make(K::Sql); e.rows[0].source_field.clear(); e })),
            ("REST API endpoint must be selected.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_endpoint.clear(); e })),
            ("REST API endpoint must be a valid URL.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_endpoint = "not a url".to_owned(); e })),
            ("Header names must be filled when a value is provided.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_headers.push(HttpHeaderRow { name: String::new(), value: "x".to_owned() }); e })),
            ("COBOL table must be selected.", false, Box::new(|| make(K::CobolTable))),
            ("Selected COBOL table must resolve to an item with OCCURS, at any level, inside a GLOBAL 01.", false, Box::new(|| { let mut e = cobol(); e.selected_cobol_table = "NO-SUCH-TABLE".to_owned(); e })),
            ("COBOL table occurs item must be resolved.", false, Box::new(|| { let mut e = cobol(); e.cobol_tables[0].occurs_item.clear(); e })),
            ("API key authentication needs key name and key value.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_auth.mode = RestAuthMode::ApiKey; e })),
            ("Bearer token authentication needs a token.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_auth.mode = RestAuthMode::BearerToken; e })),
            ("Basic auth needs username and password.", false, Box::new(|| { let mut e = make(K::RestApi); e.rest_auth.mode = RestAuthMode::BasicAuth; e })),
            ("{} needs a dropdown origin.", true, Box::new(|| dropdown(&|d| d.origin = None))),
            ("{} needs at least one static option.", true, Box::new(|| dropdown(&|d| d.origin = Some(DropdownOrigin::StaticValues)))),
            ("{} needs a positive dropdown line limit.", true, Box::new(|| dropdown(&|d| d.line_limit = 0))),
            ("{} needs a dropdown source.", true, Box::new(|| dropdown(&|d| d.source_ref.clear()))),
            ("{} needs a dropdown display field.", true, Box::new(|| dropdown(&|d| d.display_field.clear()))),
            ("{} needs a dropdown value field.", true, Box::new(|| dropdown(&|d| d.value_field.clear()))),
        ];
        let mut failures = Vec::new();
        for (english, names_a_field, build) in &cases {
            let editor = build();
            let field = editor.rows.first().map(|r| r.source_field.clone()).unwrap_or_default();
            let expected = english.replace("{}", &field);
            let mut in_english = String::new();
            for &lang in crate::i18n::Language::ALL.iter() {
                crate::ui_text::begin(lang);
                let message = match build().validate() {
                    Err(m) => m,
                    Ok(()) => {
                        failures.push(format!("{english:?}: the case does not provoke the refusal"));
                        break;
                    }
                };
                if lang == crate::i18n::Language::English {
                    if message != expected {
                        failures.push(format!("{english:?}: English reads {message:?}, expected {expected:?}"));
                    }
                    in_english = message;
                    continue;
                }
                if message == in_english {
                    failures.push(format!("{english:?}: still English in {lang:?}"));
                }
                if message.contains("{}") || (*names_a_field && !message.contains(&field)) {
                    failures.push(format!("{english:?}: {lang:?} reads {message:?} without the field {field:?}"));
                }
            }
        }
        crate::ui_text::begin(crate::i18n::Language::English);
        println!("{} refusals checked in six languages, {} failures", cases.len(), failures.len());
        assert!(failures.is_empty(), "{failures:#?}");
    }

    /// A window the pane opens — the DataGrid settings, the data binding editor in each of its
    /// sources and states, the dropdown configuration, the animation editor — has none of its
    /// words left in English in every language (the closed pane is held to it by
    /// `no_word_of_the_pane_is_left_in_english_in_every_language`).
    #[test]
    fn no_word_of_the_panes_windows_is_left_in_english_in_every_language() {
        use std::collections::BTreeMap;
        type Open = Box<dyn Fn(&mut PropertiesPanel)>;
        let (form, grid) = form_with_cobol_binding_table();
        let files = vec![sample_cidx()];
        let editor = {
            let form = form.clone();
            let grid = grid.clone();
            let files = files.clone();
            move |kind: BindingEditorSourceKind| {
                let mut e = BindingEditorState::new(&form, &grid, kind, &files).expect("editor opens");
                if kind == BindingEditorSourceKind::CobolTable {
                    select_customer_cobol_table(&mut e);
                }
                if kind == BindingEditorSourceKind::Sql {
                    e.rows.push(sql_row());
                }
                e
            }
        };
        let mut cases: Vec<(String, Open)> = Vec::new();
        {
            let id = grid.id.clone();
            cases.push(("DataGrid settings".into(), Box::new(move |p| p.datagrid_editor = Some(id.clone()))));
        }
        for kind in BindingEditorSourceKind::ALL {
            let ed = editor.clone();
            cases.push((format!("binding editor / {kind:?}"), Box::new(move |p| p.binding_editor = Some(ed(kind)))));
            let ed = editor.clone();
            cases.push((
                format!("binding editor / {kind:?} / clear confirmation"),
                Box::new(move |p| {
                    let mut e = ed(kind);
                    e.confirm_clear = true;
                    p.binding_editor = Some(e);
                }),
            ));
            // Each message the editor can refuse with, shown the way the window shows it.
            let ed = editor.clone();
            cases.push((
                format!("binding editor / {kind:?} / refusal"),
                Box::new(move |p| {
                    let mut e = ed(kind);
                    e.rows.clear();
                    e.validation_error = e.validate().err();
                    p.binding_editor = Some(e);
                }),
            ));
        }
        // Spec 108: the PartiQL source over a form that has IndexedFile controls - filled in,
        // with the Test query area open on a result and on an error, and writable.
        let (_partiql_dir, partiql_cidx) = partiql_project(60);
        let partiql_editor = {
            let (pform, pgrid) = partiql_form(&partiql_cidx);
            move |query: &str| {
                let mut e = BindingEditorState::new(&pform, &pgrid, BindingEditorSourceKind::PartiQl, &[])
                    .expect("editor opens");
                e.partiql.query = query.to_owned();
                e.partiql.parameters = vec!["WS-FROM".to_owned(), "WS-TO".to_owned()];
                e.reseed_partiql();
                e
            }
        };
        let between = "SELECT CUST-ID, CUST-NAME FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?";
        {
            let ed = partiql_editor.clone();
            cases.push(("binding editor / PartiQL / filled in".into(), Box::new(move |p| p.binding_editor = Some(ed(between)))));
            let ed = partiql_editor.clone();
            cases.push((
                "binding editor / PartiQL / writable without the key".into(),
                Box::new(move |p| {
                    let mut e = ed("SELECT CUST-NAME FROM CUSTOMERS WHERE CUST-ID BETWEEN ? AND ?");
                    e.mode = BindingMode::Writable;
                    p.binding_editor = Some(e);
                }),
            ));
            let ed = partiql_editor.clone();
            let cidx = partiql_cidx.clone();
            cases.push((
                "binding editor / PartiQL / test result".into(),
                Box::new(move |p| {
                    let mut e = ed(between);
                    e.partiql.test.open = true;
                    e.partiql.test.values = vec!["1".to_owned(), "60".to_owned()];
                    e.partiql.test.result = Some(partiql_test_query(&cidx, between, &e.partiql.test.values));
                    p.binding_editor = Some(e);
                }),
            ));
            let ed = partiql_editor.clone();
            cases.push((
                "binding editor / PartiQL / test error".into(),
                Box::new(move |p| {
                    let mut e = ed(between);
                    e.partiql.test.open = true;
                    e.partiql.test.result = Some(partiql_test_query("", between, &[]));
                    p.binding_editor = Some(e);
                }),
            ));
            let ed = partiql_editor.clone();
            cases.push((
                "binding editor / PartiQL / refusal".into(),
                Box::new(move |p| {
                    let mut e = ed(between);
                    e.partiql.parameters.pop();
                    e.validation_error = e.validate().err();
                    p.binding_editor = Some(e);
                }),
            ));
        }
        for origin in DropdownOrigin::ALL {
            let ed = editor.clone();
            cases.push((
                format!("dropdown configuration / {origin:?}"),
                Box::new(move |p| {
                    let mut e = ed(BindingEditorSourceKind::CobolTable);
                    e.rows[0].edit_control = BindingEditControl::Dropdown;
                    e.rows[0].dropdown.origin = Some(origin);
                    e.dropdown_config_row = Some(0);
                    p.binding_editor = Some(e);
                }),
            ));
        }
        for mode in RestAuthMode::ALL {
            let ed = editor.clone();
            cases.push((
                format!("binding editor / REST / {mode:?}"),
                Box::new(move |p| {
                    let mut e = ed(BindingEditorSourceKind::RestApi);
                    e.rest_auth.mode = mode;
                    e.rest_headers.push(HttpHeaderRow::default());
                    p.binding_editor = Some(e);
                }),
            ));
        }
        // The test sees what is drawn: the wheel has to take a window to its last row.
        {
            let id = grid.id.clone();
            let drawn = super::pane_words::texts(
                crate::i18n::Language::English,
                &form,
                Some(&grid),
                InspectorTab::Visuals,
                &move |p| p.datagrid_editor = Some(id.clone()),
            );
            assert!(drawn.iter().any(|t| t == "Delimiter"), "the DataGrid settings window is scrolled to its end");
        }
        let mut left: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for (name, open) in &cases {
            for tab in [InspectorTab::Visuals] {
                for t in super::pane_words::left_in_english(&form, Some(&grid), tab, open.as_ref()) {
                    left.entry(t).or_default().push(name.clone());
                }
            }
        }
        // The animation editor, with an animation to edit, on a control that animates.
        let mut button = Control::new("B".to_owned(), ControlType::Button, 0, 0);
        button.animations.push(cobolt_forms::model::AnimationDef::new("fly-in"));
        let mut animated = Form::new("F", "F", 640, 480);
        animated.controls.push(button.clone());
        for tab in [InspectorTab::Visuals, InspectorTab::Events] {
            for t in super::pane_words::left_in_english(&animated, Some(&button), tab, &|_| {}) {
                left.entry(t).or_default().push(format!("animations / {tab:?}"));
            }
        }
        for (t, where_) in &left {
            println!("English in every language: {t:?}  ({})", where_.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        }
        crate::ui_text::begin(crate::i18n::Language::English);
        println!("{} windows and states drawn in six languages, {} words left in English", cases.len() + 2, left.len());
        assert!(left.is_empty(), "{} words of the pane's windows are English in every language", left.len());
    }

    #[test]
    fn control_array_editor_maps_fields_to_member_properties() {
        let mut form = Form::new("MAIN", "Main", 800, 600);
        let mut group = Control::new("CARD", ControlType::GroupBox, 0, 0);
        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        let mut label = Control::new("NAME-LBL", ControlType::Label, 10, 10);
        label.parent = Some("CARD".into());
        let mut photo = Control::new("PHOTO", ControlType::PictureBox, 10, 40);
        photo.parent = Some("CARD".into());
        form.controls = vec![group.clone(), label, photo];

        let mut editor = BindingEditorState::new(&form, &group, BindingEditorSourceKind::Sql, &[])
            .expect("editor should open for a repeating GroupBox");
        // Member controls are discovered with their default bindable property.
        assert!(
            editor
                .member_controls
                .iter()
                .any(|m| m.id == "PHOTO" && m.property == "ImagePath"),
            "PictureBox member should default to its ImagePath property"
        );
        // The two columns of the SELECT, typed by hand (a SQL source starts empty).
        editor.rows.push(sql_row());
        editor.rows.push(BindingFieldRow::new(
            "PHOTO_URL",
            "X(200)",
            BindingDataType::Text,
            "Photo",
            BindingEditControl::Textbox,
            DropdownConfig::empty(),
        ));
        assert_eq!(editor.rows.len(), 2);
        editor.rows[0].target_member = "NAME-LBL".to_owned();
        editor.rows[1].target_member = "PHOTO".to_owned();

        let binding = editor.to_binding(&form).expect("binding builds");
        // Only mapped fields produce mappings, each to the chosen member+property.
        assert_eq!(binding.mappings.len(), 2);
        let image = binding.mappings.iter().find_map(|m| match &m.target {
            BindingTargetPath::ControlProperty {
                control_id,
                property_name,
                ..
            } if control_id == "PHOTO" => Some(property_name.clone()),
            _ => None,
        });
        assert_eq!(image.as_deref(), Some("ImagePath"));
    }

    #[test]
    fn from_existing_reopens_saved_binding_config_for_editing() {
        let mut form = Form::new("MAIN", "Main", 800, 600);
        let mut group = Control::new("CARD", ControlType::GroupBox, 0, 0);
        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        let mut label = Control::new("NAME-LBL", ControlType::Label, 10, 10);
        label.parent = Some("CARD".into());
        form.controls = vec![group.clone(), label];

        // Configure + save a binding through the editor.
        let mut editor = BindingEditorState::new(&form, &group, BindingEditorSourceKind::Sql, &[])
            .expect("editor opens");
        editor.display_name = "Customers -> CARD".to_owned();
        editor.binding_id = "BND-CARD".to_owned();
        editor.selected_sql_control = "SQL-CUST".to_owned();
        editor.rows.push(sql_row());
        let field = editor.rows[0].source_field.clone();
        editor.rows[0].target_member = "NAME-LBL".to_owned();
        let binding = editor.to_binding(&form).expect("binding builds");
        form.data_bindings.push(binding);

        // Reopening the editor must restore the saved config, not start blank.
        let existing = form
            .binding_for_control("CARD")
            .cloned()
            .expect("existing binding found for the bound control");
        let reopened = BindingEditorState::from_existing(&form, &group, &existing, &[])
            .expect("editor reopens from the saved binding");
        assert_eq!(reopened.binding_id, "BND-CARD");
        assert_eq!(reopened.display_name, "Customers -> CARD");
        assert_eq!(reopened.selected_source, Some(BindingEditorSourceKind::Sql));
        assert_eq!(reopened.selected_sql_control, "SQL-CUST");
        assert!(
            reopened.rows.iter().any(|r| r.source_field == field),
            "persisted source fields should be restored as rows"
        );
        assert!(
            reopened.rows.iter().any(|r| r.target_member == "NAME-LBL"),
            "the field→member mapping should be restored"
        );
    }

    #[test]
    fn source_button_opens_and_keeps_editor_for_repeating_groupbox() {
        // A repeating GroupBox whose ArrayName differs from its control id used to
        // key the editor by the array name, so the modal opened then instantly
        // cleared (the source button "did nothing") and apply couldn't resolve the
        // target. The editor must be keyed by the control id.
        let mut form = Form::new("MAIN", "Main", 800, 600);
        let mut group = Control::new("CARD", ControlType::GroupBox, 0, 0);
        group.set_prop("IsRepeatingGroup", PropValue::Bool(true));
        group.set_prop("ArrayName", PropValue::String("CUSTOMERS".into()));
        let mut member = Control::new("NAME", ControlType::TextBox, 10, 10);
        member.parent = Some("CARD".into());
        form.controls = vec![group.clone(), member];

        let editor = BindingEditorState::new(&form, &group, BindingEditorSourceKind::Sql, &[])
            .expect("editor should open for a repeating GroupBox");
        assert_eq!(
            editor.target_control_id, "CARD",
            "editor must be keyed by the control id, not the array name"
        );
        let binding = editor
            .to_binding(&form)
            .expect("editor must build a binding at apply time");
        assert!(matches!(
            binding.target,
            cobolt_forms::BindingTargetDescriptor::ControlArray { .. }
        ));
        assert_eq!(binding.target.primary_control_id(), "CUSTOMERS");
    }

    #[test]
    fn data_binding_editor_requires_indexed_backend_for_indexed_source() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());

        let without_files =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::IndexedFile, &[])
                .expect("DataGrid should be an approved binding target");
        assert_eq!(without_files.selected_source, None);

        let with_files = BindingEditorState::new(
            &form,
            &grid,
            BindingEditorSourceKind::IndexedFile,
            &[sample_cidx()],
        )
        .expect("DataGrid should be an approved binding target");
        assert_eq!(
            with_files.selected_source,
            Some(BindingEditorSourceKind::IndexedFile)
        );
        assert_eq!(with_files.selected_indexed_file, sample_cidx());
        assert_eq!(
            with_files.indexed_record_name, "CUSTOMER-RECORD",
            "the record item is read from the definition"
        );
    }

    /// 1.91.225: an indexed source's fields are the definition's — one row per leaf
    /// field with its PICTURE, its type and its key flag — and the record name is the
    /// definition's level-01 item; the editor used to seed six sample fields and the
    /// constant `CUSTOMER-RECORD` whatever the file held.
    #[test]
    fn data_binding_editor_reads_the_fields_of_the_indexed_definition() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        let editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::IndexedFile, &[sample_cidx()])
                .expect("DataGrid should be an approved binding target");

        let seen: Vec<(&str, &str, BindingDataType, bool)> = editor
            .rows
            .iter()
            .map(|r| (r.source_field.as_str(), r.picture.as_str(), r.data_type.clone(), r.key))
            .collect();
        assert_eq!(
            seen,
            vec![
                ("CUST-ID", "9(8)", BindingDataType::Integer, true),
                ("CUST-NAME", "X(40)", BindingDataType::Text, false),
                ("CUST-BALANCE", "9(6)V99", BindingDataType::Decimal, false),
            ]
        );
        assert!(editor.validate().is_ok(), "{:?}", editor.validate());

        let binding = editor.to_binding(&form).expect("binding builds");
        match binding.source {
            BindingSourceDescriptor::IndexedFile {
                definition_path,
                record_name,
                key_field,
                fields,
                ..
            } => {
                assert_eq!(definition_path, sample_cidx());
                assert_eq!(record_name, "CUSTOMER-RECORD");
                assert_eq!(key_field.as_deref(), Some("CUST-ID"));
                assert_eq!(fields.len(), 3);
                assert_eq!(fields[2].cobol_mask, "9(6)V99");
            }
            other => panic!("expected an indexed source, got {other:?}"),
        }

        // A definition the IDE cannot read seeds nothing and is refused by name.
        let missing = "nowhere/missing.cidx".to_owned();
        let unreadable =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::IndexedFile, &[missing.clone()])
                .expect("the editor opens");
        assert!(unreadable.rows.is_empty());
        assert_eq!(unreadable.indexed_record_name, "");
        assert_eq!(
            unreadable.validate().unwrap_err(),
            format!("Indexed file {missing} could not be read.")
        );
    }

    /// The refusal for an unreadable definition reads in the language of the IDE and
    /// names the file.
    #[test]
    fn an_unreadable_indexed_file_is_refused_in_the_language_of_the_ide() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        let missing = "nowhere/missing.cidx".to_owned();
        let mut in_english = String::new();
        for &lang in crate::i18n::Language::ALL.iter() {
            crate::ui_text::begin(lang);
            let editor =
                BindingEditorState::new(&form, &grid, BindingEditorSourceKind::IndexedFile, &[missing.clone()])
                    .expect("the editor opens");
            let message = editor.validate().unwrap_err();
            assert!(message.contains(&missing), "{lang:?}: {message:?} does not name the file");
            if lang == crate::i18n::Language::English {
                in_english = message;
            } else {
                assert_ne!(message, in_english, "{lang:?}: still English");
            }
        }
        crate::ui_text::begin(crate::i18n::Language::English);
    }

    /// 1.91.225: the SQL picker lists the form's SqlDatabase controls and nothing else —
    /// it used to list four stand-in ids — and a SQL source starts with no rows, since
    /// its columns are the SELECT's: a row is added and named by hand.
    #[test]
    fn data_binding_editor_lists_the_forms_sql_controls_and_starts_with_no_columns() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        form.controls.push(Control::new("DB-ORDERS", ControlType::SqlDatabase, 0, 0));
        form.controls.push(Control::new("DB-STOCK", ControlType::SqlDatabase, 0, 0));
        form.controls.push(Control::new("REST-1", ControlType::RestClient, 0, 0));

        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::Sql, &[])
            .expect("DataGrid should be an approved binding target");
        assert_eq!(editor.selected_source, Some(BindingEditorSourceKind::Sql));
        assert_eq!(editor.sql_controls, vec!["DB-ORDERS".to_owned(), "DB-STOCK".to_owned()]);
        assert_eq!(editor.selected_sql_control, "DB-ORDERS");
        assert_eq!(editor.rest_controls, vec!["REST-1".to_owned()]);
        assert!(editor.rows.is_empty(), "no stand-in columns");
        assert_eq!(editor.validate().unwrap_err(), "At least one source field must remain visible.");

        let mut row = sql_row();
        row.source_field.clear();
        editor.rows.push(row);
        assert_eq!(editor.validate().unwrap_err(), "Every SQL source field needs a column name.");
        editor.rows[0].source_field = "ORDER_ID".to_owned();
        assert!(editor.validate().is_ok(), "{:?}", editor.validate());
        match editor.to_binding(&form).expect("binding builds").source {
            BindingSourceDescriptor::Sql {
                source_control_id,
                key_fields,
                ..
            } => {
                assert_eq!(source_control_id, "DB-ORDERS");
                assert_eq!(key_fields, vec!["ORDER_ID".to_owned()]);
            }
            other => panic!("expected a SQL source, got {other:?}"),
        }

        // A form with no SqlDatabase control offers nothing, and says so on Apply.
        let (bare_form, bare_grid) = form_with_cobol_binding_table();
        let bare = BindingEditorState::new(&bare_form, &bare_grid, BindingEditorSourceKind::Sql, &[])
            .expect("the editor opens");
        assert!(bare.sql_controls.is_empty());
        assert_eq!(bare.selected_sql_control, "");
        assert_eq!(bare.validate().unwrap_err(), "SQL control must be selected.");
    }

    #[test]
    fn data_binding_editor_initializes_cobol_table_source_rows_and_dropdowns() {
        let (form, grid) = form_with_cobol_binding_table();

        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[])
                .expect("DataGrid should be an approved binding target");

        assert_eq!(
            editor.selected_source,
            Some(BindingEditorSourceKind::CobolTable)
        );
        assert_eq!(editor.selected_cobol_table, "");
        assert!(editor.rows.is_empty());
        assert_eq!(editor.cobol_tables.len(), 1);
        select_customer_cobol_table(&mut editor);
        assert_eq!(editor.selected_cobol_occurs_item(), "WS-CUSTOMER-ROW");
        assert_eq!(editor.rows.len(), 6);
        assert_eq!(editor.rows[0].source_field, "CUSTOMER-ID");
        assert_eq!(editor.rows[0].picture, "9(6)");
        assert_eq!(editor.rows[0].cobol_mask, "PIC 9(6)");
        assert_eq!(editor.rows[4].source_field, "CATEGORY-ID");
        assert_eq!(editor.rows[4].edit_control, BindingEditControl::Textbox);
        assert_eq!(editor.rows[5].source_field, "REGION-ID");
        assert!(editor.validate().is_ok());
    }

    /// Operator report, 2026-09-25: a table whose OCCURS item is ELEMENTARY —
    /// here the UF value table, a level-01 `PIC X(002) REDEFINES … OCCURS` —
    /// never appeared in the table list, because only subordinate fields were
    /// collected. It is a one-column table, the column being the item itself.
    #[test]
    fn an_elementary_occurs_item_is_a_one_column_cobol_table() {
        let mut form = Form::new("UfForm", "UfForm", 800, 600);
        form.user_ws_source = "\
01  WS-UFS GLOBAL.
    05  F                PIC X(002) VALUE \"AC\".
    05  F                PIC X(002) VALUE \"AL\".
01  WS-TAB-UFS GLOBAL    PIC X(002)
                         REDEFINES WS-UFS OCCURS 2 TIMES.
01  WS-CODES GLOBAL.
    05  WS-CODE          PIC 9(03) OCCURS 5 TIMES.
"
        .to_owned();
        let tables = cobol_table_binding_metadata(&form);
        let summary: Vec<(String, String, Vec<(String, String)>)> = tables
            .iter()
            .map(|t| {
                (
                    t.name.clone(),
                    t.occurs_item.clone(),
                    t.fields
                        .iter()
                        .map(|f| (f.name.clone(), f.picture.clone()))
                        .collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            vec![
                (
                    "WS-TAB-UFS".to_owned(),
                    "WS-TAB-UFS".to_owned(),
                    vec![("WS-TAB-UFS".to_owned(), "X(2)".to_owned())],
                ),
                (
                    "WS-CODES".to_owned(),
                    "WS-CODE".to_owned(),
                    vec![("WS-CODE".to_owned(), "9(3)".to_owned())],
                ),
            ]
        );
    }

    /// A table may be declared at any level under a GLOBAL 01, not only at the
    /// 01 or its direct child: every outermost OCCURS is offered, named by its
    /// own item — except the one the old rule found, which keeps the 01's name
    /// so a binding saved against it still resolves. A table inside another
    /// table's occurrence is not a table of its own.
    #[test]
    fn a_cobol_table_at_any_level_is_offered() {
        let mut form = Form::new("DeepForm", "DeepForm", 800, 600);
        form.user_ws_source = "\
01  G GLOBAL.
    03  G-INNER.
        05  V-DATA           PIC X(12).
        05  V-TAB REDEFINES V-DATA.
            10  V-ROW OCCURS 3.
                49  V-NAME   PIC XX.
                49  V-CODE   PIC XX.
    03  E-OUTER.
        05  E-WRAP.
            07  E-ITEM       PIC XX OCCURS 2.
01  H GLOBAL.
    05  H-ROW OCCURS 4.
        10  H-ID             PIC 9(3).
        10  H-SUB OCCURS 2.
            15  H-SUB-VAL    PIC X.
01  NOT-GLOBAL.
    05  N-ROW PIC X OCCURS 2.
"
        .to_owned();
        let tables: Vec<(String, String, Vec<String>)> = cobol_table_binding_metadata(&form)
            .iter()
            .map(|t| (t.name.clone(), t.occurs_item.clone(), t.fields.iter().map(|f| f.name.clone()).collect()))
            .collect();
        assert_eq!(
            tables,
            vec![
                ("V-ROW".to_owned(), "V-ROW".to_owned(), vec!["V-NAME".to_owned(), "V-CODE".to_owned()]),
                ("E-ITEM".to_owned(), "E-ITEM".to_owned(), vec!["E-ITEM".to_owned()]),
                // The old rule's table (a direct child of the 01) keeps the 01's name.
                ("H".to_owned(), "H-ROW".to_owned(), vec!["H-ID".to_owned(), "H-SUB-VAL".to_owned()]),
            ]
        );
    }

    #[test]
    fn data_binding_editor_rejects_invalid_cobol_table_settings() {
        let (form, grid) = form_with_cobol_binding_table();
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[])
                .expect("DataGrid should be an approved binding target");

        editor.selected_cobol_table.clear();
        assert_eq!(
            editor.validate().unwrap_err(),
            "COBOL table must be selected."
        );

        editor.selected_cobol_table = "WS-NOT-OCCURS".to_owned();
        assert_eq!(
            editor.validate().unwrap_err(),
            "Selected COBOL table must resolve to an item with OCCURS, at any level, inside a GLOBAL 01."
        );

        editor.selected_cobol_table = "WS-CUSTOMER-TABLE".to_owned();
        editor.rows = editor.rows_for_selected_cobol_table(&[]);
        editor.rows[4].edit_control = BindingEditControl::Dropdown;
        editor.rows[4].dropdown = DropdownConfig::category_cobol_table();
        editor.rows[4].dropdown.value_field.clear();
        assert_eq!(
            editor.validate().unwrap_err(),
            "CATEGORY-ID needs a dropdown value field."
        );
    }

    // ── Spec 095: the Writable switch and what the grid still needs ─────────

    fn editor_for(kind: BindingEditorSourceKind) -> (Form, Control, BindingEditorState) {
        let (form, grid) = form_with_cobol_binding_table();
        let mut editor = BindingEditorState::new(&form, &grid, kind, &[sample_cidx()])
            .expect("DataGrid is an approved binding target");
        match kind {
            BindingEditorSourceKind::CobolTable => select_customer_cobol_table(&mut editor),
            BindingEditorSourceKind::Sql => editor.rows.push(sql_row()),
            _ => {}
        }
        (form, grid, editor)
    }

    /// R2: the needs come from the editor's own state and the grid's property.
    #[test]
    fn writable_needs_names_what_the_grid_still_lacks() {
        use WritableNeed::*;
        // An indexed file or a SQL table needs a key; the sample rows tick the first.
        let (_, mut grid, mut editor) = editor_for(BindingEditorSourceKind::IndexedFile);
        assert!(editor.rows.iter().any(|r| r.key), "the sample ticks a key");
        assert_eq!(writable_needs(&editor, &grid), vec![CellEditing], "cell editing is off on a new grid");
        editor.rows.iter_mut().for_each(|r| r.key = false);
        assert_eq!(writable_needs(&editor, &grid), vec![KeyField, CellEditing]);
        grid.set_prop("AllowCellEditing", PropValue::Bool(true));
        assert_eq!(writable_needs(&editor, &grid), vec![KeyField], "cell editing on: only the key is missing");
        editor.rows[0].key = true;
        assert!(writable_needs(&editor, &grid).is_empty(), "nothing left to do");

        // SQL also needs the table an edit updates.
        let (_, mut grid, mut editor) = editor_for(BindingEditorSourceKind::Sql);
        grid.set_prop("AllowCellEditing", PropValue::Bool(true));
        assert_eq!(writable_needs(&editor, &grid), vec![SqlTable]);
        editor.sql_table = "items".to_owned();
        assert!(writable_needs(&editor, &grid).is_empty());

        // A COBOL table needs no key — it is rewritten whole from the grid.
        let (_, grid, mut editor) = editor_for(BindingEditorSourceKind::CobolTable);
        editor.rows.iter_mut().for_each(|r| r.key = false);
        assert_eq!(writable_needs(&editor, &grid), vec![CellEditing], "no KeyField for a COBOL table");

        // Only a DataGrid is told about cell editing.
        let other = Control::new("TXT", ControlType::TextBox, 0, 0);
        assert!(writable_needs(&editor, &other).is_empty());
    }

    /// One frame of the Writable section: every text it painted, and where.
    fn writable_frame(
        ctx: &egui::Context,
        editor: &mut BindingEditorState,
        ctrl: &Control,
        action: &mut InspectorAction,
        events: Vec<egui::Event>,
    ) -> Vec<(String, egui::Rect)> {
        let tr = &crate::i18n::Language::English.tr();
        let mut out = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(760.0, 600.0))),
                events,
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| show_writable_section(ui, editor, ctrl, action, tr));
            },
        );
        out.textures_delta.clear();
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, egui::Rect)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), egui::Rect::from_min_size(t.pos, t.galley.size()))),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let mut found = Vec::new();
        for clipped in &out.shapes {
            texts(&clipped.shape, &mut found);
        }
        found
    }

    /// R1, R2: the switch is there and off; once it is on the section lists what
    /// is missing, the missing cell editing has a one-click fix, and the fix turns
    /// the property on through the inspector's own `set_props` (an undoable step of
    /// its own).
    #[test]
    fn the_writable_section_lists_the_needs_and_the_fix_turns_cell_editing_on() {
        let (_, grid, mut editor) = editor_for(BindingEditorSourceKind::CobolTable);
        editor.rows.iter_mut().for_each(|r| r.key = false);
        let ctx = egui::Context::default();
        let mut action = InspectorAction::default();
        let has = |texts: &[(String, egui::Rect)], needle: &str| texts.iter().any(|(t, _)| t.contains(needle));

        let off = writable_frame(&ctx, &mut editor, &grid, &mut action, vec![]);
        assert!(has(&off, "Writable — write edits made in the grid back to this source"), "{off:?}");
        assert!(!has(&off, "The grid still needs:"), "read-only: no list of needs");

        editor.mode = BindingMode::Writable;
        let on = writable_frame(&ctx, &mut editor, &grid, &mut action, vec![]);
        assert!(has(&on, "The grid still needs:"), "{on:?}");
        assert!(has(&on, "Allow cell editing — it is off"), "{on:?}");
        assert!(has(&on, "No key is needed: a COBOL table is rewritten whole from the grid"), "{on:?}");
        assert!(!has(&on, "tick Key"), "a COBOL table is not asked for a key");

        // Click the fix: pointer over the button, press, release.
        let fix = on.iter().find(|(t, _)| t == "Turn on cell editing").expect("the fix button is painted").1;
        let at = fix.center();
        writable_frame(&ctx, &mut editor, &grid, &mut action, vec![egui::Event::PointerMoved(at)]);
        let button = |pressed| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::default(),
        };
        writable_frame(&ctx, &mut editor, &grid, &mut action, vec![button(true)]);
        writable_frame(&ctx, &mut editor, &grid, &mut action, vec![button(false)]);
        assert_eq!(action.set_props.len(), 1, "one click, one change: {:?}", action.set_props.len());
        let (id, key, value) = &action.set_props[0];
        assert_eq!((id.as_str(), key.as_str()), ("CustomerGrid", "AllowCellEditing"));
        assert_eq!(*value, PropValue::Bool(true));

        // With the grid editable, nothing is left to do.
        let mut ready = grid.clone();
        ready.set_prop("AllowCellEditing", PropValue::Bool(true));
        let done = writable_frame(&ctx, &mut editor, &ready, &mut action, vec![]);
        assert!(has(&done, "Everything the grid needs to write back is in place."), "{done:?}");
        println!("Writable section: switch off -> on lists the 1 need and the whole-table note; the fix sets AllowCellEditing; then 'in place'");
    }

    /// A REST source cannot be written back: no switch is drawn for it.
    #[test]
    fn a_rest_source_gets_no_writable_switch() {
        let (_, grid, mut editor) = editor_for(BindingEditorSourceKind::RestApi);
        let ctx = egui::Context::default();
        let mut action = InspectorAction::default();
        let shown = writable_frame(&ctx, &mut editor, &grid, &mut action, vec![]);
        assert!(shown.is_empty(), "{shown:?}");
    }

    // ── Spec 095: a Dropdown's list is kept with the binding ─────────────────

    /// A form with a second COBOL table, so a Dropdown has a real list to read.
    fn form_with_lookup_table() -> (Form, Control) {
        let (mut form, grid) = form_with_cobol_binding_table();
        form.user_ws_source.push_str(
            "01 WS-CATEGORY-TABLE GLOBAL.\n   05 WS-CATEGORY-ROW OCCURS 10 TIMES.\n      10 CATEGORY-ID   PIC 9(04).\n      10 CATEGORY-NAME PIC X(30).\n",
        );
        (form, grid)
    }

    /// The modal offers the form's own tables and their items, and a project's
    /// indexed definitions and their fields — not the fixed stand-ins, which are
    /// only a fallback for a project that has none.
    #[test]
    fn the_dropdown_choices_are_the_projects_own_tables_files_and_fields() {
        let (form, grid) = form_with_lookup_table();
        let editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[]).expect("editor opens");
        let cidx = concat!(env!("CARGO_MANIFEST_DIR"), "/../../examples/PowerDemo3/indexed/actors.cidx").to_owned();
        let choices = DropdownChoices { cobol_tables: editor.cobol_tables.clone(), indexed_files: vec![cidx.clone()] };

        let tables = choices.sources(DropdownOrigin::CobolTable);
        assert!(tables.iter().any(|t| t == "WS-CATEGORY-TABLE") && tables.iter().any(|t| t == "WS-CUSTOMER-TABLE"), "{tables:?}");
        assert!(!tables.iter().any(|t| t == "CUSTOMER_TIERS"), "a stand-in is not offered when the form has tables: {tables:?}");
        assert_eq!(choices.fields(Some(DropdownOrigin::CobolTable), "WS-CATEGORY-TABLE"), ["CATEGORY-ID (9(4))", "CATEGORY-NAME (X(30))"]);

        assert_eq!(choices.sources(DropdownOrigin::IndexedFile), [cidx.clone()]);
        let fields = choices.fields(Some(DropdownOrigin::IndexedFile), &cidx);
        assert!(fields.iter().any(|f| f.starts_with("ACTOR-CAPTION (")), "the definition's own fields: {fields:?}");

        // Nothing real to offer: the stand-ins, as before.
        let bare = DropdownChoices { cobol_tables: Vec::new(), indexed_files: Vec::new() };
        assert!(bare.sources(DropdownOrigin::CobolTable).iter().any(|t| t == "CUSTOMER_TIERS"));
        println!("dropdown choices: tables {tables:?}; actors.cidx fields {}", fields.len());
    }

    /// A list the runtime can read is saved on the binding's field and restored when
    /// the editor reopens; a stand-in source, a SQL list and a Textbox field save none.
    #[test]
    fn a_dropdown_list_the_runtime_can_read_is_kept_with_the_binding_and_restored() {
        let (mut form, grid) = form_with_lookup_table();
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[]).expect("editor opens");
        select_customer_cobol_table(&mut editor);
        // CATEGORY-ID reads the form's own lookup table; REGION-ID a static list;
        // ACTIVE a stand-in; BALANCE a SQL list.
        editor.rows[4].edit_control = BindingEditControl::Dropdown;
        editor.rows[4].dropdown = DropdownConfig {
            origin: Some(DropdownOrigin::CobolTable),
            source_ref: "WS-CATEGORY-TABLE".to_owned(),
            display_field: "CATEGORY-NAME (X(30))".to_owned(),
            value_field: "CATEGORY-ID (9(04))".to_owned(),
            line_limit: 50,
            static_options: String::new(),
        };
        editor.rows[5].edit_control = BindingEditControl::Dropdown;
        editor.rows[5].dropdown = DropdownConfig {
            origin: Some(DropdownOrigin::StaticValues),
            static_options: "N=North\nS=South".to_owned(),
            ..DropdownConfig::empty()
        };
        editor.rows[3].edit_control = BindingEditControl::Dropdown;
        editor.rows[3].dropdown = DropdownConfig::tier_cobol_table();
        editor.rows[2].edit_control = BindingEditControl::Dropdown;
        editor.rows[2].dropdown = DropdownConfig::country_sql();

        let binding = editor.to_binding(&form).expect("binding builds");
        let fields = binding.source.fields().to_vec();
        assert_eq!(
            fields[4].dropdown,
            Some(DataGridDropdown {
                origin: DataGridDropdownOrigin::CobolTable,
                source: "WS-CATEGORY-TABLE".to_owned(),
                value_field: "CATEGORY-ID".to_owned(),
                display_field: "CATEGORY-NAME".to_owned(),
                limit: 50,
                items: String::new(),
            })
        );
        assert_eq!(
            fields[5].dropdown.as_ref().map(DataGridDropdown::static_items),
            Some(vec![("N".to_owned(), "North".to_owned()), ("S".to_owned(), "South".to_owned())])
        );
        assert_eq!(fields[3].dropdown, None, "CUSTOMER_TIERS is not a table of this form: not saved");
        assert_eq!(fields[2].dropdown, None, "the runtime does not read a SQL list: not saved");
        assert_eq!(fields[0].dropdown, None, "a Textbox field has no list");

        form.data_bindings.push(binding);
        let existing = form.binding_for_control("CustomerGrid").cloned().expect("the binding is on the grid");
        let reopened = BindingEditorState::from_existing(&form, &grid, &existing, &[]).expect("editor reopens");
        let category = &reopened.rows[4].dropdown;
        assert_eq!(category.origin, Some(DropdownOrigin::CobolTable));
        assert_eq!(
            (category.source_ref.as_str(), category.value_field.as_str(), category.display_field.as_str(), category.line_limit),
            ("WS-CATEGORY-TABLE", "CATEGORY-ID", "CATEGORY-NAME", 50),
            "the list is restored (it used to come back empty)"
        );
        assert_eq!(reopened.rows[5].dropdown.static_options, "N=North\nS=South");
        println!("dropdown config: COBOL-table and static lists saved and restored; stand-in and SQL lists not saved");
    }

    /// Spec 095 R1: a new binding is read-only, whatever the source.
    #[test]
    fn a_new_binding_is_read_only() {
        let (form, grid) = form_with_cobol_binding_table();
        for kind in [BindingEditorSourceKind::IndexedFile, BindingEditorSourceKind::Sql, BindingEditorSourceKind::CobolTable] {
            let editor = BindingEditorState::new(&form, &grid, kind, &[sample_cidx()])
                .expect("DataGrid is an approved binding target");
            assert_eq!(editor.mode, BindingMode::ReadOnly, "{kind:?}");
            let binding = editor.to_binding(&form).expect("binding builds");
            assert_eq!(binding.mode, BindingMode::ReadOnly, "{kind:?}");
        }
    }

    /// Spec 095 R1: the Writable switch is saved as the binding's `mode`, a
    /// reopened binding keeps the mode it was saved with, and applying it again
    /// does not turn it back to read-only (it used to: the editor had no mode, so
    /// every Apply built a read-only binding).
    #[test]
    fn reopening_a_writable_binding_and_applying_keeps_it_writable() {
        let (mut form, grid) = form_with_cobol_binding_table();
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[]).expect("editor opens");
        select_customer_cobol_table(&mut editor);
        editor.rows[0].key = true;
        editor.mode = BindingMode::Writable;
        let saved = editor.to_binding(&form).expect("binding builds");
        assert_eq!(saved.mode, BindingMode::Writable, "the switch is saved as the mode");
        form.data_bindings.push(saved);

        let existing = form.binding_for_control("CustomerGrid").cloned().expect("the binding is on the grid");
        let reopened = BindingEditorState::from_existing(&form, &grid, &existing, &[]).expect("editor reopens");
        assert_eq!(reopened.mode, BindingMode::Writable, "a saved binding keeps its mode");
        let applied = reopened.to_binding(&form).expect("binding builds again");
        assert_eq!(applied.mode, BindingMode::Writable, "and Apply does not make it read-only");

        // A REST or Agent source cannot be written by the runtime: whatever the
        // state says, it is saved read-only.
        let mut rest = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::RestApi, &[]).expect("editor opens");
        rest.mode = BindingMode::Writable;
        assert_eq!(rest.to_binding(&form).expect("binding builds").mode, BindingMode::ReadOnly);
    }

    /// Spec 095 R1: a hand-written binding that names its key on the source but
    /// flags no field keeps that key when the editor is applied over it — the
    /// runtime reads the source's key list, so losing it would turn a working
    /// writable binding into one that cannot find its rows.
    #[test]
    fn a_hand_written_binding_keeps_its_keys_on_apply() {
        let (form, grid) = form_with_cobol_binding_table();
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[]).expect("editor opens");
        select_customer_cobol_table(&mut editor);
        editor.rows[0].key = true;
        editor.mode = BindingMode::Writable;
        let mut binding = editor.to_binding(&form).expect("binding builds");
        // Hand-written: the source lists the key, no field carries the flag.
        if let BindingSourceDescriptor::CobolTable { fields, key_fields, .. } = &mut binding.source {
            fields.iter_mut().for_each(|field| field.key = false);
            *key_fields = vec!["customer-id".to_owned()];
        }
        let reopened = BindingEditorState::from_existing(&form, &grid, &binding, &[]).expect("editor reopens");
        assert!(reopened.rows[0].key, "the named key is a key row again");
        match reopened.to_binding(&form).expect("binding builds").source {
            BindingSourceDescriptor::CobolTable { key_fields, .. } => {
                assert_eq!(key_fields, vec!["CUSTOMER-ID".to_owned()], "the key survives Apply")
            }
            other => panic!("expected COBOL table source, got {other:?}"),
        }
    }

    #[test]
    fn data_binding_editor_builds_cobol_table_descriptor_from_selected_table() {
        let (form, grid) = form_with_cobol_binding_table();
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[])
                .expect("DataGrid should be an approved binding target");
        select_customer_cobol_table(&mut editor);
        editor.rows[0].key = true;

        let binding = editor
            .to_binding(&form)
            .expect("valid COBOL table editor should build a binding");

        match binding.source {
            BindingSourceDescriptor::CobolTable {
                table_name,
                occurs_item,
                fields,
                key_fields,
                writable,
            } => {
                assert_eq!(table_name, "WS-CUSTOMER-TABLE");
                assert_eq!(occurs_item, "WS-CUSTOMER-ROW");
                assert_eq!(fields.len(), 6);
                assert_eq!(fields[0].name, "CUSTOMER-ID");
                assert_eq!(fields[4].display_name, "Category Id");
                assert_eq!(key_fields, vec!["CUSTOMER-ID".to_owned()]);
                assert!(writable);
            }
            other => panic!("expected COBOL table source, got {other:?}"),
        }
    }

    #[test]
    fn data_binding_editor_lists_only_missing_cobol_table_fields_for_add() {
        let (form, grid) = form_with_cobol_binding_table();
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[])
                .expect("DataGrid should be an approved binding target");
        select_customer_cobol_table(&mut editor);

        assert!(
            editor.missing_cobol_table_fields().is_empty(),
            "all table fields are mapped immediately after selecting the table"
        );

        let removed = editor.rows.remove(2);
        assert_eq!(removed.source_field, "BALANCE");
        editor.removed_rows.push(removed);
        let missing = editor.missing_cobol_table_fields();
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].name, "BALANCE");

        editor.rows.push(missing[0].to_row());
        assert!(
            editor.missing_cobol_table_fields().is_empty(),
            "Add field choices disappear once the missing table field is mapped again"
        );
    }

    #[test]
    fn data_binding_editor_initializes_rest_source_rows_and_preview_state() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("ProductGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());

        let editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::RestApi, &[])
            .expect("DataGrid should be an approved binding target");

        assert_eq!(
            editor.selected_source,
            Some(BindingEditorSourceKind::RestApi)
        );
        assert_eq!(editor.rest_endpoint, "https://api.example.com/v1/products");
        assert_eq!(editor.rest_method, RestMethod::Get);
        assert!(editor.rest_headers.is_empty());
        assert_eq!(editor.rest_auth.mode, RestAuthMode::None);
        assert!(editor.show_jsonpath_help);
        assert_eq!(editor.rows.len(), 4);
        assert_eq!(editor.rows[0].source_field, "$.[*].title");
        assert_eq!(editor.rows[0].picture, "PIC X(60)");
        assert_eq!(editor.rows[0].cobol_mask, "X(60)");
        assert_eq!(editor.rows[2].source_field, "$.[*].category");
        assert_eq!(editor.rows[2].edit_control, BindingEditControl::Dropdown);
        assert_eq!(editor.rows[3].edit_control, BindingEditControl::Checkbox);
        assert!(rest_response_preview_json().contains("\"Wireless Headphones\""));
        assert!(editor.validate().is_ok());
    }

    #[test]
    fn data_binding_editor_rejects_invalid_rest_settings() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("ProductGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        let mut editor =
            BindingEditorState::new(&form, &grid, BindingEditorSourceKind::RestApi, &[])
                .expect("DataGrid should be an approved binding target");

        editor.rest_endpoint = "not-a-url".to_owned();
        assert_eq!(
            editor.validate().unwrap_err(),
            "REST API endpoint must be a valid URL."
        );

        editor.rest_endpoint = "https://api.example.com/v1/products".to_owned();
        editor.rest_headers.push(HttpHeaderRow {
            name: String::new(),
            value: "application/json".to_owned(),
        });
        assert_eq!(
            editor.validate().unwrap_err(),
            "Header names must be filled when a value is provided."
        );

        editor.rest_headers.clear();
        editor.rows[0].source_field = "title".to_owned();
        assert_eq!(
            editor.validate().unwrap_err(),
            "title is not a valid JSONPath expression."
        );

        editor.rows[0].source_field = "$.[*].title".to_owned();
        editor.rest_auth.mode = RestAuthMode::ApiKey;
        assert_eq!(
            editor.validate().unwrap_err(),
            "API key authentication needs key name and key value."
        );
    }

    #[test]
    fn data_binding_editor_builds_rest_descriptor_from_endpoint() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("ProductGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        // 1.91.225: the source is the form's RestClient, not the stand-in `REST-API`.
        form.controls.push(Control::new("REST-PRODUCTS", ControlType::RestClient, 0, 0));
        let editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::RestApi, &[])
            .expect("DataGrid should be an approved binding target");
        assert_eq!(editor.rest_controls, vec!["REST-PRODUCTS".to_owned()]);
        assert_eq!(editor.selected_rest_control, "REST-PRODUCTS");

        let binding = editor
            .to_binding(&form)
            .expect("valid REST editor should build a binding");

        match binding.source {
            BindingSourceDescriptor::RestApi {
                source_control_id,
                endpoint_name,
                response_data_item,
                fields,
                update,
            } => {
                assert_eq!(source_control_id, "REST-PRODUCTS");
                assert_eq!(endpoint_name, "https://api.example.com/v1/products");
                assert_eq!(response_data_item, "REST-RESPONSE");
                assert_eq!(fields.len(), 4);
                assert_eq!(fields[0].name, "$.[*].title");
                assert_eq!(fields[2].display_name, "Category");
                assert!(update.is_none());
            }
            other => panic!("expected REST API source, got {other:?}"),
        }

        // No RestClient on the form: the binding names none, and the guardian says so.
        let (bare_form, bare_grid) = form_with_cobol_binding_table();
        let bare = BindingEditorState::new(&bare_form, &bare_grid, BindingEditorSourceKind::RestApi, &[])
            .expect("the editor opens");
        assert!(bare.rest_controls.is_empty());
        match bare.to_binding(&bare_form).expect("binding builds").source {
            BindingSourceDescriptor::RestApi { source_control_id, .. } => assert_eq!(source_control_id, ""),
            other => panic!("expected REST API source, got {other:?}"),
        }
    }

    #[test]
    fn data_binding_dropdown_origin_reset_uses_latest_indexed_lookup_mock() {
        let mut config = DropdownConfig::country_sql();
        config.reset_for_origin(DropdownOrigin::IndexedFile);

        assert_eq!(config.source_ref, "COUNTRY-CODES (CNTRYIDX)");
        assert_eq!(config.display_field, "COUNTRY_NAME (X(100))");
        assert_eq!(config.value_field, "COUNTRY_ID (9(5))");
        assert_eq!(
            mock_dropdown_sources(DropdownOrigin::IndexedFile),
            &["COUNTRY-CODES (CNTRYIDX)", "REGION-CODES (REGIONST)"]
        );
    }

    #[test]
    fn data_binding_editor_rejects_incomplete_field_mapping() {
        let mut form = Form::new("CustomerForm", "CustomerForm", 800, 600);
        let grid = Control::new("CustomerGrid", ControlType::DataGrid, 10, 10);
        form.controls.push(grid.clone());
        let mut editor = BindingEditorState::new(
            &form,
            &grid,
            BindingEditorSourceKind::IndexedFile,
            &[sample_cidx()],
        )
        .expect("DataGrid should be an approved binding target");

        editor.rows[0].friendly_name.clear();
        assert!(editor.validate().is_err());

        editor.rows[0].friendly_name = "Customer ID".to_owned();
        editor.rows[1].edit_control = BindingEditControl::Dropdown;
        editor.rows[1].dropdown = DropdownConfig {
            origin: Some(DropdownOrigin::IndexedFile),
            source_ref: sample_cidx(),
            display_field: "CUST-NAME (X(40))".to_owned(),
            value_field: String::new(),
            line_limit: 1000,
            static_options: String::new(),
        };
        assert!(editor.validate().is_err());

        editor.rows[1].dropdown.value_field = "CUST-ID (9(8))".to_owned();
        editor.rows[1].dropdown.line_limit = 0;
        assert!(editor.validate().is_err());

        editor.rows[1].dropdown.line_limit = 1000;
        assert!(editor.validate().is_ok(), "{:?}", editor.validate());
    }

    #[test]
    fn user_control_child_controls_collects_nested_descendants() {
        let mut form = Form::new("Main", "Main", 640, 480);

        let mut root = Control::new("AddressBlock-1", ControlType::GroupBox, 10, 10);
        root.properties.insert(
            "UserControl".to_owned(),
            PropValue::String("AddressBlock".to_owned()),
        );

        let mut street = Control::new("AddressBlock-1-Street", ControlType::TextBox, 20, 20);
        street.parent = Some("AddressBlock-1".to_owned());
        street.z_order = 2;

        let mut phone = Control::new("AddressBlock-1-Phone", ControlType::GroupBox, 20, 48);
        phone.parent = Some("AddressBlock-1".to_owned());
        phone.z_order = 1;

        let mut phone_button =
            Control::new("AddressBlock-1-Phone-Button", ControlType::Button, 24, 52);
        phone_button.parent = Some("AddressBlock-1-Phone".to_owned());

        let mut sibling = Control::new("Other", ControlType::Button, 100, 100);
        sibling.parent = None;

        form.controls = vec![root, street, phone, phone_button, sibling];

        let ids: Vec<&str> = user_control_child_controls(&form, "addressblock-1")
            .into_iter()
            .map(|ctrl| ctrl.id.as_str())
            .collect();

        assert_eq!(
            ids,
            vec![
                "AddressBlock-1-Phone",
                "AddressBlock-1-Phone-Button",
                "AddressBlock-1-Street"
            ]
        );
    }
}

#[cfg(test)]
mod caption_editor_tests {
    use super::*;
    use cobolt_forms::model::{Control, ControlType, PropValue};

    /// A wrapping caption is edited across lines; a non-wrapping one is not.
    ///
    /// The inspector's caption box was always single-line, so a Label with
    /// WordWrap on — a caption written deliberately as a paragraph — showed
    /// one strip of it with the rest scrolled out of sight behind the caret.
    /// This pins the decision the editor makes, which is otherwise only
    /// visible by eye.
    #[test]
    fn only_a_wrapping_caption_gets_the_taller_box() {
        let wraps = |c: &Control| {
            c.get_prop("WordWrap")
                .map(|v| v.as_bool())
                .unwrap_or(false)
        };

        let mut label = Control::new("Label-1", ControlType::Label, 0, 0);
        label.set_prop("Caption", PropValue::String("one line".into()));

        // A fresh Label does not wrap, so the box stays single-line.
        assert!(!wraps(&label), "WordWrap is off until asked for");

        label.set_prop("WordWrap", PropValue::Bool(true));
        assert!(wraps(&label), "turning WordWrap on must switch the editor");

        label.set_prop("WordWrap", PropValue::Bool(false));
        assert!(!wraps(&label), "and turning it off must switch back");
    }

    /// Three rows: enough to read a wrapped caption as a paragraph, not so
    /// many that Appearance's remaining rows are pushed off-screen.
    #[test]
    fn the_wrapped_caption_box_is_three_rows() {
        assert_eq!(CAPTION_WRAP_ROWS, 3);
    }
}

#[cfg(test)]
mod folder_row_tests {
    use super::*;

    /// Where the folder picker opens, for each shape of what is already typed.
    /// The interesting case is the middle one: a destination that has since
    /// been moved or deleted should still land the developer next door, not at
    /// whatever the OS considers home.
    #[test]
    fn the_picker_reopens_where_the_developer_last_pointed() {
        let tmp = std::env::temp_dir().join("prc_folder_row_tests");
        let child = tmp.join("dest");
        std::fs::create_dir_all(&child).expect("temp dirs");

        assert_eq!(folder_dialog_start_dir(""), None, "blank: let the OS choose");
        assert_eq!(
            folder_dialog_start_dir("   "),
            None,
            "whitespace is blank too"
        );
        assert_eq!(
            folder_dialog_start_dir(&child.display().to_string()),
            Some(child.clone()),
            "an existing folder reopens itself"
        );
        assert_eq!(
            folder_dialog_start_dir(&child.join("gone").display().to_string()),
            Some(child.clone()),
            "a missing folder falls back to its parent"
        );
        assert_eq!(
            folder_dialog_start_dir("/no/such/place/at/all"),
            None,
            "nothing to anchor to: let the OS choose"
        );
        // Leading and trailing space is the developer's typo, not a path.
        assert_eq!(
            folder_dialog_start_dir(&format!("  {}  ", child.display())),
            Some(child),
            "the path is trimmed before it is tested"
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    /// The row draws, and seeds its edit buffer from the property. A row that
    /// panics or shows an empty field would be obvious in the IDE and invisible
    /// to the two tests above, which only exercise the decisions behind it.
    #[test]
    fn the_row_draws_and_shows_the_current_folder() {
        let ctx = egui::Context::default();
        let mut hints = HintState::default();
        let mut action = InspectorAction::default();
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(420.0, 300.0),
        ));
        let mut out = ctx.run_ui(input, |root| {
            egui::Area::new(egui::Id::new("folder_row_probe"))
                .fixed_pos(egui::Pos2::new(4.0, 4.0))
                .show(root.ctx(), |ui| {
                    ui.set_max_width(360.0);
                    folder_row_hint(
                        ui,
                        &mut hints,
                        "Drop-1",
                        "DestinationFolder",
                        "/tmp/inbox",
                        "Destination:",
                        "folder to copy accepted files into",
                        &mut action,
                    );
                });
        });
        out.textures_delta.clear();

        let buf = hints
            .bufs
            .get("Drop-1-DestinationFolder")
            .expect("the row must register its edit buffer");
        assert_eq!(buf.text, "/tmp/inbox", "the field shows the stored folder");
        assert!(
            action.set_props.is_empty(),
            "merely drawing the row must not write the property back"
        );
    }

    /// The destination is stored absolute, and clearing it stores the empty
    /// string rather than removing the property — the runtime reads
    /// `DestinationFolder` as "blank leaves files where they are", so the key
    /// must survive being cleared.
    #[test]
    fn clearing_the_destination_leaves_an_empty_string() {
        use cobolt_forms::model::{Control, ControlType};
        let mut zone = Control::new("Drop-1", ControlType::FileDropZone, 0, 0);
        zone.set_prop(
            "DestinationFolder",
            PropValue::String("/tmp/inbox".to_owned()),
        );
        assert_eq!(
            zone.get_prop("DestinationFolder").map(|v| v.as_str().to_owned()),
            Some("/tmp/inbox".to_owned())
        );

        // What the ✕ pushes.
        zone.set_prop("DestinationFolder", PropValue::String(String::new()));
        let after = zone.get_prop("DestinationFolder");
        assert!(
            after.is_some(),
            "the property must still exist after clearing"
        );
        assert_eq!(after.map(|v| v.as_str().to_owned()), Some(String::new()));
        // And that is exactly what the dropzone treats as "leave them alone".
        assert_eq!(
            cobolt_forms::dropzone::commit_files(&["/a/b.csv".to_owned()], "").len(),
            1,
            "a blank destination still reports an outcome per file"
        );
    }
}

#[cfg(test)]
mod snackbar_colour_row_tests {
    use super::*;
    use cobolt_forms::model::{Control, ControlType, PropValue};

    // ── Viewer (spec 058 T28) ───────────────────────────────────────────

    /// Every text a Viewer's type-specific rows actually PAINT, for one
    /// control. Four frames, for the reason recorded below `painted`.
    fn viewer_painted(ctrl: &Control) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let tr = crate::i18n::Language::English.tr();
        let mut texts: Vec<String> = Vec::new();
        for _ in 0..4 {
            texts.clear();
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 6000.0),
            ));
            let mut out = ctx.run_ui(input, |root| {
                egui::Area::new(egui::Id::new("viewer_property_probe"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(root.ctx(), |ui| {
                        ui.set_max_width(360.0);
                        let mut action = InspectorAction::default();
                        for phase in [TypeSection::Basic, TypeSection::Rest] {
                            panel.show_type_specific(ui, ctrl, "VWR-1", &[], &mut action, &tr, phase);
                        }
                    });
            });
            for cs in &out.shapes {
                if let egui::epaint::Shape::Text(t) = &cs.shape {
                    texts.push(t.galley.text().to_owned());
                }
            }
            out.textures_delta.clear();
        }
        texts
    }

    /// **R22 reaches the Properties panel too.** Every function is settable
    /// from COBOL *and* from the designer — a property a developer can only
    /// reach from code is half a control.
    #[test]
    fn a_viewers_properties_are_all_editable_from_the_designer() {
        let ctrl = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        let painted = viewer_painted(&ctrl);
        println!("{} row label(s) painted for an unsplit Viewer", painted.len());
        for want in [
            "Source",
            "Format",
            "Layout",
            "FontSize",
            "Zoom (%)",
            "View1ViewMode",
            "CardSize (%)",
            "Show filmstrip",
            "Fullscreen",
            "SplitMode",
            "Find bar open",
            "SearchText",
            "Match case",
            "Highlight matches",
            "RenderAsHtml",
        ] {
            let found = painted.iter().any(|t| t.contains(want));
            println!("  {:<20} {}", want, if found { "editable" } else { "MISSING" });
            assert!(found, "R22: {want:?} must be editable from the Properties panel");
        }
    }

    /// **A Source the developer can only type is a Source they get wrong.**
    ///
    /// The whole property is one long string with no feedback until Run, so it
    /// carries the two affordances every other path property in the IDE has:
    /// **📂** opens the operating system's own chooser, **✕** clears the
    /// selection (operator, 2026-09-20). Both views get them — a split Viewer's
    /// second document is picked the same way as its first.
    #[test]
    fn a_viewers_source_can_be_browsed_for_and_cleared() {
        let unsplit = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        let mut split = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        split.set_prop("SplitMode", PropValue::String("LeftRight".into()));

        for (what, ctrl, wanted) in [
            ("one view", &unsplit, 1usize),
            ("split in two", &split, 2usize),
        ] {
            let painted = viewer_painted(ctrl);
            let browse = painted.iter().filter(|t| t.contains('\u{1F4C2}')).count();
            let clear = painted.iter().filter(|t| t.contains('\u{2715}')).count();
            println!("  {what:<14} browse buttons: {browse}, clear buttons: {clear}");
            assert_eq!(
                browse, wanted,
                "{what}: every document Source must offer a browse button"
            );
            assert_eq!(
                clear, wanted,
                "{what}: every document Source must offer a clear button"
            );
        }
    }

    /// The `View2*` group appears **only** when `SplitMode != None` — until
    /// then there is no second view for it to mean anything about.
    #[test]
    fn the_second_views_properties_appear_only_once_the_control_is_split() {
        let unsplit = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        let mut split = Control::new("VWR-1", ControlType::Viewer, 0, 0);
        split.set_prop("SplitMode", PropValue::String("LeftRight".into()));

        let before = viewer_painted(&unsplit);
        let after = viewer_painted(&split);
        let has = |rows: &[String], needle: &str| rows.iter().any(|t| t.contains(needle));
        for row in ["View2 Source", "View2 Zoom (%)", "View2ViewMode", "Divider (%)"] {
            println!(
                "  {:<18} SplitMode=None: {:<7} SplitMode=LeftRight: {}",
                row,
                has(&before, row),
                has(&after, row)
            );
            assert!(!has(&before, row), "{row:?} must not show before the control is split");
            assert!(has(&after, row), "{row:?} must show once it is");
        }
        // And the first view's rows are there either way.
        assert!(has(&before, "SplitMode") && has(&after, "SplitMode"));
        assert!(has(&before, "Zoom (%)") && has(&after, "Zoom (%)"));
    }

    /// Every text the Snackbar's type-specific rows actually PAINT.
    ///
    /// Four frames, for the reason `border_row_tests` records: egui settles an
    /// Area over several passes and a one-frame probe reports nothing, which
    /// reads exactly like a missing row.
    fn painted(ctrl: &Control) -> Vec<String> {
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let tr = crate::i18n::Language::English.tr();
        let mut texts: Vec<String> = Vec::new();
        for _ in 0..4 {
            texts.clear();
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 4000.0),
            ));
            let mut out = ctx.run_ui(input, |root| {
                egui::Area::new(egui::Id::new("snackbar_colour_probe"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(root.ctx(), |ui| {
                        ui.set_max_width(360.0);
                        let mut action = InspectorAction::default();
                        for phase in [TypeSection::Basic, TypeSection::Rest] {
                            panel.show_type_specific(ui, ctrl, "SNK-1", &[], &mut action, &tr, phase);
                        }
                    });
            });
            for cs in &out.shapes {
                if let egui::epaint::Shape::Text(t) = &cs.shape {
                    texts.push(t.galley.text().to_owned());
                }
            }
            out.textures_delta.clear();
        }
        texts
    }

    /// **A Snackbar's colours can be seen, and can be put back.**
    ///
    /// The section deliberately had NO colour rows, on the reasoning that they
    /// start empty and the Category supplies them. That holds only while
    /// nothing else writes them — and once something did, the developer could
    /// see the wrong colour on the running notification and had no way in the
    /// inspector to clear it: the Category's own palette had become
    /// unreachable. Reported as a Critical snackbar that was not red, its
    /// background sitting at #F0F0F0 (operator, 2026-09-07).
    #[test]
    fn a_snackbars_colours_can_be_seen_and_cleared() {
        // A fresh template: all three colours empty, so each row reads
        // "default" and there is nothing to put back.
        let fresh = Control::new("SNK-1", ControlType::Snackbar, 0, 0);
        let t = painted(&fresh);
        for label in ["BackgroundColor", "ForegroundColor", "CategoryIconColor"] {
            assert!(
                t.iter().any(|s| s == label),
                "the {label:?} row is not painted: {t:?}"
            );
        }
        assert!(
            t.iter().any(|s| s == "default"),
            "an unset colour must read as the category's default: {t:?}"
        );
        assert!(
            !t.iter().any(|s| s == "↺"),
            "a fresh template has nothing to clear: {t:?}"
        );

        // The reported case: an override is SHOWN as its own hex, and the ↺
        // that restores "the Category decides" is offered beside it.
        let mut overridden = fresh.clone();
        overridden.set_prop("BackgroundColor", PropValue::String("#F0F0F0".into()));
        let t = painted(&overridden);
        assert!(
            t.iter().any(|s| s.starts_with("#F0F0F0")),
            "the override is not shown: {t:?}"
        );
        assert!(
            t.iter().any(|s| s == "↺"),
            "an overridden colour cannot be cleared back to the category: {t:?}"
        );
    }
}

#[cfg(test)]
mod border_row_tests {
    use super::*;
    use cobolt_forms::model::{Control, ControlType};

    /// Which of the border rows the inspector actually PAINTS for a freshly
    /// dropped control of this type.
    ///
    /// Several frames on purpose: egui settles an Area's layout over a few
    /// passes, and a one-frame probe reports no shapes at all — which reads
    /// exactly like "the row is missing" and is how this check first lied.
    fn painted_rows(ct: ControlType) -> (bool, bool) {
        let ctrl = Control::new("C-1", ct, 0, 0);
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let tr = crate::i18n::Language::English.tr();
        let (mut style, mut color) = (false, false);
        for _ in 0..4 {
            style = false;
            color = false;
            let mut input = egui::RawInput::default();
            input.screen_rect = Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(400.0, 4000.0),
            ));
            let mut out = ctx.run_ui(input, |root| {
                egui::Area::new(egui::Id::new("border_row_probe"))
                    .fixed_pos(egui::Pos2::ZERO)
                    .show(root.ctx(), |ui| {
                        ui.set_max_width(360.0);
                        let mut action = InspectorAction::default();
                        for phase in [TypeSection::Basic, TypeSection::Rest] {
                            panel.show_type_specific(
                                ui,
                                &ctrl,
                                "C-1",
                                &[],
                                &mut action,
                                &tr,
                                phase,
                            );
                        }
                    });
            });
            for cs in &out.shapes {
                if let egui::epaint::Shape::Text(t) = &cs.shape {
                    match t.galley.text() {
                        "BorderStyle" => style = true,
                        "BorderColor" => color = true,
                        _ => {}
                    }
                }
            }
            out.textures_delta.clear();
        }
        (style, color)
    }

    /// A ComboBox seeds `BorderStyle` "Single" and `draw_control_body` paints
    /// that rim — but the inspector arm never drew the row, so the rim could
    /// not be turned off or changed. The property was there the whole time;
    /// only the way in was missing (operator, 2026-09-07: "where is the border
    /// style property of combobox control? The lack of this property is
    /// breaking the style").
    #[test]
    fn a_combobox_offers_the_border_style_row() {
        let seeded = Control::new("C-1", ControlType::ComboBox, 0, 0);
        assert!(
            seeded.get_prop("BorderStyle").is_some(),
            "the property must be seeded for a row to be possible at all"
        );
        let (style, _color) = painted_rows(ControlType::ComboBox);
        assert!(
            style,
            "the ComboBox inspector must paint a BorderStyle row — without it \
             the seeded \"Single\" rim is unreachable"
        );
    }

    /// The ListBox is the control the ComboBox arm was measured against: the
    /// two sit side by side in the same match and behave the same way, so if
    /// this ever stops holding the comparison the fix rested on is gone.
    #[test]
    fn the_listbox_reference_still_offers_both_rows() {
        let (style, color) = painted_rows(ControlType::ListBox);
        assert!(style, "ListBox must paint a BorderStyle row");
        assert!(color, "ListBox must paint a BorderColor row");
    }
}

/// The label/value split of the property grid is dragged, not typed — and a
/// drag is many frames. The grip's id used to hash the row's `top`: the first
/// frame of a drag re-wraps the labels above, their rows change height, the
/// dragged row moves, the id changes under the pointer and egui drops the
/// drag — so the split moved one frame's worth and stopped (operator,
/// 2026-09-19: "I can't resize"). This drives a real multi-frame drag on the
/// SECOND row's grip while the FIRST row's label re-wraps, and expects the
/// whole distance, not one frame of it.
#[cfg(test)]
mod property_split_tests {
    use super::*;

    const START: f32 = 220.0;

    /// One frame: the split as the rows saw it, and the cursor the frame
    /// asked for (the grip requests `ResizeHorizontal` while hovered — which
    /// is how the test finds it instead of guessing row heights).
    fn frame(ctx: &egui::Context, events: Vec<egui::Event>) -> (f32, egui::CursorIcon) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(480.0, 400.0),
            )),
            events,
            ..Default::default()
        };
        let mut seen = 0.0;
        let mut full = ctx.run_ui(input, |ui| {
            // No margin: the grip's x is then exactly the split.
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| {
                    if ui.data(|d| d.get_temp::<f32>(property_split_id())).is_none() {
                        ui.data_mut(|d| d.insert_temp(property_split_id(), START));
                    }
                    ScrollArea::vertical().show(ui, |ui| {
                        // A label that wraps to more lines as the split
                        // shrinks — so dragging the row BELOW it moves it.
                        property_row(
                            ui,
                            "Timeout in milliseconds, minus one means the category default and zero means never",
                            |ui| {
                                ui.label("-1");
                            },
                        );
                        property_row(ui, "Size", |ui| {
                            ui.label("Medium");
                        });
                        seen = current_property_split(ui);
                    });
                });
        });
        full.textures_delta.clear();
        (seen, full.platform_output.cursor_icon)
    }

    /// **A long label or hint never widens its row, and a label is one line.**
    ///
    /// The label used to wrap to up to three lines and a value-cell hint
    /// extended past the row; both handed their width back to the pane, which
    /// then widened itself (operator, 2026-12-10). Now the label is cut with
    /// "…" and the row is as wide as the pane gave it, and as tall as a
    /// one-word row.
    #[test]
    fn a_long_label_or_hint_stays_inside_its_row() {
        const W: f32 = 480.0;
        let ctx = egui::Context::default();
        for frame_no in 0..3 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(W, 400.0))),
                ..Default::default()
            };
            let mut used = egui::Rect::NOTHING;
            let (mut long_h, mut short_h) = (0.0, 0.0);
            let mut full = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ui, |ui| {
                    if ui.data(|d| d.get_temp::<f32>(property_split_id())).is_none() {
                        ui.data_mut(|d| d.insert_temp(property_split_id(), START));
                    }
                    let top = ui.cursor().top();
                    property_row(
                        ui,
                        "Background colour of the highlighted icon when the pointer rests on it in the rail",
                        |ui| {
                            ui.label("(locks X/Y against the mouse, while the keyboard still moves it) ".repeat(6));
                        },
                    );
                    let mid = ui.cursor().top();
                    property_row(ui, "Size", |ui| {
                        ui.label("Medium");
                    });
                    short_h = ui.cursor().top() - mid;
                    long_h = mid - top;
                    used = ui.min_rect();
                });
            });
            full.textures_delta.clear();
            assert!(
                used.width() <= W + 0.5,
                "frame {frame_no}: the rows took {:.1}px of a {W}px pane",
                used.width()
            );
            assert!(
                (long_h - short_h).abs() < 0.5,
                "frame {frame_no}: the long-label row is {long_h:.1}px tall, a one-word row {short_h:.1}px"
            );
        }
    }

    #[test]
    fn the_grip_follows_a_multi_frame_drag_while_rows_above_rewrap() {
        let ctx = egui::Context::default();
        for _ in 0..2 {
            frame(&ctx, vec![]);
        }
        // Find the SECOND row's grip by its cursor: rows sit flush, so the
        // grips form one run down the split line; its bottom end is the
        // second (last) row — the one that MOVES when the first row's label
        // re-wraps, which is the case the old id lost.
        let mut hits: Vec<f32> = Vec::new();
        let mut y = 2.0;
        while y < 200.0 {
            let (_, cursor) = frame(&ctx, vec![egui::Event::PointerMoved(egui::pos2(START, y))]);
            if cursor == egui::CursorIcon::ResizeHorizontal {
                hits.push(y);
            }
            y += 2.0;
        }
        assert!(
            hits.len() >= 4,
            "the grip must request a resize cursor along x = split: {hits:?}"
        );
        let second_row_y = hits.last().copied().unwrap() - 6.0;
        let grip = egui::pos2(START, second_row_y);
        frame(&ctx, vec![egui::Event::PointerMoved(grip)]);
        frame(
            &ctx,
            vec![egui::Event::PointerButton {
                pos: grip,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            }],
        );
        // Drag left in four steps of 20 px — each step re-wraps the first
        // row's label and moves the row being dragged.
        let mut pos = grip;
        for _ in 0..4 {
            pos.x -= 20.0;
            frame(&ctx, vec![egui::Event::PointerMoved(pos)]);
        }
        let (after, _) = frame(
            &ctx,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        assert!(
            (after - (START - 80.0)).abs() < 6.0,
            "the split must follow the whole drag (expected ≈{}, got {after})",
            START - 80.0
        );
        println!("property split: {START} → {after} over a 4-step, 80 px drag");
    }

    /// The panel must CARRY a drag from one frame to the next, whatever drew
    /// the rows.
    ///
    /// The test above proves the grip itself works, driving `property_row`
    /// directly. That is not enough, and this is the gap it left: the grip
    /// writes the new split into egui's temp store, while `show_selection`
    /// writes `self.property_split` into that SAME slot at the top of every
    /// frame. Unless the panel reads the grip's value back before the next
    /// frame overwrites it, the drag is lost and the split snaps home.
    ///
    /// That read-back used to be copied into `show_control` and `show_form`.
    /// A mixed-type multi-selection draws through neither — it goes to
    /// `show_shared_properties` — so it got no copy and could not be dragged
    /// at all, while a single control and a uniform selection both could
    /// (operator, 2026-09-20). The fix gave the read-back one owner. This
    /// test drives the real panel, through the real mixed path, so a fifth
    /// way of drawing rows cannot quietly lose it again.
    #[test]
    fn a_mixed_multi_selection_keeps_a_dragged_split() {
        use crate::i18n::Language;
        use cobolt_forms::{Control, ControlType, Form};

        let tr = Language::English.tr();
        let mut form = Form::new("F1", "Test", 800, 600);
        form.controls
            .push(Control::new("BTN-1", ControlType::Button, 10, 10));
        form.controls
            .push(Control::new("LBL-1", ControlType::Label, 10, 60));
        let primary = form.controls[0].clone();
        // Not uniform: a Button and a Label. This is the path that broke.
        let selection = MultiSelection {
            count: 2,
            uniform: false,
            common_keys: vec![
                "Width".to_owned(),
                "Height".to_owned(),
                "Caption".to_owned(),
            ],
            ids: Vec::new(),
        };

        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let mut run = |ctx: &egui::Context,
                       panel: &mut PropertiesPanel,
                       events: Vec<egui::Event>|
         -> egui::CursorIcon {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(420.0, 600.0),
                )),
                events,
                ..Default::default()
            };
            let mut full = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        panel.show_multi(ui, &form, Some(&primary), &[], &tr, selection.clone());
                    });
            });
            full.textures_delta.clear();
            full.platform_output.cursor_icon
        };

        // Settle, so `property_split` holds whatever the panel chose.
        run(&ctx, &mut panel, vec![]);
        run(&ctx, &mut panel, vec![]);
        let settled = panel.property_split;

        // Find a grip the same way the sibling test does: it is the only
        // thing along x = split asking for a horizontal-resize cursor.
        let mut grip_y = None;
        let mut y = 4.0;
        while y < 560.0 {
            let cursor = run(
                &ctx,
                &mut panel,
                vec![egui::Event::PointerMoved(egui::pos2(settled, y))],
            );
            if cursor == egui::CursorIcon::ResizeHorizontal {
                grip_y = Some(y);
                break;
            }
            y += 2.0;
        }
        let grip = egui::pos2(settled, grip_y.expect("a mixed selection must draw draggable rows"));

        run(&ctx, &mut panel, vec![egui::Event::PointerMoved(grip)]);
        run(
            &ctx,
            &mut panel,
            vec![egui::Event::PointerButton {
                pos: grip,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::default(),
            }],
        );
        let mut pos = grip;
        for _ in 0..3 {
            pos.x -= 20.0;
            run(&ctx, &mut panel, vec![egui::Event::PointerMoved(pos)]);
        }
        run(
            &ctx,
            &mut panel,
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::default(),
            }],
        );
        // One more frame with no events: this is the one that used to undo
        // the whole drag, by writing the stale field back over the slot.
        run(&ctx, &mut panel, vec![]);

        let expected = settled - 60.0;
        println!(
            "mixed selection: settled {settled}, dragged 60 px left, panel kept {}",
            panel.property_split
        );
        assert!(
            (panel.property_split - expected).abs() < 8.0,
            "a mixed multi-selection must keep the dragged split \
             (expected ≈{expected}, got {})",
            panel.property_split
        );
    }
}

/// Drawing the pane in each language, for the tests that hold every word of it to the table.
#[cfg(test)]
mod pane_words {
    use super::*;
    use std::collections::BTreeSet;

    /// Every text the pane paints in `lang` once `open` has been applied to a new panel (to open
    /// a window, say): windows included, scrolled to their ends.
    pub(super) fn texts(
        lang: crate::i18n::Language,
        form: &Form,
        ctrl: Option<&Control>,
        tab: InspectorTab,
        open: &dyn Fn(&mut PropertiesPanel),
    ) -> Vec<String> {
        crate::ui_text::probe::texts(
            lang,
            &|| {
                let mut panel = PropertiesPanel::new();
                panel.active_tab = tab;
                open(&mut panel);
                panel
            },
            &|panel, ui, tr| {
                let _ = panel.show(ui, form, ctrl, &[], tr);
            },
        )
    }

    /// The words the pane paints in English that no other language changes.
    pub(super) fn left_in_english(
        form: &Form,
        ctrl: Option<&Control>,
        tab: InspectorTab,
        open: &dyn Fn(&mut PropertiesPanel),
    ) -> BTreeSet<String> {
        crate::ui_text::probe::left_in_english(
            &|| {
                let mut panel = PropertiesPanel::new();
                panel.active_tab = tab;
                open(&mut panel);
                panel
            },
            &|panel, ui, tr| {
                let _ = panel.show(ui, form, ctrl, &[], tr);
            },
        )
    }
}

#[cfg(test)]
mod label_help_tests {
    use super::*;

    /// Rows are drawn in A–Z order of their labels within each section
    /// (operator, 2026-09-30). The form's Geometry section is drawn in code
    /// order X, Y, Width, Height, Start Position; on screen, after the first
    /// frame measured it, it reads Height, Start Position, Width, X, Y.
    #[test]
    fn rows_read_a_to_z_within_a_section() {
        let tr = &crate::i18n::Language::English.tr();
        let form = Form::new("F", "F", 640, 480);
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        let mut shapes = Vec::new();
        for _ in 0..3 {
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 20000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, &form, None, &[], tr);
                    });
                },
            );
            full.textures_delta.clear();
            shapes = full.shapes;
        }
        fn texts(shape: &egui::Shape, out: &mut Vec<(String, f32)>) {
            match shape {
                egui::Shape::Text(t) => out.push((t.galley.text().to_owned(), t.pos.y)),
                egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                _ => {}
            }
        }
        let mut all = Vec::new();
        for cs in &shapes {
            texts(&cs.shape, &mut all);
        }
        let y = |needle: &str| {
            all.iter()
                .filter(|(t, _)| t.trim_end_matches(':') == needle)
                .map(|(_, y)| *y)
                .fold(f32::INFINITY, f32::min)
        };
        let order = ["Height", "Start Position", "Width", "X", "Y"];
        let ys: Vec<f32> = order.iter().map(|l| y(l)).collect();
        assert!(ys.iter().all(|v| v.is_finite()), "every row drawn: {order:?} → {ys:?}");
        assert!(ys.windows(2).all(|w| w[0] < w[1]), "A–Z: {order:?} → {ys:?}");
        println!("Geometry reads A–Z: {:?}", order.iter().zip(&ys).collect::<Vec<_>>());
    }

    /// Render the pane for `ctrl` (or the form) on `tab` with `filter` typed in
    /// its search box, and return every text it painted.
    fn painted_texts(form: &Form, ctrl: Option<&Control>, tab: InspectorTab, filter: &str) -> Vec<String> {
        let tr = &crate::i18n::Language::English.tr();
        let ctx = egui::Context::default();
        let mut panel = PropertiesPanel::new();
        panel.active_tab = tab;
        panel.property_filter = filter.to_owned();
        panel.event_filter = filter.to_owned();
        let mut out = Vec::new();
        // Two frames: the A–Z placement settles on the second.
        for _ in 0..2 {
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 20000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, ctrl, &[], tr);
                    });
                },
            );
            full.textures_delta.clear();
            fn texts(shape: &egui::Shape, out: &mut Vec<String>) {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_owned()),
                    egui::Shape::Vec(v) => v.iter().for_each(|s| texts(s, out)),
                    _ => {}
                }
            }
            out.clear();
            for cs in &full.shapes {
                texts(&cs.shape, &mut out);
            }
        }
        out
    }

    /// Typing in a search box never makes the pane wider: the box and its ✕
    /// fit the width the pane HAS. The ✕ was given 26 points and took more, so
    /// the row overflowed, the pane grew to hold it — and the next frame laid the
    /// box out across the grown width again, so the pane crept (operator,
    /// 2026-10-04: "the property search is resizing the property pane").
    #[test]
    fn a_search_box_with_text_fits_the_pane() {
        let tr = &crate::i18n::Language::English.tr();
        let form = Form::new("F", "F", 640, 480);
        let mut ctrl = Control::new("Pnl".to_owned(), cobolt_forms::ControlType::Panel, 0, 0);
        ctrl.rect = cobolt_forms::model::Rect::new(0, 0, 100, 100);
        for tab in [InspectorTab::Visuals, InspectorTab::Events] {
            for filter in ["", "transp"] {
                let ctx = egui::Context::default();
                let mut panel = PropertiesPanel::new();
                panel.active_tab = tab;
                panel.property_filter = filter.to_owned();
                panel.event_filter = filter.to_owned();
                let mut over = 0.0f32;
                for _ in 0..3 {
                    let mut full = ctx.run_ui(
                        egui::RawInput {
                            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 4000.0))),
                            ..Default::default()
                        },
                        |ui| {
                            egui::CentralPanel::default().show_inside(ui, |ui| {
                                let room = ui.max_rect().right();
                                let _ = panel.show(ui, &form, Some(&ctrl), &[], tr);
                                over = over.max(ui.min_rect().right() - room);
                            });
                        },
                    );
                    full.textures_delta.clear();
                }
                assert!(over <= 0.5, "{tab:?} with {filter:?}: the content is {over} points wider than the pane");
            }
        }
    }

    /// The box keeps the keyboard when the ✕ appears beside it: the first
    /// letter typed brings the ✕, and the second must still reach the box.
    #[test]
    fn a_search_box_keeps_its_focus_when_the_clear_button_appears() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let screen = Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400.0, 200.0)));
        let at = egui::pos2(100.0, 18.0);
        let frames: Vec<Vec<egui::Event>> = vec![
            vec![],
            vec![egui::Event::PointerMoved(at), egui::Event::PointerButton {
                pos: at, button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() }],
            vec![egui::Event::PointerButton {
                pos: at, button: egui::PointerButton::Primary, pressed: false, modifiers: Default::default() }],
            vec![egui::Event::Text("t".into())],
            vec![],
            vec![egui::Event::Text("r".into())],
            vec![],
        ];
        for events in frames {
            let mut full = ctx.run_ui(egui::RawInput { screen_rect: screen, events, ..Default::default() }, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| search_box(ui, &mut text, "Search", "Clear"));
            });
            full.textures_delta.clear();
        }
        assert_eq!(text, "tr", "both letters reached the box");
    }

    /// A search that matches nothing leaves nothing but the tabs, the box, its
    /// ✕ and the "no match" line — on the Properties and the Events tab, for
    /// the form and every control type. Anything else painted is content the
    /// search does not reach (operator, 2026-10-04).
    #[test]
    fn a_search_that_matches_nothing_shows_nothing_else() {
        let tr = &crate::i18n::Language::English.tr();
        let allowed: Vec<String> = [
            tr.tab_props, tr.tab_events, tr.tab_procs, tr.tab_anim,
            "zzqqxx", "✕", tr.prop_search_none, tr.event_search_none,
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let form = Form::new("F", "F", 640, 480);
        let mut leaks = Vec::new();
        let mut cases = vec![("Form".to_owned(), None)];
        for t in cobolt_forms::ControlType::ALL {
            cases.push((format!("{t:?}"), Some(Control::new("X".to_owned(), t.clone(), 0, 0))));
        }
        for (name, ctrl) in &cases {
            let mut f = form.clone();
            if let Some(c) = ctrl {
                f.controls.push(c.clone());
            }
            // The selection's own identity — its id and type tag — sits above
            // the rows and is not something a search narrows.
            let identity = ctrl.as_ref().map(|c| (c.id.clone(), format!("[{:?}]", c.control_type)));
            for tab in [InspectorTab::Visuals, InspectorTab::Events] {
                for text in painted_texts(&f, ctrl.as_ref(), tab, "zzqqxx") {
                    let is_identity = identity.as_ref().is_some_and(|(id, ty)| &text == id || &text == ty);
                    if !text.trim().is_empty() && !is_identity && !allowed.iter().any(|a| a == &text) {
                        leaks.push(format!("{name} {tab:?}: {text:?}"));
                    }
                }
            }
        }
        println!("search leaks: {}", leaks.len());
        for l in &leaks {
            println!("  {l}");
        }
        assert!(leaks.is_empty(), "{} texts survive a search that matches nothing", leaks.len());
    }

    /// What a search shows: a purpose finds the rows that serve it, a section's
    /// name brings the whole section, and an empty box shows everything.
    #[test]
    fn a_search_finds_rows_by_purpose_section_and_name() {
        let form = Form::new("F", "F", 640, 480);
        let shown = |filter: &str| painted_texts(&form, None, InspectorTab::Visuals, filter);
        let has = |texts: &[String], label: &str| texts.iter().any(|t| t.trim_end_matches(':') == label);
        let size = shown("size");
        assert!(has(&size, "Width") && has(&size, "Height"), "size finds Width and Height: {size:?}");
        assert!(!has(&size, "Title"), "but not the title: {size:?}");
        let geometry = shown("geometry");
        assert!(has(&geometry, "X") && has(&geometry, "Start Position"), "the section's name brings it whole: {geometry:?}");
        let all = shown("");
        assert!(all.len() > geometry.len() && all.len() > size.len(), "an empty search shows everything");
        println!("form: size → {} texts, geometry → {}, everything → {}", size.len(), geometry.len(), all.len());

        // Events: by name, and — for the form's grouped events — by the
        // group's name, though a group is collapsed when nothing is searched.
        let mut f = form.clone();
        let btn = Control::new("BTN".to_owned(), cobolt_forms::ControlType::Button, 0, 0);
        f.controls.push(btn.clone());
        let clicks = painted_texts(&f, Some(&btn), InspectorTab::Events, "click");
        assert!(has(&clicks, "onClick"), "click finds onClick: {clicks:?}");
        assert!(!has(&clicks, "onGotFocus"), "and not focus events: {clicks:?}");
        let lifecycle = painted_texts(&form, None, InspectorTab::Events, "lifecycle");
        assert!(has(&lifecycle, "onLoad") && has(&lifecycle, "onClose"), "a group's name finds its events: {lifecycle:?}");
        assert!(!has(&lifecycle, "onMouseDown"), "and only them: {lifecycle:?}");
        let mouse = painted_texts(&form, None, InspectorTab::Events, "mouse");
        assert!(has(&mouse, "onMouseDown"), "a word finds the events named with it: {mouse:?}");
    }

    /// The rows and section headers the Props tab draws for `ctrl` (or for the form), in order.
    fn pane_order(form: &Form, ctrl: Option<&Control>) -> Vec<RowLogEntry> {
        let lang = crate::i18n::Language::English;
        let tr = &lang.tr();
        let ctx = egui::Context::default();
        crate::i18n::set_language(&ctx, lang);
        let mut panel = PropertiesPanel::new();
        let _ = take_row_log();
        let mut full = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 20000.0))),
                ..Default::default()
            },
            |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    let _ = panel.show(ui, form, ctrl, &[], tr);
                });
            },
        );
        full.textures_delta.clear();
        take_row_log()
    }

    /// Properties that go together, as the operator reads them (2026-10-15: "properties
    /// that go together — gradient start colour / end colour, for example — are placed one
    /// after the other"). In any pane, the members of a family that are present sit one
    /// after the other: no other row, and no section header, between two of them.
    ///
    /// A family lists exact property names. It is a statement about the ORDER ONLY — which
    /// rows a control has is its own business, so a member a control lacks is simply absent.
    const FAMILIES: &[(&str, &[&str])] = &[
        ("background", &["BackgroundColor", "BackgroundGradientEnabled", "BackgroundGradientStartColor", "BackgroundGradientEndColor", "BackgroundGradientDirection"]),
        ("border", &["BorderColor", "BorderStyle", "BorderWidth", "BorderGradientEnabled", "BorderGradientStartColor", "BorderGradientEndColor", "BorderGradientDirection", "BorderBlur", "BorderTransparency", "BorderGlowTopLeft", "BorderGlowTopRight", "BorderGlowBottomRight", "BorderGlowBottomLeft"]),
        ("font", &["FontName", "FontSize", "Bold"]),
        ("button icon", &["IconPath", "IconAlignment", "IconPadding", "IconSize"]),
        ("rail icons", &["IconEffect", "IconSize", "IconSizeCollapsed"]),
        ("rail collapse", &["Collapsed", "CollapsedWidth"]),
        ("rail breadcrumb", &["BreadcrumbHeight", "BreadcrumbBackgroundColor", "BreadcrumbTextAlign", "BreadcrumbFontSize", "BreadcrumbIconSize"]),
        ("rail highlight", &["HighlightBgColor", "HighlightFgColor", "SelectedBgColor", "SelectedFgColor"]),
        ("tree icons", &["ShowIcons", "ParentIcon", "ParentIconOpen", "LeafIcon", "IconSize", "IconColor"]),
        ("tree lines", &["ShowLines", "ShowRootLines", "LineColor"]),
        ("tree hot tracking", &["HotTracking", "HotTrackColor"]),
        ("tree selection", &["SelectionColor", "HighContrastText"]),
        ("tree metrics", &["RowHeight", "NodeSpacing", "IndentWidth"]),
        ("tree edit", &["AllowEdit", "AllowDrag"]),
        ("image", &["ImagePath", "ImageAlignment", "SizeMode"]),
        ("check marks", &["CheckBoxes", "CheckAlignment", "CheckColor", "CheckSpacing", "CheckSize", "CheckBoxSize", "CheckBoxColor", "CheckBoxBorderStyle", "CheckBoxBorderColor", "CheckBoxBorderWidth"]),
        ("group caption", &["HideCaption", "CaptionEnabled", "CaptionAlignment", "CaptionSize", "CaptionShape", "CaptionBackgroundStyle", "CaptionPadding", "CaptionPaddingHorizontal", "CaptionPaddingVertical"]),
        ("scroll", &["HScroll", "VScroll"]),
        ("expand", &["Expandable", "Expanded"]),
        ("tabs", &["Tabs", "TabPosition", "TabPadding", "ActiveTabColor", "ActiveTabForegroundColor", "InactiveTabColor", "InactiveTabForegroundColor"]),
        ("list item colours", &["ActiveItemColor", "ActiveItemTextColor", "HoverItemColor", "SelectedItemsColor"]),
        ("list contents", &["Items", "ItemsFile"]),
        ("text box layout", &["TextAlignment", "VerticalAlignment", "InnerPadding"]),
        ("text box lines", &["Multiline", "WordWrap", "ScrollBars"]),
        ("range", &["Minimum", "Maximum", "Value", "Step", "LargeChange"]),
        ("date range", &["Format", "CustomFormat", "MinimumDate", "MaximumDate"]),
        ("slider ticks", &["TickFrequency", "TickStyle"]),
        ("show value", &["ShowValue", "ShowRange"]),
        ("slider colours", &["FillColor", "TrackColor", "ThumbColor"]),
        ("knob colours", &["Accent", "FaceColor", "RimColor", "TrackColor"]),
        ("splitter grip", &["GripStyle", "GripSize", "GripColor"]),
        ("splitter line", &["LineColor", "LineSize"]),
        ("line direction", &["LineDirection", "LineAngle"]),
        ("line style", &["LineColor", "LineThickness", "DashStyle", "RoundedEnds"]),
        ("radar scale", &["GridLevels", "MinValue", "MaxValue", "ShowAxisValues"]),
        ("shape fill", &["FillStyle", "FillColor"]),
        ("shape line", &["LineStyle", "LineThickness", "LineColor"]),
        ("chart title", &["Title", "TitleFontSize", "TitleColor"]),
        ("chart axes", &["ShowGridLines", "ShowXAxis", "XAxisLabel", "ShowYAxis", "YAxisLabel"]),
        ("chart animation", &["AnimateOnLoad", "AnimateValues", "AnimationDuration"]),
        ("chart monochrome", &["Monochrome", "MonochromeColor", "MonochromeGradient"]),
        ("chart points", &["Smooth", "ShowPoints", "PointRadius", "FillAlpha"]),
        ("chart data", &["DataSource", "DataCount", "LabelField", "ValueFields", "SeriesLabels", "SeriesColors"]),
        ("gauge levels", &["NormalColor", "WarningThreshold", "WarningColor", "CriticalThreshold", "CriticalColor"]),
        ("gauge needle", &["ShowNeedle", "NeedleColor"]),
        ("maps colours", &["MarkerColor", "MarkerBorderColor", "RouteColor", "RouteCasingColor", "RegionFillColor", "RegionBorderColor", "TileBackgroundColor", "TileLoadingColor"]),
        ("snackbar stack", &["StackAnchor", "Margin", "StackSpacing", "StackOrder"]),
        ("agent generation", &["Temperature", "MaximumTokens", "MaximumContinuations"]),
        ("agent tools", &["ToolProtocol", "MaximumToolRounds"]),
        ("agent output", &["StreamReply", "Verbose"]),
        ("agent model", &["AgentAPI", "AgentURL", "AgentModel", "AgentEndpoint", "AgentAPIKey"]),
        ("rest request", &["BaseURL", "DefaultMethod", "DefaultHeaders"]),
        ("rest auth", &["AuthType", "AuthToken"]),
        ("rest transport", &["TimeoutSeconds", "FollowRedirects", "VerifyTLS"]),
        ("polly output", &["VoiceId", "Engine", "OutputFormat", "OutputFile"]),
        ("viewer view", &["View1Zoom", "View1ViewMode", "View1CardSize", "View1ShowFilmstrip"]),
        ("viewer bubbles", &["UserBubbleColor", "UserBubbleTextColor", "UserBubbleBold", "AgentBubbleColor", "AgentBubbleTextColor"]),
        ("grid cell", &["GridColumn", "ColumnSpan", "GridRow", "RowSpan", "JustifySelf", "AlignSelf"]),
        ("flex item", &["FlexGrow", "FlexShrink", "FlexBasis", "AlignSelf", "Order"]),
        ("size limits", &["MinWidth", "MaxWidth", "MinHeight", "MaxHeight"]),
        ("font scaling", &["ScaleFont", "MinFontSize", "MaxFontSize"]),
        ("padding", &["Padding", "PaddingLeft", "PaddingTop", "PaddingRight", "PaddingBottom"]),
        ("flex container", &["FlexDirection", "FlexWrap", "JustifyContent", "AlignItems", "AlignContent"]),
        ("grid container", &["GridColumns", "GridRows", "GridMerges", "JustifyItems", "AlignItems"]),
        ("gaps", &["Gap", "RowGap", "ColumnGap"]),
        ("3D tilt", &["RotateX", "RotateY", "PerspectiveDistance", "PerspectiveStrength"]),
        ("3D pins", &["PinTopLeftX", "PinTopLeftY", "PinTopRightX", "PinTopRightY", "PinBottomRightX", "PinBottomRightY", "PinBottomLeftX", "PinBottomLeftY"]),
    ];

    /// Splits left on purpose, each with its reason: `(control type, family)`.
    const KEPT_APART: &[(&str, &str, &str)] = &[
        // The bar's own frame (1.61.69) draws `BackgroundColor` again with the bar's own
        // defaults — transparent, radius 10 — which the standard row does not show; with a
        // gradient on, the standard row is hidden and this one stays.
        ("ToolBar", "background", "its own frame repeats BackgroundColor with the bar's own defaults"),
    ];

    /// Pairs that read as one: the second row comes straight after the first.
    const NEXT_TO: &[(&str, &str)] = &[
        ("GridColumn", "ColumnSpan"),
        ("GridRow", "RowSpan"),
        ("MinWidth", "MaxWidth"),
        ("MinHeight", "MaxHeight"),
    ];

    /// A responsive form with the control inside a Panel laid out in `mode`, and the control
    /// itself laid out the same way (so a container shows its own layout rows too): the rows
    /// of the Layout section, which a free-form form does not show.
    fn layout_scenario(t: &cobolt_forms::ControlType, mode: &str) -> (Form, Control) {
        let mut form = Form::new("F", "F", 640, 480);
        form.responsive = true;
        let mut panel = Control::new("P".to_owned(), cobolt_forms::ControlType::Panel, 0, 0);
        panel.set_prop("LayoutMode", mode);
        let mut c = Control::new("X".to_owned(), t.clone(), 0, 0);
        c.parent = Some("P".to_owned());
        c.set_prop("LayoutMode", mode);
        form.controls.push(panel);
        form.controls.push(c.clone());
        (form, c)
    }

    /// The three states the census reads: as a control is born, with every boolean property
    /// on, and with every one off — the rows that appear only for a setting are then seen.
    fn pane_states(t: &cobolt_forms::ControlType) -> Vec<(&'static str, Control)> {
        let born = Control::new("X".to_owned(), t.clone(), 0, 0);
        let flipped = |on: bool| {
            let mut c = born.clone();
            let keys: Vec<String> = c
                .properties
                .iter()
                .filter(|(_, v)| matches!(v, PropValue::Bool(_)))
                .map(|(k, _)| k.clone())
                .collect();
            for k in keys {
                c.set_prop(&k, PropValue::Bool(on));
            }
            c
        };
        vec![("born", born.clone()), ("all on", flipped(true)), ("all off", flipped(false))]
    }

    /// **Properties that go together are drawn one after the other**, for every control type
    /// (operator, 2026-10-15) — and a gradient's start colour is followed by its end colour.
    #[test]
    fn properties_that_go_together_are_drawn_one_after_the_other() {
        let form = Form::new("F", "F", 640, 480);
        let mut broken: Vec<String> = Vec::new();
        let mut checked = 0usize;
        let mut panes = 0usize;
        for t in cobolt_forms::ControlType::ALL {
            let mut scenarios: Vec<(String, Form, Control)> = Vec::new();
            for (state, c) in pane_states(t) {
                let mut f = form.clone();
                f.controls.push(c.clone());
                scenarios.push((state.to_owned(), f, c));
            }
            for mode in ["Absolute", "Flex", "Flow", "Grid"] {
                let (f, c) = layout_scenario(t, mode);
                scenarios.push((format!("responsive, {mode}"), f, c));
            }
            for (state, f, c) in scenarios {
                let state = state.as_str();
                let rows = pane_order(&f, Some(&c));
                panes += 1;
                let keys: Vec<Option<&str>> = rows
                    .iter()
                    .map(|e| match e {
                        RowLogEntry::Row { key, .. } => key.as_deref(),
                        RowLogEntry::Section(_) => None,
                    })
                    .collect();
                // A property drawn twice (ToolBar and Viewer repeat a few of the standard rows
                // in their own sections) is not a split of a family: it is a duplicate, and is
                // left out of the check rather than counted against either place.
                let drawn_twice: std::collections::HashSet<&str> = {
                    let mut seen = std::collections::HashSet::new();
                    keys.iter().flatten().copied().filter(|k| !seen.insert(*k)).collect()
                };
                for (family, members) in FAMILIES {
                    if KEPT_APART.iter().any(|(ty, fam, _)| *ty == t.as_str() && fam == family) {
                        continue;
                    }
                    let at: Vec<usize> = keys
                        .iter()
                        .enumerate()
                        .filter(|(_, k)| k.is_some_and(|k| members.contains(&k) && !drawn_twice.contains(k)))
                        .map(|(i, _)| i)
                        .collect();
                    if at.len() < 2 {
                        continue;
                    }
                    checked += 1;
                    // The rows between the first and last member that are neither members nor
                    // a duplicate of one.
                    let foreign: Vec<usize> = (at[0]..=at[at.len() - 1])
                        .filter(|i| !at.contains(i) && !keys[*i].is_some_and(|k| drawn_twice.contains(k) && members.contains(&k)))
                        .collect();
                    if !foreign.is_empty() {
                        let between: Vec<String> = foreign
                            .iter()
                            .copied()
                            .map(|i| match &rows[i] {
                                RowLogEntry::Section(s) => format!("[{s}]"),
                                RowLogEntry::Row { label, key } => key.clone().unwrap_or_else(|| label.clone()),
                            })
                            .collect();
                        broken.push(format!("{t:?} ({state}): {family}: {} | between: {}", at.iter().map(|i| keys[*i].unwrap_or("")).collect::<Vec<_>>().join(", "), between.join(", ")));
                    }
                }
                // A gradient's start colour is followed by its end colour.
                for (i, k) in keys.iter().enumerate() {
                    if let Some(k) = k.filter(|k| k.contains("GradientStart")) {
                        let end = k.replace("Start", "End");
                        if keys.get(i + 1).copied().flatten() != Some(end.as_str()) {
                            broken.push(format!("{t:?} ({state}): {k} is not followed by {end}"));
                        }
                    }
                    for (first, second) in NEXT_TO {
                        if *k == Some(first) && keys.get(i + 1).copied().flatten() != Some(second) {
                            broken.push(format!("{t:?} ({state}): {first} is not followed by {second}"));
                        }
                    }
                }
            }
        }
        broken.sort();
        broken.dedup();
        for b in &broken {
            println!("split: {b}");
        }
        println!("{} family checks over {panes} panes ({} control types × 3 states + 4 layout modes), {} split", checked, cobolt_forms::ControlType::ALL.len(), broken.len());
        assert!(broken.is_empty(), "{} groups of properties that go together are split:\n{}", broken.len(), broken.join("\n"));
    }

    /// Spec 117 T49: a Viewer's *Insight* row names the insight its `Source` shows, and its *Start page* row the page,
    /// read from the project; a source that is no insight shows (none) and no page row.
    #[test]
    fn a_viewers_insight_and_start_page_rows_name_what_its_source_shows() {
        let project = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/PowerInsights");
        let texts = |lang: crate::i18n::Language, source: &str| {
            let mut c = Control::new("VWR-1".to_owned(), cobolt_forms::ControlType::Viewer, 0, 0);
            c.properties.insert("Source".to_owned(), PropValue::String(source.to_owned()));
            let mut form = Form::new("F", "F", 640, 480);
            form.controls.push(c.clone());
            TEST_PROJECT.with(|t| *t.borrow_mut() = Some(project.clone()));
            let out = crate::ui_text::probe::texts(lang, &PropertiesPanel::new, &|panel, ui, tr| {
                let _ = panel.show(ui, &form, Some(&c), &[], tr);
            });
            TEST_PROJECT.with(|t| *t.borrow_mut() = None);
            out
        };
        use crate::i18n::Language::{English, Japanese};
        let t = texts(English, "insight:sales-performance-2026#regions");
        for want in ["Insight", "Sales performance 2026", "Start page", "Regions & channels"] {
            assert!(t.iter().any(|x| x == want), "{want}: {t:?}");
        }
        let t = texts(English, "insight:sales-performance-2026");
        assert!(t.iter().any(|x| x == "First page"), "no #page is the first page: {t:?}");
        let t = texts(English, "insight:sales-performance-2026#gone");
        assert!(t.iter().any(|x| x == "gone ⚠"), "a page the insight has not: {t:?}");
        let t = texts(English, "insight:no-such-insight");
        assert!(t.iter().any(|x| x == "no-such-insight ⚠"), "an insight the project has not: {t:?}");
        let t = texts(English, "docs/manual.pdf");
        assert!(t.iter().any(|x| x == "(none)") && !t.iter().any(|x| x == "Start page"), "{t:?}");
        let t = texts(Japanese, "insight:sales-performance-2026");
        assert!(t.iter().any(|x| x == "開始ページ") && t.iter().any(|x| x == "最初のページ"), "{t:?}");
    }

    /// Every label the Props tab shows — for the form and for each control
    /// type — explains itself on hover (operator, 2026-09-30: "review labels
    /// to fix those without a tooltip").
    #[test]
    fn every_label_on_the_props_tab_has_a_tooltip() {
        for &lang in crate::i18n::Language::ALL.iter() {
        let tr = &lang.tr();
        let run = |form: &Form, ctrl: Option<&Control>| {
            let ctx = egui::Context::default();
            crate::i18n::set_language(&ctx, lang);
            let mut panel = PropertiesPanel::new();
            let mut full = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 20000.0))),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show_inside(ui, |ui| {
                        let _ = panel.show(ui, form, ctrl, &[], tr);
                    });
                },
            );
            full.textures_delta.clear();
        };
        let _ = take_help_misses();
        let form = Form::new("F", "F", 640, 480);
        run(&form, None);
        for t in cobolt_forms::ControlType::ALL {
            let c = Control::new("X".to_owned(), t.clone(), 0, 0);
            let mut f = form.clone();
            f.controls.push(c.clone());
            run(&f, Some(&c));
        }
        let misses = take_help_misses();
        for (ty, label) in &misses {
            println!("no tooltip [{lang:?}]: {ty} / {label:?}");
        }
        println!("{lang:?}: {} label(s) without a tooltip", misses.len());
        // A row relabelled for a language still explains itself: the explanation is looked up by
        // the property, not by the wording drawn (the SQL connection row lost it outside English).
        assert!(misses.is_empty(), "{lang:?}: {} labels have no tooltip: {misses:?}", misses.len());
        }
    }

    /// Every text the Properties pane paints that is a **word of the IDE** — a descriptive label,
    /// a section or group title, a hint, a note — comes out differently in at least one language:
    /// none is left in English everywhere. (Property and event names are the COBOL names the
    /// developer types and stay as written, as do sample data and examples: the allow-list in
    /// `pane_words` is those, and nothing else.) The windows the pane opens are held to the same
    /// by `no_word_of_the_panes_windows_is_left_in_english_in_every_language`.
    /// Each form-event group's title says how many of its events carry code — "Lifecycle (1)" —
    /// so a closed group still tells what is inside it (operator, 2026-10-18).
    #[test]
    fn each_event_group_says_how_many_of_its_events_carry_code() {
        let mut form = Form::new("F", "F", 640, 480);
        for e in &mut form.form_events {
            e.code.clear();
        }
        let load = form.form_events.iter_mut().find(|e| e.event == "onLoad").expect("Form::new stubs onLoad");
        load.code = "           DISPLAY \"LOADED\"".to_owned();
        let texts = crate::ui_text::probe::texts(
            crate::i18n::Language::English,
            &|| {
                let mut panel = PropertiesPanel::new();
                panel.active_tab = InspectorTab::Events;
                panel
            },
            &|panel, ui, tr| {
                let _ = panel.show(ui, &form, None, &[], tr);
            },
        );
        assert!(texts.iter().any(|t| t == "Lifecycle (1)"), "{texts:?}");
        assert!(texts.iter().any(|t| t == "Mouse (0)"), "a group with no code says (0): {texts:?}");
        assert!(!texts.iter().any(|t| t == "Lifecycle"), "the bare title is gone: {texts:?}");
    }

    #[test]
    fn no_word_of_the_pane_is_left_in_english_in_every_language() {
        use std::collections::{BTreeMap, BTreeSet};
        let form = Form::new("F", "F", 640, 480);
        let mut cases: Vec<(String, Option<Control>)> = vec![("Form".to_owned(), None)];
        for t in cobolt_forms::ControlType::ALL {
            cases.push((format!("{t:?}"), Some(Control::new("X".to_owned(), t.clone(), 0, 0))));
        }
        let mut left: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (name, ctrl) in &cases {
            let mut f = form.clone();
            if let Some(c) = ctrl {
                f.controls.push(c.clone());
            }
            for tab in [InspectorTab::Visuals, InspectorTab::Events] {
                for t in super::pane_words::left_in_english(&f, ctrl.as_ref(), tab, &|_| {}) {
                    left.entry(t).or_default().insert(format!("{name}/{tab:?}"));
                }
            }
        }
        for (t, where_) in &left {
            println!("English in every language: {t:?}  ({})", where_.iter().take(3).cloned().collect::<Vec<_>>().join(", "));
        }
        // (The language the pane was last drawn in is a per-thread setting.)
        crate::ui_text::begin(crate::i18n::Language::English);
        assert!(left.is_empty(), "{} words of the pane are English in every language", left.len());
    }

    // ── Source scan: no bare English literal is handed to a widget ───────────

    /// The arguments of every call of `name(` in `code`, as source text, split at the commas
    /// that are not inside brackets, strings or character literals.
    fn call_args(code: &str, name: &str) -> Vec<Vec<String>> {
        let bytes = code.as_bytes();
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(at) = code[from..].find(name) {
            let start = from + at;
            from = start + name.len();
            // A whole word / path: not the tail of a longer name.
            if start > 0 {
                let before = bytes[start - 1] as char;
                if before.is_ascii_alphanumeric() || before == '_' {
                    continue;
                }
            }
            if bytes.get(from) != Some(&b'(') {
                continue;
            }
            let (mut depth, mut i, mut arg_start) = (0usize, from, from + 1);
            let mut args = Vec::new();
            while i < bytes.len() {
                match bytes[i] {
                    b'"' => {
                        i += 1;
                        while i < bytes.len() && bytes[i] != b'"' {
                            if bytes[i] == b'\\' {
                                i += 1;
                            }
                            i += 1;
                        }
                    }
                    b'\'' => {
                        // 'x' or '\n' is a character; 'a in `&'a str` is a lifetime.
                        if bytes.get(i + 2) == Some(&b'\'') {
                            i += 2;
                        } else if bytes.get(i + 1) == Some(&b'\\') {
                            i += 2;
                            while i < bytes.len() && bytes[i] != b'\'' {
                                i += 1;
                            }
                        }
                    }
                    b'(' | b'[' | b'{' => depth += 1,
                    b')' | b']' | b'}' => {
                        depth -= 1;
                        if depth == 0 {
                            args.push(code[arg_start..i].trim().to_owned());
                            break;
                        }
                    }
                    b',' if depth == 1 => {
                        args.push(code[arg_start..i].trim().to_owned());
                        arg_start = i + 1;
                    }
                    _ => {}
                }
                i += 1;
            }
            out.push(args);
        }
        out
    }

    /// The text of a string literal that is the whole argument, if it is one.
    fn literal(arg: &str) -> Option<String> {
        let inner = arg.strip_prefix('"')?.strip_suffix('"')?;
        if inner.contains('"') && !inner.contains("\\\"") {
            return None;
        }
        Some(inner.replace("\\n", "\n").replace("\\\"", "\""))
    }

    /// `(function, position)` of every parameter in `code` that carries a word for the person using
    /// the IDE: a `&str` called `label`, `title`, `hint`, … Discovered, not listed by hand — a row
    /// helper added tomorrow, with its label in any position, is held to the table without anyone
    /// remembering to say so. The position does not count `self`.
    fn wording_params(code: &str) -> Vec<(String, usize)> {
        const NAMES: &[&str] =
            &["label", "title", "hint", "placeholder", "message", "caption", "tooltip", "description", "heading", "tip", "note"];
        let bytes = code.as_bytes();
        let mut out = Vec::new();
        let mut from = 0;
        while let Some(at) = code[from..].find("fn ") {
            let start = from + at + 3;
            from = start;
            if at > 0 && (bytes[start - 4] as char).is_ascii_alphanumeric() {
                continue;
            }
            let name: String = code[start..].chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if name.is_empty() {
                continue;
            }
            // The parameter list: from the `(` after the name (and its generics) to its match.
            let Some(open) = code[start + name.len()..].find('(').map(|o| start + name.len() + o) else {
                continue;
            };
            if code[start + name.len()..open].contains(|c| matches!(c, ';' | '{' | '}')) {
                continue;
            }
            let (mut depth, mut i, mut params, mut cur) = (0i32, open, Vec::new(), String::new());
            while i < bytes.len() {
                let c = bytes[i] as char;
                match c {
                    '(' | '[' | '{' | '<' if !(c == '<' && false) => {
                        depth += 1;
                        if depth > 1 {
                            cur.push(c);
                        }
                    }
                    '-' if bytes.get(i + 1) == Some(&b'>') => {
                        // `->` is an arrow, not a closing `>`.
                        cur.push_str("->");
                        i += 1;
                    }
                    ')' | ']' | '}' | '>' => {
                        depth -= 1;
                        if depth == 0 {
                            params.push(cur.trim().to_owned());
                            break;
                        }
                        cur.push(c);
                    }
                    ',' if depth == 1 => params.push(std::mem::take(&mut cur).trim().to_owned()),
                    _ => cur.push(c),
                }
                i += 1;
            }
            let mut params: Vec<String> = params.into_iter().filter(|p| !p.is_empty()).collect();
            if params.first().is_some_and(|p| p.ends_with("self")) {
                params.remove(0);
            }
            for (k, p) in params.iter().enumerate() {
                let p = p.trim_start_matches("mut ");
                if let Some((pname, ty)) = p.split_once(':') {
                    if NAMES.contains(&pname.trim()) && ty.contains("str") {
                        out.push((name.clone(), k));
                    }
                }
            }
        }
        out
    }

    /// The production half of `properties.rs` (everything before its first test module).
    fn production_source() -> &'static str {
        let src = include_str!("properties.rs");
        &src[..src.find("#[cfg(test)]\nmod ").expect("a test module")]
    }

    /// Samples, examples and names that are the same in every language on purpose.
    const KEPT_AS_WRITTEN: &[&str] = &[
        "assets/logo.png",
        "assets/mark.png",
        "#4C9BE8,#E87A4C",
        "$.[*].price",
        "$.[*].title",
        "/api/chat (override)",
        "/path/to/image.png",
        "Actual,Budget",
        "CODE=Label",
        "Gauge",
        "Price",
        "RRGGBBAA",
        "SALES-AMOUNT,SALES-BUDGET",
        "Sales by Region",
        "Title",
        "dd/MM/yyyy HH:mm",
        "http://localhost:11434",
        "https://api.example.com",
        "https://api.example.com/v1/products",
        "https://search.example.com",
        "sqlite::memory:",
    ];

    fn wants_translation(text: &str) -> bool {
        let t = text.trim();
        let identifier = t.chars().next().is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
            && t.trim_end_matches(':').chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
        !identifier
            && t.chars().filter(|c| c.is_alphabetic()).count() >= 2
            && !KEPT_AS_WRITTEN.contains(&t)
            && !t.starts_with("Table binding:")
    }

    /// The pane draws its words through `ui_text`: a literal that goes straight into a label, a
    /// button, a heading, a hint, a hover text or a window title is a word that stays English in
    /// every language. (A row label handed to a row helper is translated by the helper, so it
    /// is held to the table instead: it must be in it.)
    #[test]
    fn the_pane_hands_no_bare_english_literal_to_a_widget_and_every_row_label_is_in_the_table() {
        let code = production_source();
        // (call, the argument that is the text)
        let widgets: &[(&str, usize)] = &[
            (".label", 0),
            (".button", 0),
            (".small_button", 0),
            (".heading", 0),
            ("RichText::new", 0),
            ("Label::new", 0),
            ("Button::new", 0),
            (".hint_text", 0),
            (".on_hover_text", 0),
            (".checkbox", 1),
            ("Window::new", 0),
            ("CollapsingHeader::new", 0),
            (".selectable_label", 1),
        ];
        let rows: &[(&str, usize)] = &[
            ("property_row", 1),
            ("property_row_keyed", 1),
            ("section_header", 1),
            ("bool_row", 3),
            ("bool_row_inline", 3),
            ("int_row_inline", 3),
            ("int_prop_row", 3),
            ("color_row_labeled", 3),
            ("color_row_effective", 3),
            ("combo_row_labeled", 3),
            ("combo_row_inline_labeled", 3),
            ("text_row_hint", 5),
            ("text_row_hint", 6),
        ];
        // …and every other function of the file with a word-carrying parameter.
        let discovered = wording_params(code);
        println!("{} word-carrying parameters found in the source", discovered.len());
        assert!(
            discovered.iter().any(|(n, k)| n == "datagrid_color_modal_row" && *k == 3),
            "the discovery sees a helper not in the list above: {discovered:?}"
        );
        let mut bare = std::collections::BTreeSet::new();
        for &(name, at) in widgets {
            for args in call_args(code, name) {
                if let Some(text) = args.get(at).and_then(|a| literal(a)) {
                    if wants_translation(&text) {
                        bare.insert(format!("{name}: {text:?}"));
                    }
                }
            }
        }
        let mut missing = std::collections::BTreeSet::new();
        let every_row: Vec<(String, usize)> = rows
            .iter()
            .map(|&(n, k)| (n.to_owned(), k))
            .chain(discovered)
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        for (name, at) in every_row.iter().map(|(n, k)| (n.as_str(), *k)) {
            for args in call_args(code, name) {
                if let Some(text) = args.get(at).and_then(|a| literal(a)) {
                    if wants_translation(&text) && !crate::ui_text::has(&text) {
                        missing.insert(format!("{name}: {text:?}"));
                    }
                }
            }
        }
        for b in &bare {
            println!("bare English literal -> {b}");
        }
        for m in &missing {
            println!("row label not in the table -> {m}");
        }
        assert!(bare.is_empty(), "{} bare English literals go straight to a widget", bare.len());
        assert!(missing.is_empty(), "{} row labels are not in the ui_text table", missing.len());
    }
}

#[cfg(test)]
#[path = "datagrid_settings_106_tests.rs"]
mod datagrid_settings_106_tests;

/// What the Properties panel says under a Hyperlink's Url (WASM-006 R14).
#[derive(Debug, Clone, PartialEq, Eq)]
enum UrlNote {
    Empty,
    /// The address as the URL parser reads it (Q6).
    Opens(String),
    /// The address is refused, and why (R7).
    Refused(String),
}

fn hyperlink_url_note(url: &str, tr: &Tr) -> UrlNote {
    use cobolt_forms::hyperlink::{check, parse, project_policy};
    if url.trim().is_empty() {
        return UrlNote::Empty;
    }
    match check(url, false, &project_policy()) {
        Ok(_) => UrlNote::Opens(format!("{} {}", tr.hyperlink_url_opens, parse(url, None))),
        Err(r) => UrlNote::Refused(format!("{} {}", tr.hyperlink_url_refused, r.message)),
    }
}

#[cfg(test)]
mod hyperlink_panel_tests {
    use super::*;

    /// WASM-006 T15 — a `javascript:` Url loaded from a .cfrm shows the refusal, and nothing is written
    /// back: the stored text stays as the developer wrote it (D5). An accepted one shows its parsed form.
    #[test]
    fn a_javascript_url_shows_the_refusal_and_keeps_the_stored_text() {
        for lang in [
            crate::i18n::Language::English,
            crate::i18n::Language::Spanish,
            crate::i18n::Language::Portuguese,
            crate::i18n::Language::Japanese,
            crate::i18n::Language::Chinese,
            crate::i18n::Language::French,
        ] {
            let tr = lang.tr();
            let note = hyperlink_url_note("javascript:alert(1)", &tr);
            println!("{lang:?}: {note:?}");
            assert!(matches!(&note, UrlNote::Refused(t) if t.starts_with(tr.hyperlink_url_refused) && t.contains("javascript")));
        }
        let tr = crate::i18n::Language::English.tr();
        assert_eq!(hyperlink_url_note("https://bücher.example/a b", &tr), UrlNote::Opens("Opens: https://xn--bcher-kva.example/a%20b".into()));
        assert_eq!(hyperlink_url_note("  ", &tr), UrlNote::Empty);
        let mut c = cobolt_forms::Control::new("LNK-1", ControlType::Hyperlink, 0, 0);
        c.set_prop("Url", cobolt_forms::PropValue::String("javascript:alert(1)".into()));
        let _ = hyperlink_url_note(&c.get_prop("Url").unwrap().as_str().to_string(), &tr);
        assert_eq!(c.get_prop("Url").unwrap().as_str(), "javascript:alert(1)", "never rewritten");
    }
}

#[cfg(test)]
mod binding_definition_tests {
    use super::*;

    /// The binding editor keeps the "Definition for AI": it goes into the saved binding and comes back when
    /// the binding is reopened.
    #[test]
    fn the_binding_editor_round_trips_the_definition() {
        let mut form = Form::new("F", "F", 800, 600);
        let grid = Control::new("GRID-1", ControlType::DataGrid, 0, 0);
        form.controls.push(grid.clone());
        let mut editor = BindingEditorState::new(&form, &grid, BindingEditorSourceKind::CobolTable, &[]).expect("opens");
        assert_eq!(editor.definition, "", "a new binding starts without one");
        editor.definition = "Fills the customers grid, one row per customer.".to_owned();
        let binding = editor.to_binding(&form).expect("a binding");
        assert_eq!(binding.definition, "Fills the customers grid, one row per customer.");
        let again = BindingEditorState::from_existing(&form, &grid, &binding, &[]).expect("reopens");
        assert_eq!(again.definition, binding.definition);
        println!("binding editor: the definition goes into the binding and comes back on reopen");
    }
}
