// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The title bar's *Publish* (spec 117 §9.1): what would stop the draft from being published and what to look at first, the
//! version's label, notes and reason, and then each step with its time. The IDE checks and publishes (`api/validate`,
//! `api/publish`); this only draws them, as the IDE's own *Publish…* does.

use serde::Deserialize;

use crate::{esc, icons};

/// `api/validate`.
#[derive(Debug, Clone, Deserialize)]
struct Checked {
    #[serde(default)]
    errors: Vec<String>,
    #[serde(default)]
    warnings: Vec<String>,
    /// The version the draft is the same as, when nothing changed since it was published.
    #[serde(default)]
    unchanged: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
struct Step {
    step: String,
    ms: u64,
}

/// `api/publish`.
#[derive(Debug, Clone, Deserialize)]
struct Done {
    version: u32,
    #[serde(default)]
    steps: Vec<Step>,
}

/// What the panel shows.
#[derive(Debug, Clone, Deserialize)]
pub struct Panel {
    #[serde(default)]
    lang: String,
    /// `None` while the IDE checks the draft.
    #[serde(default)]
    checked: Option<Checked>,
    #[serde(default)]
    label: String,
    #[serde(default)]
    notes: String,
    #[serde(default)]
    reason: String,
    /// The IDE is publishing.
    #[serde(default)]
    busy: bool,
    #[serde(default)]
    done: Option<Done>,
    #[serde(default)]
    error: String,
}

const CODES: [&str; 6] = ["en", "es", "pt", "ja", "zh", "fr"];

/// As the IDE's *Publish…* says them, in [`CODES`]' order.
const WORDS: &[(&str, [&str; 6])] = &[
    ("publish", ["Publish", "Publicar", "Publicar", "公開", "发布", "Publier"]),
    ("checking", ["Checking the insight and the project…", "Comprobando el insight y el proyecto…", "Verificando o insight e o projeto…", "インサイトとプロジェクトを確認しています…", "正在检查洞察和项目…", "Vérification de l'insight et du projet…"]),
    ("publishing", ["Publishing…", "Publicando…", "Publicando…", "公開しています…", "正在发布…", "Publication…"]),
    ("unchanged", ["Nothing changed since version {} was published.", "Nada ha cambiado desde que se publicó la versión {}.", "Nada mudou desde que a versão {} foi publicada.", "バージョン {} を公開してから変更はありません。", "自发布版本 {} 以来没有任何更改。", "Rien n'a changé depuis la publication de la version {}."]),
    ("errors", ["Fix these before publishing:", "Corrija esto antes de publicar:", "Corrija isto antes de publicar:", "公開する前に次を修正してください：", "发布前请修正以下问题：", "Corrigez ceci avant de publier :"]),
    ("warnings", ["Warnings:", "Avisos:", "Avisos:", "警告：", "警告：", "Avertissements :"]),
    ("label", ["Version label", "Etiqueta de la versión", "Rótulo da versão", "バージョンのラベル", "版本标签", "Libellé de la version"]),
    ("notes", ["Release notes", "Notas de la versión", "Notas da versão", "リリースノート", "发布说明", "Notes de version"]),
    ("reason", ["Reason (kept in the history)", "Motivo (queda en el historial)", "Motivo (fica no histórico)", "理由（履歴に残ります）", "原因（记入历史）", "Raison (conservée dans l'historique)"]),
    ("target", ["The new version goes live in Development.", "La nueva versión queda en vivo en Desarrollo.", "A nova versão entra no ar em Desenvolvimento.", "新しいバージョンが開発環境で公開されます。", "新版本将在开发环境上线。", "La nouvelle version est mise en ligne en Développement."]),
    ("done", ["Version {} is published and live in Development.", "La versión {} está publicada y en vivo en Desarrollo.", "A versão {} foi publicada e está no ar em Desenvolvimento.", "バージョン {} を公開し、開発環境で公開中です。", "版本 {} 已发布并在开发环境上线。", "La version {} est publiée et en ligne en Développement."]),
    ("next", ["A form that shows this insight has it the next time it runs.", "Un formulario que muestra este insight lo tendrá la próxima vez que se ejecute.", "Um formulário que mostra este insight passa a usá-la na próxima execução.", "このインサイトを表示するフォームには、次回の実行時から反映されます。", "显示此洞察的表单将在下次运行时使用它。", "Un formulaire qui affiche cet insight l'aura à sa prochaine exécution."]),
    ("validate", ["Checked", "Comprobado", "Verificado", "確認", "已检查", "Vérifié"]),
    ("regenerate", ["Backend programs generated", "Programas del backend generados", "Programas do backend gerados", "バックエンドのプログラムを生成", "已生成后端程序", "Programmes du backend générés"]),
    ("bundle", ["Web bundle built", "Paquete web creado", "Pacote web gerado", "Web バンドルを作成", "已生成 Web 包", "Paquet web créé"]),
    ("snapshot", ["Version saved", "Versión guardada", "Versão salva", "バージョンを保存", "已保存版本", "Version enregistrée"]),
    ("live pointer", ["Live in Development", "En vivo en Desarrollo", "No ar em Desenvolvimento", "開発環境で公開", "已在开发环境上线", "En ligne en Développement"]),
];

fn word<'a>(lang: &str, key: &'a str) -> &'a str {
    let at = CODES.iter().position(|c| *c == lang).unwrap_or(0);
    WORDS.iter().find(|(k, _)| *k == key).map_or(key, |(_, w)| w[at])
}

/// The panel under the *Publish* button.
pub fn panel(arg: &str) -> Result<String, String> {
    let p: Panel = serde_json::from_str(arg).map_err(|e| format!("the Studio's request: {e}"))?;
    let w = |key| esc(word(&p.lang, key));
    let mut out = format!("<h2>{}</h2>", w("publish"));
    if let Some(d) = &p.done {
        out.push_str(&format!("<p role=\"status\"><b>{}</b></p><ul class=\"psteps\">", w("done").replacen("{}", &d.version.to_string(), 1)));
        for s in &d.steps {
            out.push_str(&format!("<li>{}<span>{}</span> <small>{} ms</small></li>", icons::icon("check"), esc(word(&p.lang, &s.step)), s.ms));
        }
        out.push_str(&format!("</ul><p>{}</p>", w("next")));
        return Ok(out);
    }
    if !p.error.is_empty() {
        out.push_str(&format!("<p class=\"vbad\" role=\"alert\">{}</p>", esc(&p.error)));
    }
    let Some(c) = &p.checked else {
        if p.error.is_empty() {
            out.push_str(&format!("<p role=\"status\">{}</p>", w("checking")));
        }
        return Ok(out);
    };
    if let Some(v) = c.unchanged {
        out.push_str(&format!("<p role=\"status\">{}</p>", w("unchanged").replacen("{}", &v.to_string(), 1)));
        return Ok(out);
    }
    for (key, class, lines) in [("errors", " class=\"vbad\"", &c.errors), ("warnings", "", &c.warnings)] {
        if !lines.is_empty() {
            out.push_str(&format!("<p><b>{}</b></p><ul class=\"pfound\">", w(key)));
            lines.iter().for_each(|l| out.push_str(&format!("<li{class}>{}</li>", esc(l))));
            out.push_str("</ul>");
        }
    }
    let off = if p.busy { " disabled" } else { "" };
    let line = |key: &'static str, value: &str| format!("<label>{}<input type=\"text\" data-pub=\"{key}\" maxlength=\"200\" value=\"{}\"{off}></label>", w(key), esc(value));
    out.push_str(&line("label", &p.label));
    out.push_str(&format!("<label>{}<textarea rows=\"3\" data-pub=\"notes\" maxlength=\"4000\"{off}>{}</textarea></label>", w("notes"), esc(&p.notes)));
    out.push_str(&line("reason", &p.reason));
    let stopped = if p.busy || !c.errors.is_empty() { " disabled" } else { "" };
    out.push_str(&format!(
        "<div class=\"row\"><button type=\"button\" class=\"btn pri\" data-action=\"publish\"{stopped}>{}<span>{}</span></button><span role=\"status\">{}</span></div>",
        icons::icon("publish"),
        w("publish"),
        w(if p.busy { "publishing" } else { "target" })
    ));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn drawn(v: serde_json::Value) -> String {
        panel(&v.to_string()).unwrap()
    }

    #[test]
    fn the_panel_checks_asks_and_says_what_was_done() {
        assert!(drawn(json!({"lang": "en"})).contains("Checking the insight"));
        let ready = drawn(json!({"lang": "en", "checked": {"errors": [], "warnings": ["v01: 3.5:1 <contrast>"]}, "label": "\"Q1\"", "notes": "<b>"}));
        for part in ["<b>Warnings:</b>", "<li>v01: 3.5:1 &lt;contrast&gt;</li>", "value=\"&quot;Q1&quot;\"", ">&lt;b&gt;</textarea>", "data-action=\"publish\">", "goes live in Development"] {
            assert!(ready.contains(part), "{part}\n{ready}");
        }
        // An error stops it, and so does a publish on its way.
        let stopped = drawn(json!({"lang": "pt", "checked": {"errors": ["q-x"]}}));
        assert!(stopped.contains("Corrija isto antes de publicar:") && stopped.contains("<li class=\"vbad\">q-x</li>") && stopped.contains("data-action=\"publish\" disabled>"), "{stopped}");
        let busy = drawn(json!({"lang": "en", "checked": {}, "busy": true}));
        assert!(busy.contains("data-action=\"publish\" disabled>") && busy.contains("data-pub=\"label\" maxlength=\"200\" value=\"\" disabled>") && busy.contains("Publishing…"), "{busy}");
        // Nothing to publish: no form.
        let same = drawn(json!({"lang": "en", "checked": {"unchanged": 3}}));
        assert!(same.contains("Nothing changed since version 3 was published.") && !same.contains("data-action"), "{same}");
        let done = drawn(json!({"lang": "es", "done": {"version": 4, "steps": [{"step": "validate", "ms": 12}, {"step": "live pointer", "ms": 1}]}}));
        assert!(done.contains("La versión 4 está publicada") && done.contains("<span>Comprobado</span> <small>12 ms</small>") && done.contains("En vivo en Desarrollo") && !done.contains("data-action"), "{done}");
        let failed = drawn(json!({"lang": "en", "error": "<gone>"}));
        assert!(failed.contains("role=\"alert\">&lt;gone&gt;") && !failed.contains("Checking"), "{failed}");
    }

    #[test]
    fn every_language_has_every_word() {
        for (key, words) in WORDS {
            for (code, w) in CODES.iter().zip(words) {
                assert!(!w.trim().is_empty(), "{key} in {code}");
                assert_eq!(w.matches("{}").count(), words[0].matches("{}").count(), "{key} in {code}");
            }
        }
        assert_eq!(word("xx", "publish"), "Publish");
    }
}
