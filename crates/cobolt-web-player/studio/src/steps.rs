// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight in three steps** (spec 124 T5, R1–R4): the Studio's modes are the operator's steps, in order:
//! **1 Data** (the project's data sources), **2 Queries** (spec 118's prep flows, the insight's filters beside them)
//! and **3 Visuals** (the page), with **Preview** after them. Each step says in a line what is done there, and what
//! the next step still needs.
//!
//! This module holds the steps' words in the six languages, the step bar's markup, which step an insight opens on,
//! and the Data step's stage: each data source with its columns, and the first rows of the one selected.

use serde_json::Value;

use crate::doc::Doc;
use crate::esc;

/// The steps' words in one language.
pub struct StepTexts {
    pub code: &'static str,
    pub steps: &'static str,
    pub data: &'static str,
    pub queries: &'static str,
    pub visuals: &'static str,
    pub hint_data: &'static str,
    pub hint_queries: &'static str,
    pub hint_visuals: &'static str,
    pub needs_source: &'static str,
    pub needs_query: &'static str,
    pub sources: &'static str,
    pub no_sources: &'static str,
    pub add_in_ide: &'static str,
    pub columns: &'static str,
    pub column: &'static str,
    pub kind: &'static str,
    pub key: &'static str,
    pub sensitivity: &'static str,
    pub first_rows: &'static str,
    pub pick_source: &'static str,
    pub used: &'static str,
    pub use_it: &'static str,
    pub stop_using: &'static str,
    pub from_source: &'static str,
    pub blank: &'static str,
    pub new_query: &'static str,
    pub no_queries: &'static str,
}

impl StepTexts {
    pub fn of(code: &str) -> &'static StepTexts {
        match code {
            "es" => &ES,
            "pt" => &PT,
            "ja" => &JA,
            "zh" => &ZH,
            "fr" => &FR,
            _ => &EN,
        }
    }

    /// Every string, for the test that holds each language to having all of them.
    pub fn all(&self) -> [&'static str; 26] {
        [
            self.steps,
            self.data,
            self.queries,
            self.visuals,
            self.hint_data,
            self.hint_queries,
            self.hint_visuals,
            self.needs_source,
            self.needs_query,
            self.sources,
            self.no_sources,
            self.add_in_ide,
            self.columns,
            self.column,
            self.kind,
            self.key,
            self.sensitivity,
            self.first_rows,
            self.pick_source,
            self.used,
            self.use_it,
            self.stop_using,
            self.from_source,
            self.blank,
            self.new_query,
            self.no_queries,
        ]
    }
}

pub const LANGS: [&StepTexts; 6] = [&EN, &ES, &PT, &JA, &ZH, &FR];

static EN: StepTexts = StepTexts {
    code: "en",
    steps: "Steps",
    data: "Data",
    queries: "Queries",
    visuals: "Visuals",
    hint_data: "The data sources your queries read. Select one to see its columns and first rows.",
    hint_queries: "Build queries from the data sources: join, filter, calculate. Use the ones this insight needs.",
    hint_visuals: "Pick a query on the left, then add visuals: their wells show that query's fields.",
    needs_source: "Add a data source first: the next steps read it.",
    needs_query: "Use a query in this insight first: its visuals read queries.",
    sources: "Data sources",
    no_sources: "No data source yet.",
    add_in_ide: "Add data sources in the IDE: the + of Data Sources under Visual Insights. New SQL connections are made there too, where their passwords are kept.",
    columns: "Columns",
    column: "Column",
    kind: "Type",
    key: "Key",
    sensitivity: "Sensitivity",
    first_rows: "First rows",
    pick_source: "Select a data source to see its columns and first rows.",
    used: "Used by this insight",
    use_it: "Use in this insight",
    stop_using: "Stop using",
    from_source: "of the data source…",
    blank: "Start blank",
    new_query: "New query",
    no_queries: "No query yet. A query reads your data sources: pick one on the left, name the query, and press New query. Its result is a table this insight’s visuals read.",
};

static ES: StepTexts = StepTexts {
    code: "es",
    steps: "Pasos",
    data: "Datos",
    queries: "Consultas",
    visuals: "Visuales",
    hint_data: "Las fuentes de datos que leen sus consultas. Seleccione una para ver sus columnas y primeras filas.",
    hint_queries: "Cree consultas a partir de las fuentes de datos: combine, filtre, calcule. Use las que este insight necesita.",
    hint_visuals: "Elija una consulta a la izquierda y agregue visuales: sus campos muestran los de esa consulta.",
    needs_source: "Agregue primero una fuente de datos: los pasos siguientes la leen.",
    needs_query: "Use primero una consulta en este insight: sus visuales leen consultas.",
    sources: "Fuentes de datos",
    no_sources: "Aún no hay fuentes de datos.",
    add_in_ide: "Agregue fuentes de datos en el IDE: el + de Fuentes de datos en Visual Insights. Las nuevas conexiones SQL también se crean allí, donde se guardan sus contraseñas.",
    columns: "Columnas",
    column: "Columna",
    kind: "Tipo",
    key: "Clave",
    sensitivity: "Sensibilidad",
    first_rows: "Primeras filas",
    pick_source: "Seleccione una fuente de datos para ver sus columnas y primeras filas.",
    used: "Usada por este insight",
    use_it: "Usar en este insight",
    stop_using: "Dejar de usar",
    from_source: "de la fuente de datos…",
    blank: "Empezar en blanco",
    new_query: "Nueva consulta",
    no_queries: "Aún no hay consultas. Una consulta lee sus fuentes de datos: elija una a la izquierda, nombre la consulta y pulse Nueva consulta. Su resultado es una tabla que leen los visuales de este insight.",
};

static PT: StepTexts = StepTexts {
    code: "pt",
    steps: "Etapas",
    data: "Dados",
    queries: "Consultas",
    visuals: "Visuais",
    hint_data: "As fontes de dados que suas consultas leem. Selecione uma para ver suas colunas e primeiras linhas.",
    hint_queries: "Monte consultas a partir das fontes de dados: junte, filtre, calcule. Use as que este insight precisa.",
    hint_visuals: "Escolha uma consulta à esquerda e adicione visuais: seus campos mostram os dessa consulta.",
    needs_source: "Adicione primeiro uma fonte de dados: as próximas etapas a leem.",
    needs_query: "Use primeiro uma consulta neste insight: seus visuais leem consultas.",
    sources: "Fontes de dados",
    no_sources: "Ainda não há fonte de dados.",
    add_in_ide: "Adicione fontes de dados no IDE: o + de Fontes de dados em Visual Insights. Novas conexões SQL também são criadas lá, onde ficam suas senhas.",
    columns: "Colunas",
    column: "Coluna",
    kind: "Tipo",
    key: "Chave",
    sensitivity: "Sensibilidade",
    first_rows: "Primeiras linhas",
    pick_source: "Selecione uma fonte de dados para ver suas colunas e primeiras linhas.",
    used: "Usada por este insight",
    use_it: "Usar neste insight",
    stop_using: "Deixar de usar",
    from_source: "da fonte de dados…",
    blank: "Começar em branco",
    new_query: "Nova consulta",
    no_queries: "Ainda não há consultas. Uma consulta lê suas fontes de dados: escolha uma à esquerda, dê um nome à consulta e clique em Nova consulta. O resultado é uma tabela que os visuais deste insight leem.",
};

static JA: StepTexts = StepTexts {
    code: "ja",
    steps: "ステップ",
    data: "データ",
    queries: "クエリ",
    visuals: "ビジュアル",
    hint_data: "クエリが読むデータソースです。選択すると列と先頭の行が表示されます。",
    hint_queries: "データソースからクエリを作成します（結合、フィルター、計算）。このインサイトに必要なものを使います。",
    hint_visuals: "左でクエリを選んでからビジュアルを追加します。フィールドにはそのクエリの項目が表示されます。",
    needs_source: "まずデータソースを追加してください。次のステップはそれを読みます。",
    needs_query: "まずこのインサイトでクエリを使ってください。ビジュアルはクエリを読みます。",
    sources: "データソース",
    no_sources: "データソースはまだありません。",
    add_in_ide: "データソースは IDE で追加します（Visual Insights の「データソース」の +）。新しい SQL 接続もそこで作成し、パスワードもそこに保管されます。",
    columns: "列",
    column: "列",
    kind: "型",
    key: "キー",
    sensitivity: "機密度",
    first_rows: "先頭の行",
    pick_source: "データソースを選択すると、列と先頭の行が表示されます。",
    used: "このインサイトで使用中",
    use_it: "このインサイトで使う",
    stop_using: "使用をやめる",
    from_source: "データソースから…",
    blank: "空から始める",
    new_query: "新しいクエリ",
    no_queries: "クエリはまだありません。クエリはデータソースを読みます。左で選び、名前を付けて「新しいクエリ」を押してください。その結果はこのインサイトのビジュアルが読む表です。",
};

static ZH: StepTexts = StepTexts {
    code: "zh",
    steps: "步骤",
    data: "数据",
    queries: "查询",
    visuals: "可视化",
    hint_data: "查询所读取的数据源。选择一个即可查看其列和前几行。",
    hint_queries: "从数据源构建查询：连接、筛选、计算。使用此洞察需要的查询。",
    hint_visuals: "在左侧选择一个查询，然后添加可视化：其字段栏显示该查询的字段。",
    needs_source: "请先添加数据源：后续步骤会读取它。",
    needs_query: "请先在此洞察中使用一个查询：其可视化读取查询。",
    sources: "数据源",
    no_sources: "还没有数据源。",
    add_in_ide: "请在 IDE 中添加数据源：Visual Insights 下“数据源”的 +。新的 SQL 连接也在那里创建，其密码保存在那里。",
    columns: "列",
    column: "列",
    kind: "类型",
    key: "键",
    sensitivity: "敏感度",
    first_rows: "前几行",
    pick_source: "选择一个数据源以查看其列和前几行。",
    used: "此洞察正在使用",
    use_it: "在此洞察中使用",
    stop_using: "停止使用",
    from_source: "来自数据源…",
    blank: "从空白开始",
    new_query: "新建查询",
    no_queries: "还没有查询。查询读取您的数据源：在左侧选择一个，为查询命名，然后点击“新建查询”。其结果是此洞察的可视化读取的表。",
};

static FR: StepTexts = StepTexts {
    code: "fr",
    steps: "Étapes",
    data: "Données",
    queries: "Requêtes",
    visuals: "Visuels",
    hint_data: "Les sources de données que lisent vos requêtes. Sélectionnez-en une pour voir ses colonnes et ses premières lignes.",
    hint_queries: "Construisez des requêtes à partir des sources : jointure, filtre, calcul. Utilisez celles dont cet insight a besoin.",
    hint_visuals: "Choisissez une requête à gauche, puis ajoutez des visuels : leurs champs montrent ceux de cette requête.",
    needs_source: "Ajoutez d'abord une source de données : les étapes suivantes la lisent.",
    needs_query: "Utilisez d'abord une requête dans cet insight : ses visuels lisent des requêtes.",
    sources: "Sources de données",
    no_sources: "Aucune source de données pour l'instant.",
    add_in_ide: "Ajoutez des sources de données dans l'IDE : le + de Sources de données sous Visual Insights. Les nouvelles connexions SQL s'y créent aussi, là où leurs mots de passe sont gardés.",
    columns: "Colonnes",
    column: "Colonne",
    kind: "Type",
    key: "Clé",
    sensitivity: "Sensibilité",
    first_rows: "Premières lignes",
    pick_source: "Sélectionnez une source de données pour voir ses colonnes et ses premières lignes.",
    used: "Utilisée par cet insight",
    use_it: "Utiliser dans cet insight",
    stop_using: "Ne plus utiliser",
    from_source: "de la source de données…",
    blank: "Partir de zéro",
    new_query: "Nouvelle requête",
    no_queries: "Aucune requête pour l’instant. Une requête lit vos sources de données : choisissez-en une à gauche, nommez la requête et cliquez sur Nouvelle requête. Son résultat est une table que lisent les visuels de cet insight.",
};

/// The step an insight opens on (R2): Data while the project has no data source, Queries while an insight on no
/// model uses no query, else Visuals (`sources`, `data` or `design`, the modes' ids).
pub fn opening(doc: &Doc) -> &'static str {
    if doc.sources.is_empty() {
        "sources"
    } else if doc.insight.queries.is_empty() && doc.insight.model.is_none() {
        "data"
    } else {
        "design"
    }
}

/// The step bar: *1 Data · 2 Queries · 3 Visuals*, then Preview (`preview` is the Studio's word for it). The mode ids
/// stay those the page knows: `sources`, `data` (the prep flows), `design` (the page) and `preview`.
pub fn bar(t: &StepTexts, preview: &str, on: &str) -> String {
    let mut out = format!("<div class=\"seg modes steps\" role=\"group\" aria-label=\"{}\">", esc(t.steps));
    for (n, (id, name, hint)) in [("sources", t.data, t.hint_data), ("data", t.queries, t.hint_queries), ("design", t.visuals, t.hint_visuals)].into_iter().enumerate() {
        out.push_str(&format!(
            "<button type=\"button\" class=\"step{}\" data-mode=\"{id}\" aria-pressed=\"{}\" title=\"{}\"><i aria-hidden=\"true\">{}</i>{}</button>",
            if id == on { " on" } else { "" },
            id == on,
            esc(hint),
            n + 1,
            esc(name)
        ));
    }
    out.push_str(&format!(
        "<button type=\"button\" data-mode=\"preview\" aria-pressed=\"{}\"{}>{}</button></div>",
        on == "preview",
        if on == "preview" { " class=\"on\"" } else { "" },
        esc(preview)
    ));
    out
}

/// What the step `on` says in its line, and what the next step still needs: `(hint, needs)`.
pub fn hint(doc: &Doc, on: &str, t: &StepTexts) -> (&'static str, Option<&'static str>) {
    match on {
        "sources" => (t.hint_data, doc.sources.is_empty().then_some(t.needs_source)),
        "data" => (t.hint_queries, (doc.insight.queries.is_empty() && doc.insight.model.is_none()).then_some(t.needs_query)),
        _ => (t.hint_visuals, None),
    }
}

/// The Data step's stage for `doc`: the line of the step, the data sources on the left, and on the right the
/// selected one's columns and, when `sample` (an `api/sample` answer) is given, its first rows.
pub fn sources_stage(doc: &Doc, selected: Option<&str>, sample: Option<&Value>, t: &StepTexts) -> String {
    let (line, needs) = hint(doc, "sources", t);
    let mut out = format!("<div class=\"smain\"><p class=\"shint\">{}</p>", esc(line));
    if let Some(n) = needs {
        out.push_str(&format!("<p class=\"sneeds\">{}</p>", esc(n)));
    }
    out.push_str(&format!("<div class=\"sbody\"><aside class=\"sleft glass\" aria-label=\"{0}\"><h3>{0}</h3><ul class=\"slist\">", esc(t.sources)));
    let shown = selected.and_then(|s| doc.sources.iter().find(|d| d.table.name.eq_ignore_ascii_case(s)));
    for d in &doc.sources {
        let on = shown.is_some_and(|s| s.name == d.name);
        out.push_str(&format!(
            "<li><button type=\"button\" class=\"spick{}\" data-source-table=\"{}\" aria-pressed=\"{on}\"><b>{}</b><small>{} · {}</small></button></li>",
            if on { " on" } else { "" },
            esc(&d.table.name),
            esc(&d.name),
            esc(&format!("{:?}", d.kind).to_ascii_lowercase()),
            esc(&d.table.name)
        ));
    }
    out.push_str("</ul>");
    if doc.sources.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_sources)));
    }
    out.push_str(&format!("<p class=\"fnote\">{}</p></aside><section class=\"sstage glass\">", esc(t.add_in_ide)));
    match shown {
        None => out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.pick_source))),
        Some(d) => {
            out.push_str(&format!("<h3>{} <small>{}</small></h3><h4>{}</h4><table class=\"scols\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>", esc(&d.name), esc(&d.table.name), esc(t.columns), esc(t.column), esc(t.kind), esc(t.key), esc(t.sensitivity)));
            for c in d.table.columns.iter().filter(|c| !c.hidden) {
                let key = d.table.keys.iter().any(|k| k.eq_ignore_ascii_case(&c.name));
                out.push_str(&format!(
                    "<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td></tr>",
                    esc(&c.name),
                    esc(&format!("{:?}", c.kind).to_ascii_lowercase()),
                    if key { "✓" } else { "" },
                    esc(&c.sensitivity.map(|s| format!("{s:?}").to_ascii_lowercase()).unwrap_or_default())
                ));
            }
            out.push_str("</tbody></table>");
            if let Some(e) = sample.and_then(|s| s["error"].as_str()) {
                out.push_str(&format!("<p class=\"problem\">{}</p>", esc(e)));
            } else if let Some(s) = sample {
                out.push_str(&format!("<h4>{}</h4><div class=\"ssample\"><table><thead><tr>", esc(t.first_rows)));
                for c in s["columns"].as_array().map(Vec::as_slice).unwrap_or(&[]) {
                    out.push_str(&format!("<th>{}</th>", esc(c.as_str().or_else(|| c["name"].as_str()).unwrap_or_default())));
                }
                out.push_str("</tr></thead><tbody>");
                for r in s["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]).iter().take(20) {
                    out.push_str("<tr>");
                    for v in r.as_array().map(Vec::as_slice).unwrap_or(&[]) {
                        let text = match v {
                            Value::Null => String::new(),
                            Value::String(s) => s.clone(),
                            other => other.to_string(),
                        };
                        out.push_str(&format!("<td>{}</td>", esc(&text)));
                    }
                    out.push_str("</tr>");
                }
                out.push_str("</tbody></table></div>");
            }
        }
    }
    out.push_str("</section></div></div>");
    out
}
