// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! **The PowerRustCOBOL plugin for Claude Code** (spec 084 R6–R10), written
//! from the agent-neutral content into a local marketplace in the IDE's own
//! data folder — never into a project.
//!
//! Layout (settled by the T1 spike against Claude Code 2.1.158):
//!
//! ```text
//! <data>/cobolt/claude-code/marketplace/
//!   .claude-plugin/marketplace.json
//!   powerrustcobol/.claude-plugin/plugin.json   (userConfig: port, token)
//!   powerrustcobol/.mcp.json                    (IDE over HTTP, rcrun over stdio)
//!   powerrustcobol/skills/<name>/SKILL.md       (the review is a skill too)
//! ```
//!
//! Skills and the connection, nothing else (spec 084 R44–R46): no agents, no
//! hooks, no commands, no settings. Everything Claude Code does to a project
//! goes through the MCP connection.
//!
//! No `CLAUDE.md` (R9): the rules travel as the servers' instructions. No
//! token and no home folder in any file (R10): the token is a `userConfig`
//! option Claude Code keeps in its secure storage, and `rcrun` is named
//! `${HOME}`-relative.

use std::path::{Path, PathBuf};

use cobolt_project_tools::content::{self, gap_template_markdown, KitContent, RcrunLocation, Skill};
use serde_json::{json, Value};


/// The command that starts `rcrun`, using Claude Code's `${HOME}` expansion so
/// the home folder is never written into the plugin (R10).
pub fn rcrun_command(at: &RcrunLocation) -> String {
    match at {
        RcrunLocation::UnderHome(rest) => format!("${{HOME}}/{rest}"),
        RcrunLocation::Absolute(path) => path.clone(),
        RcrunLocation::OnPath => "rcrun".into(),
    }
}

/// The marketplace's name, and the plugin's.
pub const MARKETPLACE: &str = "powerrustcobol";
pub const PLUGIN: &str = "powerrustcobol";
/// `plugin@marketplace`, as `claude plugin install` takes it.
pub fn plugin_ref() -> String {
    format!("{PLUGIN}@{MARKETPLACE}")
}

/// Where the IDE keeps the marketplace it hands Claude Code.
pub fn bundle_dir() -> PathBuf {
    crate::llm::base_dir().join("claude-code").join("marketplace")
}

/// One file of the bundle, relative to the marketplace folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundleFile {
    pub rel: String,
    pub text: String,
}

/// The content the plugin carries, for this IDE version.
fn kit(version: &str) -> KitContent {
    content::build(content::BuildInput {
        ide_version: version.to_owned(),
        project_name: String::new(),
        ide_url: String::new(),
        rcrun: RcrunLocation::OnPath,
        tools: cobolt_project_tools::ProjectTools::<cobolt_project_tools::HeadlessHost>::tool_list()
            .into_iter()
            .map(|t| content::ToolInfo { name: t.name, description: t.description.unwrap_or_default() })
            .collect(),
        reference: Vec::new(),
    })
}

fn pretty(v: &Value) -> String {
    let mut s = serde_json::to_string_pretty(v).unwrap_or_default();
    s.push('\n');
    s
}

fn yaml_str(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

const WHERE_THE_RULES_ARE: &str = "The standing rules come with the PowerRustCOBOL tool servers (their \
     instructions); the reference is the `powerrustcobol://reference/` resources, and `kb_lookup` / \
     `kb_search` find a name or a subject in it.";

/// The plugin's icon: a rounded square with a code bracket pair, in the IDE's cyan on a dark ground.
const ICON_SVG: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 128 128\" width=\"128\" height=\"128\">\
<rect width=\"128\" height=\"128\" rx=\"24\" fill=\"#1b2030\"/>\
<path d=\"M52 36 L28 64 L52 92\" fill=\"none\" stroke=\"#70f3fc\" stroke-width=\"10\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
<path d=\"M76 36 L100 64 L76 92\" fill=\"none\" stroke=\"#70f3fc\" stroke-width=\"10\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>\
</svg>\n";

/// The plugin's README: what it is, what it needs, and where its data goes. The plugin directory's
/// review reads it, and its first line stands in as the listing summary.
fn readme_file(version: &str) -> String {
    format!(
        "PowerRustCOBOL AI plugin for Claude Code: build COBOL desktop applications with the IDE's own tools and knowledge.\n\
         \n\
         # PowerRustCOBOL AI\n\
         \n\
         Version {version}. This plugin connects Claude Code to PowerRustCOBOL AI over MCP, and everything Claude Code does to a \
         project goes through that connection: read and change files, change forms as the Form Designer does, check, regenerate, \
         build, run, debug, preview, version control, Project and IDE settings, and the IDE's own windows. It also carries skills \
         (create a form, add a control, check and fix, write Common Code, review a change, and more); nothing else.\n\
         \n\
         ## Setup\n\
         \n\
         1. Install PowerRustCOBOL AI and open it.\n\
         2. Choose Configure Claude Code in the IDE; it writes this plugin and generates the access token.\n\
         3. Give Claude Code the port and token when it asks (the port defaults to 5720).\n\
         \n\
         ## Where your data goes\n\
         \n\
         The plugin talks only to the IDE on this machine (127.0.0.1) and to `rcrun`, the command-line tool installed with it. \
         It sends nothing to a PowerRustCOBOL server. The access token stays on this machine and is never part of the plugin files.\n"
    )
}

fn skill_file(c: &KitContent, s: &Skill) -> String {
    let mut out = format!(
        "---\nname: {}\ndescription: {}\n---\n\n# {}\n\n{}\n\n## Steps\n\n",
        s.name,
        yaml_str(&s.summary),
        s.name,
        s.summary
    );
    for (i, step) in s.steps.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, step));
    }
    let tools: Vec<String> = s.uses_tools.iter().map(|t| format!("`{t}`")).collect();
    out.push_str(&format!("\n## Tools\n\n{}.\n", tools.join(", ")));
    if let Some(example) = &s.example {
        out.push_str(&format!("\n## Example\n\n{example}\n"));
    }
    if s.name == "powerrustcobol-gap-report" {
        out.push_str(&format!(
            "\n## Template\n\nSave it as `{}`.\n\n{}",
            c.gap_template.path_rule,
            gap_template_markdown(&c.gap_template)
        ));
    }
    out.push_str(&format!("\n{WHERE_THE_RULES_ARE}\n"));
    out
}

/// The review, as a skill (spec 084 R45): Claude Code runs it in its own
/// conversation, through the same connection, instead of as a subagent.
fn review_skill_file(c: &KitContent) -> String {
    let r = &c.reviewer;
    let mut out = format!(
        "---\nname: {}\ndescription: {}\n---\n\n# {}\n\n\
         Review a change to a PowerRustCOBOL project before you report it done. Do not change files \
         while you review: report what is wrong, file by file, or that the change passes; then fix \
         what you reported and review again.\n\n\
         ## Checks\n\n",
        r.name,
        yaml_str(&r.summary),
        r.name
    );
    for (i, check) in r.checks.iter().enumerate() {
        out.push_str(&format!("{}. {}\n", i + 1, check));
    }
    let tools: Vec<String> = r.uses_tools.iter().map(|t| format!("`{t}`")).collect();
    out.push_str(&format!("\n## Tools\n\n{}.\n\n{WHERE_THE_RULES_ARE}\n", tools.join(", ")));
    out
}

/// Every file of the plugin bundle for IDE `version`, with `rcrun` where
/// `rcrun` says it is.
pub fn files(version: &str, rcrun: &RcrunLocation) -> Vec<BundleFile> {
    let c = kit(version);
    let description = "PowerRustCOBOL AI: build COBOL desktop applications with the IDE's own tools and knowledge";
    let mut out = vec![
        BundleFile {
            rel: ".claude-plugin/marketplace.json".into(),
            text: pretty(&json!({
                "name": MARKETPLACE,
                "owner": { "name": "PowerRustCOBOL" },
                "description": "The PowerRustCOBOL AI plugin, installed by the IDE's Configure Claude Code",
                "plugins": [{ "name": PLUGIN, "source": format!("./{PLUGIN}"), "description": description, "version": version }]
            })),
        },
        BundleFile {
            rel: format!("{PLUGIN}/.claude-plugin/plugin.json"),
            text: pretty(&json!({
                "name": PLUGIN,
                "version": version,
                "description": description,
                "author": { "name": "PowerRustCOBOL" },
                "license": "Apache-2.0",
                "userConfig": {
                    "port": {
                        "type": "number",
                        "title": "PowerRustCOBOL AI port",
                        "description": "The port PowerRustCOBOL AI serves its tools on (Help → Claude Code Settings).",
                        "default": 5720
                    },
                    "token": {
                        "type": "string",
                        "title": "PowerRustCOBOL AI access token",
                        "description": "Generated by PowerRustCOBOL AI's Configure Claude Code.",
                        "sensitive": true
                    }
                }
            })),
        },
        BundleFile {
            rel: format!("{PLUGIN}/.mcp.json"),
            text: pretty(&json!({
                "mcpServers": {
                    "powerrustcobol-ide": {
                        "type": "http",
                        "url": "http://127.0.0.1:${user_config.port}/mcp",
                        "headers": { "Authorization": "Bearer ${user_config.token}" }
                    },
                    "powerrustcobol": {
                        "type": "stdio",
                        "command": rcrun_command(rcrun),
                        "args": ["mcp"],
                        // Spec 084 R66: rcrun hands the IDE's own tools to the running IDE.
                        "env": { "PRC_IDE_PORT": "${user_config.port}", "PRC_IDE_TOKEN": "${user_config.token}" }
                    }
                }
            })),
        },
    ];
    out.push(BundleFile { rel: format!("{PLUGIN}/README.md"), text: readme_file(version) });
    out.push(BundleFile { rel: format!("{PLUGIN}/.claude-plugin/icon.svg"), text: ICON_SVG.into() });
    for skill in &c.skills {
        out.push(BundleFile { rel: format!("{PLUGIN}/skills/{}/SKILL.md", skill.name), text: skill_file(&c, skill) });
    }
    out.push(BundleFile { rel: format!("{PLUGIN}/skills/{}/SKILL.md", c.reviewer.name), text: review_skill_file(&c) });
    out
}

/// Write the bundle into `dir`, replacing whatever an earlier version left.
pub fn write(dir: &Path, files: &[BundleFile]) -> Result<(), String> {
    if dir.exists() {
        std::fs::remove_dir_all(dir).map_err(|e| format!("cannot clear {}: {e}", dir.display()))?;
    }
    for f in files {
        let path = dir.join(&f.rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, &f.text).map_err(|e| format!("cannot write {}: {e}", f.rel))?;
    }
    Ok(())
}

/// Spec 084 R10 — refuse a bundle carrying a stored API key or a personal
/// detail of this machine; names the file and what was found, never the value.
pub fn check(files: &[BundleFile], personal: &crate::ai_bundle::Personal, llm: &crate::llm::LlmConfig) -> Result<(), String> {
    for f in files {
        if let Some(slot) = crate::ai_bundle::find_key(&f.text, llm) {
            return Err(format!("an API key ({slot}) was found in {}", f.rel));
        }
        if let Some(kind) = personal.find(&f.text) {
            return Err(format!("a personal detail ({kind}) was found in {}", f.rel));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spec 084 AC4 / AC19 / AC21: fourteen skills (spec 087 added embedded SQL, WASM-015 the Web and Backend ones,
    /// Phase D the review), both servers, the
    /// `userConfig` port and token; no agents, hooks, commands or settings, no `CLAUDE.md`, no token, no
    /// `docs/powerrustcobol/` path; every file passes the redaction check.
    #[test]
    fn the_bundle_holds_the_plugin_and_nothing_personal() {
        let files = files("1.80.test", &RcrunLocation::UnderHome("Apps/PowerRustCOBOL/rcrun".into()));
        let rels: Vec<&str> = files.iter().map(|f| f.rel.as_str()).collect();
        let skills = rels.iter().filter(|r| r.ends_with("/SKILL.md")).count();
        assert_eq!(skills, 14, "{rels:?}");
        for skill in ["build-an-application", "shell-and-navigation", "layout-and-themes"] {
            let rel = format!("{PLUGIN}/skills/powerrustcobol-{skill}/SKILL.md");
            let text = &files.iter().find(|f| f.rel == rel).unwrap_or_else(|| panic!("{rel}")).text;
            assert!(text.contains("render_form"), "{rel} names render_form");
        }
        assert!(rels.contains(&"powerrustcobol/skills/powerrustcobol-review/SKILL.md"));
        // R44: skills and the connection only.
        for f in &files {
            let under = f.rel.strip_prefix(&format!("{PLUGIN}/")).unwrap_or(&f.rel);
            assert!(
                under.starts_with("skills/")
                    || [".claude-plugin/plugin.json", ".claude-plugin/icon.svg", ".mcp.json", "README.md"].contains(&under)
                    || f.rel == ".claude-plugin/marketplace.json",
                "{} is neither a skill nor the connection",
                f.rel
            );
        }
        assert!(!rels.iter().any(|r| r.ends_with("CLAUDE.md") || r.ends_with("settings.json")), "{rels:?}");

        let get = |rel: &str| -> Value { serde_json::from_str(&files.iter().find(|f| f.rel == rel).unwrap().text).unwrap() };
        let plugin = get("powerrustcobol/.claude-plugin/plugin.json");
        assert_eq!(plugin["version"], "1.80.test");
        assert_eq!(plugin["userConfig"]["token"]["sensitive"], true);
        let mcp = get("powerrustcobol/.mcp.json");
        assert_eq!(mcp["mcpServers"]["powerrustcobol-ide"]["url"], "http://127.0.0.1:${user_config.port}/mcp");
        assert_eq!(mcp["mcpServers"]["powerrustcobol-ide"]["headers"]["Authorization"], "Bearer ${user_config.token}");
        assert_eq!(mcp["mcpServers"]["powerrustcobol"]["command"], "${HOME}/Apps/PowerRustCOBOL/rcrun");
        assert_eq!(mcp["mcpServers"]["powerrustcobol"]["args"], json!(["mcp"]));
        assert!(mcp["mcpServers"].get(content::IDE_SERVER).is_some() && mcp["mcpServers"].get(content::STDIO_SERVER).is_some());
        let market = get(".claude-plugin/marketplace.json");
        assert_eq!(market["plugins"][0]["source"], "./powerrustcobol");

        for f in &files {
            assert!(!f.text.contains("docs/powerrustcobol"), "{} still points at the per-project pack", f.rel);
            assert!(!f.text.contains("CLAUDE.md"), "{} mentions CLAUDE.md", f.rel);
        }
        let llm = crate::llm::LlmConfig::load_defaults_for_test();
        let personal = crate::ai_bundle::Personal::from_environment();
        check(&files, &personal, &llm).expect("nothing personal, no key");
        println!("plugin bundle: {} files — 14 skills (3 for building an application, 1 for embedded SQL, 2 for the web kinds, the review), 2 servers, userConfig port + sensitive token; no agents, CLAUDE.md, settings or home path", files.len());
    }

    /// Spec 084 AC22: no skill, and no instruction, sends Claude Code to its
    /// own file, edit, search or shell tools: every tool a skill names is one
    /// the servers list, and the text names none of Claude Code's own. The
    /// one exception is R74 (the `direct-edit-fallback` rule), which names
    /// none either and always comes with a priority gap report.
    #[test]
    fn no_skill_sends_claude_to_its_own_tools() {
        let listed: Vec<String> = cobolt_project_tools::ProjectTools::<cobolt_project_tools::HeadlessHost>::tool_list()
            .into_iter()
            .map(|t| t.name)
            .collect();
        let c = kit("1.80.test");
        for s in &c.skills {
            for t in &s.uses_tools {
                assert!(listed.contains(t), "skill {} names `{t}`, which no server lists", s.name);
            }
        }
        for t in &c.reviewer.uses_tools {
            assert!(listed.contains(t), "the review names `{t}`, which no server lists");
        }
        let mut texts: Vec<(String, String)> = files("1.80.test", &RcrunLocation::OnPath)
            .into_iter()
            .filter(|f| f.rel.ends_with("SKILL.md"))
            .map(|f| (f.rel, f.text))
            .collect();
        texts.push(("instructions".into(), content::server_instructions("1.80.test")));
        for (rel, text) in &texts {
            for own in ["Bash", "the Write tool", "the Edit tool", "the Read tool", "Grep", "Glob", "your shell", "a terminal", "WebFetch"] {
                assert!(!text.contains(own), "{rel} sends Claude Code to `{own}`");
            }
        }
        let instructions = content::server_instructions("1.80.test");
        assert!(instructions.contains("write_gap_report") && instructions.contains("never through"), "the MCP-only rule is in the instructions");
        assert!(
            instructions.contains("direct-edit-fallback") && instructions.contains("priority-"),
            "the only exception to the MCP-only rule, and its priority report, are in the instructions"
        );
        println!("plugin bundle: every tool a skill names is served; no skill or instruction names Claude Code's own tools; the MCP-only rule is in the instructions, with its one fallback and the priority report");
    }

    /// The written bundle passes Claude Code's own `claude plugin validate`
    /// (marketplace and plugin), where `claude` is installed; skipped — and
    /// said so — where it is not. Validation only reads the files, and runs
    /// against a throwaway configuration folder.
    #[test]
    fn claude_validates_the_written_bundle() {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let dirs = super::super::configure::candidate_dirs(home.as_deref());
        let Some(claude) = super::super::configure::find_claude(&dirs) else {
            println!("claude plugin validate: no claude on this machine — skipped");
            return;
        };
        let root = std::env::temp_dir().join(format!("prc-084-bundle-{}", std::process::id()));
        let dir = root.join("marketplace");
        write(&dir, &files(crate::version::VERSION, &RcrunLocation::OnPath)).unwrap();
        for target in [dir.clone(), dir.join(PLUGIN)] {
            let out = std::process::Command::new(&claude)
                .args(["plugin", "validate"])
                .arg(&target)
                .env("CLAUDE_CONFIG_DIR", root.join("config"))
                .output()
                .unwrap();
            let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
            assert!(out.status.success() && !text.contains('✘'), "{}: {text}", target.display());
        }
        let _ = std::fs::remove_dir_all(&root);
        println!("claude plugin validate: marketplace and plugin both pass");
    }

    /// A key stored on this machine, planted in the bundle, refuses it.
    #[test]
    fn a_planted_key_refuses_the_bundle() {
        let mut llm = crate::llm::LlmConfig::load_defaults_for_test();
        llm.store_api_key(crate::llm::provider_key_slot("openrouter"), "sk-or-PLANTED-0123456789");
        let mut files = files("1.80.test", &RcrunLocation::OnPath);
        files[0].text.push_str("sk-or-PLANTED-0123456789");
        let why = check(&files, &crate::ai_bundle::Personal::from_environment(), &llm).unwrap_err();
        assert!(why.contains("providerkey::openrouter") && !why.contains("PLANTED"), "{why}");
        println!("plugin bundle: a planted stored key is refused, named by its slot only");
    }
}
