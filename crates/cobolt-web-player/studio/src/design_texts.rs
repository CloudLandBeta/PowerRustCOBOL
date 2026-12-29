// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The words of the Design step's cards (Data, Field wells, Visuals), a row each: English, Spanish, Portuguese,
//! Japanese, Chinese, French.

const CODES: [&str; 6] = ["en", "es", "pt", "ja", "zh", "fr"];

/// The word `key` in language `code`. A key that is not in the table is its own word, which the tests refuse.
pub fn word(code: &str, key: &'static str) -> &'static str {
    let at = CODES.iter().position(|c| *c == code).unwrap_or(0);
    WORDS.iter().find(|(k, _)| *k == key).map_or(key, |(_, w)| w[at])
}

pub const WORDS: &[(&str, [&str; 6])] = &[
    ("ask_do", ["Add the visual", "Añadir el visual", "Adicionar o visual", "ビジュアルを追加", "添加视觉对象", "Ajouter le visuel"]),
    ("ask_example", ["Such as: revenue by region, highest first", "Por ejemplo: ingresos por región, de mayor a menor", "Por exemplo: receita por região, da maior para a menor", "例：地域別の売上を多い順に", "例如：按地区的收入，从高到低", "Par exemple : revenu par région, du plus élevé au plus bas"]),
    ("ask_busy", ["Asking the model…", "Preguntando al modelo…", "Perguntando ao modelo…", "モデルに問い合わせ中…", "正在询问模型…", "Question au modèle…"]),
    ("ask_told", ["The IDE's model (Grace's) gets your words and the names of this insight's fields, never its data. Undo removes the visual.", "El modelo del IDE (el de Grace) recibe sus palabras y los nombres de los campos de este insight, nunca sus datos. Deshacer quita el visual.", "O modelo do IDE (o da Grace) recebe as suas palavras e os nomes dos campos deste insight, nunca os dados. Desfazer remove o visual.", "IDE のモデル（Grace のもの）に渡るのは、入力した言葉とこのインサイトのフィールド名だけで、データは渡りません。元に戻すとビジュアルは消えます。", "IDE 的模型（Grace 使用的）只会收到您的文字和该洞察的字段名称，不会收到数据。撤消可移除该视觉对象。", "Le modèle de l'IDE (celui de Grace) reçoit vos mots et les noms des champs de cet insight, jamais ses données. Annuler retire le visuel."]),
    ("hide_panels", ["Hide panels", "Ocultar paneles", "Ocultar painéis", "パネルを隠す", "隐藏面板", "Masquer les panneaux"]),
    ("show_panels", ["Show panels", "Mostrar paneles", "Mostrar painéis", "パネルを表示", "显示面板", "Afficher les panneaux"]),
    ("fold", ["Fold or open {}", "Plegar o abrir {}", "Recolher ou abrir {}", "{}を折りたたむ／開く", "折叠或展开{}", "Replier ou ouvrir {}"]),
    ("tab_visual", ["Visual", "Visual", "Visual", "ビジュアル", "视觉对象", "Visuel"]),
    ("tab_styles", ["Styles", "Estilos", "Estilos", "スタイル", "样式", "Styles"]),
    ("dims_of", ["Dimensions of {}", "Dimensiones de {}", "Dimensões de {}", "{} のディメンション", "{} 的维度", "Dimensions de {}"]),
    ("measures_of", ["Measures of {}", "Medidas de {}", "Medidas de {}", "{} のメジャー", "{} 的度量", "Mesures de {}"]),
    ("data_type", ["Data type", "Tipo de dato", "Tipo de dado", "データ型", "数据类型", "Type de données"]),
    ("click_field", ["Click a field, or drag it to its well.", "Haz clic en un campo o arrástralo a su casilla.", "Clique em um campo ou arraste até a área dele.", "フィールドをクリックするか、ウェルにドラッグします。", "单击字段，或将其拖到字段井。", "Cliquez sur un champ, ou glissez-le dans son puits."]),
    ("sel_dims", ["Selected dimensions", "Dimensiones elegidas", "Dimensões escolhidas", "選択したディメンション", "所选维度", "Dimensions choisies"]),
    ("sel_measures", ["Selected measures", "Medidas elegidas", "Medidas escolhidas", "選択したメジャー", "所选度量", "Mesures choisies"]),
    ("empty_dims", ["What to split the numbers by. Choose dimensions in Data.", "Por qué dividir los números. Elige dimensiones en Datos.", "Pelo que dividir os números. Escolha dimensões em Dados.", "数値を何で分けるか。［データ］でディメンションを選びます。", "按什么拆分数值。请在“数据”中选择维度。", "Ce qui répartit les nombres. Choisissez des dimensions dans Données."]),
    ("empty_measures", ["The numbers to show. Choose measures in Data.", "Los números que se muestran. Elige medidas en Datos.", "Os números que aparecem. Escolha medidas em Dados.", "表示する数値。［データ］でメジャーを選びます。", "要显示的数值。请在“数据”中选择度量。", "Les nombres à montrer. Choisissez des mesures dans Données."]),
    ("unused", ["Not used by this visual", "Este visual no lo usa", "Este visual não usa", "このビジュアルでは未使用", "此视觉对象未使用", "Non utilisé par ce visuel"]),
    ("move_up", ["Move {} up", "Subir {}", "Subir {}", "{} を上へ移動", "上移{}", "Monter {}"]),
    ("remove", ["Remove {}", "Quitar {}", "Tirar {}", "{} を外す", "移除{}", "Retirer {}"]),
    ("removed", ["{} removed.", "{}: quitado.", "{}: tirado.", "{} を外しました。", "已移除{}。", "{} : retiré."]),
    ("chosen", ["{} chosen.", "{}: elegido.", "{}: escolhido.", "{} を選びました。", "已选择{}。", "{} : choisi."]),
    ("full_dims", ["A visual shows up to {} dimensions. Remove one first.", "Un visual muestra hasta {} dimensiones. Quita una primero.", "Um visual mostra até {} dimensões. Tire uma primeiro.", "ビジュアルに表示できるディメンションは {} つまでです。先に 1 つ外してください。", "一个视觉对象最多显示 {} 个维度。请先移除一个。", "Un visuel montre jusqu'à {} dimensions. Retirez-en une d'abord."]),
    ("full_measures", ["A visual shows up to {} measures. Remove one first.", "Un visual muestra hasta {} medidas. Quita una primero.", "Um visual mostra até {} medidas. Tire uma primeiro.", "ビジュアルに表示できるメジャーは {} つまでです。先に 1 つ外してください。", "一个视觉对象最多显示 {} 个度量。请先移除一个。", "Un visuel montre jusqu'à {} mesures. Retirez-en une d'abord."]),
    ("only_measures", ["{} is a measure: its place is Selected measures.", "{} es una medida: su lugar es Medidas elegidas.", "{} é uma medida: o lugar dela é Medidas escolhidas.", "{} はメジャーです。［選択したメジャー］に入れてください。", "{}是度量：请放入“所选度量”。", "{} est une mesure : sa place est dans Mesures choisies."]),
    ("change_to", ["Change this visual to", "Cambiar este visual a", "Mudar este visual para", "このビジュアルを変更", "将此视觉对象改为", "Changer ce visuel en"]),
    ("choose_one", ["Choose one to add it", "Elige uno para añadirlo", "Escolha um para adicionar", "選ぶと追加されます", "选择一个即可添加", "Choisissez-en un pour l'ajouter"]),
    ("start_hint", ["With no field chosen, a visual starts with the query's first ones.", "Si no eliges campos, el visual empieza con los primeros de la consulta.", "Sem campos escolhidos, o visual começa com os primeiros da consulta.", "フィールドを選ばないと、クエリの先頭のフィールドで始まります。", "未选择字段时，视觉对象以查询的前几个字段开始。", "Sans champ choisi, le visuel commence avec les premiers de la requête."]),
    ("add", ["Add {}", "Añade {}", "Adicione {}", "{}を追加", "添加{}", "Ajoutez {}"]),
    ("and", ["{a} and {b}", "{a} y {b}", "{a} e {b}", "{a}と{b}", "{a}和{b}", "{a} et {b}"]),
    ("one_dim", ["1 dimension", "1 dimensión", "1 dimensão", "ディメンション 1 つ", " 1 个维度", "1 dimension"]),
    ("some_dims", ["{} dimensions", "{} dimensiones", "{} dimensões", "ディメンション {} つ", " {} 个维度", "{} dimensions"]),
    ("one_measure", ["1 measure", "1 medida", "1 medida", "メジャー 1 つ", " 1 个度量", "1 mesure"]),
    ("some_measures", ["{} measures", "{} medidas", "{} medidas", "メジャー {} つ", " {} 个度量", "{} mesures"]),
    ("words", ["Words", "Palabras", "Palavras", "単語", "词语", "Mots"]),
    ("split", ["Each word of the text", "Cada palabra del texto", "Cada palavra do texto", "文章の単語ごと", "文本中的每个词", "Chaque mot du texte"]),
    ("split_hint", ["For comments and descriptions: shows the words they are made of, without the ones that only join others.", "Para comentarios y descripciones: muestra las palabras que los forman, sin las que solo unen a otras.", "Para comentários e descrições: mostra as palavras que eles têm, sem as que só ligam outras.", "コメントや説明文向け：文中の単語を表示します。つなぎの語は除きます。", "适用于评论和说明：显示其中的词语，不含仅起连接作用的词。", "Pour les commentaires et les descriptions : montre les mots qui les composent, sans ceux qui ne font que relier."]),
    ("by_slot", ["By", "Por", "Por", "分け方", "分组", "Par"]),
    ("text", ["Text", "Texto", "Texto", "文章", "文本", "Texte"]),
    ("text_hint", ["What is between brackets is written from the data: [value] and [by] are the fields in the wells, and any field of the query goes by its name. # makes a heading, - an item of a list, **two asterisks** bold words. Empty brings back the starting text.", "Lo que va entre corchetes se escribe con los datos: [value] y [by] son los campos de las casillas, y cualquier campo de la consulta va por su nombre. # hace un título, - un elemento de lista y **dos asteriscos** palabras en negrita. Vacío, vuelve el texto inicial.", "O que está entre colchetes é escrito com os dados: [value] e [by] são os campos das áreas, e qualquer campo da consulta entra pelo nome. # faz um título, - um item de lista e **dois asteriscos** palavras em negrito. Vazio, volta o texto inicial.", "角かっこの中はデータから書かれます。[value] と [by] はウェルのフィールドで、クエリのどのフィールドも名前で使えます。# は見出し、- は箇条書き、**アスタリスク 2 つ**は太字です。空にすると最初の文章に戻ります。", "方括号中的内容由数据写入：[value] 和 [by] 是字段井中的字段，查询的任何字段都可按名称使用。# 为标题，- 为列表项，**两个星号**为粗体。留空则恢复初始文本。", "Ce qui est entre crochets vient des données : [value] et [by] sont les champs des zones, et tout champ de la requête s'écrit par son nom. # fait un titre, - un élément de liste, **deux astérisques** des mots en gras. Vide, le texte de départ revient."]),
    ("insert", ["Insert from the data…", "Insertar desde los datos…", "Inserir dos dados…", "データから挿入…", "从数据插入…", "Insérer depuis les données…"]),
    ("in_total", ["{}: total", "{}: valor total", "{}: valor total", "{}：全体", "{}：总计", "{} : total"]),
    ("in_average", ["{}: average", "{}: promedio", "{}: média", "{}：平均", "{}：平均值", "{} : moyenne"]),
    ("in_highest", ["{}: highest", "{}: más alto", "{}: maior", "{}：最大", "{}：最高", "{} : le plus haut"]),
    ("in_lowest", ["{}: lowest", "{}: más bajo", "{}: menor", "{}：最小", "{}：最低", "{} : le plus bas"]),
    ("in_share", ["{}: highest, as a part of the total", "{}: el más alto, como parte del total", "{}: o maior, como parte do total", "{}：最大が全体に占める割合", "{}：最高值占总计的比例", "{} : le plus haut, en part du total"]),
    ("in_change", ["{}: change from first to last", "{}: cambio del primero al último", "{}: mudança do primeiro ao último", "{}：最初から最後への変化", "{}：从首个到末个的变化", "{} : écart du premier au dernier"]),
    ("in_trend", ["{}: rose or fell", "{}: subió o bajó", "{}: subiu ou caiu", "{}：増減", "{}：上升或下降", "{} : hausse ou baisse"]),
    ("in_trend_words", ["rose|fell|did not change", "subió|bajó|no cambió", "subiu|caiu|não mudou", "増加|減少|変化なし", "上升|下降|不变", "a monté|a baissé|n'a pas changé"]),
    ("in_list", ["{}: its values", "{}: sus valores", "{}: os valores", "{}：値の一覧", "{}：各个值", "{} : ses valeurs"]),
    ("in_count", ["{}: how many", "{}: cuántos hay", "{}: quantos são", "{}：件数", "{}：数量", "{} : combien"]),
    ("in_first", ["{}: first", "{}: primero", "{}: primeiro", "{}：最初", "{}：首个", "{} : le premier"]),
    ("in_last", ["{}: last", "{}: último", "{}: o último", "{}：最後", "{}：末个", "{} : le dernier"]),
    ("in_params", ["Parameters", "Parámetros", "Parâmetros", "パラメーター", "参数", "Paramètres"]),
    ("in_date", ["Today's date", "Fecha de hoy", "Data de hoje", "今日の日付", "今天的日期", "Date du jour"]),
    ("in_time", ["Time now", "Hora actual", "Hora atual", "現在の時刻", "当前时间", "Heure actuelle"]),
    ("in_year", ["This year", "Este año", "Este ano", "今年", "今年份", "Cette année"]),
    ("in_month", ["This month", "Este mes", "Este mês", "今月", "本月", "Ce mois-ci"]),
    ("in_weekday", ["Day of the week", "Día de la semana", "Dia da semana", "曜日", "星期几", "Jour de la semaine"]),
    ("in_insight", ["The insight's name", "Nombre del insight", "Nome do insight", "インサイト名", "洞察名称", "Nom de l'insight"]),
    ("in_page", ["The page's name", "Nombre de la página", "Nome da página", "ページ名", "页面名称", "Nom de la page"]),
    ("in_filters", ["What the page is filtered by", "Por qué está filtrada la página", "Pelo que a página está filtrada", "ページの絞り込み条件", "页面的筛选条件", "Ce qui filtre la page"]),
    ("in_analysis", ["The analysis: what Explain says (in English)", "El análisis: lo que dice Explain (en inglés)", "A análise: o que o Explain diz (em inglês)", "分析：Explain の内容（英語）", "分析：Explain 的内容（英文）", "L'analyse : ce que dit Explain (en anglais)"]),
    ("place", ["Place", "Lugar", "Lugar", "場所", "地点", "Lieu"]),
    ("shade", ["Shade by", "Sombrear por", "Sombrear por", "濃淡の値", "着色依据", "Nuancer par"]),
    ("map", ["Map", "Mapa", "Mapa", "地図", "地图", "Carte"]),
    ("map_own", ["This insight's maps", "Mapas de este insight", "Mapas deste insight", "このインサイトの地図", "此洞察的地图", "Cartes de cet insight"]),
    ("map_countries", ["Countries, by state or province", "Países, por estado o provincia", "Países, por estado ou província", "国（州・県別）", "国家（按州或省）", "Pays, par État ou province"]),
    ("map_regions", ["{} (larger regions)", "{} (regiones mayores)", "{} (regiões maiores)", "{}（広域）", "{}（大区）", "{} (grandes régions)"]),
    ("map_add", ["Add a map from a file…", "Agregar un mapa desde un archivo…", "Adicionar um mapa de um arquivo…", "ファイルから地図を追加…", "从文件添加地图…", "Ajouter une carte depuis un fichier…"]),
    ("map_hint", ["For cities, neighborhoods or sales areas: a GeoJSON file with their borders. Each region is found by its name or code in the data.", "Para ciudades, barrios o zonas de venta: un archivo GeoJSON con sus límites. Cada región se busca por su nombre o código en los datos.", "Para cidades, bairros ou áreas de venda: um arquivo GeoJSON com os limites. Cada região é encontrada pelo nome ou código nos dados.", "市区町村、地区、営業エリア向け：境界を含む GeoJSON ファイル。各地域はデータ内の名前またはコードで見つけます。", "用于城市、社区或销售区域：包含边界的 GeoJSON 文件。各区域按数据中的名称或代码匹配。", "Pour des villes, des quartiers ou des zones de vente : un fichier GeoJSON avec leurs limites. Chaque région est trouvée par son nom ou son code dans les données."]),
    ("map_added", ["Map {} added, with {n} regions.", "Mapa {} agregado, con {n} regiones.", "Mapa {} adicionado, com {n} regiões.", "地図 {} を追加しました（{n} 地域）。", "已添加地图 {}，共 {n} 个区域。", "Carte {} ajoutée, avec {n} régions."]),
    ("map_large", ["The file is larger than 64 MB.", "El archivo supera los 64 MB.", "O arquivo tem mais de 64 MB.", "ファイルが 64 MB を超えています。", "文件超过 64 MB。", "Le fichier dépasse 64 Mo."]),
    ("world", ["World", "Mundo", "Mundo", "世界", "世界", "Monde"]),
    ("africa", ["Africa", "África", "África", "アフリカ", "非洲", "Afrique"]),
    ("asia", ["Asia", "Asia", "Ásia", "アジア", "亚洲", "Asie"]),
    ("europe", ["Europe", "Europa", "Europa", "ヨーロッパ", "欧洲", "Europe"]),
    ("north-america", ["North America", "América del Norte", "América do Norte", "北アメリカ", "北美洲", "Amérique du Nord"]),
    ("oceania", ["Oceania", "Oceanía", "Oceania", "オセアニア", "大洋洲", "Océanie"]),
    ("south-america", ["South America", "América del Sur", "América do Sul", "南アメリカ", "南美洲", "Amérique du Sud"]),
    ("best", ["Best fit", "El que mejor va", "Combina melhor", "最適", "最合适", "Le plus adapté"]),
    ("now", ["Shown as {}.", "Se muestra como {}.", "Agora aparece como {}.", "{} で表示しています。", "现以{}显示。", "Affiché en {}."]),
    ("switched", ["{old} needs more fields: shown as {new}.", "{old} necesita más campos: se muestra como {new}.", "{old} precisa de mais campos: agora aparece como {new}.", "{old} にはフィールドが足りないため、{new} で表示しています。", "{old}需要更多字段：现以{new}显示。", "{old} demande plus de champs : affiché en {new}."]),
    ("new_visual", ["New visual", "Visual nuevo", "Novo visual", "新しいビジュアル", "新建视觉对象", "Nouveau visuel"]),
    ("new_here", ["The new visual goes here.", "El visual nuevo va aquí.", "O novo visual vai aqui.", "新しいビジュアルはここに入ります。", "新视觉对象将放在这里。", "Le nouveau visuel se place ici."]),
    ("new_on", ["A new visual on {}.", "Un visual nuevo con {}.", "Um novo visual com {}.", "{} の新しいビジュアル。", "基于{}的新视觉对象。", "Un nouveau visuel sur {}."]),
    ("style_of", ["Style of", "Estilo de", "Estilo de", "スタイルの対象", "样式对象", "Style de"]),
    ("style_pick", ["Select a visual on the page to style it. The whole insight's look is under Page, beside the page tabs.", "Selecciona un visual de la página para darle estilo. El aspecto de todo el insight está en Página, junto a las pestañas.", "Selecione um visual da página para mudar o estilo dele. O visual do insight inteiro fica em Página, ao lado das abas.", "ページ上のビジュアルを選ぶとスタイルを設定できます。インサイト全体の見た目は、ページタブの横の［ページ］で設定します。", "选择页面上的视觉对象即可设置其样式。整个洞察的外观在页面选项卡旁的“页面”中设置。", "Sélectionnez un visuel de la page pour le styliser. L'apparence de tout l'insight est sous Page, à côté des onglets."]),
    ("every", ["Use this style on every visual", "Usar este estilo en todos los visuales", "Usar este estilo em todos os visuais", "このスタイルをすべてのビジュアルに使う", "将此样式用于所有视觉对象", "Utiliser ce style pour tous les visuels"]),
    ("every_done", ["Every visual has this style.", "Todos los visuales tienen este estilo.", "Todos os visuais estão com este estilo.", "すべてのビジュアルがこのスタイルになりました。", "所有视觉对象均已使用此样式。", "Tous les visuels ont ce style."]),
    ("calc_on", ["Calculation on {}", "Cálculo sobre {}", "Cálculo sobre {}", "{}の計算", "{}的计算", "Calcul sur {}"]),
    ("calc_none", ["No calculation", "Sin cálculo", "Sem cálculo", "計算なし", "无计算", "Sans calcul"]),
    ("calc_running", ["Running total", "Total acumulado", "Total acumulado", "累計", "累计", "Total cumulé"]),
    ("calc_share", ["% of total", "% del total", "% do total", "全体に対する %", "占总计的 %", "% du total"]),
    ("calc_change", ["Difference from previous", "Diferencia con el anterior", "Diferença do anterior", "前との差", "与前一项的差值", "Écart avec le précédent"]),
    ("calc_growth", ["% change from previous", "% de cambio respecto al anterior", "Variação % sobre o anterior", "前からの増減率", "较前一项的变化率", "Variation en % sur le précédent"]),
    ("said_running", ["Running total of {}", "Total acumulado de {}", "Total acumulado de {}", "{}の累計", "{}的累计", "Cumul de {}"]),
    ("said_share", ["{} (% of total)", "{} (% del total)", "{} (% do total)", "{}（全体に対する %）", "{}（占总计的 %）", "{} (% du total)"]),
    ("said_change", ["Change in {}", "Cambio en {}", "Variação de {}", "{}の増減", "{}的变化", "Variation de {}"]),
    ("said_growth", ["% change in {}", "% de cambio en {}", "Variação % de {}", "{}の増減率", "{}的变化率", "Variation en % de {}"]),
    ("drill", ["Drill down", "Profundizar", "Detalhamento", "ドリルダウン", "下钻", "Exploration"]),
    ("rows_under", ["Rows under them", "Filas debajo", "Linhas abaixo", "下の行", "下级行", "Lignes en dessous"]),
    ("rows_under_hint", ["Each one is a row under the one above it, with its subtotals. Readers fold what they do not need.", "Cada uno es una fila debajo del anterior, con sus subtotales. Quien lee pliega lo que no necesita.", "Cada um é uma linha abaixo do anterior, com seus subtotais. Quem lê recolhe o que não precisa.", "それぞれが上の項目の下の行になり、小計が付きます。閲覧者は不要な行を折りたためます。", "每一项都是上一项之下的行，并带有小计。读者可折叠不需要的内容。", "Chacun est une ligne sous la précédente, avec ses sous-totaux. Les lecteurs replient ce dont ils n’ont pas besoin."]),
    ("across", ["Columns", "Columnas", "Colunas", "列", "列", "Colonnes"]),
    ("show_totals", ["Totals and subtotals", "Totales y subtotales", "Totais e subtotais", "合計と小計", "总计和小计", "Totaux et sous-totaux"]),
    ("total", ["Total", "Total", "Total", "合計", "总计", "Total"]),
    ("add_level", ["Add a level…", "Agregar un nivel…", "Adicionar um nível…", "レベルを追加…", "添加级别…", "Ajouter un niveau…"]),
    ("drill_hint", ["Readers click a value to open the next level.", "Quien lee hace clic en un valor para abrir el siguiente nivel.", "Quem lê clica em um valor para abrir o próximo nível.", "閲覧者が値をクリックすると次のレベルが開きます。", "读者点击一个值即可打开下一级。", "Les lecteurs cliquent sur une valeur pour ouvrir le niveau suivant."]),
    ("level", ["{a} is level {b}.", "{a} es el nivel {b}.", "{a} é o nível {b}.", "{a}はレベル{b}です。", "{a}是第 {b} 级。", "{a} est le niveau {b}."]),
    ("level_first", ["Choose a dimension for the axis first.", "Primero elige una dimensión para el eje.", "Primeiro escolha uma dimensão para o eixo.", "先に軸のディメンションを選んでください。", "请先为坐标轴选择一个维度。", "Choisissez d’abord une dimension pour l’axe."]),
    ("level_twice", ["{} is in the visual already.", "{} ya está en el visual.", "{} já está no visual.", "{}はすでにビジュアルにあります。", "{}已在该视觉对象中。", "{} est déjà dans le visuel."]),
    ("calc_set", ["{a}: {b}.", "{a}: {b}.", "{a}: {b}.", "{a}：{b}。", "{a}：{b}。", "{a} : {b}."]),
    ("calc_off", ["{a} shows {b} with no calculation.", "{a} muestra {b} sin cálculo.", "{a} mostra {b} sem cálculo.", "{a}は{b}を計算なしで表示します。", "{a}显示{b}，无计算。", "{a} montre {b} sans calcul."]),
    ("page_title", ["This page and the insight's look", "Esta página y el aspecto del insight", "Esta página e a aparência do insight", "このページとインサイトの見た目", "此页面与洞察的外观", "Cette page et l'apparence de l'insight"]),
];

#[cfg(test)]
mod tests {
    use super::*;

    /// Every row has six words, none empty, each with the blanks of the English one.
    #[test]
    fn every_language_has_every_word() {
        for (key, words) in WORDS {
            for (code, w) in CODES.iter().zip(words) {
                assert!(!w.trim().is_empty(), "{key} in {code}");
                for blank in ["{}", "{a}", "{b}", "{old}", "{new}"] {
                    assert_eq!(w.matches(blank).count(), words[0].matches(blank).count(), "{key} in {code}: {blank}");
                }
            }
            assert_eq!(WORDS.iter().filter(|(k, _)| k == key).count(), 1, "{key} is there once");
        }
        assert_eq!(word("pt", "add"), "Adicione {}");
        assert_eq!(word("xx", "add"), "Add {}");
    }
}
