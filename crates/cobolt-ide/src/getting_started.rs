// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Help ▸ Getting Started: the beginner's guide, opened in the system browser.
//!
//! The guide is a folder of static pages in `assets/getting-started/`, one start page per
//! language (`en.html`, `es.html`, `pt.html`, `ja.html`, `zh.html`, `fr.html`) and `index.html`
//! for a reader who opens the folder on their own. It is a web page, not a document the IDE
//! draws, because it is made of animations a browser plays. It needs no server: the pages
//! load their own files from beside them.

use crate::i18n::Language;
use std::path::{Path, PathBuf};

/// Why the guide was not opened.
#[derive(Debug, PartialEq, Eq)]
pub enum Problem {
    /// This installation carries no guide.
    Missing,
    /// The system would not open it; the reason, as the system gave it.
    NotOpened(String),
}

/// The bundled `assets/getting-started` folder, found the way the other assets are: beside the
/// executable first, then the working directory for `cargo run` from the repository root.
pub fn dir() -> PathBuf {
    if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
        let c = exe_dir.join("assets/getting-started");
        if c.is_dir() {
            return c;
        }
    }
    PathBuf::from("assets/getting-started")
}

/// The page to open for `lang` in `dir`: that language's own page, else `index.html`, which
/// starts in English and lets the reader choose. `None` when the folder has neither.
pub fn page(dir: &Path, lang: Language) -> Option<PathBuf> {
    let own = dir.join(format!("{}.html", lang.code()));
    if own.is_file() {
        return Some(own);
    }
    let index = dir.join("index.html");
    index.is_file().then_some(index)
}

/// `path` as a `file:` address a browser takes. Every byte outside the unreserved set is
/// percent-encoded, so a folder named with a space, an accent or a `#` still opens.
pub fn file_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut url = String::from("file://");
    if !text.starts_with('/') {
        // A Windows path, `C:/Program Files/...`, takes a third slash before the drive.
        url.push('/');
    }
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => url.push(b as char),
            _ => url.push_str(&format!("%{b:02X}")),
        }
    }
    url
}

/// The program that opens an address in the default browser on `os`, with the arguments that go
/// before the address. Never a shell: the address is one argument, so nothing in a folder's name
/// is read as a command.
pub fn opener(os: &str) -> Option<(&'static str, &'static [&'static str])> {
    match os {
        "macos" => Some(("open", &[])),
        "linux" => Some(("xdg-open", &[])),
        "windows" => Some(("rundll32", &["url.dll,FileProtocolHandler"])),
        _ => None,
    }
}

/// Open the guide for `lang` in the system's default browser; answers the page that was opened.
pub fn open(lang: Language) -> Result<PathBuf, Problem> {
    let page = page(&dir(), lang).ok_or(Problem::Missing)?;
    let full = page.canonicalize().unwrap_or(page);
    // `canonicalize` answers a verbatim path on Windows (`\\?\C:\...`), which is not an address.
    let shown = full.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let url = file_url(Path::new(&shown));
    let Some((program, args)) = opener(std::env::consts::OS) else {
        return Err(Problem::NotOpened("this platform offers no way to open an address".to_owned()));
    };
    let name = program.to_owned();
    match std::process::Command::new(program).args(args).arg(&url).status() {
        Ok(status) if status.success() => Ok(full),
        Ok(status) => Err(Problem::NotOpened(format!("{name}: {status}"))),
        Err(e) => Err(Problem::NotOpened(format!("{name}: {e}"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LANGUAGES: [Language; 6] =
        [Language::English, Language::Spanish, Language::Portuguese, Language::Japanese, Language::Chinese, Language::French];

    fn shipped() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/getting-started")
    }

    /// The guide ships a start page for each of the IDE's six languages, and each page is in
    /// that language: Help ▸ Getting Started never opens English for a French IDE.
    #[test]
    fn the_shipped_guide_has_a_page_for_every_language_of_the_ide() {
        let dir = shipped();
        for lang in LANGUAGES {
            let page = page(&dir, lang).unwrap_or_else(|| panic!("no page for {lang:?}"));
            assert_eq!(page.file_name().unwrap().to_string_lossy(), format!("{}.html", lang.code()));
            let html = std::fs::read_to_string(&page).unwrap();
            assert!(html.contains(&format!("data-lang=\"{}\"", lang.code())), "{lang:?}: the page is in another language");
            assert!(html.contains("data-fixed=\"1\""), "{lang:?}: the page would follow the browser's language");
        }
        println!("\n  Getting Started: {} start pages, one per language of the IDE, each in its own language", LANGUAGES.len());
    }

    /// Every picture and script a start page names is in the folder: a page that opens with a
    /// hole in it is worse than no page.
    #[test]
    fn every_file_a_start_page_names_is_shipped() {
        let dir = shipped();
        let mut checked = 0;
        for lang in LANGUAGES {
            let html = std::fs::read_to_string(page(&dir, lang).unwrap()).unwrap();
            for part in html.split("src=\"").skip(1).chain(html.split("href=\"").skip(1)) {
                let name = part.split('"').next().unwrap_or_default();
                if name.is_empty() || name.starts_with("http") || name.starts_with('#') {
                    continue;
                }
                assert!(dir.join(name).is_file(), "{lang:?}: {name} is named and not shipped");
                checked += 1;
            }
            assert!(dir.join(format!("lang/{}.js", lang.code())).is_file(), "{lang:?}: its language file is not shipped");
        }
        println!("\n  Getting Started: {checked} files named by the six start pages, all shipped");
    }

    #[test]
    fn a_folder_without_the_language_falls_back_to_index_and_an_empty_one_to_nothing() {
        let tmp = std::env::temp_dir().join(format!("prc-getting-started-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();
        assert_eq!(page(&tmp, Language::French), None);
        std::fs::write(tmp.join("index.html"), "<!DOCTYPE html>").unwrap();
        assert_eq!(page(&tmp, Language::French), Some(tmp.join("index.html")));
        std::fs::write(tmp.join("fr.html"), "<!DOCTYPE html>").unwrap();
        assert_eq!(page(&tmp, Language::French), Some(tmp.join("fr.html")));
        assert_eq!(page(&tmp, Language::Japanese), Some(tmp.join("index.html")));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn each_desktop_system_has_an_opener_and_none_is_a_shell() {
        for os in ["macos", "linux", "windows"] {
            let (program, _) = opener(os).unwrap_or_else(|| panic!("no opener for {os}"));
            assert!(!["sh", "bash", "cmd", "powershell"].contains(&program), "{os}: the address would pass through a shell");
        }
        assert_eq!(opener("plan9"), None);
    }

    #[test]
    fn a_path_becomes_an_address_a_browser_takes() {
        assert_eq!(file_url(Path::new("/opt/powerrustcobol/assets/getting-started/pt.html")), "file:///opt/powerrustcobol/assets/getting-started/pt.html");
        assert_eq!(file_url(Path::new("/Users/ana maria/Guia #1/zh.html")), "file:///Users/ana%20maria/Guia%20%231/zh.html");
        assert_eq!(file_url(Path::new(r"C:\Program Files\PowerRustCOBOL\assets\getting-started\ja.html")), "file:///C:/Program%20Files/PowerRustCOBOL/assets/getting-started/ja.html");
        assert_eq!(file_url(Path::new("/home/josé/guia.html")), "file:///home/jos%C3%A9/guia.html");
    }
}
