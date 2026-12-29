// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The tools that need the running IDE (spec 084 Phase D, R56–R64, R69–R72):
//! the Form Designer, Project Settings, run and debug, the IDE's own windows.
//! Both servers list them, so the agent sees one catalogue; each runs through
//! [`crate::host::ProjectHost::ide_tool`], which the IDE answers on its UI
//! thread and `rcrun mcp` answers with "open the IDE" (R66).

use cobolt_mcp::Tool;
use serde_json::{json, Value};

fn tool(name: &str, description: &str, properties: Value, required: &[&str]) -> Tool {
    Tool {
        name: name.into(),
        description: Some(description.into()),
        input_schema: json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false,
        }),
        annotations: None,
    }
}

fn s(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

/// `package_project` (spec 118): a Web project is packaged for every system this computer can make, into `to` (spec 122)
/// or `<project>/dist/backend`; `runner_dir` names runners of other systems.
fn package_project_tool() -> Tool {
    tool(
        "package_project",
        "Package the project as File ▸ Package Project does. A Desktop project, or a Mobile one with no Backend: a zip of its sources and assets; with `backend`, a Desktop project's Backend as an install package, for the server the \
         application calls (spec 117). A Mobile project with a Backend: the install package of that Backend, without a page (spec 127); its `[mobile] backend_url` must be the `wss://` address of a public server. \
         A Web project: the install package — for every system this computer can make, in `to` or `<project>/dist/backend`, \
         `README.txt` and one folder per system (`macos-aarch64`, `linux-x86_64`, …), each with `<name>.zip` (the page, \
         the Backend and its production settings), the install script and, on macOS and Windows, a launcher to \
         double-click. Started with no parameter, the script asks the nginx folder and the rest, then asks for \
         administrator rights. The page is built once; this computer's own system must succeed; each other system the \
         installation lists a runner for is added when its runner is here (`runner_dir`, the cache) or can be downloaded \
         from the release and verified, and otherwise named with its reason. A macOS package is made only on a Mac, a \
         Windows one only on Windows. It builds, so it answers at once; read_output says each step and ends with how to \
         install. The last package in that folder is replaced only once the new one is complete. `target` and \
         `fetch_runner` were removed (spec 118) and are refused.",
        json!({
            "to": s("Optional. A zip of the sources: an absolute, existing folder for the zip; the project folder when absent. An install package: the absolute folder the package goes into, replacing it — a new folder, an empty one, or an earlier package's; a folder holding other files is refused; `<project>/dist/backend` when absent."),
            "backend": { "type": "boolean", "description": "Optional, a Desktop project with a Backend: make the install package of that Backend instead of the zip of the sources. A Web project, and a Mobile one with a Backend, get theirs without it." },
            "runner_dir": s("Optional, an install package only: an absolute, existing folder that holds Backend runners of other systems, as `<folder>/<system>/prc-backend-runner` and its bill of materials."),
        }),
        &[],
    )
}

/// Every IDE tool, in the order the catalogue shows them.
pub fn tools() -> Vec<Tool> {
    vec![
        // ── Forms (R56, R57) ────────────────────────────────────────────────
        tool(
            "apply_change_set",
            "Change a form as the Form Designer does, in one step that applies whole or not at all. \
             `operations` is a list of objects, each with an `op`: create_form {name, title?, width?, height?, folder?}; \
             deploy_control {control_type, id?, parent?, properties?, layer?}; set_property {control_id, key, value} \
             (geometry is X, Y, Width, Height, placed exactly as given: the grid does not move it; the form itself is \
             addressed with the control_id \"Form\": Title, Width, Height, SnapToGrid, GridSize, Theme, \
             BackgroundColor, BackgroundGradient…; on a Web or Mobile project a control also takes CssClass and \
             CssStyle); delete_control {control_id}; rename_control {control_id, new_id}; \
             generate_event_handler {control_id, event, code}; create_procedure {name, code}; \
             set_form_structure {block, code} (working-storage, file-control, file-section, special-names, linkage); \
             add_layer {name?}; rename_layer {name, new_name}; delete_layer {name}; move_layer {name, position}; \
             set_layer_property {layer, key, value}; move_to_layer {control_ids, layer}; \
             set_menu_items {control_id, items}. Every operation is validated first; if one is invalid nothing \
             changes and the answer names it. A form open in a designer shows the change at once and undoes it in \
             one step. Changes the form's file.",
            json!({
                "path": s("The form, project-relative, e.g. forms/MAIN.cfrm. For a change set that starts with create_form, the folder the new form goes in may be given there instead."),
                "operations": { "type": "array", "items": { "type": "object" }, "description": "The operations, in order." },
            }),
            &["operations"],
        ),
        // ── The project (R59–R61) ───────────────────────────────────────────
        tool(
            "project_settings",
            "Read every field of Project Settings, grouped as the Settings form groups them. A secret shows only \
             whether it is set. Read-only.",
            json!({}),
            &[],
        ),
        tool(
            "set_project_settings",
            "Change Project Settings fields through the IDE's project model, which saves and seals the project. \
             `values` has the shape project_settings answers, with only what changes: a nested field is \
             {\"web\":{\"preview_port\":28613}}, or its dotted path \"web.preview_port\". A field the settings do not \
             have is refused, nothing is changed, and the answer's `changed` lists the fields whose value really \
             changed. A secret goes to the IDE's secret store and is never answered back.",
            json!({ "values": { "type": "object", "description": "The fields to change, nested as project_settings answers them (or as dotted paths) → their new values." } }),
            &["values"],
        ),
        tool(
            "sql_connections",
            "List the project's SQL connections: name, engine and where each points. Never a password. Read-only.",
            json!({}),
            &[],
        ),
        tool(
            "set_sql_connection",
            "Create or change a SQL connection of the project. `fields` holds what the SQL Connections window \
             holds (engine, host, port, database, user, file, options); `password`, when given, goes to the IDE's \
             secret store. Changes the project.",
            json!({
                "name": s("The connection's name, as EXEC SQL CONNECT names it."),
                "fields": { "type": "object", "description": "The connection's fields." },
                "password": s("Optional: the password, kept by the IDE and never answered back."),
            }),
            &["name"],
        ),
        tool(
            "remove_sql_connection",
            "Remove a SQL connection from the project (and its stored password). Changes the project.",
            json!({ "name": s("The connection's name.") }),
            &["name"],
        ),
        tool(
            "test_sql_connection",
            "Connect with a SQL connection as the SQL Connections window's Test does, and answer success or the \
             database's own error. Never a password.",
            json!({ "name": s("The connection's name.") }),
            &["name"],
        ),
        tool("save_project", "Save every open designer, editor tab and the project, as File ▸ Save Project does. Changes files.", json!({}), &[]),
        package_project_tool(),
        tool(
            "upgrade_project",
            "Upgrade a project made by an older version of PowerRustCOBOL AI to this version's layout, as the IDE \
             offers when it opens one. Changes the project.",
            json!({}),
            &[],
        ),
        // ── Run (R62) ───────────────────────────────────────────────────────
        tool(
            "run_project",
            "Run the project as Run does: it regenerates, then starts the application. Answers at once; read its \
             output and whether it ended with run_status, and stop it with stop_run. Runs the developer's code with \
             its real effects.",
            json!({}),
            &[],
        ),
        tool("run_status", "The running application's output so far, whether it ended and its exit status. Read-only.", json!({}), &[]),
        tool("stop_run", "Stop the application run_project started.", json!({}), &[]),
        tool(
            "start_backend",
            "Start the project's Backend as Run ▸ Start Backend does: a Web or Mobile project's, or a Desktop \
             project's once it has insights. Not started when another process holds the port backend/backend.toml \
             names (read_output says which). Answers its address; backend_status says whether it answers. Runs the \
             developer's code.",
            json!({}),
            &[],
        ),
        tool("backend_status", "Whether the Backend runs, its address, whether it answers, and its latest log lines. Read-only.", json!({}), &[]),
        tool("stop_backend", "Stop the Backend start_backend started.", json!({}), &[]),
        tool(
            "start_web_preview",
            "Build a Web or Mobile project's page and serve it as the Web Preview does; answers its address.",
            json!({}),
            &[],
        ),
        tool(
            "open_insight_studio",
            "Open Visual Insight Studio on an insight, as Open in Visual Insight Studio in the insight's menu does: the \
             IDE serves the Studio on 127.0.0.1 and opens it in the project's Preview browser. Without `name`, the \
             Studio lists the project's insights. With `browser` false the IDE opens nothing and answers \
             `launch_url`, a one-time address good for 120 seconds, for a browser you drive yourself (to look at the \
             Studio, screenshot it or check a change); it is the developer's session, so open it nowhere else. The \
             Studio edits the draft; its cards read the development Backend, which the first card starts. With `flow`, \
             the Studio opens in its Queries step on that query, in the insight's Studio when `name` is given too, \
             otherwise in the Queries step alone.",
            json!({
                "name": s("Optional: the insight's id or its name, as insight_describe takes it."),
                "flow": s("Optional: a query's name (insights/flows/<name>.cflow): the Queries step opens on it."),
                "browser": { "type": "boolean", "description": "Optional, true by default: open the Studio in the project's Preview browser. False: answer `launch_url` instead." },
            }),
            &[],
        ),
        tool(
            "run_mobile",
            "Run a Mobile project on an Android device or emulator, or on the iOS simulator, as Run does. \
             Answers at once; run_status follows it.",
            json!({
                "target": { "type": "string", "enum": ["android", "ios-simulator"], "description": "Where to run." },
                "device": s("Optional: the device or simulator name; the IDE's choice when absent."),
            }),
            &["target"],
        ),
        tool(
            "create_android_studio_project",
            "Create the Android Studio project of a Mobile project, as the IDE's Android Studio entry does. Writes files.",
            json!({}),
            &[],
        ),
        // ── Debugger (R63) ──────────────────────────────────────────────────
        tool(
            "debug_start",
            "Start the debugger on the project (or on one program or form), as Run ▸ Debug does; it stops at the \
             first breakpoint. The session shows in the IDE's debugger. Runs the developer's code.",
            json!({ "path": s("Optional: the program or form to debug, project-relative; the main form when absent.") }),
            &[],
        ),
        tool(
            "debug_breakpoints",
            "Set or clear breakpoints, by project-relative file and 1-based line, and answer the breakpoints now set.",
            json!({
                "set": { "type": "array", "items": { "type": "object" }, "description": "[{file, line}] to set." },
                "clear": { "type": "array", "items": { "type": "object" }, "description": "[{file, line}] to clear." },
                "clear_all": { "type": "boolean", "description": "Clear every breakpoint first." },
            }),
            &[],
        ),
        tool(
            "debug_control",
            "Drive the debug session: continue, pause, step_over, step_into, step_out or stop. Answers where it \
             stopped (debug_state's answer).",
            json!({ "action": { "type": "string", "enum": ["continue", "pause", "step_over", "step_into", "step_out", "stop"] } }),
            &["action"],
        ),
        tool(
            "debug_state",
            "Where the debug session is: running or stopped, file and line, the call stack, and the values of the \
             data items asked for (or of every watch). Read-only.",
            json!({ "variables": { "type": "array", "items": { "type": "string" }, "description": "Optional: data-item names to read." } }),
            &[],
        ),
        // ── Knowledge, data and the IDE's panes (R64) ───────────────────────
        tool(
            "project_kb_search",
            "Search the project's Knowledge Base (the documents in its Knowledge Base folder) and answer the matching \
             passages. Read-only.",
            json!({ "query": s("What to look for."), "limit": { "type": "integer", "description": "Most passages; 8 when absent." } }),
            &["query"],
        ),
        tool("project_kb_reindex", "Rebuild the project's Knowledge Base index from its documents, as the IDE's Reindex does.", json!({}), &[]),
        tool(
            "indexed_records",
            "Browse and change the records of an indexed file, as the IDE's record grid does. `action`: list, find \
             (by `key`), add, update or delete (`record` maps field names to values). Changes the data file for \
             add, update and delete.",
            json!({
                "path": s("The indexed definition (.cidx), project-relative."),
                "action": { "type": "string", "enum": ["list", "find", "add", "update", "delete"] },
                "key": s("For find, update and delete: the primary key's value."),
                "record": { "type": "object", "description": "For add and update: field name → value." },
                "limit": { "type": "integer", "description": "For list: most records; 50 when absent." },
            }),
            &["path", "action"],
        ),
        tool(
            "read_output",
            "The IDE's Output panel: its latest lines. Read-only.",
            json!({ "lines": { "type": "integer", "description": "How many of the latest lines; 200 when absent." } }),
            &[],
        ),
        tool(
            "read_diagnostics",
            "The IDE's diagnostics: the problems of the last check or build, and the latest lines of the error log. Read-only.",
            json!({ "lines": { "type": "integer", "description": "How many log lines; 100 when absent." } }),
            &[],
        ),
        tool(
            "beautify",
            "Lay a COBOL source of the project (.cbl, .cob, .cpy; not generated/) out as the editor's Beautify does, \
             with the developer's Beautify options. Refused when the result would not parse as the original did. \
             Changes the file.",
            json!({ "path": s("The source, project-relative, e.g. src/TOTALS.cbl.") }),
            &["path"],
        ),
        // ── IDE-wide settings (R69) ─────────────────────────────────────────
        tool(
            "ide_settings",
            "Read the IDE-wide settings: the IDE theme, the default form theme, the language, Debug Settings, the \
             Build Folder and the Platform SDK paths. Read-only.",
            json!({}),
            &[],
        ),
        tool(
            "set_ide_settings",
            "Change IDE-wide settings, by the names ide_settings answers. The tool server's port and access token \
             are not settable here. Changes the IDE's settings.",
            json!({ "values": { "type": "object", "description": "Setting name → new value." } }),
            &["values"],
        ),
        // ── The IDE itself (R70–R72) ────────────────────────────────────────
        tool(
            "ide_state",
            "What the IDE shows: the open project, the open tabs and windows and which is active, unsaved files, \
             the controls selected in each designer, and the panels shown. Read-only.",
            json!({}),
            &[],
        ),
        tool(
            "ide_picture",
            "A picture (PNG) of the IDE window as the developer sees it, or of one panel. Read-only.",
            json!({ "panel": s("Optional: output, project, properties, toolbox, debugger, or a designer's form path.") }),
            &[],
        ),
        tool(
            "ide_command",
            "Act on the IDE by a named operation: open_tab {path, line?}, activate_tab {path}, close_tab {path} \
             (refused while it holds unsaved changes), goto_line {path, line}, select_controls {path, ids}, \
             set_layer {path, layer}, show_panel {panel}, hide_panel {panel}, menu {entry} (e.g. \"File/Save \
             Project\", \"Run/Check\", \"Help/Developer's Guide\"). Answers what changed.",
            json!({
                "command": s("The operation's name."),
                "args": { "type": "object", "description": "The operation's arguments." },
            }),
            &["command"],
        ),
        tool(
            "ide_widget",
            "For what no ide_command covers: list the IDE's widgets (`tree`), or point at, click, type into or \
             scroll a widget found by its label or id. Never answers a dialog that would discard unsaved work.",
            json!({
                "action": { "type": "string", "enum": ["tree", "click", "type", "scroll"] },
                "target": s("For click, type and scroll: the widget's label or id, as tree answers it."),
                "text": s("For type: the text."),
                "dx": { "type": "number" },
                "dy": { "type": "number" },
            }),
            &["action"],
        ),
    ]
}

/// Whether `name` is an IDE tool.
pub fn is_ide_tool(name: &str) -> bool {
    tools().iter().any(|t| t.name == name)
}

/// IDE tools that need no project open: the IDE-wide ones and the IDE's own
/// windows and panes.
pub fn project_free(name: &str) -> bool {
    matches!(
        name,
        "ide_settings" | "set_ide_settings" | "ide_state" | "ide_picture" | "ide_command" | "ide_widget" | "read_output" | "read_diagnostics"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 118 R12 (AC9): the tool says where a Web package goes and takes `to` and `runner_dir`, none required; `target`
    /// and `fetch_runner` are gone from its schema.
    #[test]
    fn package_project_says_dist_backend_and_takes_three_arguments() {
        let tool = package_project_tool();
        let description = tool.description.clone().unwrap();
        for want in ["dist/backend", "README.txt", "launcher", "runner_dir", "spec 118"] {
            assert!(description.contains(want), "the description says {want}");
        }
        let properties = &tool.input_schema["properties"];
        let mut keys: Vec<&str> = properties.as_object().unwrap().keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, ["backend", "runner_dir", "to"]);
        assert_eq!(tool.input_schema["required"], json!([]));
        assert_eq!(tools().iter().filter(|t| t.name == "package_project").count(), 1);
    }
}
