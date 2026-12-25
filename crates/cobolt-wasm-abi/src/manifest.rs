// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! The manifest (ABI v1 §10) — `manifest.json`, also embedded in the module as
//! the custom section `prmanifest` — and the arena layout it implies (§2).

use serde::{Deserialize, Serialize};

use crate::codes::{ctrl, ABI_VERSION};

/// The custom-section name that carries the manifest inside a module.
pub const MANIFEST_SECTION: &str = "prmanifest";
/// The custom section that maps a line id to `(unit, line, column)`.
pub const LINES_SECTION: &str = "prlines";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantInfo {
    #[serde(default)]
    pub multi_memory: bool,
    #[serde(default)]
    pub conformance: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limits {
    pub arena_size: u32,
    pub batch_size: u32,
    pub answer_size: u32,
    pub frame_size: u32,
    #[serde(default)]
    pub budget_blocks: u32,
    #[serde(default)]
    pub data_pages: u32,
    /// Rows of the module's task table: one per form instance, fixed at compile
    /// time (WASM-010 R3, ABI A5). `0` when the producer does not say.
    #[serde(default)]
    pub tasks: u32,
    /// Bytes of the arena's graphics region (ABI A23), which follows frame-in and holds the display
    /// list a `DRAW` names. `0` (the default, and absent from the manifest) when the module has no
    /// Canvas2D: such a module has no such region and never emits `DRAW`.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub gfx_size: u32,
}

fn is_zero(v: &u32) -> bool {
    *v == 0
}

impl Default for Limits {
    /// The defaults of §2: a 1 MiB arena, 64 KiB batch and answer, 384 KiB frames.
    fn default() -> Self {
        Limits { arena_size: 1 << 20, batch_size: 64 * 1024, answer_size: 64 * 1024, frame_size: 384 * 1024, budget_blocks: 20_000, data_pages: 17, tasks: 0, gfx_size: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ControlEntry {
    pub id: u32,
    pub name: String,
    /// The control type as `ControlType::as_str` spells it (`Button`, `TextBox`, …).
    #[serde(rename = "type")]
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandlerEntry {
    /// A control id of the form (`0` for the form itself).
    pub ctrl: u32,
    /// An index into [`Manifest::events`].
    pub event: u32,
    /// The generator's entry point; the host never interprets it.
    #[serde(default)]
    pub entry: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormEntry {
    pub id: u32,
    pub name: String,
    /// The name of the form's file, without its extension, when it is not the form's own name (BUG-021): a program
    /// may open the form by either. Absent when the two are the same, so such a manifest is the bytes it was.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(default)]
    pub main: bool,
    /// How many instances may be alive at once (WASM-017 R2).
    pub instances: u32,
    #[serde(default)]
    pub region_size: u32,
    pub controls: Vec<ControlEntry>,
    #[serde(default)]
    pub handlers: Vec<HandlerEntry>,
    /// The form's layers above the base, in stack order (A9). Absent from a
    /// form without layers, so its manifest is the bytes it was before A9 (R24).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub layers: Vec<LayerEntry>,
}

/// A layer of a form (A9): addressed by `id`, which follows the form's
/// controls (`FormEntry::first_layer_id` + `index`); `index` is its place in
/// the stack (0 = just above the base).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LayerEntry {
    pub id: u32,
    pub name: String,
    pub index: u32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sizes {
    #[serde(default)]
    pub module: u64,
    #[serde(default)]
    pub rt_functions: u64,
    #[serde(default)]
    pub rt_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Manifest {
    pub abi: u32,
    #[serde(default)]
    pub generator: String,
    #[serde(default)]
    pub project: String,
    pub variant: VariantInfo,
    pub limits: Limits,
    pub names: Vec<String>,
    pub events: Vec<String>,
    pub forms: Vec<FormEntry>,
    #[serde(default)]
    pub builtins: Vec<String>,
    #[serde(default)]
    pub imports: Vec<String>,
    #[serde(default)]
    pub sizes: Sizes,
    /// The backend contract version this application was built against (`backend/contract/interface.json`),
    /// which the player names in its `hello` (WASM-014 R1). Absent: the project had no interface file when it was
    /// built, and the player says `0.0.0`, which a backend refuses with a message to rebuild.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub contract: Option<String>,
    /// The backend's exported programs and how each may be called (WASM-014 R9): the player repeats only the
    /// `idempotent` ones after a lost connection. Empty when there is no interface file.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remote: Vec<RemoteSig>,
    /// What the module needs beyond ABI v1 §3 (A27): names of [`crate::codes::cap`]. Absent when it needs
    /// nothing more, so the manifest of such a module is the bytes it was before A27. A host that does not
    /// provide one of them refuses to start and names it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub capabilities: Vec<String>,
}

/// One exported backend program, as the module's manifest records it (ABI v1 §10).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSig {
    /// The program's name, upper case.
    pub name: String,
    #[serde(default)]
    pub idempotent: bool,
    #[serde(default)]
    pub long_running: bool,
    #[serde(default)]
    pub stream: bool,
    #[serde(default)]
    pub independent: bool,
}

/// Why a manifest cannot be used. The text is meant for the person who built
/// the application, so it says what to rebuild, not how the host failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ManifestError {
    Json(String),
    AbiMismatch { found: u32, expected: u32 },
    Layout(String),
    Invalid(String),
}

impl core::fmt::Display for ManifestError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            ManifestError::Json(e) => write!(f, "the manifest is not valid JSON: {e}"),
            ManifestError::AbiMismatch { found: 0, .. } => {
                write!(f, "the manifest names ABI 0, which no release has built: rebuild the application with the current IDE")
            }
            ManifestError::AbiMismatch { found, expected } => write!(
                f,
                "this application was built for ABI {found}, and this release runs ABI 1 to {expected}: run it with a current PowerRustCOBOL release"
            ),
            ManifestError::Layout(e) => write!(f, "the transport arena does not fit: {e}"),
            ManifestError::Invalid(e) => write!(f, "the manifest is inconsistent: {e}"),
        }
    }
}

impl std::error::Error for ManifestError {}

/// Where each region of the arena starts and how long it is (§2). Offsets are
/// relative to the arena base (`pr_arena_base()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ArenaLayout {
    pub batch_off: u32,
    pub batch_size: u32,
    pub answer_off: u32,
    pub answer_size: u32,
    pub frame_out_off: u32,
    pub frame_in_off: u32,
    pub frame_size: u32,
    pub total: u32,
}

impl ArenaLayout {
    /// Lay the regions out in the order of §2: batch, answer, frame-out, frame-in.
    pub fn new(l: &Limits) -> Result<ArenaLayout, ManifestError> {
        let total = (l.batch_size as u64) + (l.answer_size as u64) + 2 * (l.frame_size as u64);
        if l.batch_size == 0 || l.answer_size == 0 || l.frame_size == 0 {
            return Err(ManifestError::Layout("a region has size 0".into()));
        }
        if total > l.arena_size as u64 {
            return Err(ManifestError::Layout(format!(
                "batch {} + answer {} + 2 x frame {} = {} bytes is more than the arena of {} bytes",
                l.batch_size, l.answer_size, l.frame_size, total, l.arena_size
            )));
        }
        let answer_off = l.batch_size;
        let frame_out_off = answer_off + l.answer_size;
        let frame_in_off = frame_out_off + l.frame_size;
        Ok(ArenaLayout {
            batch_off: 0,
            batch_size: l.batch_size,
            answer_off,
            answer_size: l.answer_size,
            frame_out_off,
            frame_in_off,
            frame_size: l.frame_size,
            total: total as u32,
        })
    }
}

impl Manifest {
    /// Parse and validate. Everything the host later indexes with (`forms`,
    /// `names`, `events`) is checked here once, so a bad manifest is one readable
    /// error at load rather than a panic in the middle of an event.
    pub fn parse(json: &str) -> Result<Manifest, ManifestError> {
        let m: Manifest = serde_json::from_str(json).map_err(|e| ManifestError::Json(e.to_string()))?;
        m.validate()?;
        Ok(m)
    }

    /// Every ABI from 1 to [`ABI_VERSION`] is accepted (A27): no ABI is ever dropped, so a module built by
    /// any release still loads. `expected` in the error is the newest this crate speaks.
    pub fn validate(&self) -> Result<(), ManifestError> {
        if !(1..=ABI_VERSION).contains(&self.abi) {
            return Err(ManifestError::AbiMismatch { found: self.abi, expected: ABI_VERSION });
        }
        ArenaLayout::new(&self.limits)?;
        let mains = self.forms.iter().filter(|f| f.main).count();
        if mains != 1 {
            return Err(ManifestError::Invalid(format!("exactly one form must be the main form, found {mains}")));
        }
        for (i, f) in self.forms.iter().enumerate() {
            if f.id as usize != i {
                return Err(ManifestError::Invalid(format!("form `{}` has id {} at position {i}", f.name, f.id)));
            }
            if f.instances == 0 {
                return Err(ManifestError::Invalid(format!("form `{}` allows no instance", f.name)));
            }
            let mut seen = std::collections::BTreeSet::new();
            for c in &f.controls {
                if c.id < ctrl::FIRST_CONTROL {
                    return Err(ManifestError::Invalid(format!(
                        "control `{}` of form `{}` has the reserved id {}",
                        c.name, f.name, c.id
                    )));
                }
                if !seen.insert(c.id) {
                    return Err(ManifestError::Invalid(format!("form `{}` repeats control id {}", f.name, c.id)));
                }
            }
            for (k, l) in f.layers.iter().enumerate() {
                if l.index as usize != k || l.id != f.first_layer_id() + k as u32 {
                    return Err(ManifestError::Invalid(format!(
                        "layer `{}` of form `{}` is at {k} with index {} and id {}, but layers follow the controls: id {}, index {k}",
                        l.name,
                        f.name,
                        l.index,
                        l.id,
                        f.first_layer_id() + k as u32
                    )));
                }
            }
            for h in &f.handlers {
                if h.event as usize >= self.events.len() {
                    return Err(ManifestError::Invalid(format!(
                        "a handler of form `{}` names event {} but there are {} events",
                        f.name,
                        h.event,
                        self.events.len()
                    )));
                }
                if h.ctrl != ctrl::FORM && !seen.contains(&h.ctrl) {
                    return Err(ManifestError::Invalid(format!(
                        "a handler of form `{}` names the unknown control id {}",
                        f.name, h.ctrl
                    )));
                }
            }
        }
        Ok(())
    }

    pub fn layout(&self) -> ArenaLayout {
        ArenaLayout::new(&self.limits).expect("validated")
    }

    pub fn main_form(&self) -> &FormEntry {
        self.forms.iter().find(|f| f.main).expect("validated: exactly one main form")
    }

    /// The form a program, a menu or an address asks for: by its file's name first, as Run and a Cargo Build find
    /// it, then by its own (BUG-021).
    pub fn form_by_name(&self, name: &str) -> Option<&FormEntry> {
        self.forms.iter().find(|f| f.file.as_deref().unwrap_or(&f.name).eq_ignore_ascii_case(name)).or_else(|| self.form_named(name))
    }

    /// The form whose own name — its description's — is `name`.
    pub fn form_named(&self, name: &str) -> Option<&FormEntry> {
        self.forms.iter().find(|f| f.name.eq_ignore_ascii_case(name))
    }

    /// The index of an event name in `events`.
    pub fn event_index(&self, name: &str) -> Option<u32> {
        self.events.iter().position(|e| e.eq_ignore_ascii_case(name)).map(|i| i as u32)
    }

    pub fn name(&self, id: u32) -> Option<&str> {
        self.names.get(id as usize).map(String::as_str)
    }
}

impl FormEntry {
    pub fn control(&self, id: u32) -> Option<&ControlEntry> {
        self.controls.iter().find(|c| c.id == id)
    }
    pub fn control_by_name(&self, name: &str) -> Option<&ControlEntry> {
        self.controls.iter().find(|c| c.name.eq_ignore_ascii_case(name))
    }
    /// Is a handler bound to `(ctrl, event)`? Events fire only for bound handlers.
    pub fn has_handler(&self, ctrl: u32, event: u32) -> bool {
        self.handlers.iter().any(|h| h.ctrl == ctrl && h.event == event)
    }
    /// The id of the first layer (A9): the layers follow the form's controls, so
    /// with `n` controls layer `k` is `3 + n + k`.
    pub fn first_layer_id(&self) -> u32 {
        ctrl::FIRST_CONTROL + self.controls.len() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn sample() -> Manifest {
        Manifest {
            abi: 1,
            generator: "test".into(),
            project: "demo".into(),
            variant: VariantInfo { multi_memory: true, conformance: false },
            limits: Limits::default(),
            names: vec!["Caption".into(), "Text".into()],
            events: vec!["onClick".into(), "onLoad".into()],
            forms: vec![FormEntry {
                file: None,
                id: 0,
                name: "main-form".into(),
                main: true,
                instances: 1,
                region_size: 4096,
                controls: vec![ControlEntry { id: 3, name: "BTN-OK".into(), kind: "Button".into() }],
                handlers: vec![HandlerEntry { ctrl: 3, event: 0, entry: 17 }],
                layers: vec![],
            }],
            builtins: vec![],
            imports: vec!["flush".into(), "query".into()],
            sizes: Sizes::default(),
            contract: None,
            remote: Vec::new(),
            capabilities: Vec::new(),
        }
    }

    #[test]
    fn the_spec_example_manifest_parses_and_validates() {
        let json = r#"{
          "abi": 1, "generator": "cobolt-wasm 2.0.x", "project": "name",
          "variant": { "multi_memory": true, "conformance": false },
          "limits": { "arena_size": 1048576, "batch_size": 65536, "answer_size": 65536, "frame_size": 393216,
                      "budget_blocks": 20000, "data_pages": 17 },
          "names": ["Caption", "Text"], "events": ["onClick", "onChange"],
          "forms": [ { "id": 0, "name": "main-form", "main": true, "instances": 1, "region_size": 4096,
                       "controls": [ { "id": 3, "name": "BTN-OK", "type": "Button" } ],
                       "handlers": [ { "ctrl": 3, "event": 0, "entry": 17 } ] } ],
          "builtins": ["x"], "imports": ["flush", "query", "remote", "now", "random", "abort"],
          "sizes": { "module": 0, "rt_functions": 0, "rt_bytes": 0 } }"#;
        let m = Manifest::parse(json).unwrap();
        assert_eq!(m.main_form().name, "main-form");
        assert!(m.main_form().has_handler(3, 0));
        assert!(!m.main_form().has_handler(3, 1), "events fire only for bound handlers");
        let l = m.layout();
        assert_eq!((l.batch_off, l.answer_off, l.frame_out_off, l.frame_in_off), (0, 65536, 131072, 524288));
        assert_eq!(l.total, 65536 + 65536 + 2 * 393216);
    }

    #[test]
    fn a_manifest_round_trips_through_json() {
        let m = sample();
        let json = serde_json::to_string(&m).unwrap();
        assert_eq!(Manifest::parse(&json).unwrap(), m);
    }

    /// WASM-004 T16 (R24): a form without layers writes no `layers` key, so its manifest is byte for byte what it was.
    #[test]
    fn manifest_without_layers_reads_and_writes_byte_identical() {
        let m = sample();
        let json = serde_json::to_string(&m).unwrap();
        assert!(!json.contains("layers"), "{json}");
        let again = serde_json::to_string(&Manifest::parse(&json).unwrap()).unwrap();
        assert_eq!(again, json);
        println!("{} bytes, written again identical", json.len());
    }

    /// WASM-004 T16 (A9): with `n` controls the layers are `3 + n`, `4 + n`, in stack order; anything else is refused.
    #[test]
    fn manifest_layers_follow_the_controls() {
        let mut m = sample();
        let n = m.forms[0].controls.len() as u32;
        let first = m.forms[0].first_layer_id();
        m.forms[0].layers = vec![LayerEntry { id: first, name: "LYR-DATA".into(), index: 0 }, LayerEntry { id: first + 1, name: "LYR-POPUP".into(), index: 1 }];
        assert_eq!((m.forms[0].layers[0].id, m.forms[0].layers[1].id), (3 + n, 4 + n));
        let json = serde_json::to_string(&m).unwrap();
        assert!(json.contains(r#""layers":[{"id":4,"name":"LYR-DATA","index":0},{"id":5,"name":"LYR-POPUP","index":1}]"#), "{json}");
        assert_eq!(Manifest::parse(&json).unwrap(), m);
        let mut bad = m.clone();
        bad.forms[0].layers[1].id = 9;
        assert!(bad.validate().unwrap_err().to_string().contains("layers follow the controls"));
        let mut bad = m;
        bad.forms[0].layers[0].index = 1;
        assert!(bad.validate().is_err());
    }

    #[test]
    fn each_inconsistency_is_a_readable_error() {
        let mut m = sample();
        m.abi = 2;
        assert!(matches!(m.validate(), Err(ManifestError::AbiMismatch { found: 2, expected: 1 })));

        let mut m = sample();
        m.limits.arena_size = 1000;
        assert!(matches!(m.validate(), Err(ManifestError::Layout(_))));

        let mut m = sample();
        m.forms[0].main = false;
        assert!(m.validate().unwrap_err().to_string().contains("main form"));

        let mut m = sample();
        m.forms[0].controls[0].id = 1;
        assert!(m.validate().unwrap_err().to_string().contains("reserved id"));

        let mut m = sample();
        m.forms[0].handlers[0].event = 9;
        assert!(m.validate().unwrap_err().to_string().contains("event 9"));

        let mut m = sample();
        m.forms[0].handlers[0].ctrl = 99;
        assert!(m.validate().unwrap_err().to_string().contains("unknown control id 99"));

        assert!(matches!(Manifest::parse("{"), Err(ManifestError::Json(_))));
    }

    /// WASM-014 T8: a manifest written before the backend members still loads, and one with them round-trips.
    #[test]
    fn the_backend_contract_members_are_optional_and_round_trip() {
        // An older manifest: neither member is there.
        let old = serde_json::to_string(&sample()).unwrap();
        assert!(!old.contains("\"contract\"") && !old.contains("\"remote\""), "absent members are not written: {old}");
        let m = Manifest::parse(&old).expect("an older manifest loads");
        assert_eq!((m.contract.clone(), m.remote.len()), (None, 0));
        // With them.
        let mut m = sample();
        m.contract = Some("1.2.0".into());
        m.remote = vec![
            RemoteSig { name: "SAFE-ADD".into(), idempotent: true, ..Default::default() },
            RemoteSig { name: "LONG".into(), long_running: true, ..Default::default() },
            RemoteSig { name: "TICKER".into(), stream: true, independent: true, ..Default::default() },
        ];
        let text = serde_json::to_string(&m).unwrap();
        let back = Manifest::parse(&text).expect("loads");
        assert_eq!(back, m);
        println!("manifest with contract {:?} and {} remote programs round-trips ({} bytes)", back.contract, back.remote.len(), text.len());
    }

    /// DESKTOP-WASM-001 T9 (A27, R5, C2): every ABI from 1 to `ABI_VERSION` loads; 0 and the next one do not,
    /// and each refusal says what to do.
    #[test]
    fn validate_accepts_every_abi_from_1_to_the_current_one() {
        let started = std::time::Instant::now();
        let mut pass = 0;
        let mut accepted = Vec::new();
        for abi in 1..=ABI_VERSION {
            let mut m = sample();
            m.abi = abi;
            assert_eq!(m.validate(), Ok(()), "ABI {abi}");
            accepted.push(abi);
            pass += 1;
        }
        let mut refused = Vec::new();
        for (abi, says) in [(0, "rebuild the application"), (ABI_VERSION + 1, "run it with a current PowerRustCOBOL release")] {
            let mut m = sample();
            m.abi = abi;
            let e = m.validate().unwrap_err();
            assert!(matches!(e, ManifestError::AbiMismatch { found, expected } if found == abi && expected == ABI_VERSION), "ABI {abi}: {e:?}");
            assert!(e.to_string().contains(says), "ABI {abi}: {e}");
            refused.push(abi);
            pass += 1;
        }
        println!("── validate_accepts_every_abi_from_1_to_the_current_one ──");
        println!("  ABI_VERSION {ABI_VERSION}: accepted {accepted:?}, refused {refused:?} with a message that says what to do");
        println!("  {pass} of {} checks passed in {:.3} ms", accepted.len() + refused.len(), started.elapsed().as_secs_f64() * 1000.0);
    }

    /// DESKTOP-WASM-001 T9 (A27, R3): a manifest without capabilities writes no `capabilities` key, so its bytes are
    /// what they were; one with them round-trips, in their order.
    #[test]
    fn capabilities_are_written_only_when_there_are_some() {
        let started = std::time::Instant::now();
        let before = r#"{"abi":1,"generator":"test","project":"demo","variant":{"multi_memory":true,"conformance":false},"limits":{"arena_size":1048576,"batch_size":65536,"answer_size":65536,"frame_size":393216,"budget_blocks":20000,"data_pages":17,"tasks":0},"names":["Caption","Text"],"events":["onClick","onLoad"],"forms":[{"id":0,"name":"main-form","main":true,"instances":1,"region_size":4096,"controls":[{"id":3,"name":"BTN-OK","type":"Button"}],"handlers":[{"ctrl":3,"event":0,"entry":17}]}],"builtins":[],"imports":["flush","query"],"sizes":{"module":0,"rt_functions":0,"rt_bytes":0}}"#;
        let none = serde_json::to_string(&sample()).unwrap();
        assert_eq!(none, before, "a manifest without capabilities is the bytes it was before A27");
        let mut m = sample();
        m.capabilities = vec![crate::codes::cap::FILES_INDEXED.into(), crate::codes::cap::CONSOLE.into()];
        let with = serde_json::to_string(&m).unwrap();
        assert!(with.ends_with(r#","capabilities":["files.indexed","console"]}"#), "{with}");
        assert_eq!(Manifest::parse(&with).unwrap(), m);
        assert_eq!(Manifest::parse(&none).unwrap().capabilities, Vec::<String>::new(), "absent reads as none");
        println!("── capabilities_are_written_only_when_there_are_some ──");
        println!("  without: {} bytes, identical to the bytes before A27; with 2: {} bytes, round-trips in order", none.len(), with.len());
        println!("  4 of 4 checks passed in {:.3} ms", started.elapsed().as_secs_f64() * 1000.0);
    }
}
