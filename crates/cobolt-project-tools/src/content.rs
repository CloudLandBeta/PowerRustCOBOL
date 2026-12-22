// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The kit's content, once, for every coding agent** (spec 080 R20, T4.1).
//!
//! [`KitContent`] is plain data: the brief's rules, the task skills, the
//! reviewer, the gap-report template, the reference pack, which servers to
//! connect to and what the permissions should allow. It never names a target
//! agent and never decides a file layout: the Claude Code plugin bundle (spec
//! 084) turns it into that agent's files. A second agent adds a writer, never
//! a line here.
//!
//! All text is English (R22); every COBOL example writes a built-in inline as
//! `COBOL::"NAME" ( … )`.

use serde::Serialize;

/// The MCP server the IDE serves (HTTP, `127.0.0.1`).
pub const IDE_SERVER: &str = "powerrustcobol-ide";
/// The MCP server `rcrun mcp` serves (stdio, IDE closed).
pub const STDIO_SERVER: &str = "powerrustcobol";
/// Where a gap report goes, relative to the project folder (R17).
pub const GAP_REPORT_DIR: &str = "docs/compiler-requests";
/// Where the reference pack goes, relative to the project folder (R2).
pub const REFERENCE_DIR: &str = "docs/powerrustcobol";

/// The worked example of the layout-and-themes skill: a small Spatial form that
/// obeys, number for number, every design step the skill states. A test holds
/// it to them, so the agent is never taught one thing and shown another.
pub const DESIGN_EXAMPLE_CFRM: &str = include_str!("design_example.cfrm");

/// Everything an external coding agent is told, independent of which agent.
#[derive(Debug, Clone, Serialize)]
pub struct KitContent {
    /// The product that wrote the kit, and its version (R5, R18).
    pub product: String,
    pub ide_version: String,
    /// The project's name, scrubbed of personal details before it gets here.
    pub project_name: String,
    /// The opening paragraphs of the brief.
    pub brief_intro: Vec<String>,
    /// The project layout an agent works in: `(path, what lives there)`.
    pub layout: Vec<(String, String)>,
    /// The standing rules, as instructions (R8, R16, R19 and the tool rules).
    pub brief_rules: Vec<Rule>,
    /// The project tools, as the tool set describes them.
    pub tools: Vec<ToolInfo>,
    pub skills: Vec<Skill>,
    pub reviewer: Reviewer,
    pub gap_template: GapTemplate,
    pub reference: Vec<RefDoc>,
    pub servers: Servers,
    pub permissions: PermissionIntent,
}

/// One standing rule of the brief. `id` is stable so a test can find it.
#[derive(Debug, Clone, Serialize)]
pub struct Rule {
    pub id: String,
    pub text: String,
}

/// One project tool: its MCP name and what it does.
#[derive(Debug, Clone, Serialize)]
pub struct ToolInfo {
    pub name: String,
    pub description: String,
}

/// One task skill (R9).
#[derive(Debug, Clone, Serialize)]
pub struct Skill {
    /// Lower-case, hyphenated; unique within the kit.
    pub name: String,
    /// What it is for and when to use it — one or two sentences.
    pub summary: String,
    /// The steps, in order.
    pub steps: Vec<String>,
    /// The project tools the steps call.
    pub uses_tools: Vec<String>,
    /// An optional worked example (Markdown, usually a fenced block).
    pub example: Option<String>,
}

/// The reviewer subagent (R10).
#[derive(Debug, Clone, Serialize)]
pub struct Reviewer {
    pub name: String,
    pub summary: String,
    pub checks: Vec<String>,
    pub uses_tools: Vec<String>,
}

/// The gap-report template (R17, R18).
#[derive(Debug, Clone, Serialize)]
pub struct GapTemplate {
    /// `docs/compiler-requests/<YYYY-MM-DD>-<topic>.md`.
    pub path_rule: String,
    /// The R18 fields, in the order a report lists them.
    pub fields: Vec<GapField>,
}

/// One section of a gap report.
#[derive(Debug, Clone, Serialize)]
pub struct GapField {
    pub heading: String,
    pub guidance: String,
}

/// One file of the reference pack (R7).
#[derive(Debug, Clone, Serialize)]
pub struct RefDoc {
    /// File name inside the pack folder, e.g. `controls.md`.
    pub name: String,
    pub title: String,
    pub body: String,
}

/// Where `rcrun` is, said without the developer's home folder (R4, plan F3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum RcrunLocation {
    /// Under the home folder: the path below it, `/`-separated.
    UnderHome(String),
    /// Outside the home folder: the absolute path as is.
    Absolute(String),
    /// Not found beside the IDE: the command is looked up on `PATH`.
    OnPath,
}

/// Where `rcrun` is, relative to `home` when it is under it — so the kit never
/// carries the home folder (R4, plan F3).
pub fn locate_rcrun(rcrun: Option<&std::path::Path>, home: Option<&std::path::Path>) -> RcrunLocation {
    let Some(rcrun) = rcrun else {
        return RcrunLocation::OnPath;
    };
    if let Some(rest) = home.and_then(|h| rcrun.strip_prefix(h).ok()) {
        let parts: Vec<String> = rest.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
        if !parts.is_empty() {
            return RcrunLocation::UnderHome(parts.join("/"));
        }
    }
    RcrunLocation::Absolute(rcrun.to_string_lossy().into_owned())
}

/// The two connections an agent makes (R11a).
#[derive(Debug, Clone, Serialize)]
pub struct Servers {
    pub ide_name: String,
    /// `http://127.0.0.1:<port>/mcp/<kit_id>`.
    pub ide_url: String,
    pub stdio_name: String,
    pub rcrun: RcrunLocation,
    /// The arguments before the project folder: `mcp --project`.
    pub stdio_args: Vec<String>,
}

/// What the permissions should allow and deny, independent of any agent's
/// rule syntax (R15).
#[derive(Debug, Clone, Serialize)]
pub struct PermissionIntent {
    pub edit_inside_project: bool,
    pub read_inside_project: bool,
    /// Allow every project tool on both servers.
    pub allow_project_tools: bool,
    /// Deny the shell outright (plan D10).
    pub deny_shell: bool,
}

/// What [`build`] needs that is not fixed text.
pub struct BuildInput {
    pub ide_version: String,
    /// Already scrubbed of personal details.
    pub project_name: String,
    pub ide_url: String,
    pub rcrun: RcrunLocation,
    pub tools: Vec<ToolInfo>,
    pub reference: Vec<RefDoc>,
}

/// The kit's content for one project.
pub fn build(input: BuildInput) -> KitContent {
    let v = &input.ide_version;
    let tool_names: Vec<String> = input.tools.iter().map(|t| t.name.clone()).collect();
    let has = |n: &str| tool_names.iter().any(|t| t == n);
    debug_assert!(
        ["list_files", "check", "regenerate", "add_to_project", "build", "validate", "kb_lookup"]
            .iter()
            .all(|n| has(n)),
        "the skills name every project tool"
    );
    KitContent {
        product: "PowerRustCOBOL AI".into(),
        ide_version: v.clone(),
        project_name: input.project_name.clone(),
        brief_intro: brief_intro(&input.project_name),
        layout: layout(),
        brief_rules: rules(),
        tools: input.tools,
        skills: skills(v),
        reviewer: reviewer(),
        gap_template: gap_template(),
        reference: input.reference,
        servers: Servers {
            ide_name: IDE_SERVER.into(),
            ide_url: input.ide_url,
            stdio_name: STDIO_SERVER.into(),
            rcrun: input.rcrun,
            stdio_args: vec!["mcp".into(), "--project".into()],
        },
        permissions: PermissionIntent {
            edit_inside_project: true,
            read_inside_project: true,
            allow_project_tools: true,
            deny_shell: true,
        },
    }
}

/// URI prefix of the reference documents the tool servers serve as MCP
/// resources (spec 084 R13).
pub const RESOURCE_PREFIX: &str = "powerrustcobol://reference/";

/// The instructions both tool servers send at `initialize` (spec 084 R11):
/// how to work, the standing rules, and where the reference lives. Built from
/// the same rules the exported brief carries, so the two cannot disagree.
pub fn server_instructions(version: &str) -> String {
    let mut out = format!(
        "PowerRustCOBOL AI {version} — tools for PowerRustCOBOL projects: desktop, web and mobile \
         applications written in RustCOBOL (COBOL-85 plus the PowerRustCOBOL extensions) with forms \
         (`.cfrm`), indexed-file definitions (`.cidx`), Common Code and assets. You do not have the compiler's \
         source and must not need it: what the product supports is in the reference resources \
         (`{RESOURCE_PREFIX}…`, listed by resources/list) and `kb_lookup` finds one name in them.\n\n\
         Work in this order: look the names up, make the change, `regenerate` what you changed, \
         `check` until it reports no error, then report. A change is not done while `check` \
         reports an error for it.\n\n"
    );
    out.push_str(&architecture());
    out.push_str("\n");
    out.push_str(&application_rules());
    out.push_str("\n");
    out.push_str(&resource_map());
    out.push_str("\nStanding rules:\n");
    for rule in rules() {
        out.push_str(&format!("- {}\n", rule.text));
    }
    out
}

/// The golden rules for every application a coding agent builds (operator,
/// 2026-10-03): `(id, rule)`, in the order they are told.
pub const APPLICATION_RULES: [(&str, &str); 16] = [
    (
        "responsive",
        "Responsive. Every form is responsive (`responsive=\"true\"`) and holds together at any screen \
         resolution and any form factor, from a narrow window to a wide monitor: anchors, docking and \
         Flex/Grid/Flow containers, breakpoints where the layout must change, and size limits where it \
         must stop. Never lay a form out for one size only.",
    ),
    (
        "spatial",
        "Spatial UI. The application wears the Spatial theme, in the IDE and on its forms. \
         `create_project` sets both; leave each form's own `theme` unset so it inherits Spatial, and do \
         not copy another theme or glass style from a pattern. In a project that is not in Spatial, ask \
         the developer to choose Spatial for the IDE theme and the default form theme in Settings — never \
         edit the project file. The Spatial look, which the IDE gives a new form and every control dropped \
         on one, and which you give every form you write: on the `<Form>`, `background=\"40404008\"` and \
         `transparency=\"50\"` (dim glass); on every Button, Panel and GroupBox that shows a face — \
         `BackgroundColor` `#36383EB3`, `BackgroundGradientEnabled` `true` from \
         `BackgroundGradientStartColor` `#4E4E4EB3` to `BackgroundGradientEndColor` `#000000B3` \
         (`BackgroundGradientDirection` `South`; the `B3` alpha makes the face see-through — never use \
         `Transparency` for that on a Panel, it fades everything inside), `ForegroundColor` `#FFFFFFFF`, \
         `BorderStyle` `None`, `ShadowEnabled` `true` with `ShadowOpacity` `6`, `ShadowColor` `#000000FF`, \
         `ShadowLightColor` `#4E4E4EFF`, `ShadowDirection` `SouthEast`, `ShadowDistance` `7`, \
         `ShadowBlur` `true`, `ShadowBlurStrength` `8`; Labels in `#FFFFFFFF`. A button whose colour \
         carries a meaning (the accent action, an on/off state) keeps its own colour. Every text the \
         operator reads contrasts strongly with what it sits on: on Spatial's dark glass that is white \
         text — set `ForegroundColor` `#FFFFFFFF` on every TextBox, ComboBox, ListBox and other \
         data-entry control too, never their default black, and on a DataGrid, whose cells take it \
         unless a column of its `AdvancedGrid` names a `foreground_color` of its own.",
    ),
    (
        "contrast",
        "High-contrast text — always, in EVERY theme (Spatial, Elegance, Liquid Glass, Neumorphic, any \
         asset pack). Never leave a text colour to the theme or to a control's default: in EVERY \
         control, every text the operator reads — its caption, its label, its headers AND the values it \
         shows (typed text, list items, grid cells, a date, a number) — MUST carry an explicit ink that \
         contrasts strongly with the surface it actually sits on — `ForegroundColor` on every Label, \
         Button, CheckBox, RadioButton, GroupBox, TextBox, ComboBox, ListBox, NumericUpDown, \
         DateTimePicker, TreeView, DataGrid and Snackbar, plus the control's other inks: \
         `HeaderForegroundColor` and `FilterForegroundColor` on a DataGrid, `ActiveTabForegroundColor` \
         and `InactiveTabForegroundColor` on a TabControl, `SelectedFgColor` and `HighlightFgColor` on a \
         SideMenu or MenuBar. Light ink (`#FFFFFFFF`, `#F8FAFCFF`) on a dark surface, dark ink \
         (`#0F172AFF`, `#000000FF`) on a light one; at least WCAG AA — 4.5:1 for body text, 3:1 for \
         large text — and never grey on grey, dark on dark or light on light. A DataGrid's cells take \
         the grid's `ForegroundColor` — on a dark grid a light ink (`#F0F2F6`) — and \
         `HeaderForegroundColor` inks its headers. A column that names a `foreground_color` of its own, \
         inside the grid's `AdvancedGrid` property (the JSON \"Edit DataGrid settings…\" writes), keeps \
         it, and so does a value-style rule or a cell frame that sets one: each replaces the grid's ink on \
         the cells it styles, so each must read too. A column still on the `#000000` every column is \
         seeded with names none and takes the grid's; one set to black in the editor reads `#000000FF` \
         and keeps it. When you change an existing grid's `AdvancedGrid`, write it whole, every field of \
         every column as a saved grid holds it — one missing field makes the JSON unreadable. Verify every \
         screen with `render_form` AND with `run_form` once data is in it (grid rows, list items, values \
         in boxes, disabled controls, hint text): text the operator has to squint at is a defect, and the \
         screen is not done until it is fixed.",
    ),
    (
        "shell",
        "Side menu and embedded forms. The main form carries a SideMenu and every screen is an \
         `Embedded` form loaded into its ContentPane; dialogs are child windows. Build it another way only \
         when the developer asks you to. When they ask for floating windows around a main window (a \
         toolbar above a dashboard, a rail beside it, a tab strip below), make each a `Standalone` form \
         with `title-visible=\"false\"`, a `corner-radius`, `resizable=\"false\"`, `dock-to-opener` \
         (`Top`, `Left`, `Bottom`, `Right`), `dock-gap` and `dock-length` (its share of the main \
         window's edge), and open them all from the main form's `onLoad` with \
         `INVOKE me::\"OpenFormAsync\"(\"FORM-ID\")` — never position them from COBOL: docked windows \
         follow the main window, move with it as one, and come forward together. Give the main window \
         `screen-fill` (the share of the screen the whole group takes, docked windows included), \
         `resizable=\"false\"` and `start-position=\"Center\"`; the group is then kept on the screen \
         at any resolution — the main window shrinks to its smallest layout first, and only a group \
         whose smallest layout is still too large is zoomed down as a whole, \
         and design every one of these forms at its SMALLEST size, laid out in Grid/Flex panels, so it \
         grows with the screen and never needs to shrink. Each window keeps its own language \
         timer; the language lives in a setting the forms share through Common Code.",
    ),
    (
        "slick",
        "Slick, lean design. Few controls per screen, each one earning its place; generous, even spacing \
         on the 8-point grid; aligned edges; consistent control sizes; one accent colour; short labels; \
         nothing decorative for its own sake. Look at every screen with `render_form` and remove what does \
         not help the operator. Never overlap two controls that are on screen together, never set \
         text under 12 points (body text is 14), and give depth with one soft shadow from one light, \
         never an outline or a heavy shadow; the numbers are in the `powerrustcobol-layout-and-themes` \
         skill.",
    ),
    (
        "built-in-controls",
        "Built-in controls first. Wherever one fits, use the product's own control instead of building the \
         behaviour by hand: DataGrid, TreeView, DateTimePicker, NumericUpDown, ComboBox, Switch, Slider, \
         the charts, Snackbar for messages, and the non-visual IndexedFile, RestClient, SqlDatabase and \
         AgentObject. Look the catalogue up (`powerrustcobol://reference/controls.md`, `kb_lookup`) before \
         writing anything a control already does.",
    ),
    (
        "localized",
        "Localized in six languages. Every text the operator sees exists in English, Portuguese, Spanish, \
         French, Japanese and Chinese: a table in WORKING-STORAGE with one row per text and one column per \
         language, the language chosen at run time and kept in the application's settings, and every \
         caption set from the table when the form opens and when the language changes — as \
         `powerrustcobol://patterns/indexed-maintenance` does. Data-item and paragraph names stay English.",
    ),
    (
        "github",
        "Saved on GitHub, if the developer wants. When you start a new application, ask the developer \
         whether to keep it on GitHub. If yes, help them set it up — an account, `gh auth login`, a private \
         repository — and commit and push as the work progresses. If not, carry on: the application must \
         work entirely without GitHub. Never commit an API key or a password.",
    ),
    (
        "code-style",
        "Idiomatic RustCOBOL — use the language's extensions, extensively; they exist to remove scratch \
         fields. A control's property is a data item: `IF NUD-AGE::Value > 17`, `COMPUTE SLD-1::Value = \
         SLD-1::Value * 2`, `ADD 1 TO NUD-AGE::Value`, `SET LBL-B::Caption TO TXT-A::Text`, `SET \
         CHK-1::Checked TO TRUE` — so never declare a working-storage item only to carry a value from one \
         place to another. A method that returns a value goes inside the expression that needs it (`IF \
         LST-1::GetCount() > 1`; `MOVE TXT-REC::GetText() TO WS-RECORD` puts a returned record straight \
         into its 01 group). A data item has five value methods — Trim, Upper, Lower, Replace and Split \
         (`Split(sep)(n)` for the n-th piece) — and one property, Len, written WITHOUT parentheses \
         (`WS-NAME::Len`; `WS-NAME::Len()` is an error) — and they chain: `SET WS-NAME TO WS-NAME::Replace(\", MD\", \", M.D.\")`, \
         `WS-NAME::Trim()::Upper()`. Write exactly those spellings: UpperCase, ToUpperCase, \
         LowerCase and ToLowerCase (and Length for Len) still run but are older spellings, and the IDE rewrites them \
         when the file is saved. Any other name after a data item is an error, so use INSPECT, \
         UNSTRING, reference modification or an intrinsic FUNCTION for the rest. MOVE, SET and STRING take \
         an expression (`SET WS-CNT TO WS-N * 2`, `SET WS-CNT TO WS-CNT + 1`). Write the built-ins \
         inline, `COBOL::\"OPEN-DB\" ( … )`, never `CALL \"COBOL-OPEN-DB\" USING …`. Read \"Code style\" in \
         `powerrustcobol://reference/developers-guide.md` before writing COBOL.",
    ),
    (
        "layout",
        "Readable layout, and comments before complex code — for every piece of COBOL you write: handlers, Common Code, examples. \
         Comment complex code: a calculation, a loop with an exit condition, an EVALUATE with several outcomes, a business \
         rule, a workaround. A `*>` comment of a few lines says why the code is there and what it must achieve, never \
         what each verb does. A comment block starts in the same column as the code below it, with a blank line before it \
         (none more when the line above is already blank) and a blank line after it. Layout: (1) indent with 4 spaces per level; (2) a blank line before every DIVISION and SECTION, except \
         ENVIRONMENT DIVISION; (3) 4 spaces between every VERB and its predicate (SET takes 5, so its predicate lines up with \
         MOVE's); (4) in MOVE and SET put `TO` in column 50 followed by 4 spaces — when the operand before it is too long to \
         reach column 50, put `TO` in column 50 of the next line and leave a blank line after the statement; in a \
         data entry the first clause after the name (`PIC`, `OCCURS`, the `VALUE` of an 88) starts in column 50 \
         too, `PIC    X(40)    VALUE SPACES`, and the data levels indent 4 spaces; (5) in the \
         PROCEDURE DIVISION write a period only where one is needed — to end the last statement before a SECTION or \
         paragraph name, and the last statement of the code — and close every other verb with its END-<verb> (END-IF, \
         END-PERFORM, END-EVALUATE …); (6) a blank line before and after a block of consecutive statements that use the \
         same verb; (7) call a method as a statement of its own, `Txt-Log::AppendText(WS-NL)`, never `INVOKE \
         Txt-Log::AppendText(WS-NL)`; (8) prefer SET to MOVE — `SET LBL-1::Caption TO \"Ready\"` — and keep MOVE for a \
         record moved into its 01 group. ✨ Beautify in the IDE writes exactly this layout. The model:\n\
         \x20      DATA DIVISION.\n\
         \n\
         \x20      WORKING-STORAGE SECTION.\n\
         \x20      01 WS-NL                                  PIC    X.\n\
         \n\
         \x20      PROCEDURE DIVISION.\n\
         \x20          SET     WS-NL                         TO    FUNCTION CHAR(11)\n\
         \x20          SET     VWR-1::Layout                 TO    \"Page\"\n\
         \x20          SET     VWR-1::SplitMode              TO    \"None\"\n\
         \x20          SET     VWR-1::View1ViewMode          TO    \"Full\"\n\
         \x20          SET     VWR-1::View1Zoom              TO    100\n\
         \x20          SET     VWR-1::FontSize               TO    14\n\
         \n\
         \x20          *> Something to look at before anything is picked. The sample\n\
         \x20          *> ships with the project, so the demo does not depend on where\n\
         \x20          *> the repository happens to sit.\n\
         \n\
         \x20          SET     VWR-1::View1Source            TO    \"assets/docs/viewer-sample.md\"\n\
         \x20          SET     Lbl-Status::Caption           TO    \"Ready. Pick a file, or press Start stream.\".\n\
         \n\
         \x20      SETTING-VIEWER.\n\
         \x20          Txt-Log::AppendText(\"Viewer demo ready.\")\n\
         \x20          Txt-Log::AppendText(WS-NL).\n",
    ),
    (
        "call-comments",
        "Comment every CALL to a procedure (operator, 2026-10-12) — in every piece of COBOL you write: handlers, \
         Common Code, examples. Directly above each `CALL \"NAME\"` — a procedure of the form, or a Common Code \
         program — put a `*>` block of three parts: the first line names the procedure and says what it is about \
         to do; `Uses:` lists the data items and control properties it reads, with the value each holds at that \
         call when the lines above set it; `Result:` lists the data items, control properties and files it leaves \
         changed, and how (`No data item changes.` when there is none). Take all of it from the procedure's own \
         logic: read the procedure first, and write only what you verified. Make the block specific to the call — \
         one procedure called from five places gets five blocks, each naming that call's items and values. An \
         inline built-in, `COBOL::\"NAME\" ( … )`, is not a CALL to a procedure and needs no block; a CALL written \
         after `WHEN` or `NOT INVALID KEY` on its line is commented by a block above that line. Lay the block out \
         as any comment block: in the CALL's column, a blank line before it and a blank line after it, at most \
         100 columns, and never `]]>` (it would end the form's CDATA). A comment that is already there stays \
         exactly as it is: add the block between it and the CALL. The model:\n\
         \x20      PROCEDURE DIVISION.\n\
         \x20          SET     WS-SET-NAME                   TO    \"LANG\"\n\
         \n\
         \x20          *> PS-SETTING-GET: reads one setting from the settings file by its name; it changes none.\n\
         \x20          *> Uses:   WS-SET-NAME = \"LANG\" (set just above; it is the record key) and the file.\n\
         \x20          *> Result: WS-SET-VALUE = the saved language code (\"pt\", \"es\", ...), or SPACES when\n\
         \x20          *>         the setting was never kept or the file cannot be opened.\n\
         \n\
         \x20          CALL    \"PS-SETTING-GET\" USING WS-SET-NAME WS-SET-VALUE.\n",
    ),
    (
        "powerchat",
        "PowerChat only when asked. Do not add PowerChat to an application unless the developer asks for \
         it; when they do, call `add_powerchat` — one call adds it in the application's own look and name, \
         reached from an Assistant item in the side menu — and put that item's label in the application's \
         text table in all six languages. Keep the side menu organised so the entry fits without reshaping \
         the application.",
    ),
    (
        "web-kinds",
        "Web and Mobile projects (version 2.x.x). A project has a kind — `desktop`, `web` or `mobile` — chosen \
         when it is created (`create_project` takes `kind`; a mobile one also takes `platform` `android` or \
         `ios` and `device` `phone` or `tablet`) and never changed by editing the manifest. A Web or Mobile \
         project is built to WebAssembly and shown in a browser or a mobile web view, not run by the \
         interpreter. `render_form` and `run_form` draw a web form with the system web view, headless \
         (the page the build makes, as a browser shows it; the answer names the `engine`); a step \
         of `run_form` sets Text by typing and raises onClick by a real click. Without the web view \
         helper they say so rather than show the desktop picture. Its \
         forms live in `webforms/` as `.wcfrm` (Web) or `mobileforms/` as `.mcfrm` (Mobile) — write a form there, then register \
         it with `add_to_project` — and the project may have a \
         Backend in `backend/`, which is COBOL too. A web form is responsive and wears the Spatial look \
         like every other. Every control has a class on the web. Classes A and B run in the browser as \
         they are. Class C controls — a DataGrid bound to an indexed file or to SQL, Maps and its \
         Geocode, ReverseGeocode, Directions, DistanceMatrix, PlacesSearch and TraceRoad, and the other \
         controls that need a server — work only through the Backend: the control names a backend \
         configuration and never holds a connection string, a key, a token or a password. Class D is \
         not available and `check` refuses it, with the alternative: plug-in (Custom) controls; the \
         ToolBar actions run-app, open-terminal, print and share; the Viewer methods Print and Share. \
         The browser itself holds only what a browser can run: in-memory data, in-memory INDEXED \
         files included, but no file organisation on disk, no SQL, no `EXEC RUST`, no child process, \
         no native socket and no secret. `check` of a Web or Mobile project runs the same gates as the \
         WebAssembly build and reports each one at its file and line, with the alternative; the build \
         produces no bundle while one remains. The `build` tool of a Web project reports the bundle's \
         size, its start-up, its warnings and the secret scan of the files it ships; when the product \
         does not include the WebAssembly generator yet it says so, and the forms, the Backend and the \
         settings can still be created, edited and checked.",
    ),
    (
        "web-layers",
        "Layers on a web form. A web form has the same layers as a desktop one: the base, called \
         `Form`, and up to 64 layers above it, each with a name, a backdrop and its controls. A layer \
         is addressed as `LAYER-NAME::Property` (`LAYER-1::Visible`) and is never a control: it has \
         only the properties the reference lists for a layer, and a name that is not a layer of the \
         form, or a property it does not have, is an error `check` reports. A control in a layer is \
         addressed by its own name as any other. `Non-Visuals` is a tab of the designer, not an object: \
         the controls that paint nothing at run time (Timer, SqlDatabase, IndexedFile, Snackbar and \
         the like) sit there. The layer operations of the agents (create, rename, show, hide, \
         delete) apply to `.wcfrm` and `.mcfrm` files as to `.cfrm`.",
    ),
    (
        "visual-insights",
        "Visual Insights (spec 117). An insight is a dashboard over the project's data: `insights/<id>/insight.cins` \
         (pages, visuals, queries, layouts per form factor, theme) on a semantic model (`insights/models/*.csem`) over \
         data sources (`insights/datasources/*.cdsrc`). Work on them only with the insight tools — `insight_describe`, \
         `insight_apply_patch` (the draft only), `datasource_add`, `model_apply_patch` — never by writing those files, a \
         `state.toml` or a version folder. An insight change is done only when `insight_validate` is clean and you have \
         looked at `insight_render` for each form factor that changed. `insight_publish`, `insight_restore` and \
         `insight_promote` change what is served: call them only with the developer's explicit go-ahead in the conversation for that insight. \
         A prep flow's Enrich step looks rows up in a reference table: add one from a project CSV with `reference_add`, \
         never by writing `insights/reference/`; `reference_install` downloads a dataset, so it too waits for the \
         developer's explicit go-ahead. A name a sanctions list flags is a reason to look, never a finding: never call a \
         person or a company sanctioned because of it. An outside service (`connector_add`) receives values of the \
         project once its query is refreshed: before you add one, tell the developer who receives which columns and get \
         the explicit go-ahead; a key goes in an environment variable of the Backend, never in a file. \
         `datasource_add` and `reference_add` give each column a sensitivity from its name and first rows: keep it, and set one lower \
         only when the developer says so, never to make a field visible. \
         To make a page look good, start from a theme: `theme.look` of the insight, or `style.theme` of one visual, is \
         `glass`, `midnight`, `aurora`, `neon`, `ocean`, `sunset`, `executive` or `paper`, or one of the insight's own CSS \
         themes (`theme.themes`, each `{name, css}`). Then change only what differs, in `style`: `layers` and `fills` \
         (gradients), `opacity`, `blur`, `radius`, `border`, `shadow`, `glow`, `markGlow`, `hover`, `enter`, `idle`, \
         `backdrop`. `free` places a visual off the grid, by form factor: `x` and `w` in percent, `y` and `h` in pixels. \
         Movement and glow draw the eye: use them on what matters, not on every visual. \
         The programs under `backend/generated/insights/` are generated: never edit them; change the data source or \
         the model, and they are regenerated.",
    ),
    (
        "backend-secrets",
        "Secrets and data live on the Backend. Everything in a web bundle can be read by whoever opens the \
         page: never put an API key, a password, a token or a connection string in a form, in a program \
         that runs in the browser, in an asset or in the manifest. Keep it on the Backend (`backend/`), \
         which holds the indexed files, the SQL connections and the credentials, and exports only the \
         programs a remote caller may reach; a web form reaches the Backend with \
         `CALL \"PROGRAM-NAME\" WITH WEBSOCKET LINKAGE USING … ` over the secure channel — look the phrase \
         up with `kb_lookup`, and write a gap report if the reference does not list it yet — and a \
         Backend address is `wss://`, or `ws://` only on this machine. Never invent a remote-call syntax.",
    ),
];

fn application_rules() -> String {
    let mut out = String::from("Golden rules for every application you build:\n");
    for (i, (_, rule)) in APPLICATION_RULES.iter().enumerate() {
        out.push_str(&format!("{}. {rule}\n", i + 1));
    }
    out
}

/// Spec 084 R34 — how a PowerRustCOBOL application is put together, in the
/// instructions so the agent has it before it reads anything.
fn architecture() -> String {
    "How an application is built:\n\
     - A project is a folder with a `*.project.toml` manifest (never edited by hand), `forms/`, \
     `indexed/`, `src/`, `generated/`, `COPYBOOKS/`, `Assets/` and `data/`.\n\
     - A project has a kind. A **Desktop** project is the one above. A **Web** or **Mobile** project \
     keeps its forms in `webforms/` (`.wcfrm`) or `mobileforms/` (`.mcfrm`) instead of `forms/` (`.cfrm`), may have a **Backend** in \
     `backend/` (COBOL under `backend/src/` and `backend/COPYBOOKS/`, the part that holds data and \
     secrets), and is built to a WebAssembly bundle under `dist/web/` and previewed in a web view — \
     see the `web-kinds` and `backend-secrets` rules. `list_files` shows the kind and the new \
     entries.\n\
     - Each form (`.cfrm`, XML) is one window or screen: its controls with their properties, its \
     COBOL structure blocks (working-storage, file-control, file-section), and its event handlers \
     and procedures as COBOL inside the form. `regenerate` turns a form into a COBOL program under \
     `generated/`; every form runs as its own program with its own WORKING-STORAGE.\n\
     - Forms never share data items. They talk through published properties, `super::` (the form \
     that loaded or opened this one) and the files they share.\n\
     - Exactly one form is the main form: the application starts there. A SideMenu on the main \
     form turns on the application shell — one window with a menu rail, a breadcrumb, and a \
     ContentPane where other forms (`Embedded` or `Both`) load. Without one, forms open as \
     windows (`OpenFormSync` is modal, `OpenFormAsync` modeless).\n\
     - Data lives in indexed files described by `.cidx` (or declared in a form's file-control), in \
     web services reached with RestClient, and in SQL databases — through embedded SQL \
     (`EXEC SQL … END-EXEC` with `:host` variables, connecting by the name of one of the \
     project's SQL connections), a SqlDatabase control on a desktop form, or — in a program with \
     no form, a Backend above all — the program's own database object, `COBOL::SqlDatabase::Open`, \
     `Execute`, `Query`, `Fetch`. A model is asked through an AgentObject.\n\
     - Common Code in `src/` holds COBOL programs several forms `CALL`.\n\
     - An `EXEC RUST` block may `use` std, egui and eframe, and the third-party crates the project \
     has registered under `crates/`. `add_crate` registers one (and `remove_crate` takes it away) \
     — never edit the manifest or `crates/` by hand, and add only what the task needs.\n"
        .to_owned()
}

/// Spec 084 R34 — which resource or tool answers which question.
pub const RESOURCE_MAP: [(&str, &str); 15] = [
    ("Does this control, property, method, event or built-in exist? (exact name)", "kb_lookup"),
    ("How do I …? (plain words)", "kb_search"),
    ("Every control, with its properties, events and methods", "powerrustcobol://reference/controls.md"),
    ("Is this COBOL verb or clause supported?", "powerrustcobol://reference/cobol85-supported-syntax.md"),
    ("How is a .cfrm / .cidx written?", "powerrustcobol://reference/cfrm-format.md, powerrustcobol://reference/cidx-format.md"),
    ("Layout, anchors, responsive forms, events", "powerrustcobol://reference/form-layout-and-events.md"),
    ("Themes", "powerrustcobol://reference/form-themes.md"),
    ("The whole product, chapter by chapter", "powerrustcobol://reference/developers-guide.md"),
    ("A working example of a shell, a ContentPane screen, file maintenance, REST, AI, a dialog", "powerrustcobol://patterns/README.md"),
    ("Did my change compile?", "regenerate, then check"),
    ("What does my form look like?", "render_form (in_shell for a ContentPane form; width and height for another window size)"),
    ("Does my form do what it should?", "run_form"),
    ("An insight (dashboard): what it holds, change it, check it, look at it", "insight_describe, insight_apply_patch, insight_validate, insight_render"),
    ("Add an AI chat assistant to the application (only when asked)", "add_powerchat"),
    ("An EXEC RUST block needs a third-party crate (`use csv::…`)", "add_crate (remove_crate undoes it)"),
];

fn resource_map() -> String {
    let mut out = String::from("Where to look:\n");
    for (question, answer) in RESOURCE_MAP {
        out.push_str(&format!("- {question} → {answer}\n"));
    }
    out
}

fn s(text: &str) -> String {
    text.to_owned()
}

fn brief_intro(project: &str) -> Vec<String> {
    vec![
        format!(
            "This folder is the PowerRustCOBOL project **{project}**: a desktop application written \
             in RustCOBOL (COBOL-85 plus the PowerRustCOBOL extensions), with forms designed in \
             PowerRustCOBOL AI. You create and change its COBOL, its forms (`.cfrm`), its \
             indexed-file definitions (`.cidx`) and its assets. You do not have the compiler's \
             source and you must not need it: everything the product supports is in the reference \
             pack under `{REFERENCE_DIR}/`, and the project tools check your work against the real \
             compiler."
        ),
        s("Work in this order: look the names up (reference pack or `kb_lookup`), make the \
           change, `regenerate` what you changed, `check` until it reports no error, then report. \
           A change is not done while `check` reports an error for it."),
    ]
}

fn layout() -> Vec<(String, String)> {
    [
        ("*.project.toml", "The project manifest (`cobolt.toml` in older projects). Never edit it by hand — see the rules."),
        ("forms/", "Forms: one `.cfrm` (XML) per window — its controls, properties, events and handler code."),
        ("indexed/", "Indexed-file definitions: one `.cidx` (XML) per file."),
        ("src/", "Common Code: hand-written COBOL programs and copybooks, `CALL`ed from handlers or run directly."),
        ("generated/", "Generated COBOL, written from the forms and `.cidx` files. Read it; never edit it."),
        ("COPYBOOKS/", "Per indexed file, its generated `SELECT` (`<name>.SEL`) and `FD` (`<name>.FD`)."),
        ("Assets/", "Images, audio, fonts and data files bundled with the application."),
        ("data/", "The application's data files at run time (a relative `ASSIGN` starts at the project folder)."),
        ("docs/powerrustcobol/", "The reference pack this kit wrote: what exists in this version of the product."),
        ("docs/compiler-requests/", "Your gap reports: what the product would need for a request it cannot do today."),
    ]
    .into_iter()
    .map(|(p, d)| (p.to_owned(), d.to_owned()))
    .collect()
}

/// The ids of the seven R8 rules, in R8's order.
pub const R8_RULE_IDS: [&str; 7] = [
    "generated-is-never-edited",
    "builtins-inline",
    "english-identifiers",
    "bound-events-only",
    "one-main-form",
    "parent-not-geometry",
    "reference-only-properties",
];

/// The standing rules, in brief order (spec 080 R8, R16–R19, the tool rules).
pub fn rules() -> Vec<Rule> {
    let r = |id: &str, text: &str| Rule { id: id.to_owned(), text: text.to_owned() };
    vec![
        // ── R8 — the standing COBOL rules ─────────────────────────────────────
        r(
            "generated-is-never-edited",
            "Never edit generated COBOL. Everything under `generated/` and the indexed copybooks in \
             `COPYBOOKS/` are rewritten from the `.cfrm` and `.cidx` files. Change the form or the \
             definition, then call `regenerate`.",
        ),
        r(
            "builtins-inline",
            "Write every built-in inline, as a method of the `COBOL` object: \
             `COBOL::\"HTTP-GET\" ( WS-URL WS-RESPONSE WS-HTTP-STATUS )`. Never write \
             `CALL \"COBOL-HTTP-GET\" USING …`. The built-ins are listed in \
             `powerrustcobol://reference/builtins.md`. Your own common procedures are still reached with \
             `CALL \"PROCEDURE-NAME\"`.",
        ),
        r(
            "definitions-for-ai",
            "Read what the developer wrote about each element before you change it, and keep it true. \
             `describe` returns the project, a form or an indexed file with the \"Definition for AI\" of every \
             element, written as if to someone who does not know the application. When you create or change a \
             form, control, layer, animation, data binding, indexed file or field, write its definition with \
             `set_definition` the same way: what it is for, in which unit or format, when it applies. Good: \
             \"This field contains the value of the discount applied to the goods when purchases are over the \
             percentual defined in the field MIN-AMOUNT\". Bad: \"Discount\". `check` warns about an element \
             with none, or one under 20 characters.",
        ),
        r(
            "english-identifiers",
            "COBOL identifiers and source stay in English — data items, paragraphs, programs, \
             control ids, comments — whatever language the developer writes to you in. Only the \
             texts the application's user reads may be in another language.",
        ),
        r(
            "bound-events-only",
            "An event handler runs only when it is bound: an `<Event name=\"…\" paragraph=\"…\">` \
             element inside its control (or in `<form-events>`) in the `.cfrm`. Code for an event \
             nothing binds never runs, and a control with no bound handler raises no event.",
        ),
        r(
            "one-main-form",
            "A project has exactly one main form: one `.cfrm` whose `<Form>` element carries \
             `main-form=\"true\"`. Never add it to a second form and never move it without the \
             developer asking; `check` reports two main forms as an error.",
        ),
        r(
            "parent-not-geometry",
            "A container is defined by its `parent` field, not by geometry: a control is inside a \
             GroupBox, Panel, TabControl or Splitter only when its `parent` attribute names that \
             container (and `tab` the TabControl page). Overlapping rectangles mean nothing.",
        ),
        r(
            "reference-only-properties",
            "A property, method or event exists only if the reference lists it for that control. \
             Before you write `<control>::<Property>` or `<control>::<Method>(…)`, find it in \
             `powerrustcobol://reference/controls.md` or with `kb_lookup`. A misspelled or invented \
             property is silently ignored at run time — it is never an error, so nothing will \
             tell you.",
        ),
        // ── Names and data the compiler holds you to ─────────────────────────
        r(
            "cobol-words",
            "Control ids, data items, paragraphs and procedures are COBOL words: letters, digits \
             and hyphens only, never starting or ending with a hyphen — `TEXTBOX-1`, never \
             `TEXTBOX_1`.",
        ),
        r(
            "global-for-handlers",
            "Each event handler is a program nested in its form's program, so it sees form-level \
             data only when it is declared `GLOBAL` (`01 WS-TOTAL GLOBAL PIC 9(8).`) and a file's \
             record only when its `FD` says `IS GLOBAL`. An undeclared data item is an error.",
        ),
        // ── R16, R19 — the product and the gaps ──────────────────────────────
        r(
            "product-is-off-limits",
            "Never modify, or ask for access to, PowerRustCOBOL itself — its compiler, runtime, \
             IDE or installation. You work only inside this project folder. If the product has to \
             change, that is a gap report, not an edit.",
        ),
        r(
            "gap-report-not-invention",
            "Never invent syntax, a property, a method, an event or a built-in to get around a \
             missing capability. If the reference does not list it, it does not exist: do the part \
             that is supported, write a gap report with `write_gap_report` (it lands in \
             `docs/compiler-requests/`), and tell the developer both.",
        ),
        // ── The tools ─────────────────────────────────────────────────────────
        r(
            "mcp-only",
            "Everything you do to a PowerRustCOBOL project goes through these tools — never through \
             your own file, edit, search or shell tools, and never through another program. Read with \
             `read_file`, `list_folder`, `search_files`, `list_files`, `describe` and `list_controls`; change files with \
             `write_file`, `edit_file`, `rename_file`, `remove_file` and `import_file` (they keep the \
             project and the IDE in step); change a form as the Form Designer does with \
             `apply_change_set`; keep the project in version control with `git`; run, debug, preview \
             and package with the run, debug and project tools; read and drive the IDE with \
             `ide_state`, `ide_picture`, `ide_command` and `ide_widget`. When no tool can make a \
             change the developer asked for, the `direct-edit-fallback` rule below is the only other \
             way; use no other program.",
        ),
        r(
            "direct-edit-fallback",
            "Last resort, only for a change the tools cannot make: no tool does it, or the right tool \
             refuses it or fails on it and no other tool gets round that. Then make that one change \
             directly in the project's files with your own file tools, so the developer's request is \
             not left undone, and in the same turn write a priority gap report with \
             `write_gap_report`. Its topic starts with `priority-` (for example \
             `priority-edit-file-line-endings`) and it names: the tool you needed, or the tool that \
             failed and its answer word for word; each file you changed by hand and exactly what you \
             changed; and what that tool must be able to do so that the next change like it goes \
             through the tools. A hand edit with no report is a defect. Read the file back and run \
             `check` after it, and tell the developer both what you changed and where the report is. \
             Never use the fallback because it is quicker, or when a tool would do the change. Never \
             use it for the project manifest or for generated code (`generated/` and the files \
             `regenerate` writes): the manifest is sealed and generated code is written only by \
             `regenerate` and the build, so for those you report and leave the change undone. It \
             changes files only: `gap-report-not-invention` still holds, so never write a syntax, \
             property, method, event or built-in the reference does not list.",
        ),
        r(
            "manifest-through-tools",
            "Never edit the project manifest by hand. It carries a seal over the main-form \
             designation, and a hand edit makes the application report itself corrupted. Put a \
             new form, indexed definition, source or asset in the project with `add_to_project`; \
             `regenerate` records generated files itself.",
        ),
        r(
            "which-server",
            "Use the `powerrustcobol-ide` tools whenever they answer (PowerRustCOBOL AI is running \
             with this project open). Use `powerrustcobol` only when the IDE is closed, and never \
             both on one project at the same time. The tools that need the IDE (the Form Designer, \
             Project Settings, run, debug, the IDE's windows) answer from `powerrustcobol` that the IDE \
             must be opened: ask the developer to open it.",
        ),
        r(
            "unsaved-in-the-ide",
            "When a tool answers that a file has unsaved edits in the IDE, stop and ask the \
             developer to save or close that form. Do not work around it.",
        ),
    ]
}

fn skills(version: &str) -> Vec<Skill> {
    let tools = |t: &[&str]| t.iter().map(|s| s.to_string()).collect::<Vec<_>>();
    vec![
        Skill {
            name: "powerrustcobol-create-form".into(),
            summary: "Create a new form (window) in this PowerRustCOBOL project: write its .cfrm, \
                      add it to the project, generate and check its COBOL."
                .into(),
            steps: vec![
                s("Choose a form name that is a COBOL word (`ORDER-FORM`) and a file name for it, \
                   `forms/<name>.cfrm`. Read `powerrustcobol://reference/cfrm-format.md` first."),
                s("Write the `.cfrm` with `write_file` (or build it with `apply_change_set` while the \
                   IDE is open): a `<Form name=\"…\" title=\"…\" width=\"…\" height=\"…\">` \
                   element, its `<working-storage>` (form-level items, `GLOBAL` when a handler \
                   uses them), its `<form-events>` (`onLoad`, `onClose`) and its `<Control>` \
                   elements. Leave `main-form` out unless the developer asked for a new main \
                   form — there is exactly one."),
                s("Lay it out and dress it by the steps of `powerrustcobol-layout-and-themes`: form \
                   coordinates in multiples of 8, no two controls overlapping or touching, \
                   nothing under 12 points, gaps from the scale 4, 8, 12, 16, 24, 32, 40, the \
                   Spatial faces with one soft shadow from the south-east, one accent, and every \
                   caption, label and displayed value in an explicit high-contrast ink (the \
                   contrast rule — a DataGrid's cells take its `ForegroundColor` unless a column \
                   names a `foreground_color` of its own). Look at it with `render_form` and fix what the picture shows \
                   before the next step."),
                s("Call `validate` with the path: the file must load."),
                s("Call `add_to_project` with the path. Never add it to the manifest yourself."),
                s("Call `regenerate` with the path, then `check` with the path, and fix every error \
                   in the `.cfrm` (never in `generated/`) until `check` reports none."),
            ],
            uses_tools: tools(&["write_file", "apply_change_set", "validate", "add_to_project", "regenerate", "check", "render_form"]),
            example: None,
        },
        Skill {
            name: "powerrustcobol-add-control".into(),
            summary: "Add a control to a form and bind one of its events to a COBOL handler; use \
                      whenever a form gains a control or a control gains behaviour."
                .into(),
            steps: vec![
                s("Look the control up: its `## Control:` section in \
                   `powerrustcobol://reference/controls.md`, or `kb_lookup` with its type. Use only the \
                   properties, methods and events listed there."),
                s("Add a `<Control id=\"…\" type=\"…\" x=\"…\" y=\"…\" w=\"…\" h=\"…\">` element to \
                   the form with `edit_file` (or `deploy_control` in `apply_change_set` while the IDE \
                   is open, which the designer shows at once). The id is a COBOL word, unique in the form. Inside a container, set \
                   `parent` to the container's id — position alone does not place it there. \
                   `x`, `y`, `w` and `h` are FORM coordinates, counted from the form's top-left \
                   corner even inside a container, in multiples of 8, inside its parent, and \
                   clear of every other control: look at the controls already on the form first, \
                   and never overlap or touch one."),
                s("Write only the properties you need as `<Property name=\"…\">value</Property>`; a \
                   property left out takes its default. A control that shows text always sets \
                   `FontSize` (14, never under 12) and an explicit high-contrast ink for its \
                   caption and every value it shows — `ForegroundColor`, its other inks, and on a \
                   DataGrid `HeaderForegroundColor` too, and a light `foreground_color` on any \
                   column of `AdvancedGrid` that names one of its own — the others take the \
                   grid's `ForegroundColor` (the contrast rule); a Button, \
                   Panel or GroupBox that shows a face carries the Spatial face block, and a \
                   TextBox the input well, both as the example of `powerrustcobol-layout-and-themes` \
                   writes them. Copy the values of the controls of the same class already on the \
                   form: a new Button is the height, radius, ink and shadow of the others."),
                s("Bind the event: an `<Event name=\"onClick\" paragraph=\"<ID>--ONCLICK\">` \
                   element inside the control, holding the handler's source in CDATA — \
                   `ENVIRONMENT DIVISION.`, `DATA DIVISION.`, its own `WORKING-STORAGE SECTION.` if \
                   it needs one, and `PROCEDURE DIVISION.` with the statements. A handler takes no \
                   parameters except where the reference says so."),
                s("In the handler, read and write controls as `<id>::<Property>` \
                   (`SET WS-NAME TO TXT-NAME::Text`, `SET LBL-TOTAL::Caption TO WS-TOTAL`) and call \
                   their methods as statements. Form-level data is visible only when `GLOBAL`."),
                s("Call `regenerate` with the form, then `check` with it; fix the `.cfrm` until no \
                   error remains. A diagnostic names the control ▸ event and the line inside that \
                   handler."),
            ],
            uses_tools: tools(&["kb_lookup", "read_file", "edit_file", "apply_change_set", "regenerate", "check"]),
            example: Some(
                "```xml\n\
                 <Control id=\"BTN-SAVE\" type=\"Button\" x=\"16\" y=\"200\" w=\"112\" h=\"40\">\n\
                 \x20 <Property name=\"Caption\">Save</Property>\n\
                 \x20 <Property name=\"FontSize\">14</Property>\n\
                 \x20 <Event name=\"onClick\" paragraph=\"BTN-SAVE--ONCLICK\"><![CDATA[       ENVIRONMENT DIVISION.\n\
                 \n\
                 \x20      DATA DIVISION.\n\
                 \n\
                 \x20      PROCEDURE DIVISION.\n\
                 \x20          *> Keep what was typed, then tell the operator it is saved.\n\
                 \n\
                 \x20          SET     WS-NAME                       TO    TXT-NAME::Text\n\
                 \x20          SET     LBL-STATUS::Caption           TO    \"Saved\"\n\
                 ]]></Event>\n\
                 </Control>\n\
                 ```"
                    .into(),
            ),
        },
        Skill {
            name: "powerrustcobol-define-indexed-file".into(),
            summary: "Define an indexed (ISAM) file with a .cidx, generate its facade, and use the \
                      file from a form's handlers."
                .into(),
            steps: vec![
                s("Read `powerrustcobol://reference/cidx-format.md`. Write `indexed/<name>.cidx` with \
                   `write_file`: the \
                   file's COBOL name, its `assign-path` (relative paths start at the project \
                   folder, e.g. `data/customers.idx`), access mode, keys and the record's fields \
                   with their PICTUREs, offsets and lengths. Every key part names a field of the \
                   record."),
                s("Call `validate` with the path and fix what it reports."),
                s("Call `add_to_project` with the path, then `regenerate` with it: that writes \
                   `generated/<name>-indexed.cbl` and `COPYBOOKS/<name>.SEL` / `.FD`. Never edit \
                   those."),
                s("To use the file in a form, declare it in the form's COBOL structure: the \
                   `SELECT` in the `<file-control>` block (it may be `COPY \"COPYBOOKS/<name>.SEL\".`) \
                   and the `FD` in `<file-section>` as `FD <file> IS GLOBAL.` with the record exactly \
                   as the `.cidx` describes it — handlers see the record only through `GLOBAL`, and \
                   the generated `.FD` copybook is not `GLOBAL`. Give the `SELECT` a \
                   `FILE STATUS IS` item declared `GLOBAL`."),
                s("In handlers use the standard verbs — `OPEN`, `READ`, `WRITE`, `REWRITE`, \
                   `DELETE`, `START`, `CLOSE` — and test the file status after each. A file on \
                   disk made for another layout answers `OPEN` with status 39."),
                s("Or skip the `SELECT` / `FD` altogether: drop an `IndexedFile` control on the form, set its \
                   `IndexedFile` property to the `.cidx` and `OpenMode` to `I-O` to write, and query it \
                   inline from a handler - `SET WS-N TO IXF-1::Execute( \"SELECT CUST-ID, CUST-NAME FROM \
                   CUSTOMERS WHERE CUST-ID = ?\" WS-ID )`, then `MOVE IXF-1::Fetch() TO WS-ROW` (empty \
                   past the last item) and `IXF-1::Execute( \"INSERT INTO CUSTOMERS VALUE {'CUST-ID': ?}\" \
                   WS-ID )`; `IXF-1::StatusCode` and `IXF-1::LastError` say how it went. There is no \
                   `IXF-1::Open()`, `::Write()` or sequential-read method."),
                s("Make sure the data file's folder exists (`OPEN OUTPUT` creates the file, not the \
                   folder), then `regenerate` and `check` the form until it reports no error. \
                   `indexed_records` lists, finds, adds, changes and deletes the file's records, as \
                   the IDE's record grid does."),
            ],
            uses_tools: tools(&["write_file", "edit_file", "validate", "add_to_project", "regenerate", "check", "indexed_records"]),
            example: Some(
                "```cobol\n\
                 \x20      *> <file-control> block of the form\n\
                 \x20          SELECT CUSTOMER-FILE ASSIGN TO \"data/customers.idx\"\n\
                 \x20              ORGANIZATION IS INDEXED\n\
                 \x20              ACCESS MODE IS DYNAMIC\n\
                 \x20              RECORD KEY IS CUST-ID\n\
                 \x20              FILE STATUS IS WS-CUST-FS.\n\
                 \x20      *> <file-section> block of the form\n\
                 \x20      FD  CUSTOMER-FILE IS GLOBAL.\n\
                 \x20      01  CUSTOMER-RECORD.\n\
                 \x20          05 CUST-ID     PIC 9(8).\n\
                 \x20          05 CUST-NAME   PIC X(40).\n\
                 ```"
                    .into(),
            ),
        },
        Skill {
            name: "powerrustcobol-add-assets".into(),
            summary: "Add an image, icon, font, sound or data file to the project so forms and the \
                      built application can use it."
                .into(),
            steps: vec![
                s("Put the file under `Assets/` (a sub-folder is fine) with `import_file`, which takes \
                   it from outside the project or as base64. Refer to it from a form or \
                   from COBOL by its project-relative path: assets are resolved against the \
                   application's folder, so the same path works under Run Form and in a built \
                   application."),
                s("Call `add_to_project` with its path. The list is chosen from the extension \
                   (images, fonts, sounds and data go to `assets`; `.md`, `.txt`, `.pdf` and `.html` \
                   to `documentation`); pass `list` only to override it."),
                s("Where a property takes the asset (an image or icon path), look the property up \
                   first with `kb_lookup`; then `regenerate` and `check` the form."),
            ],
            uses_tools: tools(&["import_file", "add_to_project", "kb_lookup", "regenerate", "check"]),
            example: None,
        },
        Skill {
            name: "powerrustcobol-write-common-procedure".into(),
            summary: "Write reusable COBOL in Common Code (src/) and call it from form handlers, \
                      instead of repeating logic in several handlers."
                .into(),
            steps: vec![
                s("Write `src/<name>.cbl` with `write_file` as an ordinary COBOL-85 program: `IDENTIFICATION \
                   DIVISION.`, `PROGRAM-ID. <NAME>.`, its data, a `LINKAGE SECTION` for what the \
                   caller passes, and `PROCEDURE DIVISION USING …` ending in `GOBACK`."),
                s("Check every verb and clause against `powerrustcobol://reference/cobol85-supported-syntax.md`; \
                   write built-ins inline (`COBOL::\"NAME\" ( … )`)."),
                s("Call `add_to_project` with the path, then `check` with it until it reports no \
                   error."),
                s("From a handler, `CALL \"<NAME>\" USING …` with the arguments in the order of the \
                   procedure's `USING`; then `check` the form."),
            ],
            uses_tools: tools(&["write_file", "add_to_project", "check"]),
            example: Some(
                "```cobol\n\
                 \x20      IDENTIFICATION DIVISION.\n\
                 \x20      PROGRAM-ID. CALC-TAX.\n\
                 \x20      DATA DIVISION.\n\
                 \x20      LINKAGE SECTION.\n\
                 \x20      01 LK-AMOUNT   PIC 9(7)V99.\n\
                 \x20      01 LK-TAX      PIC 9(7)V99.\n\
                 \x20      PROCEDURE DIVISION USING LK-AMOUNT LK-TAX.\n\
                 \x20          COMPUTE LK-TAX ROUNDED = LK-AMOUNT * 0.2\n\
                 \x20          GOBACK.\n\
                 ```"
                    .into(),
            ),
        },
        Skill {
            name: "powerrustcobol-check-and-fix".into(),
            summary: "Check the project against the real compiler and fix what it reports; run it \
                      before calling any change done, and before building."
                .into(),
            steps: vec![
                s("Prefer the `powerrustcobol-ide` server; use `powerrustcobol` only when the IDE is \
                   closed. Every answer is JSON: read it, do not guess from it."),
                s("Call `regenerate` for every `.cfrm` or `.cidx` you changed (or with no path for \
                   all of them)."),
                s("Call `check` (no path = the whole project). For each error, read the file it \
                   names with `read_file` — for a form, the `.cfrm`, at the control ▸ event and the line \
                   inside that handler — and fix it there with `edit_file`. A diagnostic marked as generated code points at how \
                   a property or handler is set, never at a line to edit in `generated/`."),
                s("Repeat until `check` reports no error. Warnings: fix the ones your change caused."),
                s("Only when asked for a binary, call `build`. It refuses while `check` has errors. \
                   If it answers `running`, call `build` again: it keeps waiting on the same build."),
                s("If an error comes from something the product does not support, stop changing \
                   code around it and use the gap-report skill."),
            ],
            uses_tools: tools(&["regenerate", "check", "read_file", "edit_file", "build", "list_files"]),
            example: None,
        },
        // ── Spec 084 R32 — building an application ───────────────────────────
        Skill {
            name: "powerrustcobol-build-an-application".into(),
            summary: "Build a whole multi-form PowerRustCOBOL application, or a large part of one: \
                      how it is structured and the order to build it in. Use it before creating \
                      more than one form."
                .into(),
            steps: vec![
                s("Follow the golden rules in the server instructions on every screen: responsive, \
                   Spatial, a side menu with embedded forms, slick and lean, built-in controls first, \
                   six languages, GitHub if the developer wants it, PowerChat only when asked."),
                s("Agree the shape with the developer first: the screens, the data each one keeps \
                   (indexed files, or a web service), and how the operator moves between them. \
                   Ask, do not guess, when the request leaves it open. Ask too whether to keep the \
                   application on GitHub."),
                s("Read the patterns index, `powerrustcobol://patterns/README.md`, and the pattern \
                   closest to each kind of screen. Copy their structure, not their names, nor their \
                   theme: the application is Spatial."),
                s("The frame is an application shell: the main form carries a SideMenu and the \
                   screens are `Embedded` forms loaded into its ContentPane (skill \
                   powerrustcobol-shell-and-navigation); dialogs are child windows. Only when the \
                   developer asks for separate windows does each form open as its own. There is \
                   exactly one main form; with `create_project` the project starts in Spatial, with \
                   `src/main.cbl` and no form yet."),
                s("Build in this order: (1) the data — every `.cidx`, validated, added, regenerated; \
                   (2) the main form, empty but for its frame; (3) one screen at a time, each \
                   checked before the next; (4) the menu that opens them; (5) Common Code in \
                   `src/` for logic two screens share."),
                s("Each form runs as its own program with its own WORKING-STORAGE. Forms never \
                   read each other's data: they talk through published properties, `super::` and \
                   the files they share. Design the data flow with that in mind."),
                s("After each screen: `regenerate`, `check` until no error, `render_form` to look at \
                   it (with `in_shell` for a ContentPane screen, and with `width`/`height` for a \
                   smaller and a bigger window, to see it hold on another screen) and check the \
                   picture against the list at the end of `powerrustcobol-layout-and-themes` \
                   (overlaps, text under 12 points, uneven gaps, a shadow that reads as a black \
                   rim, a second accent), then `run_form` with a short \
                   script that types, clicks and reads back what the screen must do. Fix what the \
                   picture or the run shows before going on."),
                s("Finish with `check` on the whole project and a `run_form` of the main path. \
                   Report what was built, what you verified and how, and anything left undone."),
            ],
            uses_tools: tools(&["create_project", "add_to_project", "regenerate", "check", "render_form", "run_form"]),
            example: None,
        },
        Skill {
            name: "powerrustcobol-shell-and-navigation".into(),
            summary: "Make an application shell — a main form with a SideMenu, screens loaded into \
                      its ContentPane, a breadcrumb — and move between forms: menus, child windows, \
                      `super::`, Home."
                .into(),
            steps: vec![
                s("Read `powerrustcobol://patterns/application-shell` and \
                   `powerrustcobol://patterns/contentpane-form`, and chapter 22 of \
                   `powerrustcobol://reference/developers-guide.md` (the application shell and \
                   the `super` receiver)."),
                s("Turn the shell on with a SideMenu control on the MAIN form; nothing else does it. \
                   Its menu is the sidecar `forms/<SideMenu id>.menu.yaml`, beside the form — \
                   items with `label`, `icon`, `action` and nested `items`. Actions: \
                   `open-form:<form>` loads a form into the ContentPane, `home` shows the main \
                   form's own content again, and the standalone actions open a window."),
                s("A form that loads into the ContentPane has `form-format=\"Embedded\"` (or \
                   `Both`). Size it to the pane: main form width minus the SideMenu's width, main \
                   form height minus the SideMenu's BreadcrumbHeight — a larger form scrolls."),
                s("Navigation keeps forms resident: the breadcrumb is the chain. A menu switch \
                   destroys the form it replaces unless the item sets \
                   `preserve_previous_form: true`. Close files and release resources in \
                   `onDestroy`, never in `onDeactivate` (the form only left the pane)."),
                s("Between forms: `super::<Property>` reads and writes the form that loaded or \
                   opened this one; `INVOKE super::\"<procedure>\"()` runs one of its procedures; \
                   `INVOKE ME::\"OpenFormSync\"(\"<FORM>\")` opens a modal child window (target \
                   `Standalone` or `Both`), `OpenFormAsync` a modeless one. See \
                   `powerrustcobol://patterns/modal-dialog` for a dialog that answers its caller."),
                s("Check the frame: `render_form` on the main form, then `render_form` with \
                   `in_shell` on each screen; `run_form` on the main form with an \
                   `{\"open_form\": \"<FORM>\"}` step, then the screen's own steps, proves the \
                   menu path works."),
            ],
            uses_tools: tools(&["kb_lookup", "regenerate", "check", "render_form", "run_form"]),
            example: Some(
                "```yaml\n\
                 menu:\n\
                 - id: home\n\
                 \x20 label: Home\n\
                 \x20 type: action\n\
                 \x20 icon: home\n\
                 \x20 action: home\n\
                 \x20 enabled: true\n\
                 - id: customers\n\
                 \x20 label: Customers\n\
                 \x20 type: action\n\
                 \x20 icon: users\n\
                 \x20 action: open-form:customers-form\n\
                 \x20 enabled: true\n\
                 \x20 preserve_previous_form: true\n\
                 ```"
                    .into(),
            ),
        },
        Skill {
            name: "powerrustcobol-layout-and-themes".into(),
            summary: "Lay a form out so it holds together at any window size, and give it a \
                      consistent, modern look inside the Spatial theme — no overlaps, readable \
                      type, an 8-point spacing scale, one accent, soft shadows; then look at it \
                      with render_form."
                .into(),
            steps: vec![
                s("Read `powerrustcobol://reference/form-layout-and-events.md` and \
                   `powerrustcobol://reference/form-themes.md`. Use only the properties they list."),
                s("Make the form responsive (`responsive=\"true\"` on the `<Form>`). Then give each \
                   control the behaviour it needs: `Anchor` (`Top,Left` stays put; \
                   `Top,Left,Right` stretches with the width; `Bottom,Right` follows that corner), \
                   or `Dock` (`Top`, `Bottom`, `Left`, `Right`, `Fill`) for bars and panes, or a \
                   container whose `LayoutMode` is `Flex`, `Grid` or `Flow` for rows, columns and \
                   cards. Inside a container, set `parent`; position alone does not place a \
                   control in it."),
                s("Leave room: controls that touch in the design stop the window there. Give \
                   stretching fields a `MinWidth`, and the form a `MinFormWidth` / \
                   `MinFormHeight`, so it stops at a size that still works."),
                s("Theme: the application is Spatial (a golden rule). A form takes the project's \
                   default theme unless its `<Form>` sets `theme`; leave it unset so every form \
                   inherits Spatial, which `create_project` makes the default. Set no `glass-style` \
                   and no other theme. In a project that is not yet Spatial, ask the developer to \
                   choose it in the IDE's Settings — never edit the project file. Dress the form in \
                   the Spatial look the golden rule spells out: dim glass on the `<Form>`, the dark \
                   gradient faces with their soft shadow on its Buttons, Panels and GroupBoxes, \
                   white text."),
                s("Never leave the look to a default: the product's own defaults are the dated \
                   look, and a control that sets nothing is drawn as a flat outline. `BorderStyle` \
                   `Single`, a one-pixel outline, round a Button, Panel, GroupBox and ComboBox, \
                   and `Fixed3D`, a bevel, on a TextBox; `CornerRadius` 0 (3 on a Button); text at \
                   11 points, under the floor below; `BackgroundColor` `#F0F0F0`, the grey face; \
                   `ForegroundColor` `#000000`, black ink on dark glass, on a TextBox, ComboBox, \
                   CheckBox, ListBox and grid. So every control that shows a face or text sets, in \
                   its own element, `BackgroundColor` (or the gradient), `ForegroundColor`, \
                   `BorderStyle`, `CornerRadius` and `FontSize`, with colours of eight digits. \
                   Copy the blocks of the example below."),
                s("Place every control in FORM coordinates: `x`, `y`, `w` and `h` count from the \
                   form's top-left corner, also for a control with a `parent` — written relative \
                   to its card, a child piles up in the form's corner. A child lies inside its \
                   parent's rectangle, clear of the parent's `Padding`, and every control lies \
                   inside the form. Use whole multiples of 8 for `x`, `y`, `w` and `h` (the \
                   form's `grid-size` is 8 and `snap-to-grid` is true). Two controls on screen \
                   together never overlap and never touch: compare every pair that shares a \
                   `parent` (and a `tab` page). The only overlaps that are right are a Shape, \
                   PictureBox or Panel drawn on purpose behind the controls that sit on it, the \
                   pages of one TabControl, and a surface hidden until it is shown (a drop-down, \
                   a scrim). A Timer, Snackbar, IndexedFile, RestClient, SqlDatabase, \
                   AgentObject, KnowledgeBase, WebSearch or AWS control is never drawn, so it \
                   never counts."),
                s("Space by role, from this scale only: 4, 8, 12, 16, 24, 32, 40. A label to the \
                   field it names: 8 (4 for a tight caption), the same on every field. A title \
                   to its subtitle, and a subtitle to the card under it: 8. Field to field in a \
                   group: 16. Card to card, and group to group: 24, or 32 between large \
                   sections. The `Padding` of a card and the margin between the window and its \
                   content: 24, never under 16. Buttons side by side: 8 to 16 apart, one width \
                   and one height, the primary action rightmost, a destructive one set apart. \
                   Equal roles get equal gaps — an uneven gap is a defect. Align edges: a column \
                   of controls shares one `x` and one width, a row shares one `y` and one \
                   height. Rows or columns of many similar controls belong in a Flex or Grid \
                   container with a `Gap`, not in positions you compute."),
                s("Type. Leave `FontName` unset: every system draws the built-in UI font \
                   identically, while a family that is not installed on the operator's machine \
                   falls back to it silently with other metrics, and captions clip. Sizes in \
                   points, as a scale: 12 for a hint or caption, 14 for body text — labels, \
                   inputs, buttons, grid cells —, 16 for a section heading (`Bold`), 20 to 24 \
                   for the form's title, 28 to 40 for one headline figure. Never below 12, and \
                   no more than four sizes on a form. Hierarchy comes from size and weight \
                   first, colour second: one `Bold` level, and `#FFFFFFAA` for secondary text — \
                   never a grey hex, never an alpha below AA. Align text left and numbers right \
                   (`TextAlignment`); never justify; write sentence case, no ALL-CAPS captions, \
                   no underline or italics for emphasis. Fit: translations run up to 40% longer \
                   than English, so give every caption width for 1.4 × 0.6 × `FontSize` points \
                   per character, and a height of 24 for 14-point text, 40 for an input or a \
                   Button."),
                s("Colour. One palette: Spatial's neutrals and ONE accent, `#0A84FFFF`, for the \
                   primary action and the active state, with `#050A26FF` ink on it (5.3:1 — white \
                   on that blue is only 3.6:1). Status colours mean a state and nothing else: \
                   success `#30D158FF`, warning `#FF9F0AFF`, danger `#FF453AFF`, each with the \
                   same dark ink. An input is a well — `BackgroundColor` `#12131CFF`, \
                   `BorderStyle` `Single`, `BorderColor` `#FFFFFF33`, ink `#FFFFFFFF`. Every ink \
                   still meets the contrast rule: 4.5:1 for body text, 3:1 from 18 points; \
                   never grey on grey, and never an ink the theme picked. That is every text of \
                   every control — caption, label, header and every value it shows. A DataGrid's \
                   cells take its `ForegroundColor` (`#F0F2F6` on a dark grid) unless a column of \
                   `AdvancedGrid`, a value-style rule or a cell frame names a `foreground_color` of \
                   its own, which must read too; set `HeaderForegroundColor` as well — the contrast \
                   rule says how. After a theme change, \
                   check every ink against its new surface. No second accent, no rainbow of \
                   button colours, no gradient but the Spatial face's own."),
                s("Depth is one soft shadow from one light, and nothing else: no outline to \
                   separate cards (`BorderStyle` `None`), no bevel. Keep the Spatial values \
                   inside these bands. `ShadowDirection` `SouthEast` on EVERY shadow of the \
                   application — one light, never `NorthWest` or a mix. `ShadowColor` \
                   `#000000FF`: a shadow is darker than the glass it falls on. `ShadowOpacity` 4 \
                   to 8, 6 by default: on Spatial's glass 6 leaves a halo about 1.4 times darker \
                   than the backdrop, 10 is already 1.8, and 15 or more is a black rim. \
                   `ShadowDistance` 4 to 10, 7 by default: 12 or more detaches into an offset \
                   plate. `ShadowBlur` `true` with `ShadowBlurStrength` 8 to 12 — a hard edge is \
                   a 90s shadow, and a negative strength is only for a deliberate inset well. \
                   Only a face that stands above its surface has a shadow: a Panel or card, a \
                   GroupBox, a Button. A Label, a TextBox, a CheckBox and a Panel used only to \
                   group have none. Same class, same values."),
                s("Modern, not dated. The look is Spatial: borderless dark glass lifted by a soft \
                   shadow, large radii, one accent, room to breathe, 14-point type. These are the \
                   tells of an older style, and none belongs on a form. The 90s: `BorderStyle` \
                   `Fixed3D`, `Raised` or `Sunken`; the default grey face `#F0F0F0` showing on a \
                   Button, Panel or GroupBox; square corners; text of 8 to 10 points. The 2000s: \
                   glossy or multi-colour gradients, a hard or heavy drop shadow, a `Glow` \
                   border, candy-coloured buttons, icons of mixed styles. The 2010s: flat blocks \
                   of solid colour, a one-pixel outline around every card and control, heavy \
                   divider lines, a different accent on every button. `CornerRadius` 10 to 12 on \
                   Buttons, TextBoxes and other inputs, 22 to 28 on a card, never 0 on a face \
                   that shows, and an inner radius never above its outer one. Separate groups \
                   with space and elevation, not with lines."),
                s("Consistency is one value per role. Every control of a class — all Buttons, all \
                   inputs, all cards — has the same height, `CornerRadius`, `FontSize`, ink and \
                   shadow: write one property block per class and repeat it verbatim, varying \
                   only what carries meaning (the accent action, a status). The same thing looks \
                   the same on every form of the application: the title, the card, the button \
                   row and the margins repeat from form to form."),
                s("Look at it with `render_form` (scale 1) at the designed size, then with `width` \
                   and `height` for a smaller and a bigger window (a wide monitor) — a \
                   responsive form cannot open smaller than its minimum, and the answer says \
                   when it was held there. Check the picture against this list: no two controls \
                   overlap or touch; every child inside its parent; no text under 12 points; no \
                   caption cut off, and room for the longest language; every gap from the scale \
                   and equal for equal roles; shadows a soft halo in one direction, never a \
                   black rim; one accent; none of the older-style tells. Fix the `.cfrm`, \
                   `regenerate`, `check`, and `render_form` again until the picture shows none \
                   of them — and once more after `run_form` has put real data in the screen."),
            ],
            uses_tools: tools(&["kb_lookup", "render_form", "run_form", "regenerate", "check"]),
            example: Some(format!("```xml\n{DESIGN_EXAMPLE_CFRM}```")),
        },
        Skill {
            name: "powerrustcobol-use-sql".into(),
            summary: "Read or write an SQL database from COBOL with embedded SQL (`EXEC SQL … \
                      END-EXEC`); use whenever a program or a handler needs a database table."
                .into(),
            steps: vec![
                s("Read the embedded SQL section of `powerrustcobol://reference/developers-guide.md` \
                   (search it for `EXEC SQL`), or `kb_search` \"embedded SQL\". Use only the \
                   statements it lists."),
                s("Connect by the NAME of one of the project's SQL connections — \
                   `EXEC SQL CONNECT TO 'SALES' END-EXEC`, or nothing at all when one is marked \
                   the default. SQL connections are created by the developer in the IDE, under the \
                   project tree's SQL Connections item, where Test connection proves them. If the \
                   one you need does not exist, ask the developer to create it there. Never write \
                   it into the project file, and never write a password anywhere — not in COBOL, \
                   a form, the project or a test."),
                s("Pass every value through a host variable (`:WS-CUSTOMER-ID`), declared in the \
                   program — a handler's items, or form-level items marked `GLOBAL`. Never build \
                   SQL text from what the operator typed; dynamic SQL takes `?` markers and \
                   `USING`."),
                s("After each statement test `SQLSTATE` (`00000` succeeded, `02000` no row) or \
                   declare `EXEC SQL WHENEVER SQLERROR GO TO …`, and end a unit of work with \
                   `EXEC SQL COMMIT END-EXEC` — the COBOL `COMMIT` verb is for indexed files."),
                s("In a program with no form — a Backend program above all — the program's own \
                   database object does the same without a block: \
                   `MOVE COBOL::SqlDatabase::Open(\"sql-connection:SALES\") TO WS-HANDLE`, then \
                   `COBOL::SqlDatabase::Execute(WS-SQL).` or `::Query(WS-SQL)`, `::Fetch()` (a row \
                   with its columns separated by a TAB, SPACES at the end), `::LastError`, \
                   `::StatusCode` and `::Close()`. It takes the statement TEXT only, so build the \
                   text from trusted values and use `EXEC SQL` with host variables for anything a \
                   person typed. Never add a SqlDatabase control to a Web or Mobile form."),
                s("Call `regenerate` with the form (or nothing for Common Code), then `check`; \
                   fix every error it reports in the block — an undeclared host variable, a \
                   cursor used before it is declared — until `check` reports none."),
            ],
            uses_tools: tools(&["kb_search", "regenerate", "check"]),
            example: Some(
                "```cobol\n\
                 \x20          EXEC SQL\n\
                 \x20              SELECT NAME, CITY INTO :WS-NAME, :WS-CITY\n\
                 \x20                FROM CUSTOMERS WHERE ID = :WS-CUSTOMER-ID\n\
                 \x20          END-EXEC\n\
                 \x20          EVALUATE SQLSTATE\n\
                 \x20              WHEN \"00000\" SET LBL-NAME::Caption TO WS-NAME\n\
                 \x20              WHEN \"02000\" SET LBL-NAME::Caption TO \"Not found\"\n\
                 \x20              WHEN OTHER  SET LBL-NAME::Caption TO SQLMSG\n\
                 \x20          END-EVALUATE\n\
                 ```"
                    .into(),
            ),
        },
        Skill {
            name: "powerrustcobol-web-application".into(),
            summary: "Build a Web or Mobile application: the project kind, its forms in `webforms/` or \
                      `mobileforms/`, what a browser can run, the Build and the Preview; use whenever \
                      `list_files` reports a kind other than `desktop`, or the developer asks for a web \
                      or mobile application."
                .into(),
            steps: vec![
                s("Find the kind: `list_files` reports it (`desktop`, `web` or `mobile`) and the folder \
                   the forms live in. For a new application call `create_project` with `kind` `web`, or \
                   `mobile` with `platform` (`android`, `ios`) and `device` (`phone`, `tablet`); \
                   `options` carries the template's choices — `style` (`spa` or `standalone`), \
                   `backend` (create the Backend part), `sample`. Never change the kind by editing the \
                   manifest."),
                s("Read the `web-kinds` and `backend-secrets` rules in the server instructions before \
                   writing anything: a web form is responsive and wears Spatial like every other, and \
                   it holds only what a browser can run."),
                s("Write each form in `webforms/` as `<name>.wcfrm` (Web) or `mobileforms/` as `<name>.mcfrm` (Mobile) exactly as \
                   `powerrustcobol-create-form` says — controls, anchors, handlers — and register it \
                   with `add_to_project`. Look every control up with `kb_lookup`: a control the \
                   reference does not list for the web is a gap, not a guess."),
                s("Keep out of the form, and out of every program that runs in the browser: file \
                   organisations and indexed files, SQL, `EXEC RUST`, child processes, native sockets \
                   and any secret. What needs them goes to the Backend (`powerrustcobol-backend`), and \
                   the form calls it."),
                s("`regenerate` the form, then `check`; fix every error until `check` reports none. \
                   On a Web or Mobile project `check` also runs the gates of the WebAssembly build: it \
                   reports each construct a browser cannot run, a class D control and a layer name \
                   the form does not have, at its file and line with the alternative. Fix them all."),
                s("Layers: a web form has a base, `Form`, and up to 64 layers above it. Address a layer \
                   as `LAYER-NAME::Property` (`LAYER-1::Visible`), never as a control, and use only the \
                   properties the reference lists for a layer. `Non-Visuals` is a tab of the designer \
                   for the controls that paint nothing, not an object. See the `web-layers` rule."),
                s("Call `build`: for a Web project it builds the bundle under `dist/web/` and reports \
                   its size, its start-up and its warnings. If the answer says the WebAssembly \
                   generator is not included in this program yet, tell the developer — the project is \
                   still correct. Look at a web form with `render_form` and `run_form` (the system web \
                   view, headless). The developer looks at the page with the IDE's Preview, in \
                   their browser or on a device; do not drive the IDE or a browser window."),
            ],
            uses_tools: tools(&["create_project", "list_files", "kb_lookup", "add_to_project", "regenerate", "check", "build"]),
            example: None,
        },
        Skill {
            name: "powerrustcobol-backend".into(),
            summary: "Write the Backend of a Web or Mobile application: the COBOL that holds the data and \
                      the secrets, and the programs it exports to the browser; use whenever a web form \
                      needs a file, a database, a key or a rule that must not run in the page."
                .into(),
            steps: vec![
                s("Confirm the project has a Backend: `list_files` shows `backend` files for a Web or \
                   Mobile project made with the `backend` option on. The Backend is plain RustCOBOL \
                   under `backend/src/` (with `backend/COPYBOOKS/`): it can use indexed files, SQL \
                   and the built-ins, and it runs on the machine that hosts it, never in the page. \
                   Its SQL is `EXEC SQL` or the program's own database object, \
                   `COBOL::SqlDatabase::Open(\"sql-connection:NAME\")`, `::Execute(sql)`, \
                   `::Query(sql)`, `::Fetch()`, `::LastError` and `::Close()` (look the names up \
                   with `kb_lookup`); a Web or Mobile form never holds the database — it has no \
                   SqlDatabase control, and the Backend program the form `CALL`s does the work."),
                s("Write one program per thing a form may ask for, and give each a clear, documented \
                   input and output group. Only the programs listed as exports in the project's \
                   Backend settings can be called from a form; do not export what the browser has no \
                   business calling."),
                s("Put every key, password, token and connection string here — in the Backend's \
                   configuration at run time, not in a file of the project, and never in a form or \
                   an asset. Register the files with `add_to_project`."),
                s("The form calls an exported program with `CALL \"NAME\" WITH WEBSOCKET LINKAGE \
                   USING …` over the secure channel; look the phrase up with `kb_lookup` first and, if \
                   the reference does not list it, write a gap report instead of inventing the \
                   syntax. The Backend's address is `wss://`, or `ws://` only on this machine."),
                s("A control of class C (a bound DataGrid, Maps and the like) reaches this Backend by a \
                   backend configuration name; the form never holds the connection string, key, token \
                   or password. `build` scans the files it ships for secrets and lists each finding \
                   in `secret_scan`: remove every one."),
                s("`check` the Backend files until `check` reports no error. Then start the Backend \
                   with `start_backend` (`backend_status` says whether it answers, with its latest \
                   log lines) and serve the page with `start_web_preview`, so the form's calls reach \
                   it; `stop_backend` stops it."),
            ],
            uses_tools: tools(&["list_files", "kb_lookup", "write_file", "add_to_project", "check", "start_backend", "backend_status", "start_web_preview"]),
            example: None,
        },
        Skill {
            name: "powerrustcobol-gap-report".into(),
            summary: "Write a gap report when a request needs a verb, control, property, method, \
                      event, file feature or IDE capability the reference does not list, or when a \
                      change had to be made by hand because no tool could make it."
                .into(),
            steps: vec![
                s("Confirm the gap: search the reference pack and call `kb_lookup` for the name. \
                   Only a name neither finds is a gap."),
                s("Do the part of the request that is supported, and check it."),
                format!(
                    "Write it with `write_gap_report`, which saves it as \
                     `{GAP_REPORT_DIR}/<YYYY-MM-DD>-<topic>.md` (today's date, a short hyphenated \
                     topic), with every section of the template below, in that order. The version \
                     line reads: kit and IDE {version}."
                ),
                s("If you changed the project by hand because no tool could make the change (the \
                   `direct-edit-fallback` rule), start the topic with `priority-`. Under *Missing \
                   capability* name the tool you needed, or the tool that failed and its answer word \
                   for word; under *Workaround used* list each file you changed by hand and exactly \
                   what you changed."),
                s("Tell the developer what you did, what is missing, and where the report is."),
                s("Never invent the missing syntax, property, method, event or built-in instead. A \
                   tool that is missing is the one case the `direct-edit-fallback` rule covers; use \
                   no other program."),
            ],
            uses_tools: tools(&["kb_lookup", "check", "write_gap_report"]),
            example: None,
        },
    ]
}

fn reviewer() -> Reviewer {
    Reviewer {
        name: "powerrustcobol-review".into(),
        summary: "Review a change to this PowerRustCOBOL project before it is reported done: every \
                  name against the reference, every standing rule, and a clean check. Use it after \
                  any change to a .cfrm, .cidx or COBOL source."
            .into(),
        checks: vec![
            s("Every file was read with `read_file`, `list_folder` or `search_files` and changed with \
               `write_file`, `edit_file`, `rename_file`, `remove_file`, `import_file` or \
               `apply_change_set` — nothing went through another tool or program, except a change \
               no tool could make: that one was made directly, and has its `priority-` gap report in \
               `docs/compiler-requests/`."),
            s("Every control type, property, method, event and built-in the change uses is in \
               the `powerrustcobol://reference/` resources or found by `kb_lookup` — for that control. Anything else is \
               invented: reject it."),
            s("Nothing under `generated/` or `COPYBOOKS/` was edited by hand, and the project \
               manifest was not edited (files were added with `add_to_project`)."),
            s("Built-ins are written inline (`COBOL::\"NAME\" ( … )`), never `CALL \"COBOL-…\"`."),
            s("Identifiers and source are English COBOL words (letters, digits, hyphens)."),
            s("The COBOL follows the layout rule in the server instructions: a `*>` comment before \
               complex code, in the code's column and followed by a blank line; 4-space indent; \
               `TO` in column 50; SET preferred to MOVE; method calls without `INVOKE`; periods \
               only where needed, every other verb closed with its END-<verb>."),
            s("Every `CALL \"NAME\"` to a procedure has, directly above it, the comment block of the \
               call-comments rule: the procedure's name and what it does, `Uses:` and `Result:`. Read \
               the procedure and reject a block that says something it does not do, and a block \
               pasted from another call whose items differ."),
            s("Every new handler is bound by an `<Event>` element in its control; form-level data a \
               handler uses is `GLOBAL`, and so is the `FD` of a file it reads."),
            s("Exactly one form carries `main-form=\"true\"`; every control inside a container names \
               it in `parent`."),
            s("Nothing outside the project folder was changed, and nothing of PowerRustCOBOL itself."),
            s("The golden rules hold for every changed form: responsive, Spatial (no other theme set \
               on the form), embedded in the side menu's ContentPane unless the developer asked \
               otherwise, lean, built-in controls where one fits, every visible text in all six \
               languages."),
            s("Every changed form obeys the design steps of `powerrustcobol-layout-and-themes`: no two \
               controls on screen together overlap or touch, every child is inside its parent, all \
               `x`, `y`, `w`, `h` are in form coordinates and multiples of 8; no text under 12 \
               points and `FontName` unset; gaps from the scale 4, 8, 12, 16, 24, 32, 40, equal for \
               equal roles; one accent, ink that passes the contrast rule on every caption, \
               label and displayed value (a DataGrid's cells, in its `ForegroundColor` or in a \
               column's own `foreground_color`, read on the grid); every shadow \
               `SouthEast`, black, `ShadowOpacity` 4 to 8, `ShadowDistance` 4 to 10, blurred, and \
               only on a Panel, GroupBox or Button; controls of one class share height, radius and \
               ink; none of the older-style tells (`Fixed3D`, `Raised` or `Sunken` borders, the \
               grey `#F0F0F0` face, square corners, heavy shadows, outlines around cards)."),
            s("In a Web or Mobile project (the kind `list_files` reports): the forms are `.wcfrm` in `webforms/` \
               or `.mcfrm` in `mobileforms/` and the Backend's COBOL in `backend/`; no form or browser-side program \
               holds a file organisation, SQL, `EXEC RUST`, a child process, a native socket or any \
               key, password, token or connection string; remote work is a call to a program the \
               Backend exports, written the way the reference lists it, and a Backend address is \
               `wss://` (or `ws://` on this machine only)."),
            s("In a Web or Mobile project, no control is of class D (a plug-in control, the ToolBar \
               actions run-app, open-terminal, print and share, the Viewer's Print and Share): reject \
               it. A class C control (a bound DataGrid, Maps and the like) is accepted only when the \
               project has a Backend and the control names a backend configuration; reject a \
               SqlDatabase control (the Backend's programs use `COBOL::SqlDatabase`), any use of \
               `COBOL::SqlDatabase` in a form's handler, any control holding a connection string, \
               key, token or password, and a class C control in a project with no Backend."),
            s("`check` reports no error for the changed files. A missing capability has a gap report \
               (written with `write_gap_report`, in `docs/compiler-requests/`) instead of a workaround \
               that pretends."),
        ],
        uses_tools: ["check", "kb_lookup", "validate", "list_files", "read_file", "search_files", "render_form"]
            .iter()
            .map(|t| t.to_string())
            .collect(),
    }
}

/// The headings of the seven R18 fields, in order.
pub const R18_FIELDS: [&str; 7] = [
    "Request",
    "Missing capability",
    "Why it is needed",
    "Minimal example",
    "Workaround used",
    "Versions",
    "Classification",
];

fn gap_template() -> GapTemplate {
    let guidance = [
        "The developer's request, in their words.",
        "The verb, control, property, method, event, file feature or IDE capability that is \
         missing, named precisely (e.g. `TextBox::SelectionStart`, `onDragOver` on `ListBox`). For a \
         change you made by hand: the tool you needed, or the tool that refused or failed and its \
         answer word for word.",
        "What cannot be done without it, and why the supported features do not cover it.",
        "A minimal COBOL or `.cfrm` example of the wanted behaviour, as it would be written if it \
         existed.",
        "What you did instead, if anything — or `None`. For a change made by hand: each file and \
         exactly what you changed.",
        "The kit and IDE version (the version this project's agent brief states).",
        "`Fix` — the behaviour is COBOL-85 standard and should already work; or `Feature` — a \
         capability beyond the standard or beyond what the IDE offers today. Say why.",
    ];
    GapTemplate {
        path_rule: format!("{GAP_REPORT_DIR}/<YYYY-MM-DD>-<topic>.md"),
        fields: R18_FIELDS
            .iter()
            .zip(guidance)
            .map(|(h, g)| GapField { heading: (*h).into(), guidance: g.into() })
            .collect(),
    }
}

/// The gap-report template as Markdown, the way every writer shows it.
pub fn gap_template_markdown(t: &GapTemplate) -> String {
    let mut out = String::from("```markdown\n# Gap report: <topic>\n\n");
    for f in &t.fields {
        out.push_str(&format!("## {}\n\n<{}>\n\n", f.heading, f.guidance));
    }
    out.push_str("```\n");
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn sample() -> KitContent {
        build(BuildInput {
            ide_version: "1.80.70".into(),
            project_name: "Demo".into(),
            ide_url: "http://127.0.0.1:5720/mcp/k-test".into(),
            rcrun: RcrunLocation::OnPath,
            tools: crate::ProjectTools::<crate::HeadlessHost>::tool_list()
                .into_iter()
                .map(|t| ToolInfo { name: t.name, description: t.description.unwrap_or_default() })
                .collect(),
            reference: Vec::new(),
        })
    }

    /// AC8 + R8 + R9: the template carries every R18 field, the brief every
    /// R8 rule (plus R16 and R19), and eleven skills cover the R9 subjects,
    /// building an application (spec 084 R32) and embedded SQL (spec 087).
    #[test]
    fn gap_template_has_every_r18_field() {
        let c = sample();
        let md = gap_template_markdown(&c.gap_template);
        for f in R18_FIELDS {
            assert!(md.contains(&format!("## {f}")), "R18 field {f} missing from the template");
        }
        assert_eq!(c.gap_template.path_rule, "docs/compiler-requests/<YYYY-MM-DD>-<topic>.md");

        for id in R8_RULE_IDS {
            assert!(c.brief_rules.iter().any(|r| r.id == id), "R8 rule {id} missing from the brief");
        }
        for id in ["product-is-off-limits", "gap-report-not-invention", "manifest-through-tools", "which-server", "unsaved-in-the-ide", "direct-edit-fallback"] {
            assert!(c.brief_rules.iter().any(|r| r.id == id), "rule {id} missing from the brief");
        }
        // The fallback names the report, keeps the manifest and generated code out of it, and the
        // gap-report skill and the reviewer know the `priority-` topic.
        let fallback = c.brief_rules.iter().find(|r| r.id == "direct-edit-fallback").unwrap();
        assert!(fallback.text.contains("priority-") && fallback.text.contains("write_gap_report"));
        assert!(fallback.text.contains("manifest") && fallback.text.contains("generated code"));
        let gap_skill = c.skills.iter().find(|s| s.name == "powerrustcobol-gap-report").unwrap();
        assert!(gap_skill.steps.iter().any(|st| st.contains("priority-")), "the gap-report skill names the priority topic");
        assert!(c.reviewer.checks.iter().any(|ch| ch.contains("priority-")), "the review knows the priority report");
        let all_text = serde_json::to_string(&c).unwrap();
        assert!(!all_text.contains("CALL \\\"COBOL-HTTP-GET\\\" USING WS"), "no example writes the CALL form");

        // R9 subjects → the skill that covers each.
        let subjects = [
            ("creating a form", "powerrustcobol-create-form"),
            ("adding a control and binding its event", "powerrustcobol-add-control"),
            ("an indexed file and its facade", "powerrustcobol-define-indexed-file"),
            ("adding assets", "powerrustcobol-add-assets"),
            ("a common procedure", "powerrustcobol-write-common-procedure"),
            ("the check-and-fix loop", "powerrustcobol-check-and-fix"),
            ("a gap report", "powerrustcobol-gap-report"),
            ("embedded SQL", "powerrustcobol-use-sql"),
            ("a Web or Mobile application", "powerrustcobol-web-application"),
            ("the Backend of a Web or Mobile application", "powerrustcobol-backend"),
        ];
        assert_eq!(c.skills.len(), 13);
        let tool_names: Vec<&str> = c.tools.iter().map(|t| t.name.as_str()).collect();
        for (subject, name) in subjects {
            let skill = c.skills.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no skill for {subject}"));
            assert!(!skill.steps.is_empty() && !skill.uses_tools.is_empty(), "{name} is empty");
            for t in &skill.uses_tools {
                assert!(tool_names.contains(&t.as_str()), "{name} names an unknown tool {t}");
            }
        }
        assert!(!c.reviewer.checks.is_empty());
        println!(
            "kit content: {} R18 fields in the template, {} rules in the brief ({} of them R8), \
             {} skills for the 7 R9 subjects, reviewer with {} checks",
            R18_FIELDS.len(),
            c.brief_rules.len(),
            R8_RULE_IDS.len(),
            c.skills.len(),
            c.reviewer.checks.len()
        );
    }
}
