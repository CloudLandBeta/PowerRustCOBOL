// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The title bar's *Versions* (spec 117 §3.4, M15): the insight's published versions and what differs between two of
//! them, or between one and the draft. The IDE reads both (`api/versions`, `api/compare`); this only draws them.

use serde::Deserialize;

use crate::esc;

/// `api/versions`, one line per version, newest first.
#[derive(Debug, Clone, Deserialize)]
struct Version {
    number: u32,
    #[serde(default)]
    label: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    author: String,
    #[serde(default)]
    time: String,
    /// The targets that serve it: `development`, `test`, `production`.
    #[serde(default)]
    live: Vec<String>,
    /// Why its files cannot be trusted; such a version is not compared.
    #[serde(default)]
    problem: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Field {
    field: String,
    #[serde(default)]
    from: Option<String>,
    #[serde(default)]
    to: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Difference {
    what: String,
    change: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    page: Option<String>,
    #[serde(default)]
    fields: Vec<Field>,
}

/// What the panel shows. A side is a version's number, or `draft`.
#[derive(Debug, Clone, Deserialize)]
pub struct Panel {
    #[serde(default)]
    lang: String,
    #[serde(default)]
    versions: Vec<Version>,
    #[serde(default)]
    from: String,
    #[serde(default)]
    to: String,
    /// `api/compare`'s list, once it answered.
    #[serde(default)]
    differences: Option<Vec<Difference>>,
    #[serde(default)]
    error: String,
}

struct T {
    versions: &'static str,
    none: &'static str,
    live: &'static str,
    test: &'static str,
    production: &'static str,
    compare: &'static str,
    compare_with: &'static str,
    draft: &'static str,
    same: &'static str,
    added: &'static str,
    removed: &'static str,
    changed: &'static str,
    insight: &'static str,
    theme: &'static str,
    visual: &'static str,
    page: &'static str,
    query: &'static str,
    filter: &'static str,
    model: &'static str,
    source: &'static str,
    reference: &'static str,
}

fn texts(lang: &str) -> &'static T {
    match lang {
        "es" => &ES,
        "pt" => &PT,
        "ja" => &JA,
        "zh" => &ZH,
        "fr" => &FR,
        _ => &EN,
    }
}

static EN: T = T {
    versions: "Versions",
    none: "No version yet: Publish, in the IDE, makes version 1.",
    live: "live",
    test: "Test",
    production: "Production",
    compare: "Compare",
    compare_with: "with",
    draft: "The draft",
    same: "Nothing differs.",
    added: "Added",
    removed: "Taken out",
    changed: "Changed",
    insight: "The insight's own settings",
    theme: "The theme and the page background",
    visual: "The visual “{}”, on the page “{}”",
    page: "The page “{}”",
    query: "The query “{}”",
    filter: "The filter “{}”",
    model: "The model",
    source: "The data source “{}”",
    reference: "The reference table “{}”",
};

static ES: T = T {
    versions: "Versiones",
    none: "Aún no hay versiones: Publicar, en el IDE, crea la versión 1.",
    live: "en vivo",
    test: "Prueba",
    production: "Producción",
    compare: "Comparar",
    compare_with: "con",
    draft: "El borrador",
    same: "No hay diferencias.",
    added: "Añadido",
    removed: "Quitado",
    changed: "Cambiado",
    insight: "Los ajustes del insight",
    theme: "El tema y el fondo de la página",
    visual: "El elemento visual «{}», en la página «{}»",
    page: "La página «{}»",
    query: "La consulta «{}»",
    filter: "El filtro «{}»",
    model: "El modelo",
    source: "La fuente de datos «{}»",
    reference: "La tabla de referencia «{}»",
};

static PT: T = T {
    versions: "Versões",
    none: "Ainda não há versões: Publicar, no IDE, cria a versão 1.",
    live: "no ar",
    test: "Teste",
    production: "Produção",
    compare: "Comparar",
    compare_with: "com",
    draft: "O rascunho",
    same: "Não há diferenças.",
    added: "Adicionado",
    removed: "Retirado",
    changed: "Alterado",
    insight: "As configurações do insight",
    theme: "O tema e o fundo da página",
    visual: "O visual “{}”, na página “{}”",
    page: "A página “{}”",
    query: "A consulta “{}”",
    filter: "O filtro “{}”",
    model: "O modelo",
    source: "A fonte de dados “{}”",
    reference: "A tabela de referência “{}”",
};

static JA: T = T {
    versions: "バージョン",
    none: "バージョンはまだありません。IDE の「公開」でバージョン 1 が作成されます。",
    live: "公開中",
    test: "テスト",
    production: "本番",
    compare: "比較",
    compare_with: "と",
    draft: "下書き",
    same: "違いはありません。",
    added: "追加",
    removed: "削除",
    changed: "変更",
    insight: "インサイト自体の設定",
    theme: "テーマとページの背景",
    visual: "ビジュアル「{}」（ページ「{}」）",
    page: "ページ「{}」",
    query: "クエリ「{}」",
    filter: "フィルター「{}」",
    model: "モデル",
    source: "データソース「{}」",
    reference: "参照テーブル「{}」",
};

static ZH: T = T {
    versions: "版本",
    none: "还没有版本：在 IDE 中发布会生成版本 1。",
    live: "在线",
    test: "测试",
    production: "生产",
    compare: "比较",
    compare_with: "与",
    draft: "草稿",
    same: "没有差异。",
    added: "已添加",
    removed: "已移除",
    changed: "已更改",
    insight: "洞察自身的设置",
    theme: "主题和页面背景",
    visual: "视觉对象“{}”（页面“{}”）",
    page: "页面“{}”",
    query: "查询“{}”",
    filter: "筛选器“{}”",
    model: "模型",
    source: "数据源“{}”",
    reference: "参考表“{}”",
};

static FR: T = T {
    versions: "Versions",
    none: "Aucune version pour l'instant : Publier, dans l'IDE, crée la version 1.",
    live: "en ligne",
    test: "Test",
    production: "Production",
    compare: "Comparer",
    compare_with: "avec",
    draft: "Le brouillon",
    same: "Aucune différence.",
    added: "Ajout",
    removed: "Retrait",
    changed: "Modification",
    insight: "Les réglages de l'insight",
    theme: "Le thème et l'arrière-plan de la page",
    visual: "Le visuel « {} », sur la page « {} »",
    page: "La page « {} »",
    query: "La requête « {} »",
    filter: "Le filtre « {} »",
    model: "Le modèle",
    source: "La source de données « {} »",
    reference: "La table de référence « {} »",
};

/// `template` with its `{}`s filled in order.
fn fill(template: &str, values: &[&str]) -> String {
    values.iter().fold(template.to_string(), |s, v| s.replacen("{}", v, 1))
}

/// What a difference is about, as a person names it.
fn about(t: &T, d: &Difference) -> String {
    let name = if d.name.is_empty() { &d.id } else { &d.name };
    match (d.what.as_str(), &d.page) {
        ("insight", _) => t.insight.to_string(),
        ("theme", _) => t.theme.to_string(),
        ("model", _) => t.model.to_string(),
        ("visual", Some(page)) => fill(t.visual, &[name, page]),
        ("visual" | "page", _) => fill(t.page, &[name]),
        ("query" | "insight query", _) => fill(t.query, &[name]),
        ("filter", _) => fill(t.filter, &[name]),
        ("data source", _) => fill(t.source, &[name]),
        ("reference table", _) => fill(t.reference, &[name]),
        (other, _) => format!("{other} {name}"),
    }
}

/// The two sides *Versions* opens on: the newest sound version and the draft, so it says what publishing now would
/// change. `None` with no version to compare.
fn opening(versions: &[Version]) -> Option<(String, String)> {
    versions.iter().find(|v| v.problem.is_none()).map(|v| (v.number.to_string(), "draft".to_string()))
}

/// `{"versions"}` → `{"from", "to"}`, the comparison the panel opens on, or `null`.
pub fn first_comparison(arg: &str) -> Result<String, String> {
    let p: Panel = serde_json::from_str(arg).map_err(|e| format!("the Studio's request: {e}"))?;
    Ok(opening(&p.versions).map_or(serde_json::Value::Null, |(from, to)| serde_json::json!({ "from": from, "to": to })).to_string())
}

fn side(t: &T, p: &Panel, which: &str, chosen: &str, label: &str) -> String {
    let option = |value: &str, text: &str| format!("<option value=\"{}\"{}>{}</option>", esc(value), if value == chosen { " selected" } else { "" }, esc(text));
    let mut out = format!("<select data-vside=\"{which}\" aria-label=\"{}\">", esc(label));
    for v in p.versions.iter().filter(|v| v.problem.is_none()) {
        let number = v.number.to_string();
        let plain = format!("v{number}");
        let text = if v.label.is_empty() || v.label == plain { plain } else { format!("{plain} · {}", v.label) };
        out.push_str(&option(&number, &text));
    }
    out.push_str(&option("draft", t.draft));
    out + "</select>"
}

/// The panel under the *Versions* button.
pub fn panel(arg: &str) -> Result<String, String> {
    let p: Panel = serde_json::from_str(arg).map_err(|e| format!("the Studio's request: {e}"))?;
    let t = texts(&p.lang);
    let mut out = format!("<h2>{}</h2>", esc(t.versions));
    if !p.error.is_empty() {
        out.push_str(&format!("<p class=\"vbad\" role=\"alert\">{}</p>", esc(&p.error)));
    }
    if p.versions.is_empty() {
        if p.error.is_empty() {
            out.push_str(&format!("<p>{}</p>", esc(t.none)));
        }
        return Ok(out);
    }
    out.push_str("<ul class=\"vlist\">");
    for v in &p.versions {
        out.push_str(&format!("<li><b>v{}</b>", v.number));
        for target in &v.live {
            let word = match target.as_str() {
                "test" => t.test,
                "production" => t.production,
                _ => t.live,
            };
            out.push_str(&format!(" <span class=\"st st-live\">{}</span>", esc(word)));
        }
        if !v.label.is_empty() && v.label != format!("v{}", v.number) {
            out.push_str(&format!(" <span>{}</span>", esc(&v.label)));
        }
        out.push_str(&format!(" <small>{} · {}</small>", esc(&v.author), esc(v.time.replace('T', " ").trim_end_matches('Z'))));
        if !v.notes.is_empty() {
            out.push_str(&format!("<p>{}</p>", esc(&v.notes)));
        }
        if let Some(problem) = &v.problem {
            out.push_str(&format!("<p class=\"vbad\">{}</p>", esc(problem)));
        }
        out.push_str("</li>");
    }
    out.push_str("</ul>");
    if opening(&p.versions).is_none() {
        return Ok(out);
    }
    out.push_str(&format!("<div class=\"vsides\"><b>{}</b>{}<span>{}</span>{}</div>", esc(t.compare), side(t, &p, "from", &p.from, t.compare), esc(t.compare_with), side(t, &p, "to", &p.to, t.compare_with)));
    let Some(differences) = &p.differences else { return Ok(out) };
    if differences.is_empty() {
        out.push_str(&format!("<p class=\"vsame\">{}</p>", esc(t.same)));
        return Ok(out);
    }
    out.push_str("<ul class=\"vdiff\">");
    for d in differences {
        let (class, word) = match d.change.as_str() {
            "added" => ("added", t.added),
            "removed" => ("removed", t.removed),
            _ => ("changed", t.changed),
        };
        out.push_str(&format!("<li><span class=\"vch {class}\">{}</span> {}", esc(word), esc(&about(t, d))));
        if !d.fields.is_empty() {
            out.push_str("<dl>");
            for f in &d.fields {
                let text = |v: &Option<String>| esc(v.as_deref().unwrap_or("—"));
                out.push_str(&format!("<dt>{}</dt><dd>{} → {}</dd>", esc(&f.field), text(&f.from), text(&f.to)));
            }
            out.push_str("</dl>");
        }
        out.push_str("</li>");
    }
    Ok(out + "</ul>")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn versions() -> serde_json::Value {
        json!([
            {"number": 3, "label": "v3", "author": "ana", "time": "2026-12-24T10:00:00Z", "problem": "insight.cins was modified"},
            {"number": 2, "label": "Second <edition>", "notes": "Regions", "author": "rui", "time": "2026-12-23T09:30:00Z", "live": ["development", "test"]},
            {"number": 1, "label": "v1", "author": "ana", "time": "2026-12-22T09:30:00Z", "live": ["production"]},
        ])
    }

    #[test]
    fn the_panel_lists_the_versions_and_what_differs() {
        assert_eq!(first_comparison(&json!({ "versions": versions() }).to_string()).unwrap(), r#"{"from":"2","to":"draft"}"#, "a changed version is not compared");
        assert_eq!(first_comparison(r#"{"versions":[]}"#).unwrap(), "null");
        let differences = json!([
            {"what": "visual", "change": "changed", "id": "v1", "name": "Sales", "page": "Overview", "fields": [{"field": "title", "from": "<b>", "to": null}]},
            {"what": "theme", "change": "added"},
            {"what": "query", "change": "removed", "id": "by_region"},
        ]);
        let html = panel(&json!({"lang": "en", "versions": versions(), "from": "2", "to": "draft", "differences": differences}).to_string()).unwrap();
        for part in [
            "<b>v2</b> <span class=\"st st-live\">live</span> <span class=\"st st-live\">Test</span> <span>Second &lt;edition&gt;</span> <small>rui · 2026-12-23 09:30:00</small><p>Regions</p>",
            "<p class=\"vbad\">insight.cins was modified</p>",
            "<option value=\"2\" selected>v2 · Second &lt;edition&gt;</option><option value=\"1\">v1</option><option value=\"draft\">The draft</option></select><span>with</span>",
            "<option value=\"draft\" selected>The draft</option>",
            "<span class=\"vch changed\">Changed</span> The visual “Sales”, on the page “Overview”<dl><dt>title</dt><dd>&lt;b&gt; → —</dd></dl>",
            "<span class=\"vch added\">Added</span> The theme and the page background",
            "<span class=\"vch removed\">Taken out</span> The query “by_region”",
        ] {
            assert!(html.contains(part), "{part}\n{html}");
        }
        assert!(!html.contains("<option value=\"3\""), "{html}");
        let same = panel(&json!({"lang": "pt", "versions": versions(), "from": "1", "to": "2", "differences": []}).to_string()).unwrap();
        assert!(same.contains("Não há diferenças.") && same.contains(">no ar<"), "{same}");
        assert!(panel(r#"{"lang":"es","versions":[]}"#).unwrap().contains("Aún no hay versiones"));
        assert!(panel(r#"{"lang":"en","versions":[],"error":"<gone>"}"#).unwrap().contains("role=\"alert\">&lt;gone&gt;"));
    }

    /// Every language has every text, and its placeholders.
    #[test]
    fn every_language_has_every_text() {
        let all = |t: &T| {
            [
                t.versions, t.none, t.live, t.test, t.production, t.compare, t.compare_with, t.draft, t.same, t.added, t.removed, t.changed, t.insight, t.theme, t.visual, t.page,
                t.query, t.filter, t.model, t.source, t.reference,
            ]
        };
        for t in [&ES, &PT, &JA, &ZH, &FR] {
            for (text, en) in all(t).iter().zip(all(&EN)) {
                assert!(!text.is_empty());
                assert_eq!(text.matches("{}").count(), en.matches("{}").count(), "{text}");
            }
        }
    }
}
