// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The sheets as a PDF (§12.7): the same items as the preview, at the same places (A12).
//!
//! Text is in Helvetica, which every reader has and whose widths the sheets were laid out with. A character outside
//! Windows-1252 is drawn from an outline the host gives, in a Type 3 font that holds the glyphs used and says which
//! character each one is, so the text can still be searched and copied. The same document always gives the same bytes.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write;

use super::{metrics, Document, Item, Problem};
use crate::contrast::Rgb;

/// What the PDF needs of the computer that writes it.
pub trait PdfHost {
    /// A picture of the project, by its path.
    fn picture(&self, asset: &str) -> Option<Picture>;
    /// The outline of a character Helvetica does not have.
    fn glyph(&self, c: char, bold: bool) -> Option<Glyph>;
    /// The bytes as a zlib stream; `None` leaves the PDF's streams as they are.
    fn deflate(&self, bytes: &[u8]) -> Option<Vec<u8>>;
}

/// A picture as a PDF holds it.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub pixels: Pixels,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Pixels {
    /// A JPEG file, which has 1 (gray) or 3 (color) components.
    Jpeg { file: Vec<u8>, components: u8 },
    /// Three bytes for each pixel, row by row, and one byte of opacity for each when the picture is not opaque.
    Rgb { color: Vec<u8>, alpha: Option<Vec<u8>> },
}

/// A character's outline, in thousandths of its size, y upwards from the baseline.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Glyph {
    pub advance: f64,
    pub path: Vec<Segment>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Segment {
    Move(f64, f64),
    Line(f64, f64),
    Curve([f64; 6]),
    Close,
}

/// One thing drawn on a sheet that is not laid out here: a dashboard page's sheets are these. In px from the sheet's top
/// left corner.
#[derive(Debug, Clone, PartialEq)]
pub enum Mark {
    /// Lines and curves, y downwards. A color comes with its opacity, over 0 and up to 1.
    Shape { outline: Vec<Segment>, fill: Option<(Rgb, f64)>, stroke: Option<Stroke> },
    /// A line of text from `x`, on the baseline `y`.
    Text { x: f64, y: f64, size: f64, bold: bool, color: Rgb, text: String },
}

/// How a [`Mark`]'s outline is drawn: `round` ends, and `dash`es when it has any.
#[derive(Debug, Clone, PartialEq)]
pub struct Stroke {
    pub weight: f64,
    pub color: Rgb,
    pub alpha: f64,
    pub round: bool,
    pub dash: Vec<f64>,
}

/// The numbers of the objects every file has.
const CATALOG: usize = 1;
const PAGES: usize = 2;
const INFO: usize = 3;
const REGULAR: usize = 4;
const BOLD: usize = 5;
const RESOURCES: usize = 6;

struct Writer<'a> {
    host: &'a dyn PdfHost,
    /// The objects, by number less one; one is empty until it is written.
    objects: Vec<Vec<u8>>,
    /// The glyphs drawn so far, with the place each has in the Type 3 fonts.
    glyphs: BTreeMap<(char, bool), Option<(usize, f64)>>,
    drawn: Vec<(char, Glyph)>,
    /// The pictures drawn so far, by path: the object, or `None` when the project does not have it.
    pictures: BTreeMap<String, Option<usize>>,
    /// The opacities used, in hundredths.
    alphas: BTreeSet<u8>,
    problems: Vec<Problem>,
}

/// Writes the document. `title` names it in the reader's window. Also what could not be drawn: a picture the project
/// does not have, a character no font of this computer has.
pub fn pdf(doc: &Document, title: &str, host: &dyn PdfHost) -> (Vec<u8>, Vec<Problem>) {
    write(doc.width, doc.height, &doc.sheets, title, host, |w, item, c| w.item(item, c))
}

/// The same for sheets drawn elsewhere, each `width` by `height`.
pub fn pdf_of_marks(width: f64, height: f64, sheets: &[Vec<Mark>], title: &str, host: &dyn PdfHost) -> (Vec<u8>, Vec<Problem>) {
    write(width, height, sheets, title, host, |w, mark, c| w.mark(mark, c))
}

fn write<T>(width: f64, height: f64, sheets: &[Vec<T>], title: &str, host: &dyn PdfHost, draw: impl Fn(&mut Writer, &T, &mut String)) -> (Vec<u8>, Vec<Problem>) {
    let mut w = Writer { host, objects: vec![Vec::new(); RESOURCES], glyphs: BTreeMap::new(), drawn: Vec::new(), pictures: BTreeMap::new(), alphas: BTreeSet::new(), problems: Vec::new() };
    let (width, height) = (n(width * 0.75), n(height * 0.75));
    let mut kids = String::new();
    for sheet in sheets {
        // From here on, px from the top left corner.
        let mut c = format!("0.75 0 0 -0.75 0 {height} cm\n");
        for item in sheet {
            draw(&mut w, item, &mut c);
        }
        let content = w.stream("", c.as_bytes());
        let page = w.object(format!("<</Type/Page/Parent {PAGES} 0 R/MediaBox[0 0 {width} {height}]/Resources {RESOURCES} 0 R/Contents {content} 0 R>>").into_bytes());
        let _ = write!(kids, "{page} 0 R ");
    }
    w.fonts();
    let set = |w: &mut Writer, at: usize, text: String| w.objects[at - 1] = text.into_bytes();
    set(&mut w, CATALOG, format!("<</Type/Catalog/Pages {PAGES} 0 R/ViewerPreferences<</DisplayDocTitle true/PrintScaling/None>>>>"));
    set(&mut w, PAGES, format!("<</Type/Pages/Count {}/Kids[{}]>>", sheets.len(), kids.trim_end()));
    let utf16: String = std::iter::once(0xfeff).chain(title.encode_utf16()).fold(String::new(), |mut o, u| {
        let _ = write!(o, "{u:04X}");
        o
    });
    set(&mut w, INFO, format!("<</Title<{utf16}>/Producer(PowerRustCOBOL AI)>>"));
    set(&mut w, REGULAR, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica/Encoding/WinAnsiEncoding>>".into());
    set(&mut w, BOLD, "<</Type/Font/Subtype/Type1/BaseFont/Helvetica-Bold/Encoding/WinAnsiEncoding>>".into());
    let problems = std::mem::take(&mut w.problems);
    (w.file(), problems)
}

/// At most three decimals, and none for a whole number.
fn n(v: f64) -> String {
    let t = format!("{v:.3}");
    let t = t.trim_end_matches('0').trim_end_matches('.');
    if t == "-0" { "0".into() } else { t.to_owned() }
}

fn rgb(c: Rgb) -> String {
    c.iter().map(|v| n(f64::from(*v) / 255.0)).collect::<Vec<_>>().join(" ")
}

impl Writer<'_> {
    fn object(&mut self, body: Vec<u8>) -> usize {
        self.objects.push(body);
        self.objects.len()
    }

    /// A stream object with these entries in its dictionary.
    fn stream(&mut self, entries: &str, bytes: &[u8]) -> usize {
        let packed = self.host.deflate(bytes);
        let filter = if packed.is_some() { "/Filter/FlateDecode" } else { "" };
        self.encoded(&format!("{entries}{filter}"), packed.as_deref().unwrap_or(bytes))
    }

    fn encoded(&mut self, entries: &str, bytes: &[u8]) -> usize {
        let mut body = format!("<<{entries}/Length {}>>\nstream\n", bytes.len()).into_bytes();
        body.extend(bytes);
        body.extend(b"\nendstream");
        self.object(body)
    }

    fn problem(&mut self, element: &str, message: String) {
        if !self.problems.iter().any(|p| p.message == message) {
            self.problems.push(Problem { row: None, element: element.to_owned(), message });
        }
    }

    fn item(&mut self, item: &Item, c: &mut String) {
        // Writing to a String does not fail.
        let _ = match item {
            Item::Rect { x, y, w, h, fill, stroke } => {
                if let Some(f) = fill {
                    let _ = writeln!(c, "{} rg {} {} {} {} re f", rgb(*f), n(*x), n(*y), n(*w), n(*h));
                }
                match stroke {
                    Some((t, s)) => writeln!(c, "{} RG {} w {} {} {} {} re S", rgb(*s), n(*t), n(*x), n(*y), n(*w), n(*h)),
                    None => Ok(()),
                }
            }
            Item::Line { x1, y1, x2, y2, weight, color } => writeln!(c, "{} RG {} w {} {} m {} {} l S", rgb(*color), n(*weight), n(*x1), n(*y1), n(*x2), n(*y2)),
            Item::Path { points, fill, stroke } => {
                // `1 j` joins the lines round.
                let _ = write!(c, "q 1 j ");
                if let Some(f) = fill {
                    let _ = write!(c, "{} rg ", rgb(*f));
                }
                if let Some((t, s)) = stroke {
                    let _ = write!(c, "{} RG {} w ", rgb(*s), n(*t));
                }
                for (i, (x, y)) in points.iter().enumerate() {
                    let _ = write!(c, "{} {} {} ", n(*x), n(*y), if i == 0 { 'm' } else { 'l' });
                }
                let paint = match (fill, stroke) {
                    (Some(_), Some(_)) => "b",
                    (Some(_), None) => "f",
                    (None, Some(_)) => "S",
                    (None, None) => "n",
                };
                writeln!(c, "{paint} Q")
            }
            Item::Barcode { x, y, w, h, light, dark, bars } => {
                let _ = writeln!(c, "{} rg {} {} {} {} re f {} rg", rgb(*light), n(*x), n(*y), n(*w), n(*h), rgb(*dark));
                for b in bars {
                    let _ = writeln!(c, "{} {} {} {} re", n(x + b.x), n(y + b.y), n(b.w), n(b.h));
                }
                writeln!(c, "f")
            }
            Item::Image { x, y, w, h, asset } => match self.picture(asset) {
                // An image fills the unit square, y upwards.
                Some(o) => writeln!(c, "q {} 0 0 -{} {} {} cm /I{o} Do Q", n(*w), n(*h), n(*x), n(y + h)),
                None => Ok(()),
            },
            Item::Text { x, y, size, bold, color, text, .. } => {
                let _ = writeln!(c, "BT {} rg", rgb(*color));
                self.text(text, (*x, *y), *size, *bold, c);
                writeln!(c, "ET")
            }
        };
    }

    fn mark(&mut self, mark: &Mark, c: &mut String) {
        match mark {
            Mark::Text { x, y, size, bold, color, text } => {
                let _ = writeln!(c, "BT {} rg", rgb(*color));
                self.text(text, (*x, *y), *size, *bold, c);
                let _ = writeln!(c, "ET");
            }
            Mark::Shape { outline, fill, stroke } => {
                let path = outline_of(outline).0;
                if let Some((color, alpha)) = fill {
                    let _ = writeln!(c, "q {}{} rg\n{path}f Q", self.seen_through(*alpha), rgb(*color));
                }
                if let Some(s) = stroke {
                    let ends = if s.round { "1 J 1 j " } else { "" };
                    let dash = if s.dash.is_empty() { String::new() } else { format!("[{}] 0 d ", s.dash.iter().map(|d| n(*d)).collect::<Vec<_>>().join(" ")) };
                    let _ = writeln!(c, "q {}{} RG {} w {ends}{dash}\n{path}S Q", self.seen_through(s.alpha), rgb(s.color), n(s.weight));
                }
            }
        }
    }

    /// The operator that sets an opacity; nothing for an opaque mark.
    fn seen_through(&mut self, alpha: f64) -> String {
        let hundredths = (alpha.clamp(0.0, 1.0) * 100.0).round() as u8;
        if hundredths == 100 {
            return String::new();
        }
        self.alphas.insert(hundredths);
        format!("/A{hundredths} gs ")
    }

    /// A line of text, as runs of characters Helvetica has and runs it has not, each at its measured place.
    fn text(&mut self, text: &str, (mut x, y): (f64, f64), size: f64, bold: bool, c: &mut String) {
        let mut rest = text;
        while let Some(first) = rest.chars().next() {
            let own = metrics::code(first).is_some();
            let end = rest.find(|ch: char| metrics::code(ch).is_some() != own).unwrap_or(rest.len());
            let run = &rest[..end];
            rest = &rest[end..];
            let width = metrics::width(run, size, bold);
            if own {
                let codes = run.chars().filter_map(metrics::code).fold(String::new(), |mut o, b| {
                    let _ = write!(o, "{b:02X}");
                    o
                });
                let _ = writeln!(c, "/F{} {} Tf 1 0 0 -1 {} {} Tm <{codes}> Tj", if bold { BOLD } else { REGULAR }, n(size), n(x), n(y));
            } else {
                self.outlined(run, (x, y), size, bold, width, c);
            }
            x += width;
        }
    }

    /// A run of outlines. Their own widths differ from the measured one, so the run is stretched or narrowed to it.
    fn outlined(&mut self, run: &str, (x, y): (f64, f64), size: f64, bold: bool, width: f64, c: &mut String) {
        let glyphs: Vec<(usize, f64)> = run.chars().filter(|ch| metrics::width(&ch.to_string(), 1000.0, bold) > 0.0).filter_map(|ch| self.glyph(ch, bold)).collect();
        let natural: f64 = glyphs.iter().map(|g| g.1).sum::<f64>() * size / 1000.0;
        if natural <= 0.0 {
            return;
        }
        let stretch = width / natural;
        let mut at = x;
        for part in glyphs.chunk_by(|a, b| a.0 / 256 == b.0 / 256) {
            let codes = part.iter().fold(String::new(), |mut o, g| {
                let _ = write!(o, "{:02X}", g.0 % 256);
                o
            });
            let _ = writeln!(c, "/G{} {} Tf {} 0 0 -1 {} {} Tm <{codes}> Tj", part[0].0 / 256, n(size), n(stretch), n(at), n(y));
            at += part.iter().map(|g| g.1).sum::<f64>() * size / 1000.0 * stretch;
        }
    }

    /// The glyph's place in the Type 3 fonts, and its width.
    fn glyph(&mut self, ch: char, bold: bool) -> Option<(usize, f64)> {
        if let Some(known) = self.glyphs.get(&(ch, bold)) {
            return *known;
        }
        let made = self.host.glyph(ch, bold).map(|g| {
            let advance = g.advance;
            self.drawn.push((ch, g));
            (self.drawn.len() - 1, advance)
        });
        if made.is_none() {
            self.problem("", format!("No font of this computer has the character {ch} (U+{:04X}).", u32::from(ch)));
        }
        self.glyphs.insert((ch, bold), made);
        made
    }

    fn picture(&mut self, asset: &str) -> Option<usize> {
        if let Some(known) = self.pictures.get(asset) {
            return *known;
        }
        let made = self.host.picture(asset).map(|p| {
            let head = |space: &str| format!("/Type/XObject/Subtype/Image/Width {}/Height {}/BitsPerComponent 8/ColorSpace/{space}", p.width, p.height);
            match &p.pixels {
                Pixels::Jpeg { file, components } => self.encoded(&format!("{}/Filter/DCTDecode", head(if *components == 1 { "DeviceGray" } else { "DeviceRGB" })), file),
                Pixels::Rgb { color, alpha } => {
                    let mask = alpha.as_ref().map(|a| self.stream(&head("DeviceGray"), a));
                    let mask = mask.map_or(String::new(), |m| format!("/SMask {m} 0 R"));
                    self.stream(&format!("{}{mask}", head("DeviceRGB")), color)
                }
            }
        });
        if made.is_none() {
            self.problem("", format!("The picture {asset} cannot be read."));
        }
        self.pictures.insert(asset.to_owned(), made);
        made
    }

    /// The Type 3 fonts, 256 glyphs each, and the resources every page shares.
    fn fonts(&mut self) {
        let drawn = std::mem::take(&mut self.drawn);
        let mut fonts = format!("/F{REGULAR} {REGULAR} 0 R/F{BOLD} {BOLD} 0 R");
        for (k, part) in drawn.chunks(256).enumerate() {
            let (mut procs, mut names, mut widths, mut unicode) = (String::new(), String::new(), String::new(), String::new());
            let mut bounds = [0.0f64, 0.0, 0.0, 0.0];
            for (code, (ch, g)) in part.iter().enumerate() {
                let (path, b) = outline_of(&g.path);
                bounds = [bounds[0].min(b[0]), bounds[1].min(b[1]), bounds[2].max(b[2]), bounds[3].max(b[3])];
                let body = format!("{} 0 {} d1\n{path}f", n(g.advance), b.map(n).join(" "));
                let o = self.stream("", body.as_bytes());
                let _ = write!(procs, "/g{code} {o} 0 R");
                let _ = write!(names, "/g{code}");
                let _ = write!(widths, "{} ", n(g.advance));
                let mut units = [0u16; 2];
                let hex: String = ch.encode_utf16(&mut units).iter().map(|u| format!("{u:04X}")).collect();
                let _ = writeln!(unicode, "<{code:02X}> <{hex}>");
            }
            // A block of a character map has at most 100 lines.
            let lines: Vec<&str> = unicode.lines().collect();
            let blocks: String = lines.chunks(100).map(|b| format!("{} beginbfchar\n{}\nendbfchar\n", b.len(), b.join("\n"))).collect();
            let map = format!("/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo <</Registry (Adobe) /Ordering (UCS) /Supplement 0>> def\n/CMapName /Adobe-Identity-UCS def\n/CMapType 2 def\n1 begincodespacerange\n<00> <FF>\nendcodespacerange\n{blocks}endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend");
            let map = self.stream("", map.as_bytes());
            let font = format!(
                "<</Type/Font/Subtype/Type3/FontBBox[{}]/FontMatrix[0.001 0 0 0.001 0 0]/FirstChar 0/LastChar {}/Widths[{}]/CharProcs<<{procs}>>/Encoding<</Type/Encoding/Differences[0{names}]>>/ToUnicode {map} 0 R/Resources<<>>>>",
                bounds.map(n).join(" "),
                part.len() - 1,
                widths.trim_end()
            );
            let o = self.object(font.into_bytes());
            let _ = write!(fonts, "/G{k} {o} 0 R");
        }
        let images: String = self.pictures.values().flatten().map(|o| format!("/I{o} {o} 0 R")).collect();
        let alphas: String = self.alphas.iter().map(|a| format!("/A{a}<</ca {v}/CA {v}>>", v = n(f64::from(*a) / 100.0))).collect();
        // Only a file that has any names them, so a paper page's bytes stay as they were.
        let states = if alphas.is_empty() { alphas } else { format!("/ExtGState<<{alphas}>>") };
        self.objects[RESOURCES - 1] = format!("<</Font<<{fonts}>>/XObject<<{images}>>{states}>>").into_bytes();
    }

    fn file(self) -> Vec<u8> {
        let mut out = b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n".to_vec();
        let mut places = Vec::new();
        for (i, o) in self.objects.iter().enumerate() {
            places.push(out.len());
            out.extend(format!("{} 0 obj\n", i + 1).bytes());
            out.extend(o);
            out.extend(b"\nendobj\n");
        }
        let id = &crate::version::sha256_hex(&out)[..32];
        let table = out.len();
        let mut end = format!("xref\n0 {}\n0000000000 65535 f \n", places.len() + 1);
        for p in &places {
            let _ = write!(end, "{p:010} 00000 n \n");
        }
        let _ = write!(end, "trailer\n<</Size {}/Root {CATALOG} 0 R/Info {INFO} 0 R/ID[<{id}><{id}>]>>\nstartxref\n{table}\n%%EOF\n", places.len() + 1);
        out.extend(end.bytes());
        out
    }
}

/// An outline as path operators, and its bounds: left, bottom, right, top.
fn outline_of(path: &[Segment]) -> (String, [f64; 4]) {
    let mut out = String::new();
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for s in path {
        let (points, op): (&[f64], &str) = match s {
            Segment::Move(x, y) => (&[*x, *y], "m"),
            Segment::Line(x, y) => (&[*x, *y], "l"),
            Segment::Curve(p) => (p, "c"),
            Segment::Close => (&[], "h"),
        };
        for p in points.chunks(2) {
            b = [b[0].min(p[0]), b[1].min(p[1]), b[2].max(p[0]), b[3].max(p[1])];
            let _ = write!(out, "{} {} ", n(p[0]), n(p[1]));
        }
        out.push_str(op);
        out.push('\n');
    }
    if b[0] > b[2] { (out, [0.0; 4]) } else { (out, b) }
}
