// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The methods of the controls: `LST-1::AddItem("x")`, `TXT::GetText()`, `NUD-1::Increment()`.
//!
//! Each arm is the interpreter's (`cobolt-runtime/src/interpreter.rs`, `exec_method`) carried
//! over without change of meaning, because a program must do the same thing in a browser as on
//! the desktop (WASM-002 R4). Where the interpreter writes a *pseudo-property* the desktop host
//! reads back as a command (`_SetFocus`, `_SelectAll`, `_ShowSnackbar`), the player records a
//! [`Change::Command`] for the renderer instead — the same intent, with no state left over. A tree
//! the desktop's form host shows ([`FormTree::desktop`]) writes the pseudo-property, as the interpreter does.
//!
//! A method name the closed vocabulary (`cobolt-ast/src/methods.rs`) knows but the browser
//! cannot do (`LoadFromFile`, `Print`, the AWS and database verbs) answers [`MethodError::Unsupported`]
//! with a message that says why; the host reports it as a readable run-time error and carries on.

use cobolt_forms::model::{ControlType, SELECTED_PROP};

use crate::tree::{Ctl, EventReq, FormTree, Kind};
use crate::value::{b01, fmt_number, index1, parse_f64, parse_i64, truthy};

/// What a method did.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// The answer, for `CALLR`; `None` for a method with no result.
    pub value: Option<String>,
    /// Observer events the writes it made raised.
    pub events: Vec<EventReq>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MethodError {
    /// The method is not available on this control in a browser.
    Unsupported(String),
    /// The host refuses it (a policy: a forbidden URL scheme, …).
    Refused(String),
}

impl std::fmt::Display for MethodError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            MethodError::Unsupported(m) | MethodError::Refused(m) => f.write_str(m),
        }
    }
}


fn answer(v: impl Into<String>) -> Result<Outcome, MethodError> {
    Ok(Outcome { value: Some(v.into()), events: Vec::new() })
}

fn is_list(c: &Ctl) -> bool {
    matches!(c.kind, Kind::Control(ControlType::ListBox | ControlType::ComboBox))
}

pub(crate) fn is_class(c: &Ctl, t: ControlType) -> bool {
    matches!(&c.kind, Kind::Control(x) if *x == t)
}

/// Apply `set` and gather its events into `out`.
fn put(tree: &mut FormTree, ctl: usize, name: &str, value: &str, out: &mut Outcome) {
    out.events.extend(tree.set(ctl, name, value));
}

/// One `key=value` line of a grid's run-time table (`_RuntimeColumnWidths`, …), replaced or added; an empty value
/// removes it (`Interpreter::set_datagrid_runtime_kv`).
fn grid_kv(tree: &mut FormTree, ctl: usize, prop: &str, key: &str, value: &str, out: &mut Outcome) {
    let key = key.trim();
    if key.is_empty() {
        return;
    }
    let mut entries: Vec<String> = tree
        .get(ctl, prop)
        .lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            let k = k.trim();
            (!k.is_empty() && !k.eq_ignore_ascii_case(key)).then(|| format!("{k}={}", v.trim()))
        })
        .collect();
    if !value.trim().is_empty() {
        entries.push(format!("{key}={}", value.trim()));
    }
    put(tree, ctl, prop, &entries.join("\n"), out);
}

/// The sequences of `SetFocus()` and `SelectAll()` on the desktop: one for the whole process, as the
/// interpreter's, so a form reopened in the same window never repeats a value its predecessor used.
static SET_FOCUS_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static SELECT_ALL_SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// A command to the renderer. The page is sent `cmd`. The desktop's form host instead watches the
/// pseudo-property `prop`, and acts each time its value changes, so there the program writes it a
/// value it never held, as the interpreter writes it (DESKTOP-WASM-001 AC19): the next number of `seq`,
/// the process's count.
fn command_or_count(tree: &mut FormTree, ctl: usize, cmd: &str, prop: &str, seq: &std::sync::atomic::AtomicU64, out: &mut Outcome) {
    if !tree.desktop {
        tree.command(ctl, cmd, Vec::new());
        return;
    }
    let n = seq.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
    put(tree, ctl, prop, &n.to_string(), out);
}

/// A Snackbar's `Show()` or `DismissAll()`. The page is sent `cmd`. On the desktop the program writes the next
/// number of the control's own count to `prop`, as the interpreter does. `Show()` raises a notification from
/// the Snackbar's properties as they are at the call, and a handler may change its `Text` and show it again:
/// so the control's writes so far go to the window in order, with the count last ([`crate::tree::ORDERED_WRITES`]).
fn snackbar_command(tree: &mut FormTree, ctl: usize, cmd: &str, prop: &str, out: &mut Outcome) {
    if !tree.desktop {
        tree.command(ctl, cmd, Vec::new());
        return;
    }
    let n = parse_i64(&tree.get(ctl, prop)).max(0) + 1;
    put(tree, ctl, prop, &n.to_string(), out);
    let writes = tree.take_pending_writes(ctl);
    tree.command(ctl, crate::tree::ORDERED_WRITES, writes.into_iter().flat_map(|(k, v)| [k, v]).collect());
}

fn lines(items: &str) -> Vec<String> {
    items.lines().map(str::to_owned).collect()
}

/// The count of items in a newline-separated list (`""` is none).
fn count(items: &str) -> usize {
    if items.trim().is_empty() {
        0
    } else {
        items.lines().count()
    }
}

// ── a chart's points ─────────────────────────────────────────────────────────────────────────────
//
// What the interpreter keeps of a chart (its points, their values in further series, a
// ScatterChart's bubble sizes) and sends whole after each change is the chart's `__ChartData` (one
// `label<TAB>value[<TAB>more…]` line per point) and `__ChartSizes` (one size per line), which here
// are the store. The chart methods `AddPoint`, `Clear` and `Refresh` and the built-ins
// `COBOL::"CHART-*"` share these, as they share the interpreter's.

fn chart_lines(text: String) -> Vec<String> {
    if text.is_empty() {
        Vec::new()
    } else {
        text.split('\n').map(str::to_owned).collect()
    }
}

fn chart_send(tree: &mut FormTree, ctl: usize, data: &str, sizes: &str) {
    let _ = tree.set(ctl, "__ChartData", data);
    let _ = tree.set(ctl, "__ChartSizes", sizes);
}

/// `COBOL::"CHART-SET-TABLE"`: the chart's points become the table's, read as the interpreter reads
/// it: `count` rows of a `PIC X(64)` label and a `PIC 9(18)V9(6)` value (24 digits, 6 of them
/// decimals), counted in characters; the label trimmed, the value's digits only. A row that runs
/// past the table ends it. The chart has no further series and no sizes after it.
pub(crate) fn chart_set_table(tree: &mut FormTree, ctl: usize, raw: &str, count: usize) {
    const LABEL: usize = 64;
    const DIGITS: usize = 24;
    const ROW: usize = LABEL + DIGITS;
    let chars: Vec<char> = raw.chars().collect();
    let mut rows = Vec::new();
    for i in 0..count {
        let start = i * ROW;
        if start + ROW > chars.len() {
            break;
        }
        let label: String = chars[start..start + LABEL].iter().collect();
        let digits: String = chars[start + LABEL..start + ROW].iter().filter(|c| c.is_ascii_digit()).collect();
        let value = digits.parse::<f64>().unwrap_or(0.0) / 1_000_000.0;
        rows.push(format!("{}\t{value}", label.trim().replace(['\t', '\n'], " ")));
    }
    chart_send(tree, ctl, &rows.join("\n"), "");
}

/// `AddPoint` and `COBOL::"CHART-ADD-POINT"`: one more point. On a ScatterChart the first further
/// value is the point's bubble size; once a chart has sizes every point has one, 0 when none is
/// given. On any other chart each further value is the point's value in the next series, and every
/// point keeps the same number of series, padded with 0.
pub(crate) fn chart_add_point(tree: &mut FormTree, ctl: usize, label: &str, value: f64, rest: &[f64]) {
    let mut rows = chart_lines(tree.get(ctl, "__ChartData"));
    let mut sizes = chart_lines(tree.get(ctl, "__ChartSizes"));
    let scatter = matches!(tree.ctls[ctl].control_type(), Some(ControlType::ScatterChart));
    let point = format!("{}\t{value}", label.trim().replace(['\t', '\n'], " "));
    let size = if scatter { rest.first().copied() } else { None };
    if size.is_some() || !sizes.is_empty() {
        sizes.resize(rows.len(), "0".into());
        sizes.push(size.unwrap_or(0.0).to_string());
    }
    let extras = |r: &str| r.split('\t').skip(2).map(str::to_owned).collect::<Vec<_>>();
    if scatter || (rest.is_empty() && rows.iter().all(|r| extras(r).is_empty())) {
        rows.push(point);
    } else {
        let mut more: Vec<Vec<String>> = rows.iter().map(|r| extras(r)).collect();
        more.push(rest.iter().map(f64::to_string).collect());
        rows.push(point);
        let width = more.iter().map(Vec::len).max().unwrap_or(0);
        for (r, m) in rows.iter_mut().zip(more.iter_mut()) {
            m.resize(width, "0".into());
            let head: Vec<String> = r.split('\t').take(2).map(str::to_owned).collect();
            *r = head.into_iter().chain(m.iter().cloned()).collect::<Vec<_>>().join("\t");
        }
    }
    chart_send(tree, ctl, &rows.join("\n"), &sizes.join("\n"));
}

/// `Clear` on a chart and `COBOL::"CHART-CLEAR"`: no points, no sizes.
pub(crate) fn chart_clear(tree: &mut FormTree, ctl: usize) {
    chart_send(tree, ctl, "", "");
}

/// `Refresh` on a chart and `COBOL::"CHART-REFRESH"`: the chart is sent what it holds.
pub(crate) fn chart_refresh(tree: &mut FormTree, ctl: usize) {
    let (data, sizes) = (tree.get(ctl, "__ChartData"), tree.get(ctl, "__ChartSizes"));
    chart_send(tree, ctl, &data, &sizes);
}

/// `Name::Prop` / `Name.Prop` → (control index, property); a bare name → (this control, name).
pub(crate) fn resolve_ref(tree: &FormTree, ctl: usize, p: &str) -> (usize, String) {
    for sep in ["::", "."] {
        if let Some((c, prop)) = p.split_once(sep) {
            if let Some(i) = tree.by_name(c) {
                return (i, prop.trim().to_owned());
            }
        }
    }
    (ctl, p.trim().to_owned())
}

/// Call method `method` (any case) on `ctl` with `args`.
pub fn call(tree: &mut FormTree, ctl: usize, method: &str, args: &[&str]) -> Result<Outcome, MethodError> {
    let m = method.trim().to_ascii_uppercase();
    let arg = |i: usize| args.get(i).map(|s| s.trim().to_owned()).unwrap_or_default();
    let mut out = Outcome::default();
    let kind = tree.ctls[ctl].kind.clone();
    let is_snackbar = matches!(kind, Kind::Control(ControlType::Snackbar));
    let is_chart = matches!(
        &kind,
        Kind::Control(
            ControlType::BarChart
                | ControlType::LineChart
                | ControlType::PieChart
                | ControlType::AreaChart
                | ControlType::ScatterChart
                | ControlType::DonutChart
                | ControlType::RadarChart
        )
    );

    // `GET-x` / `SET-x` are accessors (spec 010).
    if let Some(prop) = m.strip_prefix("GET-") {
        return answer(tree.get(ctl, prop));
    }
    if let Some(prop) = m.strip_prefix("SET-") {
        put(tree, ctl, prop, &arg(0), &mut out);
        return Ok(out);
    }

    // The polled input state of a canvas (WASM-018 R13): the held keys the page keeps, the pads the page last saw. No part is asked.
    if let Some(a) = polled_input(tree, ctl, &m, args) {
        return answer(a);
    }

    // Canvas 2D (WASM-018): the drawing vocabulary is the graphics crate's, run by the Canvas part.
    if let Some(k) = crate::kinds::player_kind(&tree.ctls[ctl]) {
        if !matches!(m.as_str(), "SHOW" | "HIDE" | "ENABLE" | "DISABLE" | "SETFOCUS" | "FOCUS") {
            if k == crate::kinds::PlayerKind::Canvas2D {
                return canvas_method(tree, ctl, method, &m, args);
            }
            // The other six answer at once from the part (`is_gfx_sync_call`); a host that has none says so.
            return Err(MethodError::Unsupported(format!("{method} on a {} needs the graphics part of the player, which this host does not have", k.name())));
        }
    }

    match m.as_str() {
        // ── universal lifecycle / visibility ────────────────────────────────
        "SHOW" => {
            if is_snackbar {
                snackbar_command(tree, ctl, "show", "_ShowSnackbar", &mut out);
            } else {
                put(tree, ctl, "Visible", "1", &mut out);
            }
        }
        "HIDE" => put(tree, ctl, "Visible", "0", &mut out),
        "ENABLE" => put(tree, ctl, "Enabled", "1", &mut out),
        "DISABLE" => put(tree, ctl, "Enabled", "0", &mut out),
        "SETFOCUS" | "FOCUS" => command_or_count(tree, ctl, "focus", "_SetFocus", &SET_FOCUS_SEQ, &mut out),
        // ── TextBox caption (spec 110) ──────────────────────────────────────
        "RESETCAPTION" => {
            let names: Vec<&str> = if args.is_empty() {
                cobolt_forms::caption::INHERITABLE.to_vec()
            } else {
                (0..args.len()).filter_map(|i| cobolt_forms::caption::inheritable(&arg(i))).collect()
            };
            for n in names {
                tree.unset(ctl, n);
            }
        }
        "CAPTIONISSET" => {
            let set = cobolt_forms::caption::inheritable(&arg(0))
                .is_some_and(|n| tree.ctl(ctl).props.contains_key(&n.to_ascii_lowercase()));
            return answer(if set { "1" } else { "0" });
        }
        "BRINGTOFRONT" => put(tree, ctl, "ZOrder", "10000", &mut out),
        "SENDTOBACK" => put(tree, ctl, "ZOrder", "-10000", &mut out),
        "REFRESH" | "VALIDATE" => {
            if is_chart {
                chart_refresh(tree, ctl);
            }
            tree.command(ctl, "refresh", Vec::new());
        }
        // ── geometry ────────────────────────────────────────────────────────
        "MOVETO" => {
            put(tree, ctl, "X", &arg(0), &mut out);
            put(tree, ctl, "Y", &arg(1), &mut out);
        }
        "RESIZE" => {
            put(tree, ctl, "Width", &arg(0), &mut out);
            put(tree, ctl, "Height", &arg(1), &mut out);
        }
        // ── generic property access ─────────────────────────────────────────
        "SETPROPERTY" => {
            let (target, key) = resolve_ref(tree, ctl, &arg(0));
            put(tree, target, &key, &arg(1), &mut out);
        }
        "GETPROPERTY" => {
            let (target, key) = resolve_ref(tree, ctl, &arg(0));
            return answer(tree.get(target, &key));
        }
        // ── text / caption ──────────────────────────────────────────────────
        "SETCAPTION" => put(tree, ctl, "Caption", &arg(0), &mut out),
        "SETTEXT" => put(tree, ctl, "Text", &arg(0), &mut out),
        "GETCAPTION" => return answer(tree.get(ctl, "Caption")),
        "GETTEXT" => return answer(tree.get(ctl, "Text")),
        "APPENDTEXT" => {
            let cur = tree.get(ctl, "Text");
            put(tree, ctl, "Text", &format!("{cur}{}", args.first().copied().unwrap_or("")), &mut out);
        }
        "SETCOLOR" => put(tree, ctl, "ForegroundColor", &arg(0), &mut out),
        "SELECTALL" => command_or_count(tree, ctl, "select-all", "_SelectAll", &SELECT_ALL_SEQ, &mut out),
        "CLEAR" => {
            if is_snackbar {
                put(tree, ctl, "Buttons", "", &mut out);
                return Ok(out);
            }
            if is_chart {
                chart_clear(tree, ctl);
            }
            put(tree, ctl, "Text", "", &mut out);
            put(tree, ctl, "Items", "", &mut out);
            if is_list(&tree.ctls[ctl]) {
                put(tree, ctl, "SelectedIndex", "0", &mut out);
                put(tree, ctl, "Value", "", &mut out);
            }
        }
        // ── charts ──────────────────────────────────────────────────────────
        "ADDPOINT" | "ADD-POINT" if is_chart => {
            let rest: Vec<f64> = args.iter().skip(2).map(|v| parse_f64(v).unwrap_or(0.0)).collect();
            chart_add_point(tree, ctl, &arg(0), parse_f64(&arg(1)).unwrap_or(0.0), &rest);
        }
        // ── snackbar ────────────────────────────────────────────────────────
        "DISMISSALL" if is_snackbar => snackbar_command(tree, ctl, "dismiss-all", "_DismissAllSnackbar", &mut out),
        "ADDBUTTON" | "ADD-BUTTON" if is_snackbar => {
            let existing = tree.get(ctl, "Buttons");
            match cobolt_forms::snackbar::add_button(&existing, &arg(0)) {
                Some(next) => put(tree, ctl, "Buttons", &next, &mut out),
                None => {
                    return Err(MethodError::Unsupported(format!(
                        "AddButton(\"{}\") declares no id — nothing added",
                        arg(0)
                    )))
                }
            }
        }
        // ── checkbox / radio ────────────────────────────────────────────────
        "ISCHECKED" | "ISSELECTED" => {
            let key = if matches!(kind, Kind::Control(ControlType::RadioButton)) { SELECTED_PROP } else { "Checked" };
            return answer(b01(&tree.get(ctl, key)));
        }
        "SETCHECKED" | "SETSELECTED" => put(tree, ctl, "Checked", &b01(&arg(0)), &mut out),
        "SELECT" => put(tree, ctl, "Checked", "1", &mut out),
        "TOGGLE" => {
            let cur = tree.get(ctl, "Checked");
            put(tree, ctl, "Checked", if truthy(&cur) { "0" } else { "1" }, &mut out);
        }
        // ── numeric value ───────────────────────────────────────────────────
        "SETVALUE" => put(tree, ctl, "Value", &arg(0), &mut out),
        "GETVALUE" => return answer(tree.get(ctl, "Value")),
        "INCREMENT" | "DECREMENT" => {
            let step = parse_f64(&tree.get(ctl, "Step")).filter(|s| *s != 0.0).map(f64::abs).unwrap_or(1.0);
            let v = parse_f64(&tree.get(ctl, "Value")).unwrap_or(0.0);
            let mut n = if m == "INCREMENT" { v + step } else { v - step };
            if let Some(lo) = parse_f64(&tree.get(ctl, "Minimum")) {
                n = n.max(lo);
            }
            if let Some(hi) = parse_f64(&tree.get(ctl, "Maximum")) {
                n = n.min(hi);
            }
            put(tree, ctl, "Value", &fmt_number(n), &mut out);
        }
        "RESET" => {
            let default = tree.get(ctl, "DefaultValue");
            let back = if !default.trim().is_empty() {
                default
            } else {
                let min = tree.get(ctl, "Minimum");
                if min.trim().is_empty() { "0".to_owned() } else { min }
            };
            put(tree, ctl, "Value", &back, &mut out);
        }
        // ── items (list / combo) ────────────────────────────────────────────
        "ADDITEM" => {
            let cur = tree.get(ctl, "Items");
            let nv = if cur.is_empty() { arg(0) } else { format!("{cur}\n{}", arg(0)) };
            put(tree, ctl, "Items", &nv, &mut out);
        }
        "REMOVEITEM" | "REMOVEAT" => {
            let cur = tree.get(ctl, "Items");
            let mut ls = lines(&cur);
            let at = if m == "REMOVEAT" {
                index1(&arg(0))
            } else {
                let wanted = args.first().copied().unwrap_or("").trim_end().to_owned();
                ls.iter().position(|l| l.trim_end() == wanted)
            };
            if let Some(i) = at.filter(|i| *i < ls.len()) {
                let removed = ls.remove(i);
                put(tree, ctl, "Items", &ls.join("\n"), &mut out);
                if is_list(&tree.ctls[ctl]) && tree.get(ctl, "Value") == removed {
                    put(tree, ctl, "SelectedIndex", "0", &mut out);
                    put(tree, ctl, "Value", "", &mut out);
                }
            }
        }
        "GETSELECTED" => return answer(tree.get(ctl, "Value")),
        "GETSELECTEDINDEX" | "GETINDEX" => return answer(tree.get(ctl, "SelectedIndex")),
        // `Value` follows the index (`FormTree::set`), as the control's own pick writes both.
        "SETSELECTEDINDEX" | "SETINDEX" => put(tree, ctl, "SelectedIndex", &arg(0), &mut out),
        "GETCOUNT" => return answer(count(&tree.get(ctl, "Items")).to_string()),
        "LOADFROMFILE" => {
            return Err(MethodError::Unsupported(
                "LoadFromFile reads a file of the machine, which a browser application has none of: load the lines from the backend and AddItem them".into(),
            ))
        }
        // ── TreeView ────────────────────────────────────────────────────────
        "ADDNODE" => {
            let level = parse_i64(&arg(0)).max(1) as usize - 1;
            let text = arg(1);
            if !text.is_empty() {
                let mut line = format!("{}{text}", "  ".repeat(level));
                let fields = [arg(2), arg(3), arg(4)];
                if let Some(last) = fields.iter().rposition(|f| !f.is_empty()) {
                    for f in &fields[..=last] {
                        line.push('\t');
                        line.push_str(f);
                    }
                }
                let cur = tree.get(ctl, "Items");
                let nv = if cur.is_empty() { line } else { format!("{cur}\n{line}") };
                put(tree, ctl, "Items", &nv, &mut out);
            }
        }
        "NODECOUNT" => return answer(cobolt_forms::treenodes::nodes(&tree.get(ctl, "Items")).len().to_string()),
        "NODEINDEXOF" => {
            let r = cobolt_forms::treenodes::index_of(&tree.get(ctl, "Items"), &arg(0)).map(|i| i + 1).unwrap_or(0);
            return answer(r.to_string());
        }
        "NODETEXT" | "NODENAME" => return answer(node_field(tree, ctl, &arg(0), |n| n.text.clone())),
        "NODEPATH" => return answer(node_field(tree, ctl, &arg(0), |n| n.path.clone())),
        "NODELEVEL" => return answer(node_field(tree, ctl, &arg(0), |n| (n.level + 1).to_string())),
        "NODEICON" => return answer(node_field(tree, ctl, &arg(0), |n| n.icon.clone().unwrap_or_default())),
        "NODECOLOR" | "NODECOLOUR" => return answer(node_field(tree, ctl, &arg(0), |n| n.color.clone().unwrap_or_default())),
        "NODEBACKCOLOR" | "NODEBACKGROUND" => {
            return answer(node_field(tree, ctl, &arg(0), |n| n.background.clone().unwrap_or_default()))
        }
        "NODECHILDCOUNT" => return answer(node_field(tree, ctl, &arg(0), |n| n.child_count.to_string())),
        "NODEHASCHILDREN" => {
            return answer(node_field(tree, ctl, &arg(0), |n| if n.child_count > 0 { "1" } else { "0" }.to_owned()))
        }
        "NODEPARENT" => return answer(node_link(tree, ctl, &arg(0), |n| n.parent)),
        "NODEFIRSTCHILD" => return answer(node_link(tree, ctl, &arg(0), |n| n.first_child)),
        "NODELASTCHILD" => return answer(node_link(tree, ctl, &arg(0), |n| n.last_child)),
        "NODENEXTSIBLING" => return answer(node_link(tree, ctl, &arg(0), |n| n.next_sibling)),
        "NODEPREVSIBLING" | "NODEPREVIOUSSIBLING" => return answer(node_link(tree, ctl, &arg(0), |n| n.prev_sibling)),
        "NODECHECKED" => {
            let text = node_field(tree, ctl, &arg(0), |n| n.text.clone());
            return answer(list_holds(&tree.get(ctl, "CheckedNodes"), &text));
        }
        "NODECOLLAPSED" => {
            let text = node_field(tree, ctl, &arg(0), |n| n.text.clone());
            return answer(list_holds(&tree.get(ctl, "CollapsedNodes"), &text));
        }
        "REMOVENODE" => {
            let items = tree.get(ctl, "Items");
            return match tree_without(&items, &arg(0)) {
                Some(rest) => {
                    put(tree, ctl, "Items", &rest, &mut out);
                    out.value = Some("1".into());
                    Ok(out)
                }
                None => answer("0"),
            };
        }
        "EXPANDALL" => put(tree, ctl, "CollapsedNodes", "", &mut out),
        "COLLAPSEALL" => {
            let parents: Vec<String> = cobolt_forms::treenodes::nodes(&tree.get(ctl, "Items"))
                .into_iter()
                .filter(|n| n.child_count > 0)
                .map(|n| n.text)
                .collect();
            put(tree, ctl, "CollapsedNodes", &parents.join("\n"), &mut out);
        }
        "GETSELECTEDNODE" => return answer(tree.get(ctl, "SelectedNode")),
        "SETSELECTEDNODE" => put(tree, ctl, "SelectedNode", &arg(0), &mut out),
        // ── DataGrid (in-memory rows) ───────────────────────────────────────
        "GETROWCOUNT" => return answer(rows_of(tree, ctl).len().to_string()),
        "GETCELLVALUE" => {
            let v = index1(&arg(0))
                .zip(index1(&arg(1)))
                .and_then(|(r, c)| rows_of(tree, ctl).get(r).and_then(|cells| cells.get(c)).cloned())
                .unwrap_or_default();
            return answer(v);
        }
        "SETCELLVALUE" => {
            if let (Some(row), Some(col)) = (index1(&arg(0)), index1(&arg(1))) {
                let mut rows = rows_of(tree, ctl);
                let width = column_count(tree, ctl).max(col + 1);
                while rows.len() <= row {
                    rows.push(vec![String::new(); width]);
                }
                if rows[row].len() <= col {
                    rows[row].resize(col + 1, String::new());
                }
                rows[row][col] = arg(2);
                set_rows(tree, ctl, &rows, &mut out);
            }
        }
        "ADDROW" => {
            let mut rows = rows_of(tree, ctl);
            let row = if args.is_empty() {
                vec![String::new(); column_count(tree, ctl)]
            } else {
                args[0].trim().split('\t').map(str::to_owned).collect()
            };
            rows.push(row);
            set_rows(tree, ctl, &rows, &mut out);
        }
        "DELETEROW" => {
            if let Some(row) = index1(&arg(0)) {
                let mut rows = rows_of(tree, ctl);
                if row < rows.len() {
                    rows.remove(row);
                    set_rows(tree, ctl, &rows, &mut out);
                }
            }
        }
        "CLEARROWS" => put(tree, ctl, "Rows", "", &mut out),
        "SORT" => {
            if let Some(col) = index1(&arg(0)) {
                let mut rows = rows_of(tree, ctl);
                crate::par::sort_rows(&mut rows, col);
                set_rows(tree, ctl, &rows, &mut out);
            }
        }
        // The grid's run-time layout, written as the interpreter writes it (`exec_method`, the DataGrid arms) into the
        // properties the grid's view reads (`view/datagrid.rs` ADVANCED_PROPS): they used to be commands the page ignored.
        "SETCOLUMNWIDTH" => grid_kv(tree, ctl, "_RuntimeColumnWidths", &arg(0), &arg(1), &mut out),
        "SETCOLUMNTITLE" => grid_kv(tree, ctl, "_RuntimeColumnTitles", &arg(0), &arg(1).replace(['\n', '\r'], " "), &mut out),
        "SETFILTER" => {
            grid_kv(tree, ctl, "_RuntimeColumnFilters", &arg(0), &arg(1), &mut out);
            grid_kv(tree, ctl, "ColumnFilters", &arg(0), &arg(1), &mut out);
        }
        "CLEARFILTERS" => {
            put(tree, ctl, "_RuntimeColumnFilters", "", &mut out);
            put(tree, ctl, "ColumnFilters", "", &mut out);
        }
        "FREEZECOLUMNS" => {
            put(tree, ctl, "_RuntimeFrozenColumns", &arg(0), &mut out);
            put(tree, ctl, "FrozenColumns", &arg(0), &mut out);
        }
        "FREEZEROWS" => {
            put(tree, ctl, "_RuntimeFrozenRows", &arg(0), &mut out);
            put(tree, ctl, "FrozenRows", &arg(0), &mut out);
        }
        // `SetRowHeight(row, pixels)`: one row (0 pixels hands it back to the uniform height), held to the painter's range.
        "SETROWHEIGHT" if !arg(1).trim().is_empty() => {
            if let Some(row) = index1(&arg(0)) {
                use cobolt_forms::datagrid::{format_row_height_overrides, parse_row_height_overrides, ROW_HEIGHT_OVERRIDES_PROP, ROW_HEIGHT_OVERRIDE_RANGE};
                let px = arg(1).trim().parse::<f32>().unwrap_or(0.0);
                let mut map = parse_row_height_overrides(&tree.get(ctl, ROW_HEIGHT_OVERRIDES_PROP));
                if px > 0.0 {
                    map.insert(row, px.clamp(ROW_HEIGHT_OVERRIDE_RANGE.0, ROW_HEIGHT_OVERRIDE_RANGE.1));
                } else {
                    map.remove(&row);
                }
                put(tree, ctl, ROW_HEIGHT_OVERRIDES_PROP, &format_row_height_overrides(&map), &mut out);
            }
        }
        "SETROWHEIGHT" => {
            put(tree, ctl, "_RuntimeRowHeight", &arg(0), &mut out);
            put(tree, ctl, "RowHeight", &arg(0), &mut out);
        }
        // A grid bound to an indexed file or a SQL query is the host's (`Host::grid_method`,
        // WASM-005 T16) and never reaches this arm; any other grid has no source the player can call.
        "REFRESHBINDING" | "COMMITEDIT" | "DISCARDEDIT" | "SAVE" if is_class(&tree.ctls[ctl], ControlType::DataGrid) => {
            return Err(MethodError::Unsupported(format!(
                "{method} needs a data binding the backend serves (an indexed file or a SQL query, WASM-005 R13); this grid has none"
            )))
        }
        // ── Timer ───────────────────────────────────────────────────────────
        "START" => {
            put(tree, ctl, "Enabled", "1", &mut out);
            tree.command(ctl, "timer-start", Vec::new());
        }
        "STOP" => {
            put(tree, ctl, "Enabled", "0", &mut out);
            tree.command(ctl, "timer-stop", Vec::new());
        }
        "SETINTERVAL" => put(tree, ctl, "Interval", &arg(0), &mut out),
        "ISENABLED" => return answer(b01(&tree.get(ctl, "Enabled"))),
        "ISBUSY" => return answer(b01(&tree.get(ctl, "Busy"))),
        // ── Panel / GroupBox (spec 090) ─────────────────────────────────────
        "EXPAND" => put(tree, ctl, "Expanded", "1", &mut out),
        "COLLAPSE" => put(tree, ctl, "Expanded", "0", &mut out),
        // ── animation ───────────────────────────────────────────────────────
        "PLAYANIMATION" | "PLAY" | "STOPANIMATION" | "PAUSE" => {
            tree.command(ctl, &m.to_ascii_lowercase(), args.iter().map(|s| (*s).to_owned()).collect());
        }
        // ── Viewer: the conversation (spec 058 §8), kept in the tree like the interpreter keeps it ──
        "APPENDHTML" | "APPEND-HTML" | "APPENDMARKDOWN" | "APPEND-MARKDOWN" | "APPENDRAW" | "APPEND-RAW"
            if is_class(&tree.ctls[ctl], ControlType::Viewer) =>
        {
            use cobolt_forms::viewer::{AppendMode, MessageRole};
            let mode = if m.contains("HTML") {
                AppendMode::Html
            } else if m.contains("MARKDOWN") {
                AppendMode::Markdown
            } else {
                AppendMode::Raw
            };
            let content = args.first().copied().unwrap_or("");
            let role = MessageRole::from_str(&arg(1));
            let render = truthy(&tree.get(ctl, "RenderAsHtml"));
            let conv = tree.conversation_mut(ctl);
            conv.set_render_as_html(render);
            // The message's id comes back, so a streamed reply can extend it with `AppendToMessage`.
            let id = conv.append_as(mode, content, role);
            tree.changed(ctl, "__conversation");
            return answer(id);
        }
        "APPENDTOMESSAGE" | "APPEND-TO-MESSAGE" | "REPLACEMESSAGE" | "REPLACE-MESSAGE" | "REMOVEMESSAGE" | "REMOVE-MESSAGE"
            if is_class(&tree.ctls[ctl], ControlType::Viewer) =>
        {
            use cobolt_forms::viewer::AppendMode;
            let id = arg(0);
            let content = args.get(1).copied().unwrap_or("");
            let mode = AppendMode::from_str(&arg(2));
            let render = truthy(&tree.get(ctl, "RenderAsHtml"));
            let conv = tree.conversation_mut(ctl);
            conv.set_render_as_html(render);
            let ok = if m.contains("REMOVE") {
                conv.remove_message(&id)
            } else if m.contains("REPLACE") {
                conv.replace_message(&id, mode, content)
            } else {
                conv.append_to_message(&id, mode, content)
            };
            if ok {
                tree.changed(ctl, "__conversation");
            } else {
                // A chunk for a message that never started is a caller error worth reporting.
                put(tree, ctl, "LastError", &format!("no conversation message with id {id:?}"), &mut out);
                out.events.push(EventReq { ctl, event: "onError" });
            }
        }
        "NEWCONVERSATION" | "NEW-CONVERSATION" if is_class(&tree.ctls[ctl], ControlType::Viewer) => {
            let was_empty = tree.conversation_mut(ctl).is_empty();
            if !was_empty {
                tree.conversation_mut(ctl).clear();
                tree.changed(ctl, "__conversation");
                put(tree, ctl, "ConversationId", "", &mut out);
                out.events.push(EventReq { ctl, event: "onConversationCreated" });
            }
        }
        "SELECTCONVERSATION" | "SELECT-CONVERSATION" if is_class(&tree.ctls[ctl], ControlType::Viewer) => {
            tree.conversation_mut(ctl).clear();
            tree.changed(ctl, "__conversation");
            put(tree, ctl, "ConversationId", &arg(0), &mut out);
            out.events.push(EventReq { ctl, event: "onConversationSelected" });
        }
        "JUMPTOLATEST" | "JUMP-TO-LATEST" if is_class(&tree.ctls[ctl], ControlType::Viewer) => {
            tree.command(ctl, "jump-to-latest", Vec::new());
        }
        "FIND" | "FINDNEXT" | "FIND-NEXT" | "FINDPREVIOUS" | "FIND-PREVIOUS" | "FINDCLOSE" | "FIND-CLOSE"
            if is_class(&tree.ctls[ctl], ControlType::Viewer) =>
        {
            // The find bar's state is the control's properties, as on the desktop; the page counts the matches,
            // highlights them and reports the current one back (`dom/find.rs`). Next and Previous need the
            // count, which only the page has, so they are commands to it.
            match m.as_str() {
                "FINDNEXT" | "FIND-NEXT" => tree.command(ctl, "find-next", Vec::new()),
                "FINDPREVIOUS" | "FIND-PREVIOUS" => tree.command(ctl, "find-prev", Vec::new()),
                "FIND" => {
                    if !args.is_empty() {
                        put(tree, ctl, "View1SearchText", &arg(0), &mut out);
                        put(tree, ctl, "View1SearchCurrentMatch", "0", &mut out);
                    }
                    if !truthy(&tree.get(ctl, "View1FindOpen")) {
                        put(tree, ctl, "View1FindOpen", "1", &mut out);
                        out.events.push(EventReq { ctl, event: "onFindOpened" });
                    }
                }
                "FINDCLOSE" | "FIND-CLOSE" => {
                    if truthy(&tree.get(ctl, "View1FindOpen")) {
                        put(tree, ctl, "View1FindOpen", "0", &mut out);
                        out.events.push(EventReq { ctl, event: "onFindClosed" });
                    }
                }
                _ => {}
            }
        }
        // A document the program already holds (the Backend built it), shown with no file: the desktop's `LoadBytes`. The
        // text and the format its content has wait in the tree for the Viewer's document loader (`ensure_viewer_docs`), which
        // makes the document the page draws. The argument is text, so a text, Markdown or HTML document is what can arrive;
        // a PDF or an image is binary, and is a file of the application (`Source`) in the browser.
        "LOADBYTES" if is_class(&tree.ctls[ctl], ControlType::Viewer) => {
            use cobolt_forms::viewer::{detect_format, ViewerFormat, ViewerLoadError};
            // NOT `arg(0)`: it trims, and the argument is the document itself, its indent and its last newline too.
            let data = args.first().copied().unwrap_or("");
            match detect_format(None, data.as_bytes()) {
                Some(f @ (ViewerFormat::Text | ViewerFormat::Markdown | ViewerFormat::HtmlSubset)) => {
                    let seq = tree.get(ctl, "_LoadBytesSeq").trim().parse::<u64>().unwrap_or(0) + 1;
                    put(tree, ctl, "_LoadBytes", data, &mut out);
                    put(tree, ctl, "_LoadBytesFormat", f.as_str(), &mut out);
                    put(tree, ctl, "_LoadBytesSeq", &seq.to_string(), &mut out);
                    put(tree, ctl, "Format", f.as_str(), &mut out);
                    put(tree, ctl, "Progress", "100", &mut out);
                    put(tree, ctl, "LastError", "", &mut out);
                    out.events.push(EventReq { ctl, event: "onLoaded" });
                }
                other => {
                    let why = match other {
                        Some(f) => format!("a {f} document cannot be loaded from text in the browser: make it a file of the application and set Source"),
                        None => ViewerLoadError::UnsupportedFormat.to_message(),
                    };
                    put(tree, ctl, "LastError", &why, &mut out);
                    out.events.push(EventReq { ctl, event: "onError" });
                }
            }
        }
        // Spec 117 §11.2 (T63): the desktop's rules, from the Viewer's properties. `InsightRefresh` is a command to
        // the page, which reads the site's `live.json` again.
        _ if is_class(&tree.ctls[ctl], ControlType::Viewer) && cobolt_forms::viewer_insight::METHODS.contains(&m.as_str()) => {
            use cobolt_forms::viewer_insight as vi;
            struct Side<'a> {
                tree: &'a mut FormTree,
                ctl: usize,
                out: &'a mut Outcome,
            }
            impl vi::InsightSide for Side<'_> {
                fn get(&self, prop: &str) -> String {
                    self.tree.get(self.ctl, prop)
                }
                fn set(&mut self, prop: &str, value: String) {
                    put(self.tree, self.ctl, prop, &value, self.out);
                }
                fn event(&mut self, name: &str) {
                    if let Some(event) = vi::EVENTS.iter().chain(["onError"].iter()).find(|e| **e == name) {
                        self.out.events.push(EventReq { ctl: self.ctl, event: *event });
                    }
                }
            }
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            match vi::method(&mut Side { tree, ctl, out: &mut out }, &m, &args) {
                Some(vi::MethodDone::Refresh) => tree.command(ctl, vi::REFRESH_COMMAND, Vec::new()),
                Some(vi::MethodDone::Export { .. }) => vi::fail(&mut Side { tree, ctl, out: &mut out }, vi::EXPORT_IN_BROWSER),
                Some(vi::MethodDone::Done) | None => {}
            }
        }
        "PRINT" | "SHARE" | "SAVEAS" | "SAVEASPDF" | "SAVE-AS-PDF" if is_class(&tree.ctls[ctl], ControlType::Viewer) => {
            return Err(MethodError::Unsupported(format!(
                "{method} needs the operating system (class D); use the backend to produce the document and download it"
            )))
        }
        // ── Hyperlink (WASM-006 R12) ──
        "SETURL" | "GETURL" | "OPEN" | "OPENIN" if is_class(&tree.ctls[ctl], ControlType::Hyperlink) => {
            return crate::hyperlink::method(tree, ctl, &m, args);
        }
        _ => {
            return Err(MethodError::Unsupported(format!(
                "the method {method} is not available on a {} in the browser",
                kind.type_name()
            )))
        }
    }
    Ok(out)
}

/// The methods a canvas answers from the input state the page keeps (`IsKeyDown`, `GamepadAxis`, `GamepadButton`), and
/// `CenterPointer`, which a page cannot honour (it may not move the visitor's pointer) and answers by doing nothing, so a
/// program written for the desktop runs unchanged.
fn is_polled_input(m: &str) -> bool {
    matches!(m, "ISKEYDOWN" | "GAMEPADAXIS" | "GAMEPADBUTTON" | "CENTERPOINTER")
}

/// The answer of a polled-input method of a canvas, or `None` when `m` is not one or the control is not a canvas. The text a
/// handler reads is the desktop's: `1` or `0` for a key or a button, the axis with three decimals.
fn polled_input(tree: &FormTree, ctl: usize, m: &str, args: &[&str]) -> Option<String> {
    use crate::kinds::PlayerKind as K;
    if !is_polled_input(m) || !matches!(crate::kinds::player_kind(&tree.ctls[ctl]), Some(K::Canvas2D | K::Canvas3D)) {
        return None;
    }
    let number = |i: usize| args.get(i).and_then(|a| a.trim().parse::<u32>().ok()).unwrap_or(0);
    Some(match m {
        "ISKEYDOWN" => {
            let name = args.first().map(|a| a.trim()).unwrap_or("");
            let held = tree.get(ctl, "_Keys");
            u8::from(!name.is_empty() && held.split(',').any(|k| k.trim().eq_ignore_ascii_case(name))).to_string()
        }
        "CENTERPOINTER" => String::new(),
        "GAMEPADAXIS" => format!("{:.3}", cobolt_forms::gamepad::axis_of(&cobolt_forms::gamepad::snapshot(&cobolt_forms::gamepad::current()), number(1), number(0))),
        _ => cobolt_forms::gamepad::button_of(&cobolt_forms::gamepad::snapshot(&cobolt_forms::gamepad::current()), number(1), number(0)).to_string(),
    })
}

/// Does `method` of the control need the graphics part's answer at once (WASM-018 T25/T26)? On a Canvas2D that is a
/// read-back of the picture (`GetPixel`, `MeasureText`, `ToImage`, ...; not the three the control answers from its own
/// properties); on every other graphics object (ImageBuffer, Plot, Scene3D, Physics2D/3D, Canvas3D) it is every method,
/// since each answers something (a handle, a count) the program reads next. The page answers them from the part
/// (`Host::gfx_sync`), which is loaded before the form opens.
pub(crate) fn is_gfx_sync_call(ctl: &crate::tree::Ctl, method: &str) -> bool {
    use crate::kinds::PlayerKind as K;
    let m = method.trim().to_ascii_uppercase();
    if is_polled_input(&m) {
        return false;
    }
    match crate::kinds::player_kind(ctl) {
        None => false,
        Some(K::Canvas2D) => !matches!(m.as_str(), "GETWIDTH" | "GETHEIGHT" | "GETPIXELRATIO") && (m.starts_with("GET") || m.starts_with("IS") || m.starts_with("MEASURE") || matches!(m.as_str(), "PENDINGCOMMANDS" | "HOSTCALLS" | "TAKEPRESENTED" | "TOIMAGE" | "CAPTURE")),
        Some(_) => !matches!(m.as_str(), "SHOW" | "HIDE" | "ENABLE" | "DISABLE" | "SETFOCUS" | "FOCUS") && !m.starts_with("GET-") && !m.starts_with("SET-"),
    }
}

/// A method of a Canvas2D. A drawing method is **recorded for the page**, which runs it in the order it was
/// called when the Canvas part has loaded (a form with a canvas loads it before it opens; the part is a module of
/// its own) and paints the picture when `Present` runs. The reads of the picture go to the part at once
/// (`is_gfx_sync_call`); a host with no part to ask refuses them with that reason.
fn canvas_method(tree: &mut FormTree, ctl: usize, method: &str, m: &str, args: &[&str]) -> Result<Outcome, MethodError> {
    let mut out = Outcome::default();
    match m {
        "GETWIDTH" => return answer(tree.get(ctl, "Width").trim().parse::<f64>().map(|w| (w.max(1.0) as u32).to_string()).unwrap_or_else(|_| "300".into())),
        "GETHEIGHT" => return answer(tree.get(ctl, "Height").trim().parse::<f64>().map(|h| (h.max(1.0) as u32).to_string()).unwrap_or_else(|_| "150".into())),
        "GETPIXELRATIO" => return answer("1"),
        _ if m.starts_with("GET") || m.starts_with("IS") || m.starts_with("MEASURE") || matches!(m, "PENDINGCOMMANDS" | "HOSTCALLS" | "TAKEPRESENTED" | "TOIMAGE" | "CAPTURE") => {
            return Err(MethodError::Unsupported(format!(
                "{method} reads the picture back, which needs an answer at once; in the browser the drawing is done by a module loaded on demand, so only drawing methods are available on a Canvas2D for now"
            )))
        }
        "RESIZE" => {
            let (w, h) = (args.first().map(|s| s.trim()).unwrap_or(""), args.get(1).map(|s| s.trim()).unwrap_or(""));
            if !w.is_empty() && !h.is_empty() {
                put(tree, ctl, "Width", w, &mut out);
                put(tree, ctl, "Height", h, &mut out);
            }
        }
        _ => {}
    }
    let mut a = vec![method.trim().to_owned()];
    a.extend(args.iter().map(|s| (*s).to_owned()));
    tree.command(ctl, "canvas-call", a);
    Ok(out)
}

fn rows_of(tree: &FormTree, ctl: usize) -> Vec<Vec<String>> {
    cobolt_forms::datagrid::parse_rows(&tree.get(ctl, "Rows"))
}

fn set_rows(tree: &mut FormTree, ctl: usize, rows: &[Vec<String>], out: &mut Outcome) {
    let value = rows.iter().map(|r| r.join("\t")).collect::<Vec<_>>().join("\n");
    put(tree, ctl, "Rows", &value, out);
}

/// How many columns the grid declares (`Columns` is `Name:Type` per line or comma).
fn column_count(tree: &FormTree, ctl: usize) -> usize {
    let cols = tree.get(ctl, "Columns");
    if cols.trim().is_empty() {
        return 0;
    }
    cols.split(|c| c == '\n' || c == ',').filter(|s| !s.trim().is_empty()).count()
}

fn node_field(tree: &FormTree, ctl: usize, handle: &str, f: impl Fn(&cobolt_forms::treenodes::NodeInfo) -> String) -> String {
    index1(handle)
        .and_then(|i| cobolt_forms::treenodes::node_at(&tree.get(ctl, "Items"), i))
        .map(|n| f(&n))
        .unwrap_or_default()
}

fn node_link(
    tree: &FormTree,
    ctl: usize,
    handle: &str,
    f: impl Fn(&cobolt_forms::treenodes::NodeInfo) -> Option<usize>,
) -> String {
    index1(handle)
        .and_then(|i| cobolt_forms::treenodes::node_at(&tree.get(ctl, "Items"), i))
        .and_then(|n| f(&n))
        .map(|l| (l + 1).to_string())
        .unwrap_or_else(|| "0".into())
}

fn list_holds(list: &str, text: &str) -> String {
    let needle = text.trim();
    let held = !needle.is_empty() && list.lines().map(str::trim).any(|l| !l.is_empty() && l == needle);
    if held { "1" } else { "0" }.to_owned()
}

fn tree_without(items: &str, handle: &str) -> Option<String> {
    let line = index1(handle)?;
    let all = cobolt_forms::treenodes::nodes(items);
    let node = all.iter().find(|n| n.index == line)?;
    let ls: Vec<&str> = items.lines().collect();
    let end = all.iter().find(|n| n.index > line && n.level <= node.level).map_or(ls.len(), |n| n.index);
    Some(ls[..line].iter().chain(ls[end..].iter()).copied().collect::<Vec<_>>().join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::testing::tree;

    fn t() -> (FormTree, usize, usize, usize) {
        let t = tree();
        let lst = t.by_name("LST-1").unwrap();
        let nud = t.by_name("NUD-1").unwrap();
        let txt = t.by_name("TXT-IN").unwrap();
        (t, lst, nud, txt)
    }

    fn val(o: Result<Outcome, MethodError>) -> String {
        o.unwrap().value.unwrap_or_default()
    }

    /// The grid's run-time layout verbs write what the interpreter writes (`exec_method`, DataGrid; scout D8): they were
    /// commands the page ignored, so `SetColumnWidth` changed nothing on a page.
    #[test]
    fn the_grid_layout_verbs_write_the_tables_the_grid_is_drawn_from() {
        let (mut t, g) = crate::tree::testing::tree_with("DataGrid", "GRD-1", &[("Columns", "A,B,C")]);
        call(&mut t, g, "SetColumnWidth", &["1", "330"]).unwrap();
        call(&mut t, g, "SetColumnWidth", &["2", "110"]).unwrap();
        call(&mut t, g, "SetColumnWidth", &["1", "300"]).unwrap();
        assert_eq!(t.get(g, "_RuntimeColumnWidths"), "2=110\n1=300", "a column set again is replaced, at the end, as the interpreter does");
        call(&mut t, g, "SetColumnWidth", &["2", ""]).unwrap();
        assert_eq!(t.get(g, "_RuntimeColumnWidths"), "1=300", "an empty width removes the column's");
        call(&mut t, g, "SetColumnTitle", &["B", "Bê\nzinho"]).unwrap();
        assert_eq!(t.get(g, "_RuntimeColumnTitles"), "B=Bê zinho");
        call(&mut t, g, "SetFilter", &["A", "x"]).unwrap();
        assert_eq!((t.get(g, "_RuntimeColumnFilters"), t.get(g, "ColumnFilters")), ("A=x".into(), "A=x".into()));
        call(&mut t, g, "ClearFilters", &[]).unwrap();
        assert_eq!(t.get(g, "ColumnFilters"), "");
        call(&mut t, g, "FreezeColumns", &["2"]).unwrap();
        call(&mut t, g, "FreezeRows", &["1"]).unwrap();
        assert_eq!((t.get(g, "FrozenColumns"), t.get(g, "_RuntimeFrozenRows")), ("2".into(), "1".into()));
        call(&mut t, g, "SetRowHeight", &["3", "1000"]).unwrap();
        assert_eq!(t.get(g, "RowHeightOverrides"), cobolt_forms::datagrid::format_row_height_overrides(&[(2usize, 400.0f32)].into_iter().collect()), "row 3, held to 400");
        call(&mut t, g, "SetRowHeight", &["28"]).unwrap();
        assert_eq!((t.get(g, "RowHeight"), t.get(g, "_RuntimeRowHeight")), ("28".into(), "28".into()));
        assert!(!t.take_changes().iter().any(|c| matches!(c, crate::tree::Change::Command { .. })), "no command left for the page to ignore");
    }

    /// A page may not move the visitor's pointer: `CenterPointer` is accepted on a Canvas2D and on a Canvas3D and does nothing
    /// (no answer, no property written, nothing for the page to run), so a program written for the desktop runs unchanged; it
    /// is not a read-back that needs the graphics part, and it is not refused as an unknown method.
    #[test]
    fn center_pointer_is_accepted_and_does_nothing_in_the_browser() {
        let started = std::time::Instant::now();
        let mut report = Vec::new();
        for kind in ["Canvas2D", "Canvas3D"] {
            let (mut t, c) = crate::tree::testing::tree_with(kind, "CNV-1", &[("Width", "200"), ("Height", "100")]);
            let before = (t.get(c, "PointerX"), t.get(c, "PointerY"), t.get(c, "_PointerRequest"));
            let answer = call(&mut t, c, "CenterPointer", &[]).expect("accepted").value;
            let sync = is_gfx_sync_call(&t.ctls[c], "CenterPointer");
            let after = (t.get(c, "PointerX"), t.get(c, "PointerY"), t.get(c, "_PointerRequest"));
            let commands = t.take_changes().iter().filter(|ch| matches!(ch, crate::tree::Change::Command { .. })).count();
            report.push(format!("{kind}: answer {answer:?}, asks the graphics part {sync}, {commands} commands"));
            assert_eq!(answer.unwrap_or_default(), "", "{kind}: no answer");
            assert!(!sync, "{kind}: the page answers it itself");
            assert_eq!(before, after, "{kind}: nothing written");
            assert_eq!(commands, 0, "{kind}: nothing for the page to run");
        }
        println!("CenterPointer in the browser: {} ({} us)", report.join("; "), started.elapsed().as_micros());
    }

    #[test]
    fn a_canvas2d_records_drawing_methods_for_the_page_in_order_and_refuses_read_backs_with_the_reason() {
        let (mut t, c) = crate::tree::testing::tree_with("Canvas2D", "CNV-1", &[("Width", "200"), ("Height", "100")]);
        call(&mut t, c, "SetFillColor", &["#FF0000"]).unwrap();
        call(&mut t, c, "FillRect", &["0", "0", "10", "5"]).unwrap();
        call(&mut t, c, "Present", &[]).unwrap();
        let sent: Vec<Vec<String>> = t
            .take_changes()
            .into_iter()
            .filter_map(|ch| match ch {
                crate::tree::Change::Command { name, args, .. } if name == "canvas-call" => Some(args),
                _ => None,
            })
            .collect();
        assert_eq!(sent, vec![vec!["SetFillColor", "#FF0000"], vec!["FillRect", "0", "0", "10", "5"], vec!["Present"]], "each call, in the order made, with its arguments");
        assert_eq!(val(call(&mut t, c, "GetWidth", &[])), "200");
        assert_eq!(val(call(&mut t, c, "GetHeight", &[])), "100");
        for m in ["GetPixel", "MeasureText", "IsPointInPath", "ToImage", "Capture", "HostCalls"] {
            let e = call(&mut t, c, m, &["1", "1"]).unwrap_err();
            assert!(matches!(&e, MethodError::Unsupported(r) if r.contains("reads the picture back")), "{m}: {e:?}");
        }
        // A resize changes the element's size as well as asking the part to resize its picture.
        call(&mut t, c, "Resize", &["320", "240"]).unwrap();
        assert_eq!((t.get(c, "Width"), t.get(c, "Height")), ("320".to_owned(), "240".to_owned()));
        assert!(t.take_changes().iter().any(|ch| matches!(ch, crate::tree::Change::Command { name, args, .. } if name == "canvas-call" && args[0] == "Resize")));
        // The universal ones stay the form's own.
        call(&mut t, c, "Hide", &[]).unwrap();
        assert_eq!(t.get(c, "Visible"), "false");
    }

    #[test]
    fn list_methods_follow_the_interpreters_semantics() {
        let (mut t, lst, ..) = t();
        assert_eq!(val(call(&mut t, lst, "GetCount", &[])), "2");
        call(&mut t, lst, "AddItem", &["three"]).unwrap();
        assert_eq!(t.get(lst, "Items"), "one\ntwo\nthree");
        assert_eq!(val(call(&mut t, lst, "getcount", &[])), "3");
        call(&mut t, lst, "SetSelectedIndex", &["2"]).unwrap();
        assert_eq!(val(call(&mut t, lst, "GetSelected", &[])), "two");
        // Removing the selected item takes the selection with it.
        call(&mut t, lst, "RemoveItem", &["two"]).unwrap();
        assert_eq!(t.get(lst, "Items"), "one\nthree");
        assert_eq!(val(call(&mut t, lst, "GetSelectedIndex", &[])), "0");
        call(&mut t, lst, "RemoveAt", &["1"]).unwrap();
        assert_eq!(t.get(lst, "Items"), "three");
        call(&mut t, lst, "Clear", &[]).unwrap();
        assert_eq!(val(call(&mut t, lst, "GetCount", &[])), "0");
    }

    /// A program's write of `SelectedIndex` moves `Value` with it, and a write of `Value` moves the
    /// index, counting the items as the list shows them (`Sorted` applied), as the interpreter does
    /// (`cobolt_forms::list_selection`). `GetSelected()` answers `Value`: before, only
    /// `SetSelectedIndex` moved it, without `Sorted`, so `SET CMB-1::SelectedIndex TO 3` left it on
    /// the item picked before.
    #[test]
    fn a_programs_selected_index_or_value_moves_the_other_as_the_list_shows_it() {
        let (mut t, cmb) = crate::tree::testing::tree_with("ComboBox", "CMB-1", &[("Items", "pear\napple\nfig")]);
        t.set(cmb, "SelectedIndex", "2");
        assert_eq!(val(call(&mut t, cmb, "GetSelected", &[])), "apple", "the property, not only the method");
        t.set(cmb, "Value", "fig   ");
        assert_eq!(t.get(cmb, "SelectedIndex"), "3", "a padded COBOL field finds its item");
        t.set(cmb, "Value", "typed in");
        assert_eq!(t.get(cmb, "SelectedIndex"), "0", "a value no item has selects none");
        t.set(cmb, "Sorted", "true");
        call(&mut t, cmb, "SetSelectedIndex", &["3"]).unwrap();
        assert_eq!(val(call(&mut t, cmb, "GetSelected", &[])), "pear", "sorted: apple, fig, pear");
        t.set(cmb, "SelectedIndex", "0");
        assert_eq!(val(call(&mut t, cmb, "GetSelected", &[])), "", "0 clears it");
        let (mut t, lst) = crate::tree::testing::tree_with("ListBox", "LST-1", &[("Items", "AC\nAL\nAM")]);
        t.set(lst, "SelectedIndex", "2");
        assert_eq!(val(call(&mut t, lst, "GetSelected", &[])), "AL");
    }

    #[test]
    fn increment_steps_and_clamps_and_raises_the_observer_event_once_per_change() {
        let (mut t, _, nud, _) = t();
        let o = call(&mut t, nud, "Increment", &[]).unwrap();
        assert_eq!(t.get(nud, "Value"), "7");
        assert_eq!(o.events.len(), 1);
        call(&mut t, nud, "Increment", &[]).unwrap();
        call(&mut t, nud, "Increment", &[]).unwrap();
        assert_eq!(t.get(nud, "Value"), "10", "clamped to Maximum");
        let o = call(&mut t, nud, "Increment", &[]).unwrap();
        assert!(o.events.is_empty(), "a write that changes nothing raises nothing");
        call(&mut t, nud, "Reset", &[]).unwrap();
        assert_eq!(t.get(nud, "Value"), "0", "Reset goes to Minimum when there is no DefaultValue");
    }

    #[test]
    fn text_methods_and_the_generic_accessors() {
        let (mut t, _, _, txt) = t();
        call(&mut t, txt, "AppendText", &[" world"]).unwrap();
        assert_eq!(val(call(&mut t, txt, "GetText", &[])), "hello world");
        call(&mut t, txt, "SetProperty", &["Text", "x"]).unwrap();
        assert_eq!(val(call(&mut t, txt, "GetProperty", &["text"])), "x");
        call(&mut t, txt, "SetProperty", &["LST-1.Items", "a\nb"]).unwrap();
        let lst = t.by_name("LST-1").unwrap();
        assert_eq!(t.get(lst, "Items"), "a\nb", "Name.Prop addresses another control");
        call(&mut t, txt, "Set-Width", &["300"]).unwrap();
        assert_eq!(val(call(&mut t, txt, "Get-Width", &[])), "300");
        call(&mut t, txt, "Hide", &[]).unwrap();
        assert_eq!(t.get(txt, "Visible"), "false");
        call(&mut t, txt, "SetFocus", &[]).unwrap();
        assert!(t.take_changes().iter().any(|c| matches!(c, crate::tree::Change::Command { name, .. } if name == "focus")));
    }

    /// On the desktop the four commands are the pseudo-properties the interpreter writes, each call a value never
    /// held before, and no command is left for the runner to drop (DESKTOP-WASM-001 AC19, PowerSpatial's snackbars).
    /// A Snackbar's commands carry its writes in order, so each `Show()` reaches the window with the text it saw.
    #[test]
    fn the_desktop_gets_a_new_value_for_each_command() {
        let mut t = crate::tree::testing::tree_of(
            r#"<Control id="SNK-1" type="Snackbar" x="10" y="10" w="300" h="40"></Control><Control id="TXT-1" type="TextBox" x="10" y="60" w="300" h="24"></Control>"#,
        );
        t.desktop = true;
        let (bar, txt) = (t.by_name("SNK-1").unwrap(), t.by_name("TXT-1").unwrap());
        let _ = t.take_changes();
        let visible = t.ctls[bar].raw("Visible").map(str::to_owned);
        t.set(bar, "Text", "First");
        call(&mut t, bar, "Show", &[]).unwrap();
        t.set(bar, "Text", "Second");
        call(&mut t, bar, "Show", &[]).unwrap();
        call(&mut t, bar, "DismissAll", &[]).unwrap();
        t.set(bar, "Text", "Third");
        assert_eq!(t.get(bar, "_ShowSnackbar"), "2", "Show() twice is two notifications");
        assert_eq!(t.get(bar, "_DismissAllSnackbar"), "1");
        assert_eq!(t.ctls[bar].raw("Visible").map(str::to_owned), visible, "a Snackbar's Show() writes no Visible");
        let focus = |t: &mut FormTree| {
            call(t, txt, "SetFocus", &[]).unwrap();
            parse_i64(&t.get(txt, "_SetFocus"))
        };
        let (first, second) = (focus(&mut t), focus(&mut t));
        assert!(second > first && first > 0, "each SetFocus() a new value: {first} then {second}");
        call(&mut t, txt, "SelectAll", &[]).unwrap();
        assert!(parse_i64(&t.get(txt, "_SelectAll")) > 0);
        // The Snackbar's writes in order, each with the value it had at its command; its last write after them.
        let mut sent: Vec<String> = Vec::new();
        for c in t.take_changes() {
            match c {
                crate::tree::Change::Command { ctl, name, args } if ctl == bar && name == crate::tree::ORDERED_WRITES => {
                    sent.extend(args.chunks(2).map(|kv| format!("{}={}", kv[0], kv[1])));
                }
                crate::tree::Change::Command { name, .. } => panic!("a command for the runner to drop: {name}"),
                crate::tree::Change::Prop { ctl, key } if ctl == bar => sent.push(format!("{key}={}", t.get(bar, &key))),
                crate::tree::Change::Prop { .. } => {}
            }
        }
        assert_eq!(sent, ["Text=First", "_ShowSnackbar=1", "Text=Second", "_ShowSnackbar=2", "_DismissAllSnackbar=1", "text=Third"]);
        // The page still gets commands, and no property.
        let (mut page, bar) = crate::tree::testing::tree_with("Snackbar", "SNK-1", &[]);
        call(&mut page, bar, "Show", &[]).unwrap();
        assert_eq!(page.get(bar, "_ShowSnackbar"), "");
        assert!(page.take_changes().iter().any(|c| matches!(c, crate::tree::Change::Command { name, .. } if name == "show")));
    }

    #[test]
    fn checkbox_and_radio_methods_use_the_state_property() {
        let mut t = tree();
        let chk = t.by_name("CHK-1").unwrap();
        let a = t.by_name("RAD-A").unwrap();
        call(&mut t, chk, "Toggle", &[]).unwrap();
        assert_eq!(val(call(&mut t, chk, "IsChecked", &[])), "1");
        call(&mut t, chk, "Toggle", &[]).unwrap();
        assert_eq!(val(call(&mut t, chk, "IsChecked", &[])), "0");
        call(&mut t, a, "Select", &[]).unwrap();
        assert_eq!(val(call(&mut t, a, "IsSelected", &[])), "1");
    }

    #[test]
    fn tree_nodes_are_one_based_handles_and_traversal_chains() {
        let mut t = tree();
        // reuse the ListBox as a TreeView stand-in for the Items text
        let lst = t.by_name("LST-1").unwrap();
        call(&mut t, lst, "Clear", &[]).unwrap();
        call(&mut t, lst, "AddNode", &["1", "Root"]).unwrap();
        call(&mut t, lst, "AddNode", &["2", "Child A"]).unwrap();
        call(&mut t, lst, "AddNode", &["2", "Child B", "star"]).unwrap();
        assert_eq!(val(call(&mut t, lst, "NodeCount", &[])), "3");
        assert_eq!(val(call(&mut t, lst, "NodeParent", &["2"])), "1");
        assert_eq!(val(call(&mut t, lst, "NodeNextSibling", &["2"])), "3");
        assert_eq!(val(call(&mut t, lst, "NodeNextSibling", &["3"])), "0");
        assert_eq!(val(call(&mut t, lst, "NodeIcon", &["3"])), "star");
        assert_eq!(val(call(&mut t, lst, "NodePath", &["3"])), "Root/Child B");
        assert_eq!(val(call(&mut t, lst, "RemoveNode", &["1"])), "1", "takes the subtree with it");
        assert_eq!(val(call(&mut t, lst, "NodeCount", &[])), "0");
    }

    #[test]
    fn datagrid_rows_are_tab_separated_lines_and_an_empty_line_is_a_row() {
        let mut t = tree();
        let lst = t.by_name("LST-1").unwrap(); // any control carries the Rows text here
        call(&mut t, lst, "AddRow", &["a\tb"]).unwrap();
        call(&mut t, lst, "AddRow", &["c\td"]).unwrap();
        assert_eq!(val(call(&mut t, lst, "GetRowCount", &[])), "2");
        assert_eq!(val(call(&mut t, lst, "GetCellValue", &["2", "2"])), "d");
        call(&mut t, lst, "SetCellValue", &["1", "2", "B"]).unwrap();
        assert_eq!(val(call(&mut t, lst, "GetCellValue", &["1", "2"])), "B");
        call(&mut t, lst, "Sort", &["1"]).unwrap();
        call(&mut t, lst, "DeleteRow", &["1"]).unwrap();
        assert_eq!(val(call(&mut t, lst, "GetRowCount", &[])), "1");
    }

    /// The Cnd_PRC report, defect 8: `LoadBytes` on a Viewer stopped the handler with run-time error -4 ("not available on a
    /// Viewer in the browser"). The document the program holds is now the control's: text, Markdown and the HTML subset,
    /// each with the format its content has, `onLoaded` raised, the argument kept as it came (the desktop does not trim it).
    #[test]
    fn a_viewer_takes_the_document_the_program_holds() {
        let (mut t, v) = crate::tree::testing::tree_with("Viewer", "VWR-1", &[]);
        let started = std::time::Instant::now();
        let mut shown = Vec::new();
        for (case, body, format) in [
            ("plain text", "  Dear Ana,\n\n  your letter.\n", "Text"),
            ("Markdown", "# Carta\n\nUm **aviso** para o morador.\n", "Markdown"),
            ("HTML", "<html><body><h1>Carta</h1><p>Texto</p></body></html>", "HtmlSubset"),
        ] {
            let out = call(&mut t, v, "LoadBytes", &[body]).unwrap_or_else(|e| panic!("{case}: {e}"));
            assert!(out.events.iter().any(|e| e.event == "onLoaded" && e.ctl == v), "{case}: onLoaded is raised");
            assert!(!out.events.iter().any(|e| e.event == "onError"), "{case}");
            assert_eq!(t.get(v, "Format"), format, "{case}: the format its content has");
            assert_eq!((t.get(v, "Progress"), t.get(v, "LastError")), ("100".into(), String::new()), "{case}");
            assert_eq!(t.get(v, "_LoadBytes"), body, "{case}: kept as it came, indent and last newline too");
            assert_eq!(t.get(v, "_LoadBytesFormat"), format, "{case}");
            shown.push(format!("{case} -> {format}"));
        }
        assert_eq!(t.get(v, "_LoadBytesSeq"), "3", "each call is a new document for the page to draw");
        // A document no text carries is refused as the desktop refuses an unknown one, and says what to do.
        let out = call(&mut t, v, "LoadBytes", &["%PDF-1.7\n1 0 obj\n"]).unwrap();
        assert!(out.events.iter().any(|e| e.event == "onError"), "a PDF is binary: onError");
        assert!(t.get(v, "LastError").contains("Source"), "{}", t.get(v, "LastError"));
        assert_eq!(t.get(v, "_LoadBytesSeq"), "3", "the document on show is the last one that loaded");
        println!(
            "Viewer LoadBytes in the browser: {} (3 loaded, onLoaded each), a PDF refused with onError and a reason, in {:.2} ms",
            shown.join(", "),
            started.elapsed().as_secs_f64() * 1000.0
        );
    }

    #[test]
    fn what_a_browser_cannot_do_is_a_readable_unsupported_not_a_silent_nothing() {
        let (mut t, lst, ..) = t();
        let e = call(&mut t, lst, "LoadFromFile", &["x.txt"]).unwrap_err();
        assert!(e.to_string().contains("backend"), "{e}");
        let e = call(&mut t, lst, "NoSuchMethod", &[]).unwrap_err();
        assert!(e.to_string().contains("not available"), "{e}");
    }
}
