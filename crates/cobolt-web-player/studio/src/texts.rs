// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The Studio's texts in the IDE's six languages (spec 117 T32). Product names (*Visual Insight
//! Studio*) stay English.

/// The languages, by the IDE's codes.
pub const CODES: &[&str] = &["en", "es", "pt", "ja", "zh", "fr"];

pub struct Texts {
    pub code: &'static str,
    pub title: &'static str,
    pub data: &'static str,
    pub visuals: &'static str,
    pub canvas: &'static str,
    pub format: &'static str,
    pub query: &'static str,
    pub theme: &'static str,
    pub choose: &'static str,
    pub no_insights: &'static str,
    pub read_only: &'static str,
    pub live: &'static str,
    pub created: &'static str,
    pub edited: &'static str,
    pub published: &'static str,
    pub archived: &'static str,
    pub removed: &'static str,
}

impl Texts {
    /// The texts of `code`; English for a code the Studio does not know.
    pub fn of(code: &str) -> &'static Texts {
        match code {
            "es" => &ES,
            "pt" => &PT,
            "ja" => &JA,
            "zh" => &ZH,
            "fr" => &FR,
            _ => &EN,
        }
    }

    /// A state's name (`published` → *Published*).
    pub fn state(&self, state: &str) -> &'static str {
        match state {
            "edited" => self.edited,
            "published" => self.published,
            "archived" => self.archived,
            "removed" => self.removed,
            _ => self.created,
        }
    }

    pub fn all(&self) -> [&'static str; 16] {
        [
            self.title,
            self.data,
            self.visuals,
            self.canvas,
            self.format,
            self.query,
            self.theme,
            self.choose,
            self.no_insights,
            self.read_only,
            self.live,
            self.created,
            self.edited,
            self.published,
            self.archived,
            self.removed,
        ]
    }
}

const TITLE: &str = "Visual Insight Studio";

static EN: Texts = Texts {
    code: "en",
    title: TITLE,
    data: "Data",
    visuals: "Visuals",
    canvas: "Page",
    format: "Format",
    query: "Query",
    theme: "Theme",
    choose: "Choose an insight",
    no_insights: "This project has no insight yet.",
    read_only: "Read only",
    live: "live",
    created: "Created",
    edited: "Edited",
    published: "Published",
    archived: "Archived",
    removed: "Removed",
};

static ES: Texts = Texts {
    code: "es",
    title: TITLE,
    data: "Datos",
    visuals: "Visualizaciones",
    canvas: "Página",
    format: "Formato",
    query: "Consulta",
    theme: "Tema",
    choose: "Elija un insight",
    no_insights: "Este proyecto aún no tiene insights.",
    read_only: "Solo lectura",
    live: "en vivo",
    created: "Creado",
    edited: "Editado",
    published: "Publicado",
    archived: "Archivado",
    removed: "Quitado",
};

static PT: Texts = Texts {
    code: "pt",
    title: TITLE,
    data: "Dados",
    visuals: "Visuais",
    canvas: "Página",
    format: "Formato",
    query: "Consulta",
    theme: "Tema",
    choose: "Escolha um insight",
    no_insights: "Este projeto ainda não tem insight.",
    read_only: "Somente leitura",
    live: "no ar",
    created: "Criado",
    edited: "Editado",
    published: "Publicado",
    archived: "Arquivado",
    removed: "Removido",
};

static JA: Texts = Texts {
    code: "ja",
    title: TITLE,
    data: "データ",
    visuals: "ビジュアル",
    canvas: "ページ",
    format: "書式",
    query: "クエリ",
    theme: "テーマ",
    choose: "インサイトを選択",
    no_insights: "このプロジェクトにはまだインサイトがありません。",
    read_only: "読み取り専用",
    live: "公開中",
    created: "作成済み",
    edited: "編集中",
    published: "公開済み",
    archived: "アーカイブ済み",
    removed: "削除済み",
};

static ZH: Texts = Texts {
    code: "zh",
    title: TITLE,
    data: "数据",
    visuals: "视觉对象",
    canvas: "页面",
    format: "格式",
    query: "查询",
    theme: "主题",
    choose: "选择一个洞察",
    no_insights: "此项目还没有洞察。",
    read_only: "只读",
    live: "在线",
    created: "已创建",
    edited: "已编辑",
    published: "已发布",
    archived: "已归档",
    removed: "已移除",
};

static FR: Texts = Texts {
    code: "fr",
    title: TITLE,
    data: "Données",
    visuals: "Visuels",
    canvas: "Page",
    format: "Format",
    query: "Requête",
    theme: "Thème",
    choose: "Choisissez un insight",
    no_insights: "Ce projet n'a pas encore d'insight.",
    read_only: "Lecture seule",
    live: "en ligne",
    created: "Créé",
    edited: "Modifié",
    published: "Publié",
    archived: "Archivé",
    removed: "Retiré",
};
