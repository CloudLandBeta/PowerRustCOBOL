// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The words of the Styles tab (spec 125), a row each: English, Spanish, Portuguese, Japanese, Chinese, French.

const CODES: [&str; 6] = ["en", "es", "pt", "ja", "zh", "fr"];

/// The word `key` in language `code`. A key that is not in the table is its own word, which the tests refuse.
pub fn word(code: &str, key: &'static str) -> &'static str {
    let at = CODES.iter().position(|c| *c == code).unwrap_or(0);
    WORDS.iter().find(|(k, _)| *k == key).map_or(key, |(_, w)| w[at])
}

pub const WORDS: &[(&str, [&str; 6])] = &[
    ("style", ["Style", "Estilo", "Estilo", "スタイル", "样式", "Style"]),
    ("themes", ["Themes", "Temas", "Temas", "テーマ", "主题", "Thèmes"]),
    ("themes_one", ["A click dresses the selected visual.", "Un clic viste el visual seleccionado.", "Um clique veste o visual selecionado.", "クリックすると、選択したビジュアルに適用します。", "单击即可应用到所选视觉对象。", "Un clic habille le visuel sélectionné."]),
    ("themes_many", ["A click dresses the {} selected visuals.", "Un clic viste los {} visuales seleccionados.", "Um clique veste os {} visuais selecionados.", "クリックすると、選択した {} 個のビジュアルに適用します。", "单击即可应用到所选的 {} 个视觉对象。", "Un clic habille les {} visuels sélectionnés."]),
    ("themes_all", ["A click dresses the whole insight. Select visuals to dress only them: Shift-click adds one, ⌘A or Ctrl+A takes them all.", "Un clic viste todo el insight. Selecciona visuales para vestir solo esos: Mayús+clic añade uno, ⌘A o Ctrl+A los toma todos.", "Um clique veste o insight inteiro. Selecione visuais para vestir só eles: Shift+clique adiciona um, ⌘A ou Ctrl+A pega todos.", "クリックすると、インサイト全体に適用します。ビジュアルを選択すると、それだけに適用します。Shift+クリックで追加、⌘A または Ctrl+A ですべて選択します。", "单击即可应用到整个洞察。选择视觉对象则只应用到它们：Shift+单击可添加，⌘A 或 Ctrl+A 可全选。", "Un clic habille tout l’insight. Sélectionnez des visuels pour n’habiller qu’eux : Maj+clic en ajoute un, ⌘A ou Ctrl+A les prend tous."]),
    ("no_theme", ["Plain", "Sin tema", "Sem tema", "なし", "无主题", "Sans thème"]),
    ("inherit", ["Insight's", "Del insight", "Do insight", "インサイトと同じ", "同洞察", "De l’insight"]),
    ("applied", ["Theme “{}” applied.", "Tema «{}» aplicado.", "Tema “{}” aplicado.", "テーマ「{}」を適用しました。", "已应用主题“{}”。", "Thème « {} » appliqué."]),
    ("keep_own", ["{} visuals keep a style of their own.", "{} visuales conservan su propio estilo.", "{} visuais continuam com o estilo deles.", "{} 個のビジュアルは独自のスタイルのままです。", "{} 个视觉对象保留自己的样式。", "{} visuels gardent leur propre style."]),
    ("changed", ["Style changed.", "Estilo cambiado.", "Estilo alterado.", "スタイルを変更しました。", "样式已更改。", "Style modifié."]),
    ("moved", ["Moved “{}”.", "«{}» movido.", "“{}” mudou de lugar.", "「{}」を移動しました。", "已移动“{}”。", "« {} » déplacé."]),
    ("new_css", ["New theme (CSS)", "Tema nuevo (CSS)", "Novo tema (CSS)", "新しいテーマ (CSS)", "新建主题 (CSS)", "Nouveau thème (CSS)"]),
    ("save_as", ["Save this style as a theme", "Guardar este estilo como tema", "Salvar este estilo como tema", "このスタイルをテーマとして保存", "将此样式存为主题", "Enregistrer ce style comme thème"]),
    ("import_css", ["Import a .css file", "Importar un archivo .css", "Importar um arquivo .css", ".css ファイルを読み込む", "导入 .css 文件", "Importer un fichier .css"]),
    ("edit_css", ["Edit “{}”", "Editar «{}»", "Editar “{}”", "「{}」を編集", "编辑“{}”", "Modifier « {} »"]),
    ("delete_css", ["Delete “{}”", "Eliminar «{}»", "Excluir “{}”", "「{}」を削除", "删除“{}”", "Supprimer « {} »"]),
    ("theme_name", ["Theme name", "Nombre del tema", "Nome do tema", "テーマ名", "主题名称", "Nom du thème"]),
    ("theme_css", ["Theme's CSS", "CSS del tema", "CSS do tema", "テーマの CSS", "主题的 CSS", "CSS du thème"]),
    ("save", ["Save", "Guardar", "Salvar", "保存", "保存", "Enregistrer"]),
    ("cancel", ["Cancel", "Cancelar", "Cancelar", "キャンセル", "取消", "Annuler"]),
    ("css_ok", ["The theme reads well.", "El tema se lee bien.", "O tema está certo.", "テーマは正しく読めます。", "主题读取正常。", "Le thème se lit bien."]),
    ("saved", ["Theme “{}” saved.", "Tema «{}» guardado.", "Tema “{}” salvo.", "テーマ「{}」を保存しました。", "已保存主题“{}”。", "Thème « {} » enregistré."]),
    ("deleted", ["Theme “{}” deleted.", "Tema «{}» eliminado.", "Tema “{}” excluído.", "テーマ「{}」を削除しました。", "已删除主题“{}”。", "Thème « {} » supprimé."]),
    ("built_in", ["“{}” is a theme of the Studio's: give yours another name.", "«{}» es un tema del Studio: ponle otro nombre al tuyo.", "“{}” é um tema do Studio: dê outro nome ao seu.", "「{}」はスタジオのテーマです。別の名前を付けてください。", "“{}”是 Studio 自带的主题：请换个名称。", "« {} » est un thème du Studio : donnez un autre nom au vôtre."]),
    ("card", ["Card", "Tarjeta", "Cartão", "カード", "卡片", "Carte"]),
    ("page", ["Page background", "Fondo de la página", "Fundo da página", "ページの背景", "页面背景", "Fond de la page"]),
    ("color", ["Color", "Color", "Cor", "色", "颜色", "Couleur"]),
    ("text", ["Text", "Texto", "Texto", "文字", "文字", "Texte"]),
    ("opacity", ["Opacity", "Opacidad", "Opacidade", "不透明度", "不透明度", "Opacité"]),
    ("blur_behind", ["Blur what is behind", "Desenfocar lo de detrás", "Desfocar o que está atrás", "背後をぼかす", "模糊背后内容", "Flouter l’arrière-plan"]),
    ("corners", ["Round corners", "Esquinas redondeadas", "Cantos arredondados", "角の丸み", "圆角", "Coins arrondis"]),
    ("border", ["Border", "Borde", "Borda", "枠線", "边框", "Bordure"]),
    ("width", ["Width", "Ancho", "Largura", "幅", "宽度", "Largeur"]),
    ("gradients", ["Gradients", "Degradados", "Degradês", "グラデーション", "渐变", "Dégradés"]),
    ("gradient", ["Gradient {}", "Degradado {}", "Degradê {}", "グラデーション {}", "渐变 {}", "Dégradé {}"]),
    ("add_gradient", ["Add a gradient", "Añadir un degradado", "Adicionar um degradê", "グラデーションを追加", "添加渐变", "Ajouter un dégradé"]),
    ("add_color", ["Add a color", "Añadir un color", "Adicionar uma cor", "色を追加", "添加颜色", "Ajouter une couleur"]),
    ("remove", ["Remove", "Quitar", "Remover", "削除", "移除", "Retirer"]),
    ("shape", ["Shape", "Forma", "Forma", "形", "形状", "Forme"]),
    ("linear", ["Linear", "Lineal", "Linear", "線形", "线性", "Linéaire"]),
    ("radial", ["Radial", "Radial", "Radial", "放射状", "径向", "Radial"]),
    ("conic", ["Conic", "Cónico", "Cônico", "円錐", "锥形", "Conique"]),
    ("angle", ["Angle", "Ángulo", "Ângulo", "角度", "角度", "Angle"]),
    ("center_x", ["Center, across", "Centro, horizontal", "Centro, na horizontal", "中心（横）", "中心（水平）", "Centre, horizontal"]),
    ("center_y", ["Center, down", "Centro, vertical", "Centro, na vertical", "中心（縦）", "中心（垂直）", "Centre, vertical"]),
    ("at", ["Position", "Posición", "Posição", "位置", "位置", "Position"]),
    ("series_color", ["The series' own color", "El color de la serie", "A cor da própria série", "系列の色", "系列自身的颜色", "La couleur de la série"]),
    ("marks", ["Bars, lines and slices", "Barras, líneas y sectores", "Barras, linhas e fatias", "棒・線・扇形", "柱、线与扇区", "Barres, lignes et parts"]),
    ("series_colors", ["Series colors", "Colores de las series", "Cores das séries", "系列の色", "系列颜色", "Couleurs des séries"]),
    ("shadow_glow", ["Shadow and glow", "Sombra y brillo", "Sombra e brilho", "影と光彩", "阴影与发光", "Ombre et lueur"]),
    ("shadow", ["Drop shadow on the card", "Sombra de la tarjeta", "Sombra do cartão", "カードの影", "卡片阴影", "Ombre portée de la carte"]),
    ("glow", ["Glow around the card", "Brillo alrededor de la tarjeta", "Brilho em volta do cartão", "カードの光彩", "卡片发光", "Lueur autour de la carte"]),
    ("markShadow", ["Drop shadow on the bars, lines and slices", "Sombra de barras, líneas y sectores", "Sombra das barras, linhas e fatias", "棒・線・扇形の影", "柱、线与扇区的阴影", "Ombre des barres, lignes et parts"]),
    ("markGlow", ["Glow around the bars, lines and slices", "Brillo de barras, líneas y sectores", "Brilho das barras, linhas e fatias", "棒・線・扇形の光彩", "柱、线与扇区的发光", "Lueur des barres, lignes et parts"]),
    ("across", ["Across", "Horizontal", "Na horizontal", "横", "水平", "Horizontal"]),
    ("down", ["Down", "Vertical", "Na vertical", "縦", "垂直", "Vertical"]),
    ("softness", ["Softness", "Suavidad", "Suavidade", "ぼかし", "柔和度", "Douceur"]),
    ("size", ["Size", "Tamaño", "Tamanho", "大きさ", "大小", "Taille"]),
    ("motion", ["Movement", "Movimiento", "Movimento", "動き", "动效", "Mouvement"]),
    ("hover", ["Card under the pointer", "Tarjeta bajo el puntero", "Cartão embaixo do ponteiro", "ポインターの下のカード", "指针下的卡片", "Carte sous le pointeur"]),
    ("markHover", ["Bar or slice under the pointer", "Barra o sector bajo el puntero", "Barra ou fatia embaixo do ponteiro", "ポインターの下の棒・扇形", "指针下的柱或扇区", "Barre ou part sous le pointeur"]),
    ("enter", ["Entrance", "Entrada", "Entrada", "登場", "入场", "Entrée"]),
    ("ease", ["Pace", "Ritmo", "Ritmo", "緩急", "节奏", "Rythme"]),
    ("enterMs", ["How long", "Duración", "Duração", "長さ", "时长", "Durée"]),
    ("stagger", ["One value after another", "Un valor tras otro", "Um valor depois do outro", "値を順番に", "数值依次出现", "Une valeur après l’autre"]),
    ("idle", ["While it is on screen", "Mientras está en pantalla", "Enquanto está na tela", "表示中", "显示期间", "Tant qu’il est à l’écran"]),
    ("play", ["Play", "Reproducir", "Reproduzir", "再生", "播放", "Lire"]),
    ("none", ["None", "Nada", "Nenhum", "なし", "无", "Aucun"]),
    ("lift", ["Rises", "Se eleva", "Sobe", "浮き上がる", "升起", "Se soulève"]),
    ("grow", ["Grows", "Crece", "Cresce", "大きくなる", "放大", "Grandit"]),
    ("tilt", ["Tilts with the pointer", "Se inclina con el puntero", "Inclina com o ponteiro", "ポインターに合わせて傾く", "随指针倾斜", "S’incline avec le pointeur"]),
    ("bright", ["Lights up", "Se ilumina", "Acende", "明るくなる", "变亮", "S’illumine"]),
    ("fade", ["Fades in", "Aparece poco a poco", "Aparece aos poucos", "フェードイン", "淡入", "Apparaît en fondu"]),
    ("rise", ["Rises in", "Entra desde abajo", "Entra de baixo", "下から入る", "从下方进入", "Entre par le bas"]),
    ("slide", ["Slides in", "Entra desde un lado", "Entra pelo lado", "横から入る", "从侧面滑入", "Entre par le côté"]),
    ("zoom", ["Zooms in", "Se acerca", "Entra com zoom", "ズームイン", "缩放进入", "Zoome"]),
    ("ease-out", ["Fast, then slow", "Rápido y luego lento", "Rápido, depois devagar", "速く、次第に遅く", "先快后慢", "Vite puis lentement"]),
    ("ease-in-out", ["Slow, fast, slow", "Lento, rápido, lento", "Devagar, rápido, devagar", "遅く・速く・遅く", "慢—快—慢", "Lent, rapide, lent"]),
    ("even", ["Even", "Constante", "Constante", "一定", "匀速", "Constant"]),
    ("spring", ["Spring", "Resorte", "Mola", "ばね", "弹簧", "Ressort"]),
    ("float", ["Floats", "Flota", "Flutua", "漂う", "漂浮", "Flotte"]),
    ("pulse", ["Pulses", "Late", "Pulsa", "脈打つ", "脉动", "Palpite"]),
    ("backdrop", ["Background animation", "Animación de fondo", "Animação de fundo", "背景アニメーション", "背景动画", "Animation de fond"]),
    ("aurora", ["Aurora", "Aurora", "Aurora", "オーロラ", "极光", "Aurore"]),
    ("waves", ["Waves", "Olas", "Ondas", "波", "波浪", "Vagues"]),
    ("constellation", ["Constellation", "Constelación", "Constelação", "星座", "星座", "Constellation"]),
    ("drift", ["Drift", "Deriva", "Deriva", "漂流", "漂移", "Dérive"]),
    ("stars", ["Passing stars", "Estrellas que pasan", "Estrelas passando", "流れる星", "流动的星星", "Étoiles qui passent"]),
    ("speed", ["Speed", "Velocidad", "Velocidade", "速さ", "速度", "Vitesse"]),
    ("star_count", ["Number of stars", "Número de estrellas", "Número de estrelas", "星の数", "星星数量", "Nombre d’étoiles"]),
    ("picture", ["Vector image", "Imagen vectorial", "Imagem vetorial", "ベクター画像", "矢量图", "Image vectorielle"]),
    ("contours", ["Contours", "Curvas de nivel", "Curvas de nível", "等高線", "等高线", "Courbes de niveau"]),
    ("blueprint", ["Blueprint grid", "Cuadrícula de plano", "Grade de planta", "設計図の方眼", "蓝图网格", "Grille de plan"]),
    ("isometric", ["Isometric", "Isométrico", "Isométrico", "アイソメトリック", "等轴测", "Isométrique"]),
    ("fit", ["Fit", "Ajuste", "Ajuste", "収め方", "适配方式", "Ajustement"]),
    ("cover", ["Fill the page", "Cubrir la página", "Cobrir a página", "ページ全体を覆う", "铺满页面", "Couvrir la page"]),
    ("contain", ["Show it whole", "Mostrarla entera", "Mostrar inteira", "全体を表示", "完整显示", "L’afficher en entier"]),
    ("tile", ["Repeat", "Repetir", "Repetir", "繰り返す", "平铺", "Répéter"]),
    ("import_svg", ["Choose an .svg file", "Elegir un archivo .svg", "Escolher um arquivo .svg", ".svg ファイルを選ぶ", "选择 .svg 文件", "Choisir un fichier .svg"]),
    ("picture_note", ["SVG only, up to 512 KB. It is stored in the insight without scripts, links, bitmaps, animations or anything read from elsewhere. It takes the animation's place.", "Solo SVG, hasta 512 KB. Se guarda en el insight sin scripts, enlaces, mapas de bits, animaciones ni nada que se lea de otro lugar. Ocupa el lugar de la animación.", "Só SVG, até 512 KB. Fica guardada no insight sem scripts, links, bitmaps, animações nem nada que seja lido de outro lugar. Ela entra no lugar da animação.", "SVG のみ、512 KB まで。スクリプト、リンク、ビットマップ、アニメーション、外部から読み込むものを除いてインサイトに保存されます。背景アニメーションの代わりに表示されます。", "仅限 SVG，最大 512 KB。存入洞察时会去除脚本、链接、位图、动画以及任何从别处读取的内容。它会取代背景动画。", "SVG uniquement, jusqu’à 512 Ko. Elle est enregistrée dans l’insight sans scripts, liens, images bitmap, animations ni rien qui soit lu ailleurs. Elle prend la place de l’animation."]),
    ("picture_added", ["“{}” is behind the page.", "«{}» está detrás de la página.", "“{}” está atrás da página.", "「{}」をページの背景にしました。", "“{}”已设为页面背景。", "« {} » est derrière la page."]),
    ("picture_cleaned", ["“{}” is behind the page, without {} parts that may not be in it (scripts, links, bitmaps, animations or outside references).", "«{}» está detrás de la página, sin {} partes que no puede tener (scripts, enlaces, mapas de bits, animaciones o referencias externas).", "“{}” está atrás da página, sem {} partes que não pode ter (scripts, links, bitmaps, animações ou referências externas).", "「{}」をページの背景にしました。含められない {} 個の部分（スクリプト、リンク、ビットマップ、アニメーション、外部参照）は除きました。", "“{}”已设为页面背景，并去除了 {} 处不允许的内容（脚本、链接、位图、动画或外部引用）。", "« {} » est derrière la page, sans {} parties qu’elle ne peut contenir (scripts, liens, images bitmap, animations ou références externes)."]),
    ("strength", ["Strength", "Intensidad", "Intensidade", "強さ", "强度", "Intensité"]),
    ("seconds", ["One turn", "Una vuelta", "Uma volta", "1 周の時間", "一圈时长", "Un tour"]),
    ("colors", ["Colors", "Colores", "Cores", "色", "颜色", "Couleurs"]),
    ("position", ["Position on {}", "Posición en {}", "Posição no {}", "{} での位置", "在{}上的位置", "Position sur {}"]),
    ("free", ["Place it freely, off the grid", "Colocarlo libremente, fuera de la cuadrícula", "Posicionar livremente, fora da grade", "グリッドを離れて自由に配置", "脱离网格自由放置", "Le placer librement, hors de la grille"]),
    ("left_pct", ["From the left, %", "Desde la izquierda, %", "Da esquerda, %", "左から (%)", "距左侧 (%)", "Depuis la gauche, %"]),
    ("top_px", ["From the top, px", "Desde arriba, px", "Do topo, px", "上から (px)", "距顶部 (px)", "Depuis le haut, px"]),
    ("width_pct", ["Width, %", "Ancho, %", "Largura, %", "幅 (%)", "宽度 (%)", "Largeur, %"]),
    ("height_px", ["Height, px", "Alto, px", "Altura, px", "高さ (px)", "高度 (px)", "Hauteur, px"]),
    ("column", ["Column", "Columna", "Coluna", "列", "列", "Colonne"]),
    ("row", ["Row", "Fila", "Linha", "行", "行", "Ligne"]),
    ("columns", ["Columns wide", "Columnas de ancho", "Colunas de largura", "列数", "占列数", "Colonnes de large"]),
    ("rows", ["Rows high", "Filas de alto", "Linhas de altura", "行数", "占行数", "Lignes de haut"]),
    ("front", ["Bring to front", "Traer al frente", "Trazer para a frente", "最前面へ", "置于顶层", "Mettre devant"]),
    ("back", ["Send to back", "Enviar al fondo", "Mandar para trás", "最背面へ", "置于底层", "Mettre derrière"]),
    ("drag_hint", ["Drag the visual to move it, or its corner to resize it. The arrow keys move it too, and with Shift they resize it.", "Arrastra el visual para moverlo, o su esquina para cambiar su tamaño. Las flechas también lo mueven y, con Mayús, cambian su tamaño.", "Arraste o visual para mudar de lugar, ou o canto dele para mudar o tamanho. As setas também movem e, com Shift, mudam o tamanho.", "ドラッグで移動、角のドラッグでサイズを変更します。矢印キーでも移動でき、Shift を押しながらだとサイズを変更します。", "拖动视觉对象可移动，拖动其角可调整大小。方向键也可移动，按住 Shift 则调整大小。", "Faites glisser le visuel pour le déplacer, ou son coin pour le redimensionner. Les flèches le déplacent aussi et, avec Maj, le redimensionnent."]),
    ("reset", ["Reset", "Restablecer", "Voltar ao tema", "リセット", "重置", "Rétablir"]),
    ("selected", ["{} visuals selected", "{} visuales seleccionados", "{} visuais selecionados", "{} 個のビジュアルを選択中", "已选择 {} 个视觉对象", "{} visuels sélectionnés"]),
    ("selected_hint", ["The Styles tab changes them together. To choose data and titles, select one.", "La pestaña Estilos los cambia juntos. Para elegir datos y títulos, selecciona uno.", "A aba Estilos muda todos juntos. Para escolher dados e títulos, selecione só um.", "［スタイル］タブでまとめて変更できます。データやタイトルは 1 つ選択して設定します。", "“样式”选项卡可一并更改它们。要选择数据和标题，请只选一个。", "L’onglet Styles les modifie ensemble. Pour choisir données et titres, n’en sélectionnez qu’un."]),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_word_is_in_every_language_once() {
        for (i, (k, w)) in WORDS.iter().enumerate() {
            assert!(!WORDS[..i].iter().any(|(o, _)| o == k), "{k} twice");
            let holes = w[0].matches("{}").count();
            for (c, s) in CODES.iter().zip(w) {
                assert!(!s.trim().is_empty() && s.matches("{}").count() == holes, "{k} in {c}: {s}");
            }
        }
        assert_eq!((word("pt", "save"), word("xx", "save")), ("Salvar", "Save"));
    }
}
