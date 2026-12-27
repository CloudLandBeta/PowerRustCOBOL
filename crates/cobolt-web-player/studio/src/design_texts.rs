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
