// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A ComboBox's or a ListBox's selection, which a program reads two ways: `SelectedIndex`, counting
//! from 1 the items as the list SHOWS them (`Sorted` applied; 0 selects nothing), and `Value`, the
//! item's text (`GetSelected()` answers it). A pick on screen writes both. A program may write
//! either, so the other must follow, the same way in every host: the interpreter
//! (`Interpreter::sync_list_selection`) and the WebAssembly host that serves the browser and the
//! desktop runner (`cobolt-abi-host`, `FormTree::set`). Before this was shared, the WebAssembly host
//! kept only `SetSelectedIndex` in step, without `Sorted`, so `MOVE 3 TO CMB-1::SelectedIndex`
//! left `GetSelected()` answering the item picked before.

/// Whether a `Sorted` property's text turns sorting on.
pub fn sorted_flag(text: &str) -> bool {
    matches!(text.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

/// The items of `items` (one per line) in the order the list shows them: as typed, or sorted
/// without regard to case when `sorted`. The sort is stable, as the painters' is
/// (`paint::list_display_items`, the player's `display_items`).
pub fn shown_items(items: &str, sorted: bool) -> Vec<String> {
    let mut shown: Vec<String> = items.lines().map(str::to_owned).collect();
    if sorted {
        shown.sort_by_key(|item| item.to_lowercase());
    }
    shown
}

/// The `Value` an index written by a program selects: the item at `index` (from 1) as the list shows
/// it, or empty for 0, a negative number, a position past the end, or text that is no number.
pub fn value_at(items: &str, sorted: bool, index: &str) -> String {
    index
        .trim()
        .parse::<i64>()
        .ok()
        .and_then(|i| usize::try_from(i - 1).ok())
        .and_then(|i| shown_items(items, sorted).into_iter().nth(i))
        .unwrap_or_default()
}

/// The `SelectedIndex` a value written by a program selects: the first item equal to it as the list
/// shows it, counting from 1, or `0` when none is (a typed value in an editable ComboBox). A COBOL
/// field arrives space-padded, so trailing spaces do not count.
pub fn index_of(items: &str, sorted: bool, value: &str) -> String {
    let wanted = value.trim_end();
    shown_items(items, sorted)
        .iter()
        .position(|item| item.trim_end() == wanted)
        .map_or(0, |i| i + 1)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_index_selects_the_item_the_list_shows_there_and_zero_selects_none() {
        let items = "pear\napple\nfig";
        assert_eq!(value_at(items, false, "2"), "apple");
        assert_eq!(value_at(items, true, "3"), "pear", "sorted: apple, fig, pear");
        assert_eq!(value_at(items, false, " 1 "), "pear");
        for none in ["0", "-1", "4", "", "two"] {
            assert_eq!(value_at(items, false, none), "", "{none:?} selects nothing");
        }
    }

    #[test]
    fn a_value_selects_the_first_item_equal_to_it_and_an_unknown_one_none() {
        let items = "AC\nAL\nAM\nAL";
        assert_eq!(index_of(items, false, "AL      "), "2", "space-padded, the first match");
        assert_eq!(index_of("pear\napple\nfig", true, "pear"), "3");
        assert_eq!(index_of(items, false, "Typed"), "0");
        assert_eq!(index_of(items, false, ""), "0");
    }

    #[test]
    fn sorting_ignores_case_and_keeps_ties_as_typed() {
        assert_eq!(shown_items("b\nB\na", true), ["a", "b", "B"]);
        assert!(sorted_flag("True") && sorted_flag("1") && !sorted_flag("0") && !sorted_flag(""));
    }
}
