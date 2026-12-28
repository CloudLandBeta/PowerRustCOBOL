// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **An insight in three steps** (spec 124 T5, R1–R4): the Studio's modes are the operator's steps, in order:
//! **1 Sources** (the project's data sources), **2 Queries** (spec 118's prep flows)
//! and **3 Design** (the page), with **Preview** after them. Each step says in a line what is done there, and what
//! the next step still needs.
//!
//! This module holds the steps' words in the six languages, the step bar's markup, which step an insight opens on,
//! and the Sources step's stage: each data source with its columns, and the first rows of the one selected, with **Add
//! data source** (T6), which walks a connection or file, its tables, a look and *Add*.

use cobolt_insight::files::FileKind;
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
    pub add_source: &'static str,
    pub sql_connections: &'static str,
    pub indexed_files: &'static str,
    pub indexed_file: &'static str,
    pub csv_files: &'static str,
    pub no_connections: &'static str,
    pub no_indexed: &'static str,
    pub no_csv: &'static str,
    pub documents: &'static str,
    pub no_documents: &'static str,
    pub services: &'static str,
    pub no_services: &'static str,
    pub service_path: &'static str,
    pub service_note: &'static str,
    pub read_service: &'static str,
    pub stores: &'static str,
    pub no_stores: &'static str,
    pub store_note: &'static str,
    pub programs: &'static str,
    pub program: &'static str,
    pub no_programs: &'static str,
    pub choose_place: &'static str,
    pub tables_in: &'static str,
    pub select_all: &'static str,
    pub tick_note: &'static str,
    pub read_by: &'static str,
    pub add_none: &'static str,
    pub add_one: &'static str,
    pub add_many: &'static str,
    pub cancel: &'static str,
    pub reading: &'static str,
    pub separator: &'static str,
    pub header: &'static str,
    pub type_text: &'static str,
    pub type_integer: &'static str,
    pub type_decimal: &'static str,
    pub type_date: &'static str,
    pub type_boolean: &'static str,
    pub sens_none: &'static str,
    pub sens_internal: &'static str,
    pub sens_personal: &'static str,
    pub sens_special: &'static str,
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
    pub fn all(&self) -> [&'static str; 68] {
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
            self.add_source,
            self.sql_connections,
            self.indexed_files,
            self.indexed_file,
            self.csv_files,
            self.no_connections,
            self.no_indexed,
            self.no_csv,
            self.documents,
            self.no_documents,
            self.services,
            self.no_services,
            self.service_path,
            self.service_note,
            self.read_service,
            self.stores,
            self.no_stores,
            self.store_note,
            self.programs,
            self.program,
            self.no_programs,
            self.choose_place,
            self.tables_in,
            self.select_all,
            self.tick_note,
            self.read_by,
            self.add_none,
            self.add_one,
            self.add_many,
            self.cancel,
            self.reading,
            self.separator,
            self.header,
            self.type_text,
            self.type_integer,
            self.type_decimal,
            self.type_date,
            self.type_boolean,
            self.sens_none,
            self.sens_internal,
            self.sens_personal,
            self.sens_special,
        ]
    }
}

pub const LANGS: [&StepTexts; 6] = [&EN, &ES, &PT, &JA, &ZH, &FR];

static EN: StepTexts = StepTexts {
    code: "en",
    steps: "Steps",
    data: "Sources",
    queries: "Queries",
    visuals: "Design",
    hint_data: "The data sources your queries read. Select one to see its columns and first rows.",
    hint_queries: "Build queries from the data sources: join, filter, calculate. Use the ones this insight needs.",
    hint_visuals: "Choose a query and its fields in Data, order them in Field wells, then pick a visual and its style.",
    needs_source: "Add a data source first: the next steps read it.",
    needs_query: "Use a query in this insight first: its visuals read queries.",
    sources: "Data sources",
    no_sources: "No data source yet.",
    add_in_ide: "A new SQL connection is made in the IDE, under SQL Connections, where its password is kept.",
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
    add_source: "Add data source",
    sql_connections: "SQL Connections",
    indexed_files: "Indexed files",
    indexed_file: "Indexed file",
    csv_files: "CSV files",
    no_connections: "The project has no SQL connection yet.",
    no_indexed: "The project has no indexed file (.cidx).",
    no_csv: "The project has no CSV file. Put one in its data folder.",
    documents: "JSON, Excel and Parquet files",
    no_documents: "The project has no Excel workbook, no Parquet file and no JSON file in a data folder.",
    services: "REST services",
    no_services: "The project has no REST connection: add one in the IDE, in Settings ▸ Integrations.",
    service_path: "Path",
    service_note: "What follows the connection's address, such as /orders?status=open. The service is asked with GET and answers with JSON.",
    read_service: "Read",
    stores: "Files on Amazon S3",
    no_stores: "The project has no AWS connection: add one in the IDE, in Settings ▸ Integrations.",
    store_note: "One file of a bucket, CSV, JSON, Excel or Parquet, such as s3://sales/2026/orders.csv. It is asked for with the connection's AWS profile and region.",
    programs: "COBOL programs",
    program: "COBOL program",
    no_programs: "The Backend has no data program: one in backend/src that takes INSIGHT-REQUEST and INSIGHT-RESULT.",
    choose_place: "Choose where the tables come from: one of the project's SQL connections, indexed files, CSV files, JSON, Excel and Parquet files, REST services, files on Amazon S3 or data programs.",
    tables_in: "Tables in {}",
    select_all: "Select all",
    tick_note: "Tick the tables to add. Each becomes a data source with every column, typed and keyed as the source declares.",
    read_by: "already read by {}",
    add_none: "Add tables",
    add_one: "Add 1 table",
    add_many: "Add {} tables",
    cancel: "Cancel",
    reading: "Reading…",
    separator: "Separator",
    header: "First line names the columns",
    type_text: "Text",
    type_integer: "Integer",
    type_decimal: "Decimal",
    type_date: "Date",
    type_boolean: "Yes/No",
    sens_none: "None",
    sens_internal: "Internal",
    sens_personal: "Personal",
    sens_special: "Special",
};

static ES: StepTexts = StepTexts {
    code: "es",
    steps: "Pasos",
    data: "Fuentes",
    queries: "Consultas",
    visuals: "Diseño",
    hint_data: "Las fuentes de datos que leen sus consultas. Seleccione una para ver sus columnas y primeras filas.",
    hint_queries: "Cree consultas a partir de las fuentes de datos: combine, filtre, calcule. Use las que este insight necesita.",
    hint_visuals: "Elija una consulta y sus campos en Datos, ordénelos en Casillas de campos y luego elija un visual y su estilo.",
    needs_source: "Agregue primero una fuente de datos: los pasos siguientes la leen.",
    needs_query: "Use primero una consulta en este insight: sus visuales leen consultas.",
    sources: "Fuentes de datos",
    no_sources: "Aún no hay fuentes de datos.",
    add_in_ide: "Una conexión SQL nueva se crea en el IDE, en Conexiones SQL, donde se guarda su contraseña.",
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
    add_source: "Agregar fuente de datos",
    sql_connections: "Conexiones SQL",
    indexed_files: "Archivos indexados",
    indexed_file: "Archivo indexado",
    csv_files: "Archivos CSV",
    no_connections: "El proyecto aún no tiene conexiones SQL.",
    no_indexed: "El proyecto no tiene archivos indexados (.cidx).",
    no_csv: "El proyecto no tiene archivos CSV. Coloque uno en su carpeta data.",
    documents: "Archivos JSON, Excel y Parquet",
    no_documents: "El proyecto no tiene libros de Excel, archivos Parquet ni archivos JSON en una carpeta data.",
    services: "Servicios REST",
    no_services: "El proyecto no tiene conexiones REST: añada una en el IDE, en Configuración ▸ Integraciones.",
    service_path: "Ruta",
    service_note: "Lo que sigue a la dirección de la conexión, como /orders?status=open. El servicio se consulta con GET y responde con JSON.",
    read_service: "Leer",
    stores: "Archivos en Amazon S3",
    no_stores: "El proyecto no tiene conexiones de AWS: añada una en el IDE, en Configuración ▸ Integraciones.",
    store_note: "Un archivo de un bucket, CSV, JSON, Excel o Parquet, como s3://sales/2026/orders.csv. Se solicita con el perfil y la región de AWS de la conexión.",
    programs: "Programas COBOL",
    program: "Programa COBOL",
    no_programs: "El Backend no tiene programas de datos: uno en backend/src que reciba INSIGHT-REQUEST e INSIGHT-RESULT.",
    choose_place: "Elija de dónde vienen las tablas: una de las conexiones SQL, archivos indexados, archivos CSV, JSON, Excel y Parquet, servicios REST, archivos en Amazon S3 o programas de datos del proyecto.",
    tables_in: "Tablas de {}",
    select_all: "Seleccionar todo",
    tick_note: "Marque las tablas que quiere agregar. Cada una se convierte en una fuente de datos con todas sus columnas, con los tipos y claves que declara el origen.",
    read_by: "ya la lee {}",
    add_none: "Agregar tablas",
    add_one: "Agregar 1 tabla",
    add_many: "Agregar {} tablas",
    cancel: "Cancelar",
    reading: "Leyendo…",
    separator: "Separador",
    header: "La primera línea nombra las columnas",
    type_text: "Texto",
    type_integer: "Entero",
    type_decimal: "Decimal",
    type_date: "Fecha",
    type_boolean: "Sí/No",
    sens_none: "Ninguna",
    sens_internal: "Interna",
    sens_personal: "Personal",
    sens_special: "Especial",
};

static PT: StepTexts = StepTexts {
    code: "pt",
    steps: "Etapas",
    data: "Fontes",
    queries: "Consultas",
    visuals: "Desenho",
    hint_data: "As fontes de dados que suas consultas leem. Selecione uma para ver suas colunas e primeiras linhas.",
    hint_queries: "Monte consultas a partir das fontes de dados: junte, filtre, calcule. Use as que este insight precisa.",
    hint_visuals: "Escolha uma consulta e seus campos em Dados, ordene em Áreas de campos e depois escolha um visual e o estilo dele.",
    needs_source: "Adicione primeiro uma fonte de dados: as próximas etapas a leem.",
    needs_query: "Use primeiro uma consulta neste insight: seus visuais leem consultas.",
    sources: "Fontes de dados",
    no_sources: "Ainda não há fonte de dados.",
    add_in_ide: "Uma nova conexão SQL é criada no IDE, em Conexões SQL, onde fica a senha.",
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
    add_source: "Adicionar fonte de dados",
    sql_connections: "Conexões SQL",
    indexed_files: "Arquivos indexados",
    indexed_file: "Arquivo indexado",
    csv_files: "Arquivos CSV",
    no_connections: "O projeto ainda não tem conexão SQL.",
    no_indexed: "O projeto não tem arquivo indexado (.cidx).",
    no_csv: "O projeto não tem arquivo CSV. Coloque um na pasta data.",
    documents: "Arquivos JSON, Excel e Parquet",
    no_documents: "O projeto não tem planilha do Excel, arquivo Parquet nem arquivo JSON em uma pasta data.",
    services: "Serviços REST",
    no_services: "O projeto não tem conexão REST: adicione uma no IDE, em Configurações ▸ Integrações.",
    service_path: "Caminho",
    service_note: "O que vem depois do endereço da conexão, como /orders?status=open. O serviço é consultado com GET e responde com JSON.",
    read_service: "Ler",
    stores: "Arquivos no Amazon S3",
    no_stores: "O projeto não tem conexão AWS: adicione uma no IDE, em Configurações ▸ Integrações.",
    store_note: "Um arquivo de um bucket, CSV, JSON, Excel ou Parquet, como s3://sales/2026/orders.csv. Ele é pedido com o perfil e a região da AWS da conexão.",
    programs: "Programas COBOL",
    program: "Programa COBOL",
    no_programs: "O Backend não tem programa de dados: um em backend/src que receba INSIGHT-REQUEST e INSIGHT-RESULT.",
    choose_place: "Escolha de onde vêm as tabelas: uma das conexões SQL, arquivos indexados, arquivos CSV, JSON, Excel e Parquet, serviços REST, arquivos no Amazon S3 ou programas de dados do projeto.",
    tables_in: "Tabelas de {}",
    select_all: "Selecionar tudo",
    tick_note: "Marque as tabelas que quer adicionar. Cada uma vira uma fonte de dados com todas as colunas, com os tipos e as chaves que a origem declara.",
    read_by: "já lida por {}",
    add_none: "Adicionar tabelas",
    add_one: "Adicionar 1 tabela",
    add_many: "Adicionar {} tabelas",
    cancel: "Cancelar",
    reading: "Lendo…",
    separator: "Separador",
    header: "A primeira linha nomeia as colunas",
    type_text: "Texto",
    type_integer: "Inteiro",
    type_decimal: "Decimal",
    type_date: "Data",
    type_boolean: "Sim/Não",
    sens_none: "Nenhuma",
    sens_internal: "Interna",
    sens_personal: "Pessoal",
    sens_special: "Especial",
};

static JA: StepTexts = StepTexts {
    code: "ja",
    steps: "ステップ",
    data: "ソース",
    queries: "クエリ",
    visuals: "デザイン",
    hint_data: "クエリが読むデータソースです。選択すると列と先頭の行が表示されます。",
    hint_queries: "データソースからクエリを作成します（結合、フィルター、計算）。このインサイトに必要なものを使います。",
    hint_visuals: "［データ］でクエリとフィールドを選び、［フィールドウェル］で並べてから、ビジュアルとスタイルを選びます。",
    needs_source: "まずデータソースを追加してください。次のステップはそれを読みます。",
    needs_query: "まずこのインサイトでクエリを使ってください。ビジュアルはクエリを読みます。",
    sources: "データソース",
    no_sources: "データソースはまだありません。",
    add_in_ide: "新しい SQL 接続は IDE の「SQL 接続」で作成します。パスワードもそこに保管されます。",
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
    add_source: "データソースを追加",
    sql_connections: "SQL 接続",
    indexed_files: "索引ファイル",
    indexed_file: "索引ファイル",
    csv_files: "CSV ファイル",
    no_connections: "プロジェクトにはまだ SQL 接続がありません。",
    no_indexed: "プロジェクトに索引ファイル（.cidx）がありません。",
    no_csv: "プロジェクトに CSV ファイルがありません。data フォルダーに置いてください。",
    documents: "JSON・Excel・Parquet ファイル",
    no_documents: "プロジェクトに Excel ブックも、Parquet ファイルも、data フォルダーの JSON ファイルもありません。",
    services: "REST サービス",
    no_services: "プロジェクトに REST 接続がありません。IDE の「設定」▸「統合」で追加してください。",
    service_path: "パス",
    service_note: "接続のアドレスに続く部分です（例: /orders?status=open）。サービスは GET で呼び出され、JSON で応答します。",
    read_service: "読み込む",
    stores: "Amazon S3 のファイル",
    no_stores: "プロジェクトに AWS 接続がありません。IDE の「設定」▸「統合」で追加してください。",
    store_note: "バケット内の 1 つのファイル（CSV、JSON、Excel、Parquet）です（例: s3://sales/2026/orders.csv）。接続の AWS プロファイルとリージョンで取得します。",
    programs: "COBOL プログラム",
    program: "COBOL プログラム",
    no_programs: "バックエンドにデータプログラムがありません。INSIGHT-REQUEST と INSIGHT-RESULT を受け取るプログラムを backend/src に置いてください。",
    choose_place: "表の取得元を選んでください。プロジェクトの SQL 接続、索引ファイル、CSV ファイル、JSON・Excel・Parquet ファイル、REST サービス、Amazon S3 のファイル、データプログラムのいずれかです。",
    tables_in: "{} の表",
    select_all: "すべて選択",
    tick_note: "追加する表にチェックを付けてください。各表はすべての列を持つデータソースになり、型とキーはソースの宣言どおりです。",
    read_by: "{} が読み取り済み",
    add_none: "表を追加",
    add_one: "1 個の表を追加",
    add_many: "{} 個の表を追加",
    cancel: "キャンセル",
    reading: "読み込み中…",
    separator: "区切り文字",
    header: "1 行目が列名",
    type_text: "テキスト",
    type_integer: "整数",
    type_decimal: "小数",
    type_date: "日付",
    type_boolean: "はい/いいえ",
    sens_none: "なし",
    sens_internal: "社内",
    sens_personal: "個人",
    sens_special: "特別",
};

static ZH: StepTexts = StepTexts {
    code: "zh",
    steps: "步骤",
    data: "数据源",
    queries: "查询",
    visuals: "设计",
    hint_data: "查询所读取的数据源。选择一个即可查看其列和前几行。",
    hint_queries: "从数据源构建查询：连接、筛选、计算。使用此洞察需要的查询。",
    hint_visuals: "在“数据”中选择查询及其字段，在“字段井”中排列，然后选择视觉对象及其样式。",
    needs_source: "请先添加数据源：后续步骤会读取它。",
    needs_query: "请先在此洞察中使用一个查询：其可视化读取查询。",
    sources: "数据源",
    no_sources: "还没有数据源。",
    add_in_ide: "新的 SQL 连接在 IDE 的“SQL 连接”中创建，其密码保存在那里。",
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
    add_source: "添加数据源",
    sql_connections: "SQL 连接",
    indexed_files: "索引文件",
    indexed_file: "索引文件",
    csv_files: "CSV 文件",
    no_connections: "项目还没有 SQL 连接。",
    no_indexed: "项目没有索引文件（.cidx）。",
    no_csv: "项目没有 CSV 文件。请放一个到 data 文件夹。",
    documents: "JSON、Excel 和 Parquet 文件",
    no_documents: "项目没有 Excel 工作簿和 Parquet 文件，data 文件夹中也没有 JSON 文件。",
    services: "REST 服务",
    no_services: "项目没有 REST 连接：请在 IDE 的“设置”▸“集成”中添加。",
    service_path: "路径",
    service_note: "连接地址之后的部分，例如 /orders?status=open。以 GET 方式请求服务，服务以 JSON 回答。",
    read_service: "读取",
    stores: "Amazon S3 上的文件",
    no_stores: "项目没有 AWS 连接：请在 IDE 的“设置”▸“集成”中添加。",
    store_note: "存储桶中的一个文件，CSV、JSON、Excel 或 Parquet，例如 s3://sales/2026/orders.csv。使用连接的 AWS 配置文件和区域来请求它。",
    programs: "COBOL 程序",
    program: "COBOL 程序",
    no_programs: "后端没有数据程序：即 backend/src 中接收 INSIGHT-REQUEST 和 INSIGHT-RESULT 的程序。",
    choose_place: "选择表的来源：项目的某个 SQL 连接、索引文件、CSV 文件、JSON、Excel 和 Parquet 文件、REST 服务、Amazon S3 上的文件或数据程序。",
    tables_in: "{} 中的表",
    select_all: "全选",
    tick_note: "勾选要添加的表。每个表都会成为一个包含全部列的数据源，类型和键沿用来源的声明。",
    read_by: "已由 {} 读取",
    add_none: "添加表",
    add_one: "添加 1 个表",
    add_many: "添加 {} 个表",
    cancel: "取消",
    reading: "正在读取…",
    separator: "分隔符",
    header: "第一行是列名",
    type_text: "文本",
    type_integer: "整数",
    type_decimal: "小数",
    type_date: "日期",
    type_boolean: "是/否",
    sens_none: "无",
    sens_internal: "内部",
    sens_personal: "个人",
    sens_special: "特殊",
};

static FR: StepTexts = StepTexts {
    code: "fr",
    steps: "Étapes",
    data: "Sources",
    queries: "Requêtes",
    visuals: "Conception",
    hint_data: "Les sources de données que lisent vos requêtes. Sélectionnez-en une pour voir ses colonnes et ses premières lignes.",
    hint_queries: "Construisez des requêtes à partir des sources : jointure, filtre, calcul. Utilisez celles dont cet insight a besoin.",
    hint_visuals: "Choisissez une requête et ses champs dans Données, ordonnez-les dans Puits de champs, puis choisissez un visuel et son style.",
    needs_source: "Ajoutez d'abord une source de données : les étapes suivantes la lisent.",
    needs_query: "Utilisez d'abord une requête dans cet insight : ses visuels lisent des requêtes.",
    sources: "Sources de données",
    no_sources: "Aucune source de données pour l'instant.",
    add_in_ide: "Une nouvelle connexion SQL se crée dans l'IDE, sous Connexions SQL, où son mot de passe est gardé.",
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
    add_source: "Ajouter une source de données",
    sql_connections: "Connexions SQL",
    indexed_files: "Fichiers indexés",
    indexed_file: "Fichier indexé",
    csv_files: "Fichiers CSV",
    no_connections: "Le projet n'a pas encore de connexion SQL.",
    no_indexed: "Le projet n'a aucun fichier indexé (.cidx).",
    no_csv: "Le projet n'a aucun fichier CSV. Placez-en un dans son dossier data.",
    documents: "Fichiers JSON, Excel et Parquet",
    no_documents: "Le projet n'a ni classeur Excel, ni fichier Parquet, ni fichier JSON dans un dossier data.",
    services: "Services REST",
    no_services: "Le projet n'a pas de connexion REST : ajoutez-en une dans l'IDE, dans Paramètres ▸ Intégrations.",
    service_path: "Chemin",
    service_note: "Ce qui suit l'adresse de la connexion, comme /orders?status=open. Le service est interrogé avec GET et répond en JSON.",
    read_service: "Lire",
    stores: "Fichiers sur Amazon S3",
    no_stores: "Le projet n'a pas de connexion AWS : ajoutez-en une dans l'IDE, dans Paramètres ▸ Intégrations.",
    store_note: "Un fichier d'un bucket, CSV, JSON, Excel ou Parquet, comme s3://sales/2026/orders.csv. Il est demandé avec le profil et la région AWS de la connexion.",
    programs: "Programmes COBOL",
    program: "Programme COBOL",
    no_programs: "Le Backend n'a aucun programme de données : un programme de backend/src qui reçoit INSIGHT-REQUEST et INSIGHT-RESULT.",
    choose_place: "Choisissez d'où viennent les tables : l'une des connexions SQL, fichiers indexés, fichiers CSV, JSON, Excel et Parquet, services REST, fichiers sur Amazon S3 ou programmes de données du projet.",
    tables_in: "Tables de {}",
    select_all: "Tout sélectionner",
    tick_note: "Cochez les tables à ajouter. Chacune devient une source de données avec toutes ses colonnes, typées et avec les clés que la source déclare.",
    read_by: "déjà lue par {}",
    add_none: "Ajouter des tables",
    add_one: "Ajouter 1 table",
    add_many: "Ajouter {} tables",
    cancel: "Annuler",
    reading: "Lecture…",
    separator: "Séparateur",
    header: "La première ligne nomme les colonnes",
    type_text: "Texte",
    type_integer: "Entier",
    type_decimal: "Décimal",
    type_date: "Date",
    type_boolean: "Oui/Non",
    sens_none: "Aucune",
    sens_internal: "Interne",
    sens_personal: "Personnelle",
    sens_special: "Particulière",
};

/// A column's type in words, from its name in a `.cdsrc` (`text`, `integer`…).
fn type_word<'a>(kind: &'a str, t: &StepTexts) -> &'a str {
    match kind {
        "text" => t.type_text,
        "integer" => t.type_integer,
        "decimal" => t.type_decimal,
        "date" => t.type_date,
        "boolean" => t.type_boolean,
        other => other,
    }
}

/// A column's sensitivity in words, from its name in a `.cdsrc`; none is said as an empty cell.
fn sensitivity_word<'a>(level: &'a str, t: &StepTexts) -> &'a str {
    match level {
        "none" => t.sens_none,
        "internal" => t.sens_internal,
        "personal" => t.sens_personal,
        "special" => t.sens_special,
        other => other,
    }
}

/// `v` as the word a `.cdsrc` writes for it.
fn word<T: serde::Serialize>(v: &T) -> String {
    serde_json::to_value(v).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default()
}

/// The columns of a source: `(name, type, key, sensitivity, why)`, the last the classifier's reason, shown on hover.
fn columns_table(columns: &[(String, String, bool, String, String)], t: &StepTexts) -> String {
    let mut out = format!(
        "<table class=\"scols\"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>",
        esc(t.column),
        esc(t.kind),
        esc(t.key),
        esc(t.sensitivity)
    );
    for (name, kind, key, level, why) in columns {
        out.push_str(&format!(
            "<tr><td>{}</td><td>{}</td><td>{}</td><td title=\"{}\">{}</td></tr>",
            esc(name),
            esc(type_word(kind, t)),
            if *key { "✓" } else { "" },
            esc(why),
            esc(sensitivity_word(level, t))
        ));
    }
    out.push_str("</tbody></table>");
    out
}

/// First rows as a table, under the names in `columns`.
fn rows_table(columns: &[&str], rows: &Value, t: &StepTexts) -> String {
    let mut out = format!("<h4>{}</h4><div class=\"ssample\"><table><thead><tr>", esc(t.first_rows));
    for c in columns {
        out.push_str(&format!("<th>{}</th>", esc(c)));
    }
    out.push_str("</tr></thead><tbody>");
    for r in rows.as_array().into_iter().flatten().take(20) {
        out.push_str("<tr>");
        for v in r.as_array().into_iter().flatten() {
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
    out
}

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

/// The step bar: *1 Sources · 2 Queries · 3 Design*, then Preview (`preview` is the Studio's word for it). The mode ids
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

/// The Sources step's stage for `doc`: the line of the step, the data sources on the left with **Add data source**, and
/// on the right the selected one's columns and, when `sample` (an `api/sample` answer) is given, its first rows; or,
/// while a source is being added, [`add_panel`] of `adding`.
pub fn sources_stage(doc: &Doc, selected: Option<&str>, sample: Option<&Value>, adding: Option<&Value>, t: &StepTexts) -> String {
    let (line, needs) = hint(doc, "sources", t);
    let mut out = format!("<div class=\"smain\"><p class=\"shint\">{}</p>", esc(line));
    if let Some(n) = needs {
        out.push_str(&format!("<p class=\"sneeds\">{}</p>", esc(n)));
    }
    out.push_str(&format!("<div class=\"sbody\"><aside class=\"sleft glass\" aria-label=\"{0}\"><h3>{0}</h3>", esc(t.sources)));
    out.push_str(&format!(
        "<button type=\"button\" class=\"btn sadd{}\" data-sourceact=\"new\" aria-pressed=\"{}\">+ {}</button><ul class=\"slist\">",
        if adding.is_some() { " on" } else { "" },
        adding.is_some(),
        esc(t.add_source)
    ));
    let shown = selected.filter(|_| adding.is_none()).and_then(|s| doc.sources.iter().find(|d| d.table.name.eq_ignore_ascii_case(s)));
    for d in &doc.sources {
        let on = shown.is_some_and(|s| s.name == d.name);
        out.push_str(&format!(
            "<li><button type=\"button\" class=\"spick{}\" data-source-table=\"{}\" aria-pressed=\"{on}\"><b>{}</b><small>{}{} · {}</small></button></li>",
            if on { " on" } else { "" },
            esc(&d.table.name),
            esc(&d.name),
            esc(match word(&d.kind).as_str() {
                "indexed" => t.indexed_file,
                "csv" => "CSV",
                "json" => "JSON",
                "excel" => "Excel",
                "parquet" => "Parquet",
                "rest" => "REST",
                "program" => t.program,
                _ => "SQL",
            }),
            if d.on_s3() { " · S3" } else { "" },
            esc(&d.table.name)
        ));
    }
    out.push_str("</ul>");
    if doc.sources.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.no_sources)));
    }
    out.push_str(&format!("<p class=\"fnote\">{}</p></aside><section class=\"sstage glass\">", esc(t.add_in_ide)));
    match (adding, shown) {
        (Some(a), _) => out.push_str(&add_panel(a, t)),
        (None, None) => out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.pick_source))),
        (None, Some(d)) => {
            out.push_str(&format!("<h3>{} <small>{}</small></h3><h4>{}</h4>", esc(&d.name), esc(&d.table.name), esc(t.columns)));
            let columns: Vec<_> = d
                .table
                .columns
                .iter()
                .filter(|c| !c.hidden)
                .map(|c| {
                    let key = d.table.keys.iter().any(|k| k.eq_ignore_ascii_case(&c.name));
                    (c.name.clone(), word(&c.kind), key, c.sensitivity.map(|s| word(&s)).unwrap_or_default(), String::new())
                })
                .collect();
            out.push_str(&columns_table(&columns, t));
            if let Some(e) = sample.and_then(|s| s["error"].as_str()) {
                out.push_str(&format!("<p class=\"problem\">{}</p>", esc(e)));
            } else if let Some(s) = sample {
                let names: Vec<&str> = s["columns"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                out.push_str(&rows_table(&names, &s["rows"], t));
            }
        }
    }
    out.push_str("</section></div></div>");
    out
}

/// **Add data source** (R5), the IDE's own window in the browser: where the tables come from, the tables to tick, and
/// the columns and first rows of the one looked at. `a` is what the page holds: `{"places": api/places, "kind",
/// "name", "tables": [{"name", "readBy"}], "ticked": [names], "table": the one looked at, "look": api/source/look,
/// "delimiter", "header", "path" (what follows a REST connection's address, or a file on S3), "busy", "error", "problems": [text]}`. No credential is asked or shown: a connection is
/// its name (R6).
pub fn add_panel(a: &Value, t: &StepTexts) -> String {
    let text = |k: &str| a[k].as_str().unwrap_or_default();
    let (kind, name) = (text("kind"), text("name"));
    let mut out = format!("<div class=\"sadding\"><div class=\"splaces\"><h3>{}</h3>", esc(t.add_source));
    for (k, list, title, none) in [
        ("sql", "connections", t.sql_connections, t.no_connections),
        ("indexed", "indexed", t.indexed_files, t.no_indexed),
        ("csv", "csv", t.csv_files, t.no_csv),
        ("file", "files", t.documents, t.no_documents),
        ("rest", "rest", t.services, t.no_services),
        ("s3", "s3", t.stores, t.no_stores),
        ("program", "programs", t.programs, t.no_programs),
    ] {
        out.push_str(&format!("<h4>{}</h4>", esc(title)));
        let names: Vec<&str> = a["places"][list].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        if names.is_empty() {
            out.push_str(&format!("<p class=\"fnote\">{}</p>", esc(none)));
        }
        for n in names {
            let on = k == kind && n == name;
            out.push_str(&format!(
                "<button type=\"button\" class=\"spick{}\" data-place-kind=\"{k}\" data-place=\"{1}\" aria-pressed=\"{on}\" title=\"{1}\"><b>{1}</b></button>",
                if on { " on" } else { "" },
                esc(n)
            ));
        }
    }
    // A program of the Backend that could be one and does not parse says why.
    for e in a["places"]["unread"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        out.push_str(&format!("<p class=\"problem\">{}</p>", esc(e)));
    }
    out.push_str("</div><div class=\"stables\">");
    if let Some(e) = a["error"].as_str().filter(|e| !e.is_empty()) {
        out.push_str(&format!("<p class=\"problem\" role=\"alert\">{}</p>", esc(e)));
    }
    for p in a["problems"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        out.push_str(&format!("<p class=\"problem\" role=\"alert\">{}</p>", esc(p)));
    }
    let busy = a["busy"].as_bool().unwrap_or(false);
    let ticked: Vec<&str> = a["ticked"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if name.is_empty() {
        out.push_str(&format!("<p class=\"empty\">{}</p>", esc(t.choose_place)));
    } else {
        let tables = a["tables"].as_array().map(Vec::as_slice).unwrap_or(&[]);
        out.push_str(&format!("<div class=\"shead\"><h3>{}</h3>", esc(&t.tables_in.replacen("{}", name, 1))));
        if tables.len() > 1 {
            out.push_str(&format!("<button type=\"button\" class=\"btn\" data-sourceact=\"all\">{}</button>", esc(t.select_all)));
        }
        out.push_str("</div>");
        let service = match kind {
            "rest" => Some(("/", t.service_note)),
            "s3" => Some(("s3://bucket/folder/file.csv", t.store_note)),
            _ => None,
        };
        if let Some((hint, note)) = service {
            out.push_str(&format!(
                "<form class=\"scsv\" data-service><label>{} <input type=\"text\" data-csv=\"path\" value=\"{}\" placeholder=\"{hint}\" spellcheck=\"false\" autocomplete=\"off\"></label><button type=\"submit\" class=\"btn\"{}>{}</button></form><p class=\"fnote\">{}</p>",
                esc(t.service_path),
                esc(text("path")),
                if busy { " disabled" } else { "" },
                esc(t.read_service),
                esc(note)
            ));
        }
        out.push_str(&format!("<p class=\"fnote\">{}</p><ul class=\"slist sticks\">", esc(t.tick_note)));
        for row in tables {
            let n = row["name"].as_str().unwrap_or_default();
            let by = row["readBy"].as_str().map(|b| format!("<small>{}</small>", esc(&t.read_by.replacen("{}", b, 1)))).unwrap_or_default();
            out.push_str(&format!(
                "<li><input type=\"checkbox\" data-tick=\"{0}\" aria-label=\"{0}\"{1}><button type=\"button\" class=\"spick{2}\" data-look=\"{0}\"><b>{0}</b>{by}</button></li>",
                esc(n),
                if ticked.contains(&n) { " checked" } else { "" },
                if n == text("table") { " on" } else { "" }
            ));
        }
        out.push_str("</ul>");
        // A file on S3 is one once its tables came. Both may lack a first row that names the columns.
        let file = if kind == "s3" { text("path") } else { name };
        let csv = kind == "csv" || (kind == "s3" && !tables.is_empty() && FileKind::of_path(file).is_none());
        let headed = csv || (matches!(kind, "file" | "s3") && !tables.is_empty() && FileKind::of_path(file) == Some(FileKind::Excel));
        if headed {
            out.push_str("<div class=\"scsv\">");
        }
        if csv {
            let d = text("delimiter");
            out.push_str(&format!("<label>{} <select data-csv=\"delimiter\">", esc(t.separator)));
            for (v, shown) in [(",", ","), (";", ";"), ("\t", "Tab"), ("|", "|")] {
                out.push_str(&format!("<option value=\"{}\"{}>{shown}</option>", esc(v), if v == d || (d.is_empty() && v == ",") { " selected" } else { "" }));
            }
            out.push_str("</select></label>");
        }
        if headed {
            out.push_str(&format!(
                "<label><input type=\"checkbox\" data-csv=\"header\"{}> {}</label></div>",
                if a["header"].as_bool().unwrap_or(true) { " checked" } else { "" },
                esc(t.header)
            ));
        }
        let look = &a["look"];
        if look["table"].as_str() == Some(text("table")) && look["columns"].is_array() {
            let columns: Vec<_> = look["columns"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|c| {
                    let s = |k: &str| c[k].as_str().unwrap_or_default().to_string();
                    (s("name"), s("type"), c["key"].as_bool().unwrap_or(false), s("sensitivity"), s("why"))
                })
                .collect();
            out.push_str(&format!("<h4>{}</h4>{}", esc(t.columns), columns_table(&columns, t)));
            let names: Vec<&str> = columns.iter().map(|c| c.0.as_str()).collect();
            out.push_str(&rows_table(&names, &look["rows"], t));
        }
    }
    if busy {
        out.push_str(&format!("<p class=\"fnote\" role=\"status\">{}</p>", esc(t.reading)));
    }
    let label = match ticked.len() {
        0 => t.add_none.to_string(),
        1 => t.add_one.to_string(),
        n => t.add_many.replacen("{}", &n.to_string(), 1),
    };
    out.push_str(&format!(
        "<div class=\"sfoot\"><button type=\"button\" class=\"btn\" data-sourceact=\"cancel\">{}</button><button type=\"button\" class=\"btn pri\" data-sourceact=\"add\"{}>{}</button></div></div></div>",
        esc(t.cancel),
        if busy || ticked.is_empty() { " disabled" } else { "" },
        esc(&label)
    ));
    out
}
