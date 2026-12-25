// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The words of the band designer (spec 117 §12, T79), a row each: English, Spanish, Portuguese, Japanese, Chinese,
//! French. The templates' own texts (`c_…`) are written into the page in the Studio's language, for the developer to change.

const CODES: [&str; 6] = ["en", "es", "pt", "ja", "zh", "fr"];

/// The word `key` in language `code`. A key that is not in the table is its own word, which the tests refuse.
pub fn word(code: &str, key: &'static str) -> &'static str {
    let at = CODES.iter().position(|c| *c == code).unwrap_or(0);
    WORDS.iter().find(|(k, _)| *k == key).map_or(key, |(_, w)| w[at])
}

pub const WORDS: &[(&str, [&str; 6])] = &[
    ("elements", ["Elements", "Elementos", "Elementos", "要素", "元素", "Éléments"]),
    ("elements_hint", ["Drag one onto a band, or click it to put it in the selected band.", "Arrastra uno a una banda, o haz clic para ponerlo en la banda seleccionada.", "Arraste um para uma faixa, ou clique para colocar na faixa selecionada.", "バンドにドラッグするか、クリックして選択中のバンドに置きます。", "拖到带区上，或单击放入所选带区。", "Faites-en glisser un sur une bande, ou cliquez pour le placer dans la bande sélectionnée."]),
    ("text", ["Text", "Texto", "Texto", "テキスト", "文本", "Texte"]),
    ("field", ["Field", "Campo", "Campo", "フィールド", "字段", "Champ"]),
    ("summary", ["Total", "Suma", "Soma", "集計", "汇总", "Cumul"]),
    ("paragraph", ["Paragraph", "Párrafo", "Parágrafo", "段落", "段落", "Paragraphe"]),
    ("line", ["Line", "Línea", "Linha", "線", "线条", "Ligne"]),
    ("box", ["Box", "Recuadro", "Caixa", "枠", "方框", "Cadre"]),
    ("image", ["Picture", "Imagen", "Imagem", "画像", "图片", "Image"]),
    ("barcode", ["Barcode", "Código de barras", "Código de barras", "バーコード", "条形码", "Code-barres"]),
    ("chart", ["Chart", "Gráfico", "Gráfico", "グラフ", "图表", "Graphique"]),
    ("for_each", ["For each", "Por cada", "Para cada", "分類", "按每个", "Pour chaque"]),
    ("sorted", ["Order", "Orden", "Ordem", "並び順", "顺序", "Ordre"]),
    ("natural", ["As the values follow", "Como se suceden los valores", "Na sequência dos valores", "値の自然な順", "按值的自然顺序", "Dans l’ordre des valeurs"]),
    ("asc", ["Smallest first", "Primero el menor", "Do menor para o maior", "小さい順", "从小到大", "Du plus petit au plus grand"]),
    ("desc", ["Largest first", "Primero el mayor", "Do maior para o menor", "大きい順", "从大到小", "Du plus grand au plus petit"]),
    ("labels", ["Show the values", "Mostrar los valores", "Mostrar os valores", "値を表示", "显示数值", "Afficher les valeurs"]),
    ("marks", ["Color of the marks", "Color de las marcas", "Cor das marcas", "グラフの色", "图形颜色", "Couleur des marques"]),
    ("fields", ["Fields of the rows", "Campos de las filas", "Campos das linhas", "行のフィールド", "行的字段", "Champs des lignes"]),
    ("bands", ["Bands", "Bandas", "Faixas", "バンド", "带区", "Bandes"]),
    ("report_header", ["Report header", "Encabezado del informe", "Cabeçalho do relatório", "レポートヘッダー", "报表头", "En-tête du rapport"]),
    ("page_header", ["Page header", "Encabezado de página", "Cabeçalho da página", "ページヘッダー", "页头", "En-tête de page"]),
    ("group_header", ["Group header: {}", "Encabezado de grupo: {}", "Cabeçalho do grupo: {}", "グループヘッダー: {}", "组头：{}", "En-tête de groupe : {}"]),
    ("detail", ["Detail: once per row", "Detalle: una vez por fila", "Detalhe: uma vez por linha", "明細: 行ごとに 1 回", "明细：每行一次", "Détail : une fois par ligne"]),
    ("group_footer", ["Group footer: {}", "Pie de grupo: {}", "Rodapé do grupo: {}", "グループフッター: {}", "组尾：{}", "Pied de groupe : {}"]),
    ("report_footer", ["Report footer", "Pie del informe", "Rodapé do relatório", "レポートフッター", "报表尾", "Pied du rapport"]),
    ("page_footer", ["Page footer", "Pie de página", "Rodapé da página", "ページフッター", "页尾", "Pied de page"]),
    ("add_band", ["Add a band", "Añadir una banda", "Adicionar uma faixa", "バンドを追加", "添加带区", "Ajouter une bande"]),
    ("groups", ["Groups", "Grupos", "Grupos", "グループ", "分组", "Groupes"]),
    ("add_group", ["Group the rows by", "Agrupar las filas por", "Agrupar as linhas por", "行をグループ化", "行的分组依据", "Grouper les lignes par"]),
    ("choose", ["Choose…", "Elegir…", "Escolher…", "選択…", "选择…", "Choisir…"]),
    ("remove", ["Remove", "Quitar", "Remover", "削除", "移除", "Retirer"]),
    ("page", ["Page", "Página", "Página", "ページ", "页面", "Page"]),
    ("name", ["Name", "Nombre", "Nome", "名前", "名称", "Nom"]),
    ("remove_page", ["Remove this page", "Quitar esta página", "Remover esta página", "このページを削除", "移除此页面", "Retirer cette page"]),
    ("last_page", ["An insight has at least one page.", "Un insight tiene al menos una página.", "Um insight tem pelo menos uma página.", "インサイトには少なくとも 1 ページが必要です。", "洞察至少要有一个页面。", "Un insight a au moins une page."]),
    ("dashboard_page", ["Dashboard page", "Página de panel", "Página de painel", "ダッシュボードページ", "仪表板页面", "Page de tableau de bord"]),
    ("paper_page", ["Paper report page", "Página de informe en papel", "Página de relatório em papel", "用紙レポートページ", "纸质报表页面", "Page de rapport papier"]),
    ("templates", ["Paper templates", "Plantillas de papel", "Modelos de papel", "用紙テンプレート", "纸质模板", "Modèles papier"]),
    ("templates_hint", ["A click adds the page, with the fields of the query you have open.", "Un clic añade la página, con los campos de la consulta que tienes abierta.", "Um clique adiciona a página, com os campos da consulta que está aberta.", "クリックすると、開いているクエリのフィールドでページを追加します。", "单击即可用当前打开的查询字段添加页面。", "Un clic ajoute la page, avec les champs de la requête ouverte."]),
    ("tpl_blank", ["Blank", "En blanco", "Em branco", "空白", "空白", "Vierge"]),
    ("tpl_invoice", ["Invoice", "Factura", "Fatura", "請求書", "发票", "Facture"]),
    ("tpl_listing", ["Sales listing", "Listado de ventas", "Listagem de vendas", "売上一覧", "销售清单", "Liste des ventes"]),
    ("tpl_terms", ["Terms & conditions", "Términos y condiciones", "Termos e condições", "利用規約", "条款与条件", "Conditions générales"]),
    ("needs_group", ["This template groups the rows: the query needs a field that is not a value.", "Esta plantilla agrupa las filas: la consulta necesita un campo que no sea un valor.", "Este modelo agrupa as linhas: a consulta precisa de um campo que não seja um valor.", "このテンプレートは行をグループ化します。値ではないフィールドがクエリに必要です。", "此模板对行分组：查询需要一个非数值字段。", "Ce modèle groupe les lignes : la requête a besoin d’un champ qui ne soit pas une valeur."]),
    ("page_added", ["Page “{}” added.", "Página «{}» añadida.", "Página “{}” adicionada.", "ページ「{}」を追加しました。", "已添加页面“{}”。", "Page « {} » ajoutée."]),
    ("page_removed", ["Page “{}” removed.", "Página «{}» quitada.", "Página “{}” removida.", "ページ「{}」を削除しました。", "已移除页面“{}”。", "Page « {} » retirée."]),
    ("changed", ["Page changed.", "Página cambiada.", "Página alterada.", "ページを変更しました。", "页面已更改。", "Page modifiée."]),
    ("closed_up", ["Page changed. Its elements were narrowed to fit the sheet.", "Página cambiada. Sus elementos se estrecharon para caber en la hoja.", "Página alterada. Os elementos foram estreitados para caber na folha.", "ページを変更しました。用紙に収まるように要素の幅を縮めました。", "页面已更改。元素已收窄以适应纸张。", "Page modifiée. Ses éléments ont été resserrés pour tenir sur la feuille."]),
    ("removed", ["Removed {}.", "Quitados: {}.", "Removidos: {}.", "{} 個を削除しました。", "已移除 {} 个。", "Retirés : {}."]),
    ("copied", ["Copied {}.", "Copiados: {}.", "Copiados: {}.", "{} 個をコピーしました。", "已复制 {} 个。", "Copiés : {}."]),
    ("selected", ["{} elements selected", "{} elementos seleccionados", "{} elementos selecionados", "{} 個の要素を選択中", "已选择 {} 个元素", "{} éléments sélectionnés"]),
    ("sheet", ["Sheet", "Hoja", "Folha", "用紙", "纸张", "Feuille"]),
    ("sheet_hint", ["Click a band or an element to change it. Delete removes the selected elements, and the arrows move them (Shift: further).", "Haz clic en una banda o un elemento para cambiarlo. Supr quita los elementos seleccionados y las flechas los mueven (Mayús: más lejos).", "Clique em uma faixa ou em um elemento para alterar. Delete remove os elementos selecionados e as setas movem (Shift: mais longe).", "バンドまたは要素をクリックして変更します。Delete で選択した要素を削除し、矢印キーで移動します (Shift で大きく)。", "单击带区或元素即可更改。Delete 移除所选元素，方向键移动它们（Shift 移动更远）。", "Cliquez sur une bande ou un élément pour le modifier. Suppr retire les éléments sélectionnés, les flèches les déplacent (Maj : plus loin)."]),
    ("size", ["Size", "Tamaño", "Tamanho", "サイズ", "大小", "Taille"]),
    ("custom_size", ["Custom", "Personalizado", "Sob medida", "カスタム", "自定义", "Personnalisée"]),
    ("unit", ["Unit", "Unidad", "Unidade", "単位", "单位", "Unité"]),
    ("orientation", ["Orientation", "Orientación", "Orientação", "向き", "方向", "Orientation"]),
    ("portrait", ["Portrait", "Vertical", "Retrato", "縦", "纵向", "Portrait"]),
    ("landscape", ["Landscape", "Horizontal", "Paisagem", "横", "横向", "Paysage"]),
    ("margins", ["Margins (px)", "Márgenes (px)", "Margens (px)", "余白 (px)", "页边距 (px)", "Marges (px)"]),
    ("top", ["Top", "Superior", "Superior", "上", "上", "Haut"]),
    ("right", ["Right", "Derecha", "Direita", "右", "右", "Droite"]),
    ("bottom", ["Bottom", "Inferior", "Inferior", "下", "下", "Bas"]),
    ("left", ["Left", "Izquierda", "Esquerda", "左", "左", "Gauche"]),
    ("center", ["Center", "Centro", "Centro", "中央", "居中", "Centre"]),
    ("rows", ["Rows", "Filas", "Linhas", "行", "行", "Lignes"]),
    ("rows_from", ["The rows come from", "Las filas vienen de", "As linhas vêm de", "行の取得元", "行来自", "Les lignes viennent de"]),
    ("kept", ["Text kept in this page", "Texto guardado en esta página", "Texto guardado nesta página", "このページに保存したテキスト", "保存在此页面中的文本", "Texte gardé dans cette page"]),
    ("kept_fields", ["Field names, separated by commas", "Nombres de los campos, separados por comas", "Nomes dos campos, separados por vírgulas", "フィールド名 (カンマ区切り)", "字段名，以逗号分隔", "Noms des champs, séparés par des virgules"]),
    ("add_row", ["Add a row", "Añadir una fila", "Adicionar uma linha", "行を追加", "添加行", "Ajouter une ligne"]),
    ("order", ["Order of the rows", "Orden de las filas", "Ordem das linhas", "行の順序", "行的顺序", "Ordre des lignes"]),
    ("as_come", ["As they come", "Como llegan", "Como chegam", "取得順", "按原顺序", "Telles quelles"]),
    ("descending", ["Descending", "Descendente", "Decrescente", "降順", "降序", "Décroissant"]),
    ("money", ["Money is written", "El dinero se escribe", "O dinheiro é escrito", "金額の表記", "金额写法", "L’argent s’écrit"]),
    ("height", ["Height", "Alto", "Altura", "高さ", "高度", "Hauteur"]),
    ("width", ["Width", "Ancho", "Largura", "幅", "宽度", "Largeur"]),
    ("place", ["Place and size", "Lugar y tamaño", "Lugar e tamanho", "位置とサイズ", "位置和大小", "Place et taille"]),
    ("zebra", ["Shade every other row", "Sombrear una fila de cada dos", "Sombrear uma linha sim, outra não", "1 行おきに網掛け", "隔行加底色", "Ombrer une ligne sur deux"]),
    ("grow", ["Grow with its paragraphs", "Crece con sus párrafos", "Cresce com os parágrafos", "段落に合わせて伸ばす", "随段落增高", "S’étend avec ses paragraphes"]),
    ("collapse", ["Take no room when it is empty", "No ocupa sitio si está vacía", "Não ocupa espaço quando vazia", "空のときは詰める", "为空时不占位置", "Ne prend pas de place si elle est vide"]),
    ("off", ["Do not print", "No imprimir", "Não imprimir", "印刷しない", "不打印", "Ne pas imprimer"]),
    ("new_page", ["Each group on a new sheet", "Cada grupo en una hoja nueva", "Cada grupo em uma folha nova", "グループごとに改ページ", "每组另起一页", "Chaque groupe sur une nouvelle feuille"]),
    ("repeat", ["Repeat its header on the next sheets", "Repetir su encabezado en las hojas siguientes", "Repetir o cabeçalho nas folhas seguintes", "次の用紙でもヘッダーを繰り返す", "在后续页重复组头", "Répéter son en-tête sur les feuilles suivantes"]),
    ("format", ["Written as", "Se escribe como", "Escrito como", "表示形式", "写作", "Écrit comme"]),
    ("auto", ["As its type", "Según su tipo", "Conforme o tipo", "型に従う", "按类型", "Selon son type"]),
    ("f_money", ["Money", "Dinero", "Dinheiro", "金額", "金额", "Montant"]),
    ("f_cents", ["Money with cents", "Dinero con céntimos", "Dinheiro com centavos", "金額 (小数 2 桁)", "金额（两位小数）", "Montant avec centimes"]),
    ("f_int", ["Whole number", "Número entero", "Número inteiro", "整数", "整数", "Nombre entier"]),
    ("f_dec", ["Decimal number", "Número decimal", "Número decimal", "小数", "小数", "Nombre décimal"]),
    ("f_percent", ["Percentage", "Porcentaje", "Porcentagem", "パーセント", "百分比", "Pourcentage"]),
    ("f_date", ["Date", "Fecha", "Data", "日付", "日期", "Date"]),
    ("text_size", ["Text size", "Tamaño del texto", "Tamanho do texto", "文字サイズ", "文字大小", "Taille du texte"]),
    ("bold", ["Bold", "Negrita", "Negrito", "太字", "粗体", "Gras"]),
    ("upper", ["Upper case", "Mayúsculas", "Maiúsculas", "大文字", "大写", "Majuscules"]),
    ("align", ["Alignment", "Alineación", "Alinhamento", "配置", "对齐", "Alignement"]),
    ("color", ["Color", "Color", "Cor", "色", "颜色", "Couleur"]),
    ("adds", ["Works out", "Calcula", "Calcula", "計算方法", "计算", "Calcule"]),
    ("over", ["Over", "Sobre", "Sobre", "対象", "范围", "Sur"]),
    ("over_group", ["The group", "El grupo", "O grupo", "グループ", "该组", "Le groupe"]),
    ("over_report", ["The whole report", "Todo el informe", "O relatório inteiro", "レポート全体", "整个报表", "Tout le rapport"]),
    ("times", ["Multiplied by", "Multiplicado por", "Multiplicado por", "掛ける数", "乘以", "Multiplié par"]),
    ("weight", ["Line weight", "Grosor de la línea", "Espessura da linha", "線の太さ", "线条粗细", "Épaisseur du trait"]),
    ("fill", ["Fill", "Relleno", "Preenchimento", "塗りつぶし", "填充", "Remplissage"]),
    ("outline", ["Outline", "Contorno", "Contorno", "輪郭線", "边框", "Contour"]),
    ("none", ["None", "Ninguno", "Nenhum", "なし", "无", "Aucun"]),
    ("upload", ["Add a picture (PNG or JPEG)", "Añadir una imagen (PNG o JPEG)", "Adicionar uma imagem (PNG ou JPEG)", "画像を追加 (PNG または JPEG)", "添加图片（PNG 或 JPEG）", "Ajouter une image (PNG ou JPEG)"]),
    ("type", ["Type", "Tipo", "Tipo", "種類", "类型", "Type"]),
    ("value", ["Value", "Valor", "Valor", "値", "值", "Valeur"]),
    ("correction", ["Error correction", "Corrección de errores", "Correção de erros", "誤り訂正", "纠错级别", "Correction d’erreurs"]),
    ("by_length", ["By its length", "Según su longitud", "Conforme o tamanho", "長さに従う", "按长度", "Selon sa longueur"]),
    ("readable", ["Print the value under it", "Imprimir el valor debajo", "Imprimir o valor embaixo", "下に値を印刷する", "在下方打印该值", "Imprimer la valeur dessous"]),
    ("dark", ["Bars", "Barras", "Barras", "バー", "条", "Barres"]),
    ("light", ["Background", "Fondo", "Fundo", "背景", "背景", "Fond"]),
    ("style_hint", ["A paper page has no theme: each element's look is in the Format tab.", "Una página de papel no tiene tema: el aspecto de cada elemento está en la pestaña Formato.", "Uma página de papel não tem tema: a aparência de cada elemento fica na aba Formato.", "用紙ページにテーマはありません。各要素の外観は「書式」タブにあります。", "纸质页面没有主题：每个元素的外观在“格式”选项卡中。", "Une page papier n’a pas de thème : l’aspect de chaque élément est dans l’onglet Format."]),
    ("tokens", ["In a text you can write {page}, {pages}, {gpage}, {gpages}, {printed}, {user}, {access}, {insight}, {rows}, or a field's name in braces.", "En un texto puedes escribir {page}, {pages}, {gpage}, {gpages}, {printed}, {user}, {access}, {insight}, {rows}, o el nombre de un campo entre llaves.", "Em um texto você pode escrever {page}, {pages}, {gpage}, {gpages}, {printed}, {user}, {access}, {insight}, {rows}, ou o nome de um campo entre chaves.", "テキストには {page}、{pages}、{gpage}、{gpages}、{printed}、{user}、{access}、{insight}、{rows}、または波かっこで囲んだフィールド名を書けます。", "文本中可以写 {page}、{pages}、{gpage}、{gpages}、{printed}、{user}、{access}、{insight}、{rows}，或用大括号括起的字段名。", "Dans un texte, vous pouvez écrire {page}, {pages}, {gpage}, {gpages}, {printed}, {user}, {access}, {insight}, {rows}, ou le nom d’un champ entre accolades."]),
    ("c_new", ["Text", "Texto", "Texto", "テキスト", "文本", "Texte"]),
    ("c_invoice", ["INVOICE", "FACTURA", "FATURA", "請求書", "发票", "FACTURE"]),
    ("c_group_sheet", ["Page {gpage} of {gpages}", "Página {gpage} de {gpages}", "Página {gpage} de {gpages}", "{gpage} / {gpages} ページ", "第 {gpage} 页，共 {gpages} 页", "Page {gpage} sur {gpages}"]),
    ("c_sheet", ["Page {page} of {pages}", "Página {page} de {pages}", "Página {page} de {pages}", "{page} / {pages} ページ", "第 {page} 页，共 {pages} 页", "Page {page} sur {pages}"]),
    ("c_printed", ["Printed {printed}", "Impreso el {printed}", "Impresso em {printed}", "印刷日時 {printed}", "打印时间 {printed}", "Imprimé le {printed}"]),
    ("c_subtotal", ["Subtotal", "Subtotal", "Subtotal", "小計", "小计", "Sous-total"]),
    ("c_tax", ["Tax (10%)", "Impuesto (10 %)", "Imposto (10%)", "税 (10%)", "税（10%）", "Taxe (10 %)"]),
    ("c_total", ["Total", "Total", "Total", "合計", "合计", "Total"]),
    ("c_due", ["Payment is due within 30 days. Thank you for your business.", "El pago vence en 30 días. Gracias por su compra.", "O pagamento vence em 30 dias. Obrigado pela preferência.", "お支払い期限は 30 日以内です。ご利用ありがとうございます。", "请在 30 天内付款。感谢惠顾。", "Le paiement est dû sous 30 jours. Merci de votre confiance."]),
    ("c_terms", ["Terms & conditions", "Términos y condiciones", "Termos e condições", "利用規約", "条款与条件", "Conditions générales"]),
    ("c_clause", ["Clause", "Cláusula", "Cláusula", "条項", "条款", "Clause"]),
    ("c_clause_text", ["Write the text of this clause here. The band grows with it, and a long clause goes on to the next sheet between its lines.", "Escribe aquí el texto de esta cláusula. La banda crece con él, y una cláusula larga sigue en la hoja siguiente entre sus líneas.", "Escreva aqui o texto desta cláusula. A faixa cresce com ele, e uma cláusula longa continua na folha seguinte entre as linhas.", "この条項の本文をここに書きます。バンドは本文に合わせて伸び、長い条項は行の間で次の用紙に続きます。", "在此填写该条款的正文。带区会随之增高，较长的条款会在行间续到下一页。", "Écrivez ici le texte de cette clause. La bande s’étend avec lui, et une clause longue continue sur la feuille suivante entre deux lignes."]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_in_every_language_once_with_its_tokens() {
        let tokens = |s: &str| {
            let mut t: Vec<String> = s.split('{').skip(1).filter_map(|p| p.split_once('}')).map(|(n, _)| n.to_owned()).collect();
            t.sort();
            t
        };
        for (i, (k, w)) in WORDS.iter().enumerate() {
            assert!(!WORDS[..i].iter().any(|(o, _)| o == k), "{k} twice");
            for (c, s) in CODES.iter().zip(w) {
                assert!(!s.trim().is_empty() && tokens(s) == tokens(w[0]), "{k} in {c}: {s}");
            }
        }
        // Every word the designer asks for is here.
        let code = [include_str!("paper.rs"), include_str!("paper_edit.rs"), include_str!("paper_templates.rs")].concat();
        for part in code.split("w(\"").chain(code.split("word(t.code, \"")).filter(|p| !p.starts_with("// ")) {
            let key = part.split('"').next().unwrap_or_default();
            assert!(WORDS.iter().any(|(k, _)| *k == key), "{key}");
        }
    }
}
