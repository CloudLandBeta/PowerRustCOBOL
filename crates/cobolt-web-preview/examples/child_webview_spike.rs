// SPDX-License-Identifier: Apache-2.0
// Copyright (c) 2026 Emerson Lopes and PowerRustCOBOL contributors
//
// Licensed under the Apache License, Version 2.0.
// See the LICENSE file in the project root for full license information.

//! Spike A of spec 117 (task T1): can a system web view live inside an eframe
//! window, at a rectangle egui lays out, well enough for the Viewer's `Insight`
//! format on a desktop form?
//!
//! It opens an eframe window with a menu bar, a side panel and a central area,
//! puts a wry child web view on the central area, loads a page with a moving SVG
//! and a button that posts a message back, and measures by itself:
//!
//! - (a) whether an egui popup over the web view is hidden by it, and whether
//!   hiding the web view while the popup is open avoids that;
//! - (b) how many frames the page lags behind a change of the rectangle, when
//!   the side panel changes width and when the window changes size;
//! - (c) keyboard focus moving into the web view and back to egui;
//! - (d) placement with egui's zoom at 1× and 2×;
//! - (e) the time of a message from the page to Rust and back (median of 100).
//!
//! (a) and (d) end in a picture: when the environment variable `SPIKE_HOLD_DIR`
//! names a folder, the spike captures its window there as `<name>.png` (macOS
//! `screencapture`) and goes on. One result block is printed at the end, and the
//! window closes.
//!
//! ```text
//! cargo run -p cobolt-web-preview --example child_webview_spike
//! ```
//!
//! A spike: nothing in the product uses this file.

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
fn main() -> eframe::Result {
    spike::run()
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn main() {
    println!("child_webview_spike: this system has no web view");
}

#[cfg(any(target_os = "macos", target_os = "windows", target_os = "linux"))]
mod spike {
    use std::cell::OnceCell;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use eframe::egui;
    use wry::dpi::{LogicalPosition, LogicalSize};
    use wry::{Rect, WebView, WebViewBuilder};

    /// The page: a moving SVG, a button and a text field, and the small API the
    /// spike drives with `evaluate_script`.
    const PAGE: &str = r##"<!doctype html>
<html><head><meta charset="utf-8"><style>
html,body{margin:0;height:100%;background:#123;color:#eee;font:14px -apple-system,sans-serif;overflow:hidden}
#bar{position:absolute;left:0;top:0;right:0;padding:8px;background:#0a6;}
svg{position:absolute;left:0;top:40px;width:100%;height:calc(100% - 40px)}
</style></head><body>
<div id="bar"><button id="send">Send to Rust</button> <input id="field" value="type here"> <span id="last"></span></div>
<svg viewBox="0 0 400 200" preserveAspectRatio="none">
  <rect x="0" y="0" width="400" height="200" fill="none" stroke="#fd0" stroke-width="4"/>
  <circle r="18" cy="100" fill="#f50"><animate attributeName="cx" values="20;380;20" dur="2s" repeatCount="indefinite"/></circle>
</svg>
<script>
const post = m => window.ipc.postMessage(m);
addEventListener('resize', () => post('size:' + innerWidth + ',' + innerHeight));
addEventListener('focus', () => post('focus'));
addEventListener('blur', () => post('blur'));
document.getElementById('send').onclick = () => post('click');
window.reportSize = () => post('size:' + innerWidth + ',' + innerHeight);
window.reportFocus = () => post('hasfocus:' + document.hasFocus());
let waiting = null;
window.pong = () => { const r = waiting; waiting = null; if (r) r(); };
window.dpong = window.pong;
window.runPings = async (n, kind) => {
  const times = [];
  for (let i = 0; i < n; i++) {
    const t = performance.now();
    await new Promise(r => { waiting = r; post(kind + ':' + i); });
    times.push(performance.now() - t);
  }
  post('rt-' + kind + ':' + times.join(','));
};
post('ready');
</script></body></html>"##;

    /// Messages from the page, with the time they arrived.
    type Inbox = Arc<Mutex<Vec<(Instant, String)>>>;

    pub fn run() -> eframe::Result {
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("Spike A: a child web view in eframe")
                .with_inner_size([1100.0, 720.0])
                .with_position([60.0, 60.0])
                // On top, so macOS never occludes it: eframe draws no frames
                // for a covered window, and the script counts frames.
                .with_always_on_top(),
            ..Default::default()
        };
        eframe::run_native(
            "child_webview_spike",
            options,
            Box::new(|cc| Ok(Box::new(Spike::new(cc)))),
        )
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Step {
        WaitReady,
        PingFrame,
        PingDirect,
        Zoom(usize),
        SideResize(usize),
        WindowResize(usize),
        Focus(usize),
        Popup(usize),
        Done,
    }

    const SIDE_WIDTHS: [f32; 10] = [180.0, 260.0, 340.0, 220.0, 300.0, 200.0, 360.0, 240.0, 320.0, 280.0];
    const WINDOW_SIZES: [[f32; 2]; 6] =
        [[1000.0, 680.0], [1180.0, 760.0], [900.0, 620.0], [1100.0, 720.0], [960.0, 700.0], [1100.0, 720.0]];
    const ZOOMS: [f32; 2] = [1.0, 2.0];

    struct Spike {
        webview: Rc<OnceCell<WebView>>,
        inbox: Inbox,
        frame: u64,
        frame_times: Vec<f64>,
        last_frame_at: Option<Instant>,
        step: Step,
        step_frame: u64,
        side_w: f32,
        area: egui::Rect,
        bounds_set: Option<[f64; 4]>,
        /// Set when the rectangle changes, for (b).
        changed_at: Option<(u64, Instant)>,
        /// The page's last reported inner size.
        page_size: Option<(u32, u32)>,
        hold_dir: Option<PathBuf>,
        holding: Option<(String, Instant)>,
        show_popup: bool,
        // Results.
        rt_frame: Vec<f64>,
        rt_direct: Vec<f64>,
        zoom_rows: Vec<String>,
        side_lags: Vec<(u64, f64)>,
        window_lags: Vec<(u64, f64)>,
        focus_rows: Vec<String>,
        popup_rows: Vec<String>,
        clicks: u32,
        log: Vec<String>,
    }

    impl Spike {
        fn new(cc: &eframe::CreationContext<'_>) -> Self {
            let inbox: Inbox = Arc::default();
            let webview: Rc<OnceCell<WebView>> = Rc::default();

            let ctx = cc.egui_ctx.clone();
            let to_inbox = inbox.clone();
            let direct = webview.clone();
            let builder = WebViewBuilder::new()
                .with_html(PAGE)
                .with_bounds(Rect {
                    position: LogicalPosition::new(300.0, 60.0).into(),
                    size: LogicalSize::new(600.0, 400.0).into(),
                })
                .with_ipc_handler(move |request| {
                    let body = request.body().clone();
                    // The direct round trip answers here, in the web view's own
                    // callback, without waiting for egui's next frame.
                    if let Some(i) = body.strip_prefix("dping:") {
                        if let Some(wv) = direct.get() {
                            let _ = wv.evaluate_script(&format!("dpong({i})"));
                        }
                        return;
                    }
                    to_inbox.lock().unwrap().push((Instant::now(), body));
                    ctx.request_repaint();
                });
            let built = builder.build_as_child(cc).expect("the child web view is built");
            let _ = webview.set(built);

            Spike {
                webview,
                inbox,
                frame: 0,
                frame_times: Vec::new(),
                last_frame_at: None,
                step: Step::WaitReady,
                step_frame: 0,
                side_w: 220.0,
                area: egui::Rect::NOTHING,
                bounds_set: None,
                changed_at: None,
                page_size: None,
                hold_dir: std::env::var_os("SPIKE_HOLD_DIR").map(PathBuf::from),
                holding: None,
                show_popup: false,
                rt_frame: Vec::new(),
                rt_direct: Vec::new(),
                zoom_rows: Vec::new(),
                side_lags: Vec::new(),
                window_lags: Vec::new(),
                focus_rows: Vec::new(),
                popup_rows: Vec::new(),
                clicks: 0,
                log: Vec::new(),
            }
        }

        fn wv(&self) -> &WebView {
            self.webview.get().expect("built in new")
        }

        fn eval(&self, js: &str) {
            if let Err(e) = self.wv().evaluate_script(js) {
                eprintln!("evaluate_script failed: {e}");
            }
        }

        fn go(&mut self, step: Step) {
            eprintln!("frame {}: {step:?}", self.frame);
            self.step = step;
            // The script runs once a frame, after `place`; the next frame is the
            // step's first (age 0).
            self.step_frame = self.frame + 1;
        }

        fn age(&self) -> u64 {
            self.frame - self.step_frame
        }

        /// True once the picture called `name` is taken. With `SPIKE_HOLD_DIR`,
        /// the window is captured there as `<name>.png` with macOS's
        /// `screencapture`; elsewhere, or without it, the spike waits half a second.
        fn hold(&mut self, ctx: &egui::Context, name: &str) -> bool {
            match &self.holding {
                Some((held, since)) if held == name => {
                    if since.elapsed() < Duration::from_millis(500) {
                        return false;
                    }
                    if let Some(dir) = &self.hold_dir {
                        let z = ctx.zoom_factor();
                        if let Some(r) = ctx.input(|i| i.viewport().inner_rect) {
                            let region = format!(
                                "{:.0},{:.0},{:.0},{:.0}",
                                r.min.x * z,
                                r.min.y * z,
                                r.width() * z,
                                r.height() * z
                            );
                            let out = dir.join(format!("{name}.png"));
                            let status = std::process::Command::new("screencapture")
                                .args(["-x", "-R", &region])
                                .arg(&out)
                                .status();
                            println!("PICTURE {name}: {} ({status:?})", out.display());
                        }
                    }
                    self.holding = None;
                    true
                }
                _ => {
                    println!("HOLD {name}");
                    self.holding = Some((name.to_string(), Instant::now()));
                    false
                }
            }
        }

        /// Places the web view on the egui rectangle, in the window's logical
        /// points (egui points times the zoom factor).
        fn place(&mut self, ctx: &egui::Context, rect: egui::Rect) {
            let z = f64::from(ctx.zoom_factor());
            let b = [
                f64::from(rect.min.x) * z,
                f64::from(rect.min.y) * z,
                f64::from(rect.width()) * z,
                f64::from(rect.height()) * z,
            ];
            if self.bounds_set != Some(b) {
                let r = Rect {
                    position: LogicalPosition::new(b[0], b[1]).into(),
                    size: LogicalSize::new(b[2], b[3]).into(),
                };
                if let Err(e) = self.wv().set_bounds(r) {
                    eprintln!("set_bounds failed: {e}");
                }
                if self.bounds_set.is_some() {
                    self.changed_at = Some((self.frame, Instant::now()));
                }
                self.bounds_set = Some(b);
            }
        }

        fn expected_size(&self) -> (u32, u32) {
            let b = self.bounds_set.unwrap_or_default();
            (b[2].round() as u32, b[3].round() as u32)
        }

        fn read_inbox(&mut self) -> Vec<(Instant, String)> {
            std::mem::take(&mut *self.inbox.lock().unwrap())
        }

        fn script(&mut self, ctx: &egui::Context, msgs: &[(Instant, String)]) {
            let size_now = msgs.iter().rev().find_map(|(at, m)| {
                let s = m.strip_prefix("size:")?;
                let (w, h) = s.split_once(',')?;
                Some((*at, (w.parse::<u32>().ok()?, h.parse::<u32>().ok()?)))
            });
            if let Some((_, s)) = size_now {
                self.page_size = Some(s);
            }
            let has = |m: &str| msgs.iter().any(|(_, x)| x == m);

            match self.step {
                Step::WaitReady => {
                    if has("ready") {
                        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                        self.eval("runPings(100, 'ping')");
                        self.go(Step::PingFrame);
                    }
                }
                Step::PingFrame | Step::PingDirect => {
                    let (prefix, kind) = if self.step == Step::PingFrame {
                        ("rt-ping:", "ping")
                    } else {
                        ("rt-dping:", "dping")
                    };
                    for (_, m) in msgs {
                        if m.strip_prefix("ping:").is_some() {
                            // Answered in this egui frame, as a COBOL event would be.
                            self.eval("pong()");
                        }
                        if let Some(list) = m.strip_prefix(prefix) {
                            let times: Vec<f64> = list.split(',').filter_map(|t| t.parse().ok()).collect();
                            if kind == "ping" {
                                self.rt_frame = times;
                                self.eval("runPings(100, 'dping')");
                                self.go(Step::PingDirect);
                            } else {
                                self.rt_direct = times;
                                self.go(Step::Zoom(0));
                            }
                            return;
                        }
                    }
                    if self.age() > 3000 {
                        self.log.push(format!("{kind}: no answer after 3000 frames"));
                        self.go(Step::Zoom(0));
                    }
                }
                Step::Zoom(i) => {
                    if self.age() == 0 {
                        ctx.set_zoom_factor(ZOOMS[i]);
                        self.page_size = None;
                    }
                    if self.age() == 10 {
                        self.eval("reportSize()");
                    }
                    if self.age() > 10 && self.page_size.is_some() {
                        let name = format!("zoom-{}x", ZOOMS[i]);
                        if !self.hold(ctx, &name) {
                            return;
                        }
                        let b = self.bounds_set.unwrap_or_default();
                        let read = self.wv().bounds().ok().map(|r| {
                            let scale = f64::from(ctx.input(|i| i.viewport().native_pixels_per_point).unwrap_or(1.0));
                            let p = r.position.to_logical::<f64>(scale);
                            let s = r.size.to_logical::<f64>(scale);
                            [p.x, p.y, s.width, s.height]
                        });
                        let (ew, eh) = self.expected_size();
                        let page = self.page_size.unwrap_or_default();
                        let read_ok = read.is_some_and(|r| r.iter().zip(b).all(|(a, e)| (a - e).abs() < 1.0));
                        let page_ok = page.0.abs_diff(ew) <= 1 && page.1.abs_diff(eh) <= 1;
                        self.zoom_rows.push(format!(
                            "zoom {}x: asked {:.0},{:.0} {:.0}x{:.0}; native frame reads {}; page {}x{} {}",
                            ZOOMS[i],
                            b[0],
                            b[1],
                            b[2],
                            b[3],
                            match read {
                                Some(r) => format!("{:.0},{:.0} {:.0}x{:.0} {}", r[0], r[1], r[2], r[3], if read_ok { "(same)" } else { "(DIFFERENT)" }),
                                None => "nothing".into(),
                            },
                            page.0,
                            page.1,
                            if page_ok { "(same)" } else { "(DIFFERENT)" },
                        ));
                        if i + 1 < ZOOMS.len() {
                            self.go(Step::Zoom(i + 1));
                        } else {
                            ctx.set_zoom_factor(1.0);
                            self.go(Step::SideResize(0));
                        }
                    }
                }
                Step::SideResize(i) => {
                    if self.age() == 0 {
                        self.side_w = SIDE_WIDTHS[i];
                        self.changed_at = None;
                        return;
                    }
                    if self.lag_step(Some(i), true) {
                        if i + 1 < SIDE_WIDTHS.len() {
                            self.go(Step::SideResize(i + 1));
                        } else {
                            self.go(Step::WindowResize(0));
                        }
                    }
                }
                Step::WindowResize(i) => {
                    if self.age() == 0 {
                        self.changed_at = None;
                        ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(WINDOW_SIZES[i].into()));
                        return;
                    }
                    if self.lag_step(Some(i), false) {
                        if i + 1 < WINDOW_SIZES.len() {
                            self.go(Step::WindowResize(i + 1));
                        } else {
                            self.go(Step::Focus(0));
                        }
                    }
                }
                Step::Focus(k) => self.focus_step(ctx, k, msgs),
                Step::Popup(k) => {
                    match k {
                        0 => {
                            self.show_popup = true;
                            if self.age() > 5 && self.hold(ctx, "popup-over-webview") {
                                self.go(Step::Popup(1));
                            }
                        }
                        1 => {
                            if self.age() == 0 {
                                let r = self.wv().set_visible(false);
                                self.popup_rows.push(format!("set_visible(false) -> {r:?}"));
                            }
                            if self.age() > 5 && self.hold(ctx, "popup-webview-hidden") {
                                self.show_popup = false;
                                let _ = self.wv().set_visible(true);
                                self.popup_rows.push(
                                    "see the two pictures: popup-over-webview and popup-webview-hidden".into(),
                                );
                                self.go(Step::Done);
                            }
                        }
                        _ => unreachable!(),
                    }
                }
                Step::Done => {
                    if self.age() == 30 {
                        self.print();
                        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                }
            }
        }

        /// One step of (b): returns true when the page reported the new size.
        fn lag_step(&mut self, _i: Option<usize>, side: bool) -> bool {
            let Some((f1, t1)) = self.changed_at else {
                if self.age() > 120 {
                    self.log.push(format!("{}: the rectangle did not change", if side { "side" } else { "window" }));
                    return true;
                }
                return false;
            };
            let (ew, eh) = self.expected_size();
            if self.page_size.is_some_and(|(w, h)| w.abs_diff(ew) <= 1 && h.abs_diff(eh) <= 1) {
                let row = (self.frame - f1, t1.elapsed().as_secs_f64() * 1000.0);
                if side { self.side_lags.push(row) } else { self.window_lags.push(row) }
                return true;
            }
            if self.frame - f1 > 120 {
                self.log.push(format!("{}: the page never reported {ew}x{eh}", if side { "side" } else { "window" }));
                return true;
            }
            false
        }

        fn focus_step(&mut self, ctx: &egui::Context, k: usize, msgs: &[(Instant, String)]) {
            let egui_focused = ctx.input(|i| i.focused);
            let got = |m: &str| msgs.iter().any(|(_, x)| x == m);
            let has_focus = msgs.iter().find_map(|(_, x)| x.strip_prefix("hasfocus:").map(|v| v == "true"));
            let timeout = self.age() > 90;
            match k {
                0 => {
                    if self.age() == 0 {
                        let r = self.wv().focus();
                        self.focus_rows.push(format!("focus() -> {r:?}"));
                        self.eval("document.getElementById('field').focus()");
                    }
                    if got("focus") || timeout {
                        self.focus_rows.push(format!(
                            "page 'focus' event: {} (after {} frames); egui window focused: {egui_focused}",
                            if timeout { "NOT SEEN" } else { "seen" },
                            self.age()
                        ));
                        self.go(Step::Focus(1));
                    }
                }
                1 => {
                    if self.age() == 0 {
                        self.eval("reportFocus()");
                    }
                    if let Some(v) = has_focus {
                        self.focus_rows.push(format!("after focus(): document.hasFocus() = {v}"));
                        self.go(Step::Focus(2));
                    } else if timeout {
                        self.focus_rows.push("after focus(): hasFocus not reported".into());
                        self.go(Step::Focus(2));
                    }
                }
                2 => {
                    if self.age() == 0 {
                        let r = self.wv().focus_parent();
                        self.focus_rows.push(format!("focus_parent() -> {r:?}"));
                    }
                    if got("blur") || timeout {
                        self.focus_rows.push(format!(
                            "page 'blur' event: {} (after {} frames); egui window focused: {egui_focused}",
                            if timeout { "NOT SEEN" } else { "seen" },
                            self.age()
                        ));
                        self.go(Step::Focus(3));
                    }
                }
                3 => {
                    if self.age() == 0 {
                        self.eval("reportFocus()");
                    }
                    if let Some(v) = has_focus {
                        self.focus_rows.push(format!("after focus_parent(): document.hasFocus() = {v}"));
                        self.go(Step::Popup(0));
                    } else if timeout {
                        self.focus_rows.push("after focus_parent(): hasFocus not reported".into());
                        self.go(Step::Popup(0));
                    }
                }
                _ => unreachable!(),
            }
        }

        fn print(&self) {
            let stats = |v: &[f64]| -> String {
                if v.is_empty() {
                    return "no samples".into();
                }
                let mut s = v.to_vec();
                s.sort_by(f64::total_cmp);
                let q = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
                format!("n={} median={:.2} ms p95={:.2} ms max={:.2} ms", s.len(), q(0.5), q(0.95), q(1.0))
            };
            let lags = |v: &[(u64, f64)]| -> String {
                if v.is_empty() {
                    return "no samples".into();
                }
                let mut f: Vec<u64> = v.iter().map(|r| r.0).collect();
                f.sort_unstable();
                let ms: Vec<f64> = v.iter().map(|r| r.1).collect();
                format!("frames {:?} (median {}, max {}); {}", f, f[f.len() / 2], f[f.len() - 1], stats(&ms))
            };
            let frame_ms = stats(&self.frame_times);

            println!();
            println!("=== Spike A result: a wry child web view in an eframe window ===");
            println!("system: {} {}", std::env::consts::OS, std::env::consts::ARCH);
            println!("egui frame period: {frame_ms}");
            println!("(a) popup over the web view: {}", self.popup_rows.join("; "));
            println!("(b) page catches up with the rectangle (frames counted from the frame that moved it):");
            println!("    side panel width: {}", lags(&self.side_lags));
            println!("    window size:      {}", lags(&self.window_lags));
            println!("    the native frame itself is set synchronously, in the same egui frame");
            println!("(c) keyboard focus:");
            for r in &self.focus_rows {
                println!("    {r}");
            }
            println!("(d) placement:");
            for r in &self.zoom_rows {
                println!("    {r}");
            }
            println!("(e) page -> Rust -> page round trip:");
            println!("    answered in the next egui frame:      {}", stats(&self.rt_frame));
            println!("    answered in the web view's callback:  {}", stats(&self.rt_direct));
            println!("button clicks received: {}", self.clicks);
            for l in &self.log {
                println!("note: {l}");
            }
            println!("Windows and Linux: not verified");
            println!("=== end ===");
        }
    }

    impl eframe::App for Spike {
        fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
            let ctx = ui.ctx().clone();
            self.frame += 1;
            let now = Instant::now();
            if let Some(prev) = self.last_frame_at.replace(now) {
                if self.frame > 5 {
                    self.frame_times.push((now - prev).as_secs_f64() * 1000.0);
                }
            }

            egui::Panel::top("menu").show(ui, |ui| {
                egui::MenuBar::new().ui(ui, |ui| {
                    ui.menu_button("File", |ui| {
                        let _ = ui.button("Open…");
                        let _ = ui.button("Save");
                        let _ = ui.button("Quit");
                    });
                    ui.label(format!("step: {:?}   frame: {}", self.step, self.frame));
                });
            });
            egui::Panel::left("side").exact_size(self.side_w).show(ui, |ui| {
                ui.heading("Side panel");
                ui.label(format!("width {:.0}", self.side_w));
                ui.label(format!("zoom {:.1}", ctx.zoom_factor()));
            });
            egui::CentralPanel::default().show(ui, |ui| {
                let rect = ui.available_rect_before_wrap().shrink(8.0);
                // A red frame 2 points outside the rectangle: in a picture, the
                // web view must fill it with no gap and no overlap.
                ui.painter().rect_stroke(
                    rect.expand(2.0),
                    0.0,
                    egui::Stroke::new(2.0, egui::Color32::RED),
                    egui::StrokeKind::Outside,
                );
                self.area = rect;
            });
            let area = self.area;
            self.place(&ctx, area);

            if self.show_popup {
                egui::Area::new(egui::Id::new("fake-popup"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(area.min + egui::vec2(40.0, 40.0))
                    .show(&ctx, |ui| {
                        egui::Frame::popup(ui.style()).fill(egui::Color32::from_rgb(255, 0, 255)).show(ui, |ui| {
                            ui.set_min_size(egui::vec2(260.0, 140.0));
                            ui.colored_label(egui::Color32::BLACK, "An egui popup over the web view");
                        });
                    });
            }

            let msgs = self.read_inbox();
            self.clicks += msgs.iter().filter(|(_, m)| m == "click").count() as u32;
            self.script(&ctx, &msgs);
            ctx.request_repaint();
        }
    }
}
