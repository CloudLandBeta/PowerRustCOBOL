// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The closed vocabulary of control and collection **methods**.
//!
//! Shared by the runtime, which decides with it whether `X::name(…)` is a call
//! or a collection subscript (`Items(4)`), and by the parser, which ends a
//! MOVE's receiving fields at a method call — a method never receives a value,
//! so `ME::SetProperty(…)` on the line after `MOVE A TO B` is the next
//! statement, not a second receiver of the MOVE.

/// The methods of an ordinary DATA ITEM's value — `WS-TEXT::Trim()`,
/// `WS-CSV::Split(",")(2)` — in EVERY spelling the evaluator accepts. A data
/// item has no others: the runtime and the analyser both ask this list, so a
/// name that is not on it is an error rather than an expression that quietly
/// comes out empty.
///
/// This is the list of what RUNS. What a developer is told to WRITE is
/// [`CANONICAL_DATA_ITEM_METHODS`]; the other spellings stay on this list so
/// that no program written before the single spelling was chosen breaks, and
/// [`canonical_data_item_method`] maps each of them to the one to write.
pub const DATA_ITEM_METHODS: &[&str] = &[
    "Trim",
    "UpperCase",
    "ToUpperCase",
    "Upper",
    "LowerCase",
    "ToLowerCase",
    "Lower",
    "Replace",
    "Len",
    "Length",
    "Split",
];

/// The ONE spelling of each value method of a data item — the one the
/// documentation teaches, IntelliSense offers and the editor rewrites the
/// others to (operator, 2026-10-10: "remove the redundancy of method naming").
pub const CANONICAL_DATA_ITEM_METHODS: &[&str] = &["Trim", "Upper", "Lower", "Replace", "Len", "Split"];

/// The methods of a **collection** (spec 109 §5.3): what follows a `Split(sep)` in
/// a chain, one spelling each and no alias. `Map`, `Filter`, `SortByDescending` and
/// `Take` answer a collection; `Join`, `Sum` and `Max` reduce one to a value. They
/// are not value methods of a plain data item — `WS-TEXT::Join(",")` is an error
/// — so they are not on [`DATA_ITEM_METHODS`]; the analyser and the evaluator
/// accept them as the links of a chain that starts with a collection.
pub const COLLECTION_METHODS: &[&str] = &["Join", "Map", "Filter", "Sum", "Max", "SortByDescending", "Take"];

/// `X::Format(…)` (spec 109 §5.2): a data item shows itself in a format. It is a
/// method of a data item, but not one of [`DATA_ITEM_METHODS`] — a plain item with
/// no `FORMAT` clause has nothing to show without a name — and a control's own
/// `Format` property (DateTimePicker, Viewer) keeps its meaning.
pub fn is_format_method(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case("Format")
}

/// The methods of a **control collection** (spec 109 §5.4): `Descendants()` and
/// `Controls(id …)` answer one, `SetProperties("Name" value …)` writes to every control
/// in it. They are methods of a control (or of `ME`), listed so that none reads as a
/// subscript.
pub const CONTROL_COLLECTION_METHODS: &[&str] = &["Descendants", "Controls", "SetProperties"];

/// `true` if `name` is a collection method (see [`COLLECTION_METHODS`]); case does
/// not matter.
pub fn is_collection_method(name: &str) -> bool {
    COLLECTION_METHODS.iter().any(|m| m.eq_ignore_ascii_case(name.trim()))
}

/// The spellings that still run but are no longer written, each with the
/// canonical spelling it stands for. Matched without regard to case.
pub const DATA_ITEM_METHOD_ALIASES: &[(&str, &str)] = &[
    ("UpperCase", "Upper"),
    ("ToUpperCase", "Upper"),
    ("LowerCase", "Lower"),
    ("ToLowerCase", "Lower"),
    ("Length", "Len"),
];

/// `true` if `name` is a value method a data item answers (see
/// [`DATA_ITEM_METHODS`]); case does not matter.
pub fn is_data_item_method(name: &str) -> bool {
    DATA_ITEM_METHODS.iter().any(|m| m.eq_ignore_ascii_case(name.trim()))
}

/// The canonical spelling `name` should be written as, when `name` is an older
/// spelling of a value method: `Some("Upper")` for `UpperCase`, `ToUpperCase`
/// (and `touppercase`, `UPPERCASE` …), `Some("Lower")` for `LowerCase` and
/// `ToLowerCase`, `Some("Len")` for `Length`.
///
/// `None` for a name that is already canonical — `Upper`, `Trim`, `len` — and
/// for every name that is not a value method at all. Case is never "corrected"
/// on a canonical name: COBOL does not distinguish it, and rewriting `upper`
/// to `Upper` would be churn with no meaning.
pub fn canonical_data_item_method(name: &str) -> Option<&'static str> {
    let name = name.trim();
    DATA_ITEM_METHOD_ALIASES
        .iter()
        .find(|(alias, _)| alias.eq_ignore_ascii_case(name))
        .map(|(_, canonical)| *canonical)
}

/// The name `COBOL::SqlDatabase` takes in the syntax tree (WASM-015 AC11): the
/// program-level SQL database, a SqlDatabase that needs no control on a form.
/// The parser rewrites the two-word receiver `COBOL::SqlDatabase` to this one
/// word, so `COBOL::SqlDatabase::Query(sql)` is an ordinary member call on an
/// object of that name and runs through the verbs of the SqlDatabase control —
/// `Open`, `Execute`, `Query`, `Fetch`, `FetchAll`, `ColumnNames`,
/// `BeginTransaction`, `Commit`, `Rollback`, `Close` — with no `EXEC SQL`.
pub const SQL_DATABASE_OBJECT: &str = "COBOL-SQLDATABASE";

/// The spelling the developer writes after `COBOL::`.
pub const SQL_DATABASE_MEMBER: &str = "SqlDatabase";

/// `true` if `name` is the program-level SQL database (see [`SQL_DATABASE_OBJECT`]).
pub fn is_sql_database_object(name: &str) -> bool {
    name.trim().eq_ignore_ascii_case(SQL_DATABASE_OBJECT)
}

/// The value methods that are **properties**: `Len` (and its older spelling
/// `Length`) is written without parentheses — `WS-TEXT::Len`, `WS-TEXT::Trim()::Len`.
/// `WS-TEXT::Len()` is not a program (operator, 2026-11-01); the analyser, the
/// interpreter and the WebAssembly generator refuse it with [`property_called_message`].
pub const VALUE_PROPERTIES: &[&str] = &["Len", "Length"];

/// `true` if `name` is a value property (see [`VALUE_PROPERTIES`]); case does not matter.
pub fn is_value_property(name: &str) -> bool {
    VALUE_PROPERTIES.iter().any(|m| m.eq_ignore_ascii_case(name.trim()))
}

/// The error for a value property written as a call: `WS-A::Len()`.
pub fn property_called_message(root: &str, name: &str) -> String {
    format!(
        "'{}::{}()': {} is a property of a data item, not a method. Write '{}::{}' without the parentheses.",
        root.trim(),
        name.trim(),
        name.trim(),
        root.trim(),
        name.trim()
    )
}

/// What a data item does answer, as the sentence an error ends with. The older
/// spellings are named so that a developer who meets one in somebody else's
/// code learns that it works, and which spelling is the current one.
pub const DATA_ITEM_METHODS_TEXT: &str = "the methods Trim, Upper, Lower, Replace and Split, written with parentheses, and the property Len, written without them \
(UpperCase, ToUpperCase, LowerCase and ToLowerCase are older spellings of the methods and Length of the property; they still work)";

/// `true` if `name` is a recognised control/collection method. A `GET-`/`SET-`
/// prefix is always a method (explicit accessor, spec 010).
pub fn is_known_method(name: &str) -> bool {
    let m = name.to_ascii_uppercase();
    if m.starts_with("GET-") || m.starts_with("SET-") {
        return true;
    }
    matches!(
        m.as_str(),
        // Universal lifecycle / visibility / geometry
        "SHOW" | "HIDE" | "ENABLE" | "DISABLE" | "SETFOCUS" | "FOCUS"
            | "BRINGTOFRONT" | "SENDTOBACK" | "REFRESH" | "VALIDATE"
            | "MOVETO" | "RESIZE"
        // Generic / text / caption
            | "RESETCAPTION" | "CAPTIONISSET"
            | "SETPROPERTY" | "GETPROPERTY" | "SETCAPTION" | "SETTEXT"
            | "GETCAPTION" | "GETTEXT" | "APPENDTEXT" | "SETCOLOR" | "SELECTALL"
            | "CLEAR"
        // Checkbox / radio
            | "ISCHECKED" | "SETCHECKED" | "SELECT" | "TOGGLE"
        // Numeric value
            | "SETVALUE" | "GETVALUE" | "INCREMENT" | "DECREMENT" | "RESET"
        // Items / list / combo
            | "ADDITEM" | "REMOVEITEM" | "REMOVEAT" | "GETSELECTED" | "GETSELECTEDINDEX"
            | "GETINDEX" | "SETSELECTEDINDEX" | "SETINDEX" | "GETCOUNT"
            | "LOADFROMFILE"
        // DataGrid
            | "GETROWCOUNT" | "GETCELLVALUE" | "SETCELLVALUE" | "ADDROW"
            | "DELETEROW" | "CLEARROWS" | "SORT" | "SETFILTER" | "CLEARFILTERS"
            | "FREEZECOLUMNS" | "FREEZEROWS" | "SETROWHEIGHT" | "SETCOLUMNWIDTH" | "SETCOLUMNTITLE"
            | "GETSELECTEDTEXT" | "COPYSELECTION" | "EXPORTCSV"
        // TreeView — walking the tree, and reading a node. Every one takes the
        // node's INDEX, so every one MUST be listed here: an unlisted name
        // parses its parens as a collection subscript instead of as a call, and
        // `TV::NodeParent(3)` would silently mean "element 3 of NodeParent".
            | "ADDNODE"
            | "REMOVENODE" | "EXPANDALL" | "COLLAPSEALL" | "GETSELECTEDNODE" | "SETSELECTEDNODE"
            // Spec 072 — AgentObject tools.
            | "ADDTOOL" | "ADDTOOLPARAMETER" | "REMOVETOOL" | "SETTOOLRESULT" | "ALLOWFILE" | "DENYFILE"
            | "REGISTERFILE" | "UNREGISTERFILE"
            // Spec 068 — the KnowledgeBase control.
            | "CREATECOLLECTION" | "REMOVECOLLECTION" | "LISTCOLLECTIONS" | "GETCOLLECTION"
            | "LISTDOCUMENTS" | "GETDOCUMENT" | "GETRESULTDOCUMENT" | "GETRESULTHEADING"
            | "GETRESULTPASSAGE" | "GETRESULTSCORE" | "ADDDOCUMENT" | "UPDATEDOCUMENT"
            | "IMPORTDOCUMENT" | "DELETEDOCUMENT" | "REINDEX" | "FETCHMODEL"
            | "ALLOWKNOWLEDGEBASE" | "DENYKNOWLEDGEBASE"
            // (SEARCH and CANCEL are listed below, for WebSearch and the async
            // controls.)
            // Spec 066 — SideMenu rows added at run time.
            | "ADDSECTION" | "SETITEMLABEL" | "SETITEMICON" | "SETITEMBADGE" | "SETITEMENABLED"
            | "ACTIVATEITEM"
            | "SETITEMACTION" | "SETITEMCONTROL" | "HASITEM"
            | "NODECOUNT" | "NODEINDEXOF" | "NODETEXT" | "NODENAME" | "NODEPATH"
            | "NODELEVEL" | "NODEICON" | "NODECOLOR" | "NODECOLOUR"
            | "NODEBACKCOLOR" | "NODEBACKGROUND" | "NODECHILDCOUNT"
            | "NODEHASCHILDREN" | "NODEPARENT" | "NODEFIRSTCHILD"
            | "NODELASTCHILD" | "NODENEXTSIBLING" | "NODEPREVSIBLING"
            | "NODEPREVIOUSSIBLING" | "NODECHECKED" | "NODECOLLAPSED"
        // WebSearch. `Search()` was UNSPELLABLE: an unlisted name parses its
        // parens as a collection subscript, so `WEB-FIND::Search()` meant
        // "element Search of nothing" and did nothing at all — no request, no
        // event, not even an error (operator, 2026-09-08: "search does not
        // work"). Its four accessors sat in the same position.
            | "SEARCH" | "RESULTCOUNT" | "TOPTITLE" | "TOPSNIPPET" | "TOPLINK"
        // Maps — every one of its data methods, for the same reason.
            | "ADDMARKER" | "REMOVEMARKER" | "ADDROUTE" | "REMOVEROUTE"
            | "CLEARROUTES" | "ADDREGION" | "REMOVEREGION" | "CLEARREGIONS"
            | "GEOCODE" | "REVERSEGEOCODE" | "DIRECTIONS" | "DISTANCEMATRIX"
            | "PLACESSEARCH" | "TRACEROAD"
        // The async lifecycle every non-visual service control shares.
            | "CANCEL" | "ISBUSY"
        // Selection, on the controls that have one.
            | "ISSELECTED" | "SETSELECTED"
        // FileDropZone
            | "COMMITFILES"
        // Databound controls (DataGrid + repeating GroupBox/ControlArray)
            | "REFRESHBINDING"
        // DataGrid write-back (spec 094): confirm or discard the pending edits;
        // (spec 095) `Save()` writes them as one transaction.
            | "COMMITEDIT" | "DISCARDEDIT" | "SAVE"
        // Charts (AddPoint appends one label/value point; Clear/Refresh above)
            | "ADDPOINT" | "ADD-POINT"
        // Snackbar (055) — `Show()` mints a notification, `DismissAll()` clears
        // this control's, `Clear()` (above) empties the button row and
        // `AddButton()` declares one button. They must all be listed, arguments
        // or not: an unlisted name parses its parens as a collection subscript,
        // so `SNACK-1::AddButton("id=undo")` would silently mean "element … of
        // AddButton" rather than a call.
            | "SHOW" | "DISMISSALL" | "ADDBUTTON" | "ADD-BUTTON"
        // Viewer (058) — same rule as Snackbar's above: an unlisted name
        // parses its parens as a collection subscript, so `VWR-1::Print()`
        // would silently mean "element … of Print".
            | "LOADBYTES" | "SAVEAS" | "SAVEASPDF" | "SAVE-AS-PDF" | "PRINT" | "SHARE"
            | "FIND" | "FINDNEXT" | "FIND-NEXT" | "FINDPREVIOUS" | "FIND-PREVIOUS"
            | "FINDCLOSE" | "FIND-CLOSE"
        // Viewer showing an insight (spec 117 §11.2)
            | "INSIGHTGOTOPAGE" | "INSIGHTSETFILTER" | "INSIGHTCLEARFILTERS" | "INSIGHTASK"
            | "INSIGHTEXPORT" | "INSIGHTREFRESH"
        // Viewer conversation mode (058 §8)
            | "APPENDHTML" | "APPEND-HTML" | "APPENDMARKDOWN" | "APPEND-MARKDOWN"
            | "APPENDRAW" | "APPEND-RAW" | "APPENDTOMESSAGE" | "APPEND-TO-MESSAGE"
            | "REPLACEMESSAGE" | "REPLACE-MESSAGE" | "REMOVEMESSAGE" | "REMOVE-MESSAGE"
            | "JUMPTOLATEST" | "JUMP-TO-LATEST"
            | "NEWCONVERSATION" | "NEW-CONVERSATION"
            | "SELECTCONVERSATION" | "SELECT-CONVERSATION"
            | "REGISTERCONVERSATION" | "REGISTER-CONVERSATION"
        // Timer / animation
            | "START" | "STOP" | "SETINTERVAL" | "ISENABLED"
            | "PLAYANIMATION" | "PLAY" | "STOPANIMATION" | "PAUSE"
        // Panel / GroupBox (spec 090)
            | "EXPAND" | "COLLAPSE"
        // Agent / window / SQL / HTTP
            | "CLOSE" | "GETRESULT" | "SETTITLE" | "SETPROMPT" | "SETMODEL"
            | "ASK" | "GET" | "POST" | "PUT" | "DELETE" | "CALL" | "SETHEADER"
            | "CLEARHEADERS" | "SETTIMEOUT" | "OPEN" | "EXECUTE" | "EXEC"
            | "QUERY" | "FETCH" | "FETCHALL"
        // The form's unsaved-changes mark (WASM-011 R8): `me::SetUnsavedChanges(1)`.
            | "SETUNSAVEDCHANGES"
        // The graphics objects (WASM-018 T15) — Canvas2D, Canvas3D, ImageBuffer, Plot, Scene3D,
        // Physics2D, Physics3D: every method of every one, or `Canvas::FillRect(…)` would parse its
        // parens as a collection subscript. `cobolt-ast/tests/test_graphics_methods.rs` walks
        // `cobolt_graphics::Registry::methods` and fails on a name missing here.
            | "ADDBALL" | "ADDBODY" | "ADDBOX" | "ADDCAMERA" | "ADDCANDLE" | "ADDCAPSULE" | "ADDCATEGORY"
            | "ADDCONE" | "ADDCONVEXHULL" | "ADDCYLINDER" | "ADDDIRECTIONALLIGHT" | "ADDERRORPOINT"
            | "ADDFIXEDJOINT" | "ADDGROUP" | "ADDMESH" | "ADDORTHOGRAPHICCAMERA" | "ADDPLANE" | "ADDPOINT3"
            | "ADDPOINTLIGHT" | "ADDPRISMATICJOINT" | "ADDREVOLUTEJOINT" | "ADDSERIES" | "ADDSPHERE"
            | "ADDSPOTLIGHT" | "ADDTORUS" | "ADDTRIMESH" | "ADDVALUE" | "APPLYFORCE" | "APPLYIMPULSE"
            | "APPLYTORQUE" | "ARC" | "ARCTO" | "BEGINPATH" | "BINDNODE" | "BINDSPRITE" | "BLURBOX"
            | "BLURGAUSSIAN" | "BRIGHTNESS" | "CAPTURE" | "CLEARCATEGORIES" | "CLEARFOG" | "CLEARRANGES"
            | "CLEARRECT" | "CLEARSERIES" | "CLIP" | "CLONE" | "CLOSEPATH" | "COMPOSITE" | "CONNECT"
            | "CONTRAST" | "CONVOLVE" | "CREATE" | "CREATEMATERIAL" | "CREATEWORLD" | "CROP" | "CUBICTO"
            | "DESTROYWORLD" | "DILATE" | "DISCARD" | "DRAWCIRCLE" | "DRAWIMAGE" | "DRAWIMAGEREGION"
            | "DRAWIMAGESCALED" | "DRAWLINE" | "DRAWONTO" | "DRAWPOLYGON" | "DRAWSPRITE" | "DRAWTEXT"
            | "DRAWTEXTBOX" | "EDGEDETECT" | "ELLIPSE" | "ENCODE" | "ERODE" | "FILL" | "FILLRECT"
            | "FINDANIMATION" | "FINDNODE" | "FLIP" | "FLUSH" | "GETADAPTER" | "GETANGULARVELOCITY"
            | "GETANIMATIONDURATION" | "GETANIMATIONNAME" | "GETANIMATIONS" | "GETANIMATIONTIME"
            | "GETBACKEND" | "GETBODYCOUNT" | "GETBOUND" | "GETBOUNDS" | "GETCHILDREN" | "GETDIAGNOSTICS"
            | "GETHEIGHT" | "GETINSTANCECOUNT" | "GETJOINTCOUNT" | "GETLOADWARNINGS" | "GETMATERIAL"
            | "GETMSAA" | "GETNAME" | "GETNODECOUNT" | "GETNODEKIND" | "GETPARENT" | "GETPIXEL"
            | "GETPIXELRATIO" | "GETPOSITION" | "GETROTATION" | "GETROTATIONQUATERNION" | "GETSCALE"
            | "GETHANDLE" | "GETSERIESCOUNT" | "GETSERIESPOINTS" | "GETSHAPECOUNT" | "GETSTATEFINGERPRINT" | "GETSTATS"
            | "GETSTATUS" | "GETTRIANGLECOUNT" | "GETVELOCITY" | "GETWIDTH" | "GETWORLDCOUNT"
            | "GETWORLDPOSITION" | "GRAYSCALE" | "HISTOGRAM" | "HOSTCALLS" | "HUE" | "INVERT"
            | "ISANIMATIONPLAYING" | "ISPOINTINPATH" | "ISPOINTINSTROKE" | "ISSLEEPING" | "ISVISIBLE"
            | "LINETO" | "LOADASSET" | "LOADFONT" | "LOADFONTASSET" | "LOADFROMBYTES" | "LOADMODEL"
            | "LOADMODELFROMBYTES" | "LOOKAT" | "MEASURETEXT" | "PENDINGCOMMANDS" | "PICK" | "PRESENT"
            | "QUADTO" | "RAYCAST" | "RECT" | "RELEASEMATERIAL" | "REMOVEBODY" | "REMOVEJOINT"
            | "REMOVESERIES" | "REMOVESHAPE" | "RENDER" | "RENDERTOCANVAS" | "RESETTRANSFORM" | "RESTORE"
            | "ROTATE" | "ROUNDRECT" | "SATURATION" | "SCALE" | "SCREENSHOT" | "SETALPHA" | "SETALPHAMODE"
            | "SETAMBIENT" | "SETANGULARVELOCITY" | "SETANIMATIONTIME" | "SETBACKGROUND"
            | "SETBACKGROUNDGRADIENT" | "SETBLENDMODE" | "SETCAMERA" | "SETCONICGRADIENT" | "SETDASH"
            | "SETDOUBLESIDED" | "SETEMISSIVE" | "SETFILLCOLOR" | "SETFIXEDSTEP" | "SETFOG" | "SETFOGEXP"
            | "SETFONT" | "SETFOREGROUND" | "SETGRAVITY" | "SETHISTOGRAMBINS" | "SETINSTANCES" | "SETLIGHT"
            | "SETLINEARGRADIENT" | "SETLINECAP" | "SETLINEJOIN" | "SETLINEWIDTH" | "SETMATERIAL"
            | "SETMATERIALCOLOR" | "SETMETALLIC" | "SETMITERLIMIT" | "SETMSAA" | "SETNAME" | "SETPARENT"
            | "SETPATTERN" | "SETPIXEL" | "SETPIXELRATIO" | "SETPOSITION" | "SETRADIALGRADIENT"
            | "SETROTATION" | "SETROTATIONEULER" | "SETROTATIONQUATERNION" | "SETROUGHNESS" | "SETSCALE"
            | "SETSCENE" | "SETSERIESCLOSED" | "SETSERIESCOLOR" | "SETSERIESFROMTABLE" | "SETSERIESGRID"
            | "SETSERIESLINEWIDTH" | "SETSERIESNAME" | "SETSERIESPOINTSIZE" | "SETSERIESSURFACE"
            | "SETSHADOW" | "SETSHADOWMAPSIZE" | "SETSMOOTHING" | "SETSTROKECOLOR" | "SETTEXTALIGN"
            | "SETTEXTBASELINE" | "SETTEXTDIRECTION" | "SETTEXTURE" | "SETTHREADS" | "SETTRANSFORM"
            | "SETUNLIT" | "SETVELOCITY" | "SETVIEW3D" | "SETVISIBLE" | "SETXLABEL" | "SETXRANGE"
            | "SETYLABEL" | "SETYRANGE" | "SHARPEN" | "SHOWGRID" | "SHOWLEGEND" | "STEP" | "STROKE"
            | "STROKERECT" | "TAKEEVENT" | "TAKEEVENTS" | "TAKEPRESENTED" | "THRESHOLD" | "TOIMAGE" | "TOSVG"
            | "TRANSFORM" | "TRANSLATE" | "UNBIND" | "UPDATE"
            // Canvas input state a host answers (WASM-018 T19, T28): the held keys and the gamepad.
            | "ISKEYDOWN" | "GAMEPADAXIS" | "GAMEPADBUTTON"
            // A canvas asks the window to put the mouse pointer in its middle.
            | "CENTERPOINTER"
        // Hyperlink (WASM-006 R12): `Open` is listed above; `OpenIn(target)` takes `Self`,
        // `NewTab`, `NewWindow`, `Parent` or `Top`.
            | "SETURL" | "GETURL" | "OPENIN"
        // IndexedFile PartiQL (spec 108): `Execute`, `Fetch`, `Get`, `ColumnNames` and
        // `ColumnCount` are listed above for other controls; this one is new.
            | "EXECUTETRANSACTION"
        // SqlDatabase transactions (spec 095): the control's own verbs, so a program need
        // not send `BEGIN` as text. Listed for the usual reason — an unlisted name parses
        // its parens as a collection subscript.
            | "BEGINTRANSACTION" | "COMMIT" | "ROLLBACK" | "ISINTRANSACTION"
        // SqlDatabase result-set columns — every one MUST be listed here, or
        // `Db::ColumnName(2)` parses its parens as a collection subscript and
        // silently means "element 2 of ColumnName". Equally, a name added here
        // stops being usable as a PROPERTY on every control: `Columns` is a
        // DataGrid property, which is why the tab-joined accessor is called
        // `ColumnNames`.
            | "COLUMNNAMES" | "COLUMNCOUNT" | "COLUMNNAME"
        // AWS controls (078) — the route table's operations plus the row-set
        // accessors. `Call` is listed above.
            | "INVOKE" | "LISTFUNCTIONS" | "LISTTOOLS" | "GETROW" | "GETFIELD"
            | "LISTKNOWLEDGEBASES" | "RECORDEVENT" | "RETRIEVE" | "LISTTABLES"
            | "APPENDROWS" | "STARTJOBRUN" | "GETJOBRUN" | "STARTCRAWLER" | "GETTABLESCHEMA"
            | "ANALYZEDOCUMENT" | "CONFIRM" | "DELETEITEM" | "DELETEOBJECT" | "DESCRIBE" | "DETECTENTITIES" | "DETECTFACES" | "DETECTKEYPHRASES" | "DETECTLABELS" | "DETECTLANGUAGE" | "DETECTSENTIMENT" | "DETECTTEXT" | "GETATTRIBUTE" | "GETITEM" | "GETOBJECT" | "LIST" | "PUTITEM" | "PUTOBJECT" | "PUTVECTORS" | "QUERYVECTORS" | "SCAN" | "SIGNIN" | "SIGNOUT" | "SIGNUP" | "SYNTHESIZE" | "UPDATEITEM"
        // WASM-009 — the Authentication control (`SignOut` and `Refresh` are listed above):
        // a claim of the signed-in user's token, and the answer to `onConsentRequired`.
            | "GETCLAIM" | "GRANTCONSENT" | "DENYCONSENT"
        // AWS controls (092) — RecognizeCelebrities, ListBuckets, AwsCall.
            | "RECOGNIZECELEBRITIES" | "LISTBUCKETS" | "AWSCALL"
        // Collection verbs + scalar transforms (exec_member_method)
            | "COUNT" | "SIZE" | "REMOVE" | "ADD" | "APPEND"
            | "TOUPPERCASE" | "UPPERCASE" | "UPPER"
            | "TOLOWERCASE" | "LOWERCASE" | "LOWER" | "TRIM" | "LEN" | "LENGTH"
        // Spec 109 §5.3 — collections: without these `X::Join(",")` is a subscript.
            | "DESCENDANTS" | "CONTROLS" | "SETPROPERTIES"
            | "SPLIT" | "FORMAT" | "JOIN" | "MAP" | "FILTER" | "SUM" | "MAX" | "SORTBYDESCENDING" | "TAKE"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hyperlink_methods_are_known() {
        for m in ["SetUrl", "GetUrl", "Open", "OpenIn", "SetCaption", "GetCaption"] {
            assert!(is_known_method(m), "{m} must parse as a method call");
        }
    }

    #[test]
    fn the_authentication_methods_are_known_009() {
        for m in ["SignOut", "Refresh", "GetClaim", "GrantConsent", "DenyConsent"] {
            assert!(is_known_method(m), "{m} must parse as a method call");
        }
    }

    #[test]
    fn the_indexed_file_partiql_methods_are_known() {
        for m in ["Execute", "ExecuteTransaction", "Fetch", "Get", "ColumnNames", "ColumnCount"] {
            assert!(is_known_method(m), "{m} must parse as a method call");
        }
    }

    #[test]
    fn the_canonical_list_is_a_subset_of_what_runs_and_the_aliases_are_the_rest() {
        for m in CANONICAL_DATA_ITEM_METHODS {
            assert!(is_data_item_method(m), "{m} must run");
            assert_eq!(canonical_data_item_method(m), None, "{m} is already canonical");
        }
        for (alias, canonical) in DATA_ITEM_METHOD_ALIASES {
            assert!(is_data_item_method(alias), "{alias} must still run");
            assert!(CANONICAL_DATA_ITEM_METHODS.contains(canonical), "{alias} -> {canonical}");
        }
        // Every spelling that runs is canonical or an alias of a canonical one — nothing is in neither.
        for m in DATA_ITEM_METHODS {
            let canonical = CANONICAL_DATA_ITEM_METHODS.iter().any(|c| c.eq_ignore_ascii_case(m));
            let alias = canonical_data_item_method(m).is_some();
            assert!(canonical ^ alias, "{m} must be exactly one of canonical / alias");
        }
        assert_eq!(
            DATA_ITEM_METHODS.len(),
            CANONICAL_DATA_ITEM_METHODS.len() + DATA_ITEM_METHOD_ALIASES.len()
        );
    }

    #[test]
    fn each_older_spelling_maps_to_its_canonical_one_whatever_the_case() {
        for (name, want) in [
            ("UpperCase", "Upper"),
            ("ToUpperCase", "Upper"),
            ("toUpperCase", "Upper"),
            ("UPPERCASE", "Upper"),
            ("touppercase", "Upper"),
            ("LowerCase", "Lower"),
            ("ToLowerCase", "Lower"),
            ("tolowercase", "Lower"),
            ("Length", "Len"),
            ("LENGTH", "Len"),
            ("length", "Len"),
            (" Length ", "Len"),
        ] {
            assert_eq!(canonical_data_item_method(name), Some(want), "{name}");
        }
    }

    #[test]
    fn a_canonical_or_unknown_name_has_no_canonical_rewrite() {
        for name in ["Upper", "UPPER", "upper", "Lower", "Len", "len", "Trim", "Replace", "Split", "Contains", "Value", "", "Size"] {
            assert_eq!(canonical_data_item_method(name), None, "{name}");
        }
    }

    #[test]
    fn the_error_sentence_names_the_canonical_set_and_says_the_old_spellings_work() {
        assert!(DATA_ITEM_METHODS_TEXT.starts_with("the methods Trim, Upper, Lower, Replace and Split"));
        assert!(DATA_ITEM_METHODS_TEXT.contains("the property Len"));
        for alias in ["UpperCase", "ToUpperCase", "LowerCase", "ToLowerCase", "Length"] {
            assert!(DATA_ITEM_METHODS_TEXT.contains(alias), "{alias}");
        }
        assert!(DATA_ITEM_METHODS_TEXT.contains("still work"));
    }
}

#[cfg(test)]
mod collection_vocabulary_tests {
    use super::*;

    /// Spec 109 R37 / AC22: every collection method is on the closed vocabulary,
    /// under ONE spelling and no alias — without it `X::Join(",")` would be read as
    /// a subscript and do nothing — and is not a value method of a plain item.
    #[test]
    fn every_collection_method_is_known_and_has_one_spelling() {
        for m in COLLECTION_METHODS {
            assert!(is_known_method(m), "{m} must be in is_known_method");
            assert!(is_collection_method(m), "{m}");
            assert!(!is_data_item_method(m), "{m} is not a value method of a plain data item");
            assert!(canonical_data_item_method(m).is_none(), "{m} must have no older spelling");
        }
        assert!(is_known_method("Split"));
        for m in CONTROL_COLLECTION_METHODS {
            assert!(is_known_method(m), "{m} must be in is_known_method");
        }
    }
}
