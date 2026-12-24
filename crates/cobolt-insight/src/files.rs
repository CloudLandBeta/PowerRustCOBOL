// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The files a data program asks the Backend to read for it (`COBOL::"INSIGHT-FILE-ROWS"`, spec 117 M9, T69): what is
//! asked, and the shape of the reader. The reader itself is the crate `cobolt-insight-files`, which each Backend engine
//! gives its runs: this crate is also the browser's, where no file is read.

use std::path::PathBuf;

/// A row: the values of the columns asked for, in their order.
pub type Row = Vec<Option<String>>;
/// The columns of a table, by the names the file gives them.
pub type Columns = Vec<String>;
/// Takes one row. An error stops the reading, which then answers that error.
pub type Sink<'a> = dyn FnMut(Row) -> Result<(), String> + 'a;
/// Hands the rows of a file to a [`Sink`].
pub type ReadRows = fn(&FileAsk, &mut Sink) -> Result<(), String>;

/// What a file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileKind {
    Json,
    Excel,
}

impl FileKind {
    /// Its word in `INSIGHT-FILE-ROWS`.
    pub fn word(self) -> &'static str {
        match self {
            FileKind::Json => "JSON",
            FileKind::Excel => "EXCEL",
        }
    }

    pub fn of_word(word: &str) -> Option<FileKind> {
        [FileKind::Json, FileKind::Excel].into_iter().find(|k| k.word().eq_ignore_ascii_case(word.trim()))
    }

    /// How the names of its files end.
    pub fn endings(self) -> &'static [&'static str] {
        match self {
            FileKind::Json => &["json", "jsonl", "ndjson"],
            FileKind::Excel => &["xlsx", "xlsm", "xlsb", "xls", "ods"],
        }
    }

    /// What a file is by its name's ending.
    pub fn of_path(path: &str) -> Option<FileKind> {
        let (_, end) = path.rsplit_once('.')?;
        [FileKind::Json, FileKind::Excel].into_iter().find(|k| k.endings().iter().any(|e| e.eq_ignore_ascii_case(end)))
    }
}

impl FileAsk {
    /// The operands of `COBOL::"INSIGHT-FILE-ROWS" ( handle path format table header columns status message )`, as both
    /// engines read them: `header` is `N` for a table with none, `columns` the names separated by a tab.
    pub fn of_operands(path: PathBuf, format: &str, table: &str, header: &str, columns: &str) -> Result<FileAsk, String> {
        let kind = FileKind::of_word(format).ok_or_else(|| format!("COBOL::\"INSIGHT-FILE-ROWS\" reads JSON and EXCEL files, not “{}”", format.trim()))?;
        let columns = columns.trim_end_matches(' ');
        let columns = if columns.is_empty() { Vec::new() } else { columns.split('\t').map(|c| c.trim().to_string()).collect() };
        Ok(FileAsk { path, kind, table: table.trim().to_string(), header: !header.trim().eq_ignore_ascii_case("N"), columns })
    }
}

/// One table of a file, and the columns wanted of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileAsk {
    pub path: PathBuf,
    pub kind: FileKind,
    /// JSON: the path of the list of rows, `$.data.items`. Excel: a sheet, or cells of one, `Sales!A4:F`.
    pub table: String,
    /// Excel: whether the first row names the columns; without it a column is its letter.
    pub header: bool,
    pub columns: Columns,
}
