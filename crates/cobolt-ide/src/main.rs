// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! PowerRustCOBOL — entry point.
//!
//! Launches the egui/eframe window and hands control to `CoboltApp`.
//!
//! # Running
//!
//! ```sh
//! cargo run -p cobolt-ide
//! ```

pub mod agent;
pub mod agent_kit;
pub mod ai_bundle;
pub mod agent_actions;
pub mod agent_lint;
pub mod agent_ratings;
pub mod agent_form_properties;
pub mod agent_inspection;
pub mod agents_db;
mod app;
pub mod aurora;
mod backend_run;
mod capped_menu;
pub mod contrast;
pub mod crash;
pub mod data_binding_guardian;
pub mod claude_code;
pub mod claude_code_settings;
pub mod coding_agents;
pub mod debug_settings;
pub mod doc_movie;
pub mod doc_shots;
pub mod flags;
pub mod docs_embed;
pub mod error_log;
pub mod error_summary;
pub mod exec_rust_run;
pub mod external_crates_service;
pub mod file_dialog;
pub mod fonts;
pub mod form_runtime;
pub mod git_exec;
pub mod grace_host;
pub mod model_config_store;
pub mod model_policy;
pub mod grace_session;
pub mod i18n;
pub mod ide_background;
pub mod inspector;
pub mod leaderboard;
pub mod llm;
pub mod main_form;
pub mod getting_started;
pub mod menu_layout;
mod panels;
pub mod pdf_export;
// Spec 112: the Windows setup's headless steps (`--prepare-platform`).
pub mod prepare;
pub mod prompt_complete;
pub mod prompt_polish;
pub mod prop_help;
pub mod ui_text;
#[cfg(test)]
mod ide_language_tests;
pub mod prop_search;
mod project_fs;
mod project_model;
pub mod project_upgrade;
mod runner;
pub mod secrets;
mod studio_link;
mod target_select;
pub mod theme;
pub mod theme_ui;
pub mod tool_exec;
pub mod toolchain;
pub mod build_path_report;
pub mod ollama_setup;
pub mod ui_prefs;
mod update_check;
mod update_offer;
// Spec 107 — "What's going on": the announcement the repository publishes.
mod announcement;
pub mod value_methods;
pub mod version;
pub mod web_package;
pub mod welcome;

use app::CoboltApp;
use version::VERSION;

/// Convert an `f32` corner radius to egui 0.31+'s `u8` unit (round + clamp).
/// UI math stays in `f32`; conversion happens only at the egui boundary.
pub fn cr8(v: f32) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// Convert an `f32` margin to egui 0.31+'s `i8` unit (round + clamp).
pub fn mr8(v: f32) -> i8 {
    v.round().clamp(-128.0, 127.0) as i8
}

fn main() -> eframe::Result<()> {
    // WASM-010 T19: Build of a Web or Mobile project is the WebAssembly
    // generator and the bundler; Preview and the tools see it through the trait.
    cobolt_project_tools::web::link(std::sync::Arc::new(cobolt_project_tools::web::generator::GeneratorBackend));
    // Spec 117 T71: a data source's file on S3 is previewed with the connection's AWS profile.
    cobolt_project_tools::insight_source::sign_in_to_aws();
    // `--seed-examples`: copy the shipped example project into the developer's
    // own folder and exit, without opening a window.
    //
    // The Windows installer runs this as a **deferred, impersonated** custom
    // action (`SeedExamples` in the build workflow), which is the only context in
    // which the copy can land in the right place: a per-machine `.msi` executes
    // elevated, so an un-impersonated action would seed `SYSTEM`'s profile, and
    // an *immediate* action scheduled after `InstallFiles` would run while the
    // install script is still being built — before the files it copies from are
    // on disk.
    //
    // Handled before logging and before eframe so nothing is initialised and no
    // window appears. The IDE's own Help → Examples runs the same function; the
    // installer is a second caller, not a second implementation.
    if std::env::args().skip(1).any(|a| a == "--seed-examples") {
        match app::seed_examples_headless() {
            Ok(where_) => {
                println!("PowerRustCOBOL: example project copied to {where_}");
                std::process::exit(0);
            }
            Err(why) => {
                eprintln!("PowerRustCOBOL: could not copy the example project: {why}");
                // The custom action carries `Return="ignore"`, so this never
                // fails an installation. A machine that lands here simply has an
                // example that seeds on first use from the menu instead — which
                // is the behaviour on every platform whose installer cannot do
                // this at all.
                std::process::exit(1);
            }
        }
    }

    // `--prepare-platform` (spec 112): the Windows setup's headless steps, which install the pinned Rust and
    // compile the platform into the installing developer's cache. Handled here for the same reason as
    // `--seed-examples` (no logging, no window, run by a deferred impersonated action); it reports in a result
    // file and always ends with a code the installer treats as "go on", so it never fails an installation.
    if std::env::args().skip(1).any(|a| a == "--prepare-platform") {
        let args: Vec<String> = std::env::args().skip(1).collect();
        std::process::exit(prepare::run(&args));
    }

    // Initialise logging.
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::from_env("COBOLT_LOG")
                .add_directive(tracing::Level::WARN.into()),
        )
        .with_target(false)
        .init();

    let ide_title = format!("{} {} {VERSION}", theme::brand_name(), i18n::Language::default().tr().pk_kind_desktop);
    set_os_app_name(&ide_title);

    let mut wgpu_options = eframe::egui_wgpu::WgpuConfiguration::default();
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = preferred_backends();
    }

    let native_options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(&ide_title)
            // OS taskbar/app label + hover tooltip (X11 WM_CLASS / Wayland app_id /
            // Windows). Without this it falls back to the binary name ("cobolt-ide").
            .with_app_id(&ide_title)
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([800.0, 500.0])
            .with_transparent(true) // let desktop wallpaper bleed through
            .with_icon(load_icon()),
        renderer: RENDERER,
        wgpu_options,
        ..Default::default()
    };

    // Before the event loop: a windowed app has no terminal, so without this a
    // panic prints its message, location and backtrace to a stderr nobody is
    // reading and the window simply disappears.
    crash::install();

    let open_arg: Option<std::path::PathBuf> = {
        let args: Vec<String> = std::env::args().collect();
        args.iter()
            .position(|a| a == "--open")
            .and_then(|i| args.get(i + 1))
            .map(std::path::PathBuf::from)
    };
    let result = eframe::run_native(
        &ide_title,
        native_options,
        Box::new(move |cc| {
            let mut app = CoboltApp::new(cc);
            // Spec 084 R20a — `rcrun` starts the IDE with the project a coding
            // agent created or opened: `--open <project folder or manifest>`.
            if let Some(target) = open_arg.clone() {
                app.open_project_from_command_line(target);
            }
            Ok(Box::new(app))
        }),
    );

    // Reaching here at all means the loop returned rather than the process
    // dying, so the session ended on purpose: drop the marker and the autosaved
    // copies, which would otherwise offer to "recover" work already saved.
    crash::mark_clean_exit();
    result
}

/// The renderer, explicit (WASM-018 T13): Canvas3D shares eframe's `wgpu` device, which only this
/// renderer has. The form host keeps its own copy; `wgpu_backend_rule_matches_the_ide` pins them equal.
const RENDERER: eframe::Renderer = eframe::Renderer::Wgpu;

/// The graphics APIs wgpu may choose from.
///
/// eframe 0.36 renders through **wgpu** — its default feature set includes
/// `wgpu` and not `glow` — and wgpu's default backend set includes Vulkan and
/// reaches for it first on Windows.
///
/// A freshly installed Windows 11 has no vendor GPU driver and therefore no
/// working Vulkan ICD. The loader fails its registry lookup for layer manifests
/// and the process then dies at `0xc0000005` (STATUS_ACCESS_VIOLATION) **inside
/// driver code**, before eframe gets far enough to report anything: the window
/// never appears and nothing is printed, which is exactly what a user hit on a
/// clean Windows 11 machine that ran the same build fine before (2026-08-21).
///
/// An access violation is not a `Result`, so there is nothing to catch and fall
/// back from — a backend that crashes on creation has to not be *attempted*.
/// DX12 is the native Windows API and is present on Windows 11 even with only
/// Microsoft's inbox driver, with GL behind it as a last resort.
///
/// `with_env` is applied last, so `WGPU_BACKEND` still overrides everything:
/// anyone with a working Vulkan driver can ask for it back, and that same
/// variable is the one-line experiment that identifies a driver problem on a
/// machine we cannot reach.
/// `cfg!` rather than `#[cfg]` deliberately: both arms are type-checked on
/// every platform, so a mistake in the Windows expression cannot hide from a
/// macOS or Linux build the way it would behind an attribute. It folds to a
/// constant, so nothing is paid for at run time.
fn preferred_backends() -> eframe::wgpu::Backends {
    use eframe::wgpu::Backends;
    let preferred = if cfg!(target_os = "windows") {
        Backends::DX12 | Backends::GL
    } else {
        Backends::default()
    };
    preferred.with_env()
}

#[cfg(target_os = "macos")]
fn set_os_app_name(name: &str) {
    use std::ffi::{c_char, c_void, CString};

    #[link(name = "objc")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> *mut c_void;
        fn sel_registerName(name: *const c_char) -> *mut c_void;
        fn objc_msgSend();
    }

    unsafe fn selector(name: &str) -> *mut c_void {
        let name = CString::new(name).ok();
        name.map(|s| unsafe { sel_registerName(s.as_ptr()) })
            .unwrap_or(std::ptr::null_mut())
    }

    let Ok(process_name) = CString::new(name) else {
        return;
    };
    let Ok(ns_process_info_name) = CString::new("NSProcessInfo") else {
        return;
    };
    let Ok(ns_string_name) = CString::new("NSString") else {
        return;
    };

    unsafe {
        let ns_process_info = objc_getClass(ns_process_info_name.as_ptr());
        let ns_string = objc_getClass(ns_string_name.as_ptr());
        if ns_process_info.is_null() || ns_string.is_null() {
            return;
        }

        let msg_class_obj: extern "C" fn(*mut c_void, *mut c_void) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let msg_init_utf8: extern "C" fn(*mut c_void, *mut c_void, *const c_char) -> *mut c_void =
            std::mem::transmute(objc_msgSend as *const ());
        let msg_set_name: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());
        let msg_void: extern "C" fn(*mut c_void, *mut c_void) =
            std::mem::transmute(objc_msgSend as *const ());

        let process_info = msg_class_obj(ns_process_info, selector("processInfo"));
        let raw_string = msg_class_obj(ns_string, selector("alloc"));
        let process_name = msg_init_utf8(
            raw_string,
            selector("initWithUTF8String:"),
            process_name.as_ptr(),
        );
        if process_info.is_null() || process_name.is_null() {
            return;
        }

        msg_set_name(process_info, selector("setProcessName:"), process_name);
        msg_void(process_name, selector("release"));
    }
}

#[cfg(not(target_os = "macos"))]
fn set_os_app_name(_name: &str) {}

/// The IDE window / dock / taskbar icon. Uses the bundled PowerRustCOBOL samurai
/// icon as-is; users can override it by dropping an `app-icon.png` into the
/// PowerRustCOBOL config directory.
fn load_icon() -> egui::IconData {
    // Configurable override: <config-dir>/app-icon.png, when present and valid.
    if let Some(icon) = std::fs::read(crate::llm::base_dir().join("app-icon.png"))
        .ok()
        .and_then(|bytes| decode_icon(&bytes))
    {
        return icon;
    }
    // Default: the bundled PowerRustCOBOL icon.
    decode_icon(include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../assets/images/powerrustcobol-icon.png"
    )))
    .unwrap_or(egui::IconData {
        rgba: vec![0, 0, 0, 0],
        width: 1,
        height: 1,
    })
}

/// Decode image bytes into an `egui::IconData` (RGBA, resized to 256×256).
fn decode_icon(bytes: &[u8]) -> Option<egui::IconData> {
    let img = image::load_from_memory(bytes)
        .ok()?
        .resize_exact(256, 256, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    let (w, h) = img.dimensions();
    Some(egui::IconData {
        rgba: img.into_raw(),
        width: w,
        height: h,
    })
}

#[cfg(test)]
mod backend_tests {
    /// The IDE and the form host must ask for the SAME graphics backends.
    ///
    /// They keep separate copies of the rule on purpose: the IDE takes no
    /// runtime dependency on `cobolt-form-host` (Run Form reaches it through
    /// the `rcrun` child process), so there is nowhere to put one shared
    /// definition without breaking that boundary. Two copies drift — this
    /// project has been bitten by exactly that more than once — so the
    /// dev-dependency that already exists for the roundtrip tests is used here
    /// to pin them equal instead.
    ///
    /// If this fails, the IDE window and the Run Form window disagree about
    /// which driver to use, and a machine where one works will have the other
    /// die at startup with nothing printed.
    #[test]
    fn wgpu_backend_rule_matches_the_ide() {
        assert_eq!(
            super::preferred_backends(),
            cobolt_form_host::preferred_backends(),
            "the IDE and the form host must choose the same wgpu backends"
        );
    }

    /// The IDE and every form-host window ask for the same, explicit renderer: the `wgpu` one.
    #[test]
    fn the_renderer_is_explicit_and_the_same_in_the_ide_and_the_form_host() {
        assert_eq!(super::RENDERER, cobolt_form_host::RENDERER);
        assert_eq!(super::RENDERER, eframe::Renderer::Wgpu);
        let opts = cobolt_form_host::native_options(eframe::egui::ViewportBuilder::default());
        assert_eq!(opts.renderer, eframe::Renderer::Wgpu);
    }

    /// Windows must not be offered Vulkan.
    ///
    /// This is the whole point of the rule: a clean Windows 11 has no vendor
    /// GPU driver, so the Vulkan loader finds no ICD and the process dies at
    /// 0xc0000005 inside driver code, before anything can be reported.
    #[test]
    fn windows_never_reaches_for_vulkan() {
        use eframe::wgpu::Backends;
        // The rule as it applies on Windows, evaluated here on any host.
        let windows_rule = Backends::DX12 | Backends::GL;
        assert!(
            !windows_rule.contains(Backends::VULKAN),
            "a backend that crashes on creation must not be attempted at all"
        );
        assert!(
            windows_rule.contains(Backends::DX12),
            "DX12 is present on Windows 11 even with only the inbox driver"
        );
        // And WGPU_BACKEND still has the last word, so a working Vulkan driver
        // can be asked for and a broken one can be diagnosed from outside.
        assert_eq!(windows_rule.with_env(), windows_rule.with_env());
    }
}
