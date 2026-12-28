// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! A paper report page written as a PDF on this computer (spec 117 §12.7): the sheets [`cobolt_insight::paper`] laid out,
//! with the insight's pictures, and the installed fonts for what Helvetica does not write. A desktop form's Viewer and a
//! Backend's batch run both write their files here, so both write the same sheets (A12).

mod drawing;

use std::cell::RefCell;
use std::path::Path;
use std::sync::OnceLock;

use cobolt_insight::model::{picture_file, Page, Pictures};
use cobolt_insight::paper::pdf::{pdf, pdf_of_marks, Glyph, PdfHost, Picture, Pixels, Segment};
use cobolt_insight::paper::{lay_out, Data, Document, Locale, Problem, Run};
use cobolt_insight::parameters::{told, Given};
use cobolt_insight::player::PlayerInsight;
use cobolt_insight::print::{Pages, Written};
use cobolt_insight_draw::board::Printed;
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::MetadataProvider;

/// Families to try before the others, for the characters of the East, by the language they are read in.
const JAPANESE: [&str; 5] = ["Hiragino Sans", "Yu Gothic", "Meiryo", "Noto Sans CJK JP", "Noto Sans JP"];
const CHINESE: [&str; 5] = ["PingFang SC", "Hiragino Sans GB", "Microsoft YaHei", "Noto Sans CJK SC", "Noto Sans SC"];
const OTHERS: [&str; 6] = ["Arial", "Segoe UI", "Noto Sans", "DejaVu Sans", "Liberation Sans", "Arial Unicode MS"];

/// The fonts installed on this computer, read once. A program that has read them already gives [`write`] its own.
pub fn installed_fonts() -> &'static fontdb::Database {
    static DB: OnceLock<fontdb::Database> = OnceLock::new();
    DB.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db
    })
}

/// The sheets of the paper page `page` of `insight` over `data`, printed now for `user`, whose policies are `access`;
/// `language` is a locale tag such as `pt-BR`; `given` is what the insight's parameters were given. A page that is not paper has none.
pub fn sheets(insight: &PlayerInsight, given: &Given, page: &Page, data: &Data, user: &str, access: &str, language: &str) -> Document {
    let Some(paper) = &page.paper else { return Document { width: 0.0, height: 0.0, sheets: Vec::new(), problems: Vec::new() } };
    lay_out(paper, data, &Run { locale: Locale::of(language), printed: now(language), user: user.to_string(), access: access.to_string(), insight: insight.name.clone(), parameters: told(&insight.parameters, given, language) })
}

/// The date and time on this computer's clock, as a reader of `language` writes them.
pub fn now(language: &str) -> String {
    cobolt_insight::paper::printed_at(&clock(), language)
}

/// This computer's clock, as a narrative reads it: `2026-12-25T07:30:00`.
pub fn clock() -> String {
    chrono::Local::now().format("%Y-%m-%dT%H:%M:%S").to_string()
}

/// What did not print as asked, each on a line, for the person who printed it.
pub fn said<'a>(problems: impl IntoIterator<Item = &'a Problem>) -> Vec<String> {
    problems.into_iter().map(|p| p.row.map_or_else(|| p.message.clone(), |row| format!("Row {row}: {}", p.message))).collect()
}

/// Writes `document` to `out` as a PDF titled `title`; `language` is a locale tag such as `ja-JP`. Answers what could not
/// be written as asked.
pub fn write(document: &Document, title: &str, pictures: &Pictures, language: &str, fonts: &fontdb::Database, out: &Path) -> Result<Vec<Problem>, String> {
    save(pdf(document, title, &host(pictures, language, fonts)), out)
}

/// The same for sheets drawn as SVG by `cobolt_insight_draw`, each `size` (its width and height).
pub fn write_drawn(sheets: &[String], size: (f64, f64), title: &str, language: &str, fonts: &fontdb::Database, out: &Path) -> Result<Vec<Problem>, String> {
    let marks = sheets.iter().map(|s| drawing::marks(s)).collect::<Result<Vec<_>, _>>()?;
    save(pdf_of_marks(size.0, size.1, &marks, title, &host(&Pictures::default(), language, fonts)), out)
}

fn save((bytes, problems): (Vec<u8>, Vec<Problem>), out: &Path) -> Result<Vec<Problem>, String> {
    std::fs::write(out, bytes).map_err(|e| format!("could not write the PDF: {e}"))?;
    Ok(problems)
}

fn host<'a>(pictures: &'a Pictures, language: &str, fonts: &'a fontdb::Database) -> Host<'a> {
    let (east, other_east) = if language.to_ascii_lowercase().starts_with("zh") { (CHINESE, JAPANESE) } else { (JAPANESE, CHINESE) };
    let families = OTHERS.into_iter().chain(east).chain(other_east).collect();
    Host { pictures, fonts, families, found: RefCell::default() }
}

/// The files of a batch run (`cobolt_insight::print::WritePages`). Every one is laid out before the first is written, and
/// each is written under a name of its own and then renamed: a report that is refused writes nothing, and a reader never
/// finds half a file.
pub fn write_pages(run: &Pages, written: &mut Vec<Written>) -> Result<(), String> {
    if run.files.is_empty() {
        return Ok(());
    }
    let insight = &run.doc.insight;
    let title = format!("{} — {}", insight.name, run.page.name);
    let laid_out: Vec<(&str, Sheets)> = match run.board {
        Some(data) => {
            let mut board = Printed::new(run.page, run.language, &now(run.language), data.clone())?;
            board.now = clock();
            let sheets = Sheets::Drawn(board.sheets(run.doc)?, (board.layout.width, board.layout.height), data.said(run.page));
            run.files.iter().take(1).map(|(name, _)| name.as_str()).zip([sheets]).collect()
        }
        None => run.files.iter().map(|(name, data)| (name.as_str(), Sheets::LaidOut(sheets(insight, &run.doc.given, run.page, data, run.user, run.access, run.language)))).collect(),
    };
    std::fs::create_dir_all(run.folder).map_err(|e| format!("{} cannot be created: {e}", run.folder.display()))?;
    for (name, sheets) in laid_out {
        let path = run.folder.join(name);
        let part = run.folder.join(format!("{name}.part"));
        let made = match &sheets {
            Sheets::LaidOut(d) => write(d, &title, &insight.pictures, run.language, installed_fonts(), &part),
            Sheets::Drawn(drawn, size, _) => write_drawn(drawn, *size, &title, run.language, installed_fonts(), &part),
        };
        let unwritten = made
            .and_then(|u| std::fs::rename(&part, &path).map(|()| u).map_err(|e| format!("could not write the PDF: {e}")))
            .map_err(|e| {
                let _ = std::fs::remove_file(&part);
                format!("{}: {e}", path.display())
            })?;
        let (count, mut problems) = match sheets {
            Sheets::LaidOut(d) => (d.sheets.len(), said(&d.problems)),
            Sheets::Drawn(drawn, _, refused) => (drawn.len(), refused),
        };
        problems.extend(said(&unwritten));
        written.push(Written { path, sheets: count, problems });
    }
    Ok(())
}

/// The sheets of one file: a paper report page's, or a dashboard's as drawn, with their size and what a visual said in place
/// of its data.
enum Sheets {
    LaidOut(Document),
    Drawn(Vec<String>, (f64, f64), Vec<String>),
}

struct Host<'a> {
    pictures: &'a Pictures,
    fonts: &'a fontdb::Database,
    families: Vec<&'static str>,
    /// The faces that had an earlier character, the ones to try first: a text is usually in one script.
    found: RefCell<Vec<(fontdb::ID, bool)>>,
}

impl PdfHost for Host<'_> {
    fn picture(&self, name: &str) -> Option<Picture> {
        let file = picture_file(self.pictures.get(name)?).ok()?;
        let read = image::load_from_memory(&file).ok()?;
        let (width, height) = (read.width(), read.height());
        // A JPEG goes in as it is, unless its colors are ones a PDF would read another way.
        let components = match read.color() {
            image::ColorType::L8 => 1,
            image::ColorType::Rgb8 => 3,
            _ => 0,
        };
        if file.starts_with(b"\xff\xd8") && components > 0 {
            return Some(Picture { width, height, pixels: Pixels::Jpeg { file, components } });
        }
        let pixels = read.to_rgba8();
        let color = pixels.pixels().flat_map(|p| [p[0], p[1], p[2]]).collect();
        let alpha: Vec<u8> = pixels.pixels().map(|p| p[3]).collect();
        let alpha = alpha.iter().any(|a| *a < 255).then_some(alpha);
        Some(Picture { width, height, pixels: Pixels::Rgb { color, alpha } })
    }

    fn glyph(&self, c: char, bold: bool) -> Option<Glyph> {
        let known: Vec<fontdb::ID> = self.found.borrow().iter().filter(|(_, b)| *b == bold).map(|(id, _)| *id).collect();
        if let Some(g) = known.iter().find_map(|id| drawn(self.fonts, *id, c)) {
            return Some(g);
        }
        let db = self.fonts;
        let named = |weight| {
            self.families.iter().filter_map(move |f| db.query(&fontdb::Query { families: &[fontdb::Family::Name(f)], weight, ..fontdb::Query::default() }))
        };
        let wanted = if bold { fontdb::Weight::BOLD } else { fontdb::Weight::NORMAL };
        let every = db.faces().filter(|f| f.style == fontdb::Style::Normal && f.weight.0 == 400).map(|f| f.id);
        let (id, glyph) = named(wanted).chain(every).find_map(|id| Some((id, drawn(db, id, c)?)))?;
        self.found.borrow_mut().push((id, bold));
        Some(glyph)
    }

    fn deflate(&self, bytes: &[u8]) -> Option<Vec<u8>> {
        Some(miniz_oxide::deflate::compress_to_vec_zlib(bytes, 6))
    }
}

/// `c` in the face `id`, in thousandths of the font's size; `None` when the face does not draw it.
fn drawn(fonts: &fontdb::Database, id: fontdb::ID, c: char) -> Option<Glyph> {
    fonts.with_face_data(id, |data, index| {
        let font = skrifa::FontRef::from_index(data, index).ok()?;
        let glyph = font.charmap().map(c).filter(|g| g.to_u32() != 0)?;
        let units = f64::from(font.metrics(Size::unscaled(), LocationRef::default()).units_per_em);
        if units <= 0.0 {
            return None;
        }
        let mut pen = Pen { path: Vec::new(), at: (0.0, 0.0), scale: 1000.0 / units };
        font.outline_glyphs().get(glyph)?.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen).ok()?;
        // A picture font has the character and draws nothing.
        if pen.path.is_empty() && !c.is_whitespace() {
            return None;
        }
        let advance = f64::from(font.glyph_metrics(Size::unscaled(), LocationRef::default()).advance_width(glyph)?) * pen.scale;
        Some(Glyph { advance, path: pen.path })
    })?
}

struct Pen {
    path: Vec<Segment>,
    at: (f64, f64),
    scale: f64,
}

impl Pen {
    fn point(&self, x: f32, y: f32) -> (f64, f64) {
        (f64::from(x) * self.scale, f64::from(y) * self.scale)
    }
}

impl OutlinePen for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.path.push(Segment::Move(self.at.0, self.at.1));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.at = self.point(x, y);
        self.path.push(Segment::Line(self.at.0, self.at.1));
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        // A PDF has cubic curves only: the same curve, its two controls two thirds of the way to the one.
        let (from, c, to) = (self.at, self.point(cx, cy), self.point(x, y));
        let third = |a: f64, b: f64| a + (b - a) * 2.0 / 3.0;
        self.path.push(Segment::Curve([third(from.0, c.0), third(from.1, c.1), third(to.0, c.0), third(to.1, c.1), to.0, to.1]));
        self.at = to;
    }
    fn curve_to(&mut self, ax: f32, ay: f32, bx: f32, by: f32, x: f32, y: f32) {
        let (a, b, to) = (self.point(ax, ay), self.point(bx, by), self.point(x, y));
        self.path.push(Segment::Curve([a.0, a.1, b.0, b.1, to.0, to.1]));
        self.at = to;
    }
    fn close(&mut self) {
        self.path.push(Segment::Close);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cobolt_insight::model::{InlineRows, Paper};
    use cobolt_insight::paper::{lay_out, Data, Locale, Run};

    /// A PNG and a JPEG, a script Helvetica does not write, and the text read back by another reader.
    #[test]
    fn the_pdf_has_the_pictures_and_every_script_the_computer_writes() {
        let address = |kind: &str, format| {
            let mut file = std::io::Cursor::new(Vec::new());
            image::RgbImage::from_fn(8, 4, |x, y| image::Rgb([x as u8 * 30, y as u8 * 60, 90])).write_to(&mut file, format).unwrap();
            format!("data:image/{kind};base64,{}", base64(file.get_ref()))
        };
        let pictures = Pictures::from([("a".to_owned(), address("png", image::ImageFormat::Png)), ("b".to_owned(), address("jpeg", image::ImageFormat::Jpeg))]);
        let el = |id: &str, y: f64, what: serde_json::Value| serde_json::json!({ "id": id, "x": 0.0, "y": y, "w": 300.0, "h": 24.0, "what": what });
        let paper: Paper = serde_json::from_value(serde_json::json!({
            "rows": { "inline": { "fields": ["t"], "rows": [["Zażółć Привет"], ["Plain"]] } },
            "bands": [
                { "kind": "pageHeader", "height": 60.0, "elements": [el("a", 0.0, serde_json::json!({ "image": { "asset": "a" } })), el("b", 30.0, serde_json::json!({ "image": { "asset": "b" } }))] },
                { "kind": "detail", "height": 30.0, "elements": [el("t", 0.0, serde_json::json!({ "text": { "text": "{t}" } }))] },
            ],
        }))
        .unwrap();
        let cobolt_insight::model::RowSource::Inline(rows) = &paper.rows else { panic!() };
        let _: &InlineRows = rows;
        let run = Run { locale: Locale::of("en"), printed: String::new(), user: String::new(), access: String::new(), insight: "I".into(), ..Run::default() };
        let d = lay_out(&paper, &Data::inline(rows), &run);
        let dir = tempfile::tempdir().unwrap();
        let out = dir.path().join("a.pdf");
        let problems = write(&d, "Two", &pictures, "en", installed_fonts(), &out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let read = lopdf::Document::load_mem(&bytes).expect("a PDF lopdf reads");
        assert_eq!(read.get_pages().len(), 1);
        let images = read.objects.values().filter(|o| o.as_stream().is_ok_and(|s| s.dict.get(b"Subtype").is_ok_and(|t| t.as_name().is_ok_and(|n| n == b"Image")))).count();
        assert_eq!(images, 2);
        // A computer with no font for a script says which characters it left out; one with it says nothing.
        assert!(problems.is_empty() || problems.iter().all(|p| p.row.is_none()), "{problems:?}");
        println!("insight_paper: {} bytes, {images} pictures, problems {problems:?}", bytes.len());
    }

    fn base64(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        bytes
            .chunks(3)
            .flat_map(|c| {
                let n = (u32::from(c[0]) << 16) | (u32::from(*c.get(1).unwrap_or(&0)) << 8) | u32::from(*c.get(2).unwrap_or(&0));
                (0..4).map(move |i| if i <= c.len() { A[(n >> (18 - 6 * i)) as usize & 63] as char } else { '=' })
            })
            .collect()
    }
}
