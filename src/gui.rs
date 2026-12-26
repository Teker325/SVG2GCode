//! Нативный графический интерфейс SVG2GCode на базе `eframe` / `egui`.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui::{
    self, Align, Color32, CornerRadius, CursorIcon, FontData, FontDefinitions, FontFamily,
    FontId, Frame, Key, Layout, Margin, Pos2, Rect, RichText, ScrollArea, Sense, Stroke, Vec2,
};

use crate::core::{self, Config, Engine, Plan, PlotError};
use crate::i18n;
use crate::updater::{self, UpdateInfo};
use crate::VERSION;

const BG: Color32 = Color32::from_rgb(0xee, 0xf2, 0xf7);
const CARD: Color32 = Color32::from_rgb(0xff, 0xff, 0xff);
const BORDER: Color32 = Color32::from_rgb(0xd7, 0xdf, 0xeb);
const HEADER_BG: Color32 = Color32::from_rgb(0x0f, 0x17, 0x2a);
const TEXT_COL: Color32 = Color32::from_rgb(0x0f, 0x17, 0x2a);
const MUTED: Color32 = Color32::from_rgb(0x64, 0x74, 0x8b);
const ACCENT: Color32 = Color32::from_rgb(0x25, 0x63, 0xeb);
const ERROR_COL: Color32 = Color32::from_rgb(0xb9, 0x1c, 0x1c);
const OK_COL: Color32 = Color32::from_rgb(0x15, 0x80, 0x3d);
const WARN_COL: Color32 = Color32::from_rgb(0xb4, 0x53, 0x09);
const CANVAS_BG: Color32 = Color32::from_rgb(0xe2, 0xe8, 0xf0);
const PAPER_SHADOW: Color32 = Color32::from_rgb(0xcb, 0xd5, 0xe1);
const PAPER_BORDER: Color32 = Color32::from_rgb(0xbe, 0xc8, 0xd4);

const PAGE_PRESETS: &[(&str, Option<(f64, f64)>)] = &[
    ("preset_plotter", Some((203.0, 282.0))),
    ("preset_a4p", Some((210.0, 297.0))),
    ("preset_a4l", Some((297.0, 210.0))),
    ("preset_custom", None),
];

const SIZE_MODES: &[(&str, &str)] = &[
    ("size_long", "long"),
    ("size_height", "height"),
    ("size_width", "width"),
];

const FILL_MODES: &[(&str, &str)] = &[
    ("fill_none", "none"),
    ("fill_hatch", "hatch"),
    ("fill_cross", "cross"),
    ("fill_concentric", "concentric"),
];

enum WorkerMsg {
    Computed {
        rev: u64,
        result: Result<Plan, String>,
    },
    Update(UpdateInfo),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum StatusKind {
    Normal,
    Busy,
    Ok,
    Error,
}

fn load_first_font(candidates: &[&str]) -> Option<Vec<u8>> {
    for p in candidates {
        if let Ok(bytes) = std::fs::read(p) {
            return Some(bytes);
        }
    }
    None
}

fn configure_fonts(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();

    #[cfg(target_os = "windows")]
    let ui_candidates: &[&str] = &[
        r"C:\Windows\Fonts\segoeui.ttf",
        r"C:\Windows\Fonts\arial.ttf",
        r"C:\Windows\Fonts\tahoma.ttf",
    ];
    #[cfg(not(target_os = "windows"))]
    let ui_candidates: &[&str] = &[
        "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
        "/usr/share/fonts/truetype/ubuntu/Ubuntu-R.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/TTF/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];

    if let Some(bytes) = load_first_font(ui_candidates) {
        fonts
            .font_data
            .insert("sys_ui".to_owned(), Arc::new(FontData::from_owned(bytes)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sys_ui".to_owned());
    }

    #[cfg(target_os = "windows")]
    if let Some(sym_bytes) = load_first_font(&[r"C:\Windows\Fonts\seguisym.ttf"]) {
        fonts.font_data.insert(
            "sys_sym".to_owned(),
            Arc::new(FontData::from_owned(sym_bytes)),
        );
        let fam = fonts.families.entry(FontFamily::Proportional).or_default();
        let pos = fam.len().min(1);
        fam.insert(pos, "sys_sym".to_owned());
    }

    ctx.set_fonts(fonts);
}

fn configure_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();
    let mut vis = egui::Visuals::light();
    vis.panel_fill = BG;
    vis.window_fill = CARD;
    vis.extreme_bg_color = Color32::WHITE;
    vis.faint_bg_color = Color32::from_rgb(0xf8, 0xfa, 0xfc);
    vis.override_text_color = Some(TEXT_COL);
    vis.selection.bg_fill = ACCENT;
    vis.selection.stroke = Stroke::new(1.0_f32, Color32::WHITE);
    vis.widgets.noninteractive.bg_fill = CARD;
    vis.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    vis.widgets.inactive.bg_fill = Color32::from_rgb(0xf1, 0xf5, 0xf9);
    vis.widgets.inactive.weak_bg_fill = Color32::from_rgb(0xe2, 0xe8, 0xf0);
    vis.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, Color32::from_rgb(0xcb, 0xd5, 0xe1));
    vis.widgets.hovered.bg_fill = Color32::from_rgb(0xe2, 0xe8, 0xf0);
    vis.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, ACCENT);
    vis.widgets.active.bg_fill = Color32::from_rgb(0xcb, 0xd5, 0xe1);
    style.visuals = vis;
    style.spacing.item_spacing = Vec2::new(6.0, 6.0);
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    ctx.set_style(style);
}

fn decode_embedded_icon() -> Option<egui::IconData> {
    let png_bytes = include_bytes!("../assets/app.png");
    let mut decoder = png::Decoder::new(&png_bytes[..]);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let bytes = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => bytes.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in bytes.chunks_exact(3) {
                out.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for px in bytes.chunks_exact(2) {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in bytes {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Some(egui::IconData {
        rgba,
        width: info.width,
        height: info.height,
    })
}

fn open_url_in_browser(url: &str) {
    if !url.starts_with("https://github.com/") {
        return;
    }
    #[cfg(target_os = "windows")]
    {
        let _ = std::process::Command::new("rundll32.exe")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = std::process::Command::new("xdg-open").arg(url).spawn();
    }
}

pub struct Svg2GcodeApp {
    lang: &'static str,
    svg_path: Option<PathBuf>,

    // Значения полей ввода
    mode: String,
    fill_mode: String,
    fill_step_s: String,
    fill_angle_s: String,
    fill_inset_s: String,
    size_s: String,
    size_mode: String,
    rotation_deg: i32,
    preset_key: &'static str,
    page_w_s: String,
    page_h_s: String,
    y_flip: bool,
    also_both_y: bool,
    feed_xy_s: String,
    feed_z_s: String,
    pen_down_s: String,
    pen_up_s: String,
    return_home: bool,
    eps_s: String,
    min_len_s: String,
    raster_s: String,

    // Фоновый движок и ревизии
    engine: Arc<Mutex<Engine>>,
    tx: Sender<WorkerMsg>,
    rx: Receiver<WorkerMsg>,
    desired_rev: u64,
    worker_running: bool,
    pending_recompute_at: Option<Instant>,
    force_reload: bool,

    // Результат и предпросмотр
    plan: Option<Plan>,
    last_error: String,
    status_key: &'static str,
    status_saved_files: String,
    status_kind: StatusKind,
    preview_zoom: f64,
    preview_pan: [f64; 2],

    // Незаметная плашка обновления в строке состояния
    update_info: Option<UpdateInfo>,
    update_dismissed: bool,
}

impl Svg2GcodeApp {
    pub fn new(
        cc: &eframe::CreationContext<'_>,
        initial_file: Option<String>,
        initial_cfg: Option<Config>,
        initial_y_flip: Option<bool>,
        initial_also_yflip: Option<bool>,
        initial_lang: Option<String>,
    ) -> Self {
        configure_fonts(&cc.egui_ctx);
        configure_theme(&cc.egui_ctx);

        let lang = i18n::load_lang(initial_lang.as_deref());
        let cfg = initial_cfg.unwrap_or_default();
        let (tx, rx) = mpsc::channel();

        // Фоновая проверка обновлений на GitHub
        {
            let tx_upd = tx.clone();
            let ctx_upd = cc.egui_ctx.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(900));
                let info = updater::check_for_update(VERSION, 4.0);
                if info.update_available {
                    let _ = tx_upd.send(WorkerMsg::Update(info));
                    ctx_upd.request_repaint();
                }
            });
        }

        let mut preset_key = "preset_custom";
        for &(k, dims) in PAGE_PRESETS {
            if let Some((pw, ph)) = dims {
                if (pw - cfg.page_w).abs() < 1e-6 && (ph - cfg.page_h).abs() < 1e-6 {
                    preset_key = k;
                    break;
                }
            }
        }

        let mut app = Self {
            lang,
            svg_path: None,
            mode: cfg.mode.clone(),
            fill_mode: cfg.fill_mode.clone(),
            fill_step_s: core::fmt_num_clean(cfg.fill_step_mm),
            fill_angle_s: core::fmt_num_clean(cfg.fill_angle),
            fill_inset_s: core::fmt_num_clean(cfg.fill_inset_mm),
            size_s: core::fmt_num_clean(cfg.size_mm),
            size_mode: cfg.size_mode.clone(),
            rotation_deg: cfg.rotation.rem_euclid(360),
            preset_key,
            page_w_s: core::fmt_num_clean(cfg.page_w),
            page_h_s: core::fmt_num_clean(cfg.page_h),
            y_flip: initial_y_flip.unwrap_or(false),
            also_both_y: initial_also_yflip.unwrap_or(true),
            feed_xy_s: core::fmt_num_clean(cfg.feed_xy),
            feed_z_s: core::fmt_num_clean(cfg.feed_z),
            pen_down_s: core::fmt_num_clean(cfg.pen_down),
            pen_up_s: core::fmt_num_clean(cfg.pen_up),
            return_home: cfg.return_home,
            eps_s: format!("{:.2}", cfg.eps_mm),
            min_len_s: core::fmt_num_clean(cfg.min_len_mm),
            raster_s: cfg.raster_px.to_string(),
            engine: Arc::new(Mutex::new(Engine::new())),
            tx,
            rx,
            desired_rev: 0,
            worker_running: false,
            pending_recompute_at: None,
            force_reload: false,
            plan: None,
            last_error: String::new(),
            status_key: "status_idle",
            status_saved_files: String::new(),
            status_kind: StatusKind::Normal,
            preview_zoom: 1.0,
            preview_pan: [0.0, 0.0],
            update_info: None,
            update_dismissed: false,
        };

        if let Some(f) = initial_file {
            let p = PathBuf::from(&f);
            if p.is_file() {
                app.open_path(p, &cc.egui_ctx);
            } else {
                app.last_error = i18n::tr_fmt(lang, "msg_not_found", &[("path", &f)]);
                app.status_key = "";
                app.status_kind = StatusKind::Error;
            }
        }
        app
    }

    fn t(&self, key: &str) -> &'static str {
        i18n::tr_raw(self.lang, key)
    }

    fn tf(&self, key: &str, args: &[(&str, &str)]) -> String {
        i18n::tr_fmt(self.lang, key, args)
    }

    fn set_language(&mut self, lang: &'static str, ctx: &egui::Context) {
        if self.lang == lang {
            return;
        }
        self.lang = lang;
        i18n::save_lang(lang);
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(
            self.tf("win_title", &[("version", VERSION)]),
        ));
    }

    fn mark_changed(&mut self, immediate: bool) {
        self.desired_rev += 1;
        if self.svg_path.is_none() {
            return;
        }
        let delay = if immediate {
            Duration::ZERO
        } else {
            Duration::from_millis(260)
        };
        self.pending_recompute_at = Some(Instant::now() + delay);
    }

    fn collect_cfg(&self) -> Result<Config, PlotError> {
        let parse_num = |raw: &str, field_key: &str| -> Result<f64, PlotError> {
            let clean = raw.trim().replace(',', ".");
            clean.parse::<f64>().map_err(|_| {
                PlotError(self.tf("err_field_num", &[("name", self.t(field_key))]))
            })
        };
        let raster_clean = self.raster_s.trim().replace(',', ".");
        let raster_f = raster_clean
            .parse::<f64>()
            .map_err(|_| PlotError(self.t("err_raster").to_string()))?;
        if !raster_f.is_finite() || raster_f < 1.0 {
            return Err(PlotError(self.t("err_raster").to_string()));
        }

        let cfg = Config {
            mode: self.mode.clone(),
            size_mm: parse_num(&self.size_s, "field_size")?,
            size_mode: self.size_mode.clone(),
            rotation: self.rotation_deg,
            page_w: parse_num(&self.page_w_s, "field_page_w")?,
            page_h: parse_num(&self.page_h_s, "field_page_h")?,
            eps_mm: parse_num(&self.eps_s, "field_eps")?,
            min_len_mm: parse_num(&self.min_len_s, "field_min_len")?,
            raster_px: raster_f.round() as usize,
            feed_xy: parse_num(&self.feed_xy_s, "field_feed_xy")?,
            feed_z: parse_num(&self.feed_z_s, "field_feed_z")?,
            pen_down: parse_num(&self.pen_down_s, "field_pen_down")?,
            pen_up: parse_num(&self.pen_up_s, "field_pen_up")?,
            return_home: self.return_home,
            fill_mode: self.fill_mode.clone(),
            fill_step_mm: parse_num(&self.fill_step_s, "field_fill_step")?,
            fill_angle: parse_num(&self.fill_angle_s, "field_fill_angle")?,
            fill_inset_mm: parse_num(&self.fill_inset_s, "field_fill_inset")?,
        };
        cfg.validate()?;
        Ok(cfg)
    }

    fn maybe_spawn_worker(&mut self, ctx: &egui::Context) {
        if self.worker_running {
            return;
        }
        let Some(when) = self.pending_recompute_at else {
            return;
        };
        let now = Instant::now();
        if now < when {
            ctx.request_repaint_after(when - now);
            return;
        }
        self.pending_recompute_at = None;

        let Some(path) = self.svg_path.clone() else {
            return;
        };
        let cfg = match self.collect_cfg() {
            Ok(c) => c,
            Err(err) => {
                self.plan = None;
                self.last_error = err.0;
                self.status_key = "";
                self.status_kind = StatusKind::Error;
                return;
            }
        };

        let rev = self.desired_rev;
        let force = self.force_reload;
        self.force_reload = false;
        self.worker_running = true;
        self.last_error.clear();
        self.status_key = "status_busy";
        self.status_kind = StatusKind::Busy;

        let eng = Arc::clone(&self.engine);
        let tx = self.tx.clone();
        let ctx_clone = ctx.clone();
        thread::spawn(move || {
            let result = {
                let mut guard = eng.lock().unwrap();
                guard
                    .open(&path, force)
                    .and_then(|()| guard.compute(&cfg))
                    .map_err(|e| e.0)
            };
            let _ = tx.send(WorkerMsg::Computed { rev, result });
            ctx_clone.request_repaint();
        });
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                WorkerMsg::Update(info) => {
                    self.update_info = Some(info);
                }
                WorkerMsg::Computed { rev, result } => {
                    self.worker_running = false;
                    if rev == self.desired_rev {
                        match result {
                            Ok(mut plan) => {
                                plan.cfg.return_home = self.return_home;
                                self.plan = Some(plan);
                                self.last_error.clear();
                                self.status_key = "status_ready";
                                self.status_kind = StatusKind::Ok;
                            }
                            Err(err) => {
                                self.plan = None;
                                self.last_error = err;
                                self.status_key = "";
                                self.status_kind = StatusKind::Error;
                            }
                        }
                    } else if self.pending_recompute_at.is_none() {
                        // Во время работы воркера пользователь ещё менял поля — запускаем свежий расчёт
                        self.pending_recompute_at = Some(Instant::now());
                    }
                }
            }
        }
        self.maybe_spawn_worker(ctx);
    }

    fn open_dialog(&mut self, ctx: &egui::Context) {
        let mut dlg = rfd::FileDialog::new()
            .set_title(self.t("dlg_open_title"))
            .add_filter(self.t("dlg_svg_files"), &["svg", "svgz"])
            .add_filter(self.t("dlg_all_files"), &["*"]);
        if let Some(ref cur) = self.svg_path {
            if let Some(dir) = cur.parent() {
                dlg = dlg.set_directory(dir);
            }
        }
        if let Some(picked) = dlg.pick_file() {
            self.open_path(picked, ctx);
        }
    }

    fn open_path(&mut self, path: PathBuf, ctx: &egui::Context) {
        if !path.is_file() {
            let msg = self.tf("msg_not_found", &[("path", &path.display().to_string())]);
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(self.t("msg_err_title"))
                .set_description(&msg)
                .show();
            return;
        }
        self.svg_path = Some(path);
        self.force_reload = true;
        self.plan = None;
        self.last_error.clear();
        self.preview_zoom = 1.0;
        self.preview_pan = [0.0, 0.0];
        self.mark_changed(true);
        self.maybe_spawn_worker(ctx);
    }

    fn save_dialog(&mut self) {
        let Some(ref mut plan) = self.plan else {
            return;
        };
        plan.cfg.return_home = self.return_home;
        let plan_snapshot = plan.clone();

        let stem = self
            .svg_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        let mut dlg = rfd::FileDialog::new()
            .set_title(self.t("dlg_save_title"))
            .set_file_name(format!("{stem}_gcode.gcode"))
            .add_filter(self.t("dlg_gcode_files"), &["gcode", "nc", "ngc"])
            .add_filter(self.t("dlg_all_files"), &["*"]);
        if let Some(dir) = self.svg_path.as_ref().and_then(|p| p.parent()) {
            dlg = dlg.set_directory(dir);
        }

        let Some(mut target) = dlg.save_file() else {
            return;
        };
        if target.extension().is_none() {
            target.set_extension("gcode");
        }

        let write_one = |out_p: &Path, yflip: bool| -> Result<(), String> {
            let text = plan_snapshot.gcode(yflip);
            let probs = core::check_gcode(&text, &plan_snapshot.cfg);
            if !probs.is_empty() {
                return Err(i18n::tr_fmt(
                    self.lang,
                    "err_gcode_check",
                    &[("probs", &probs.join("; "))],
                ));
            }
            std::fs::write(out_p, text.as_bytes()).map_err(|e| e.to_string())
        };

        let mut written: Vec<PathBuf> = Vec::new();
        if let Err(err) = write_one(&target, self.y_flip) {
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(self.t("msg_save_err_title"))
                .set_description(&err)
                .show();
            return;
        }
        written.push(target.clone());

        if self.also_both_y {
            let alt_flip = !self.y_flip;
            let suffix = if alt_flip { "_yflip" } else { "_ytop" };
            let parent = target.parent().unwrap_or_else(|| Path::new(""));
            let fstem = target
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("output");
            let ext = target
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("gcode");
            let alt_path = parent.join(format!("{fstem}{suffix}.{ext}"));
            if let Err(err) = write_one(&alt_path, alt_flip) {
                let _ = rfd::MessageDialog::new()
                    .set_level(rfd::MessageLevel::Error)
                    .set_title(self.t("msg_save_err_title"))
                    .set_description(&err)
                    .show();
                return;
            }
            written.push(alt_path);
        }

        let short_names: Vec<String> = written
            .iter()
            .filter_map(|p| p.file_name().and_then(|s| s.to_str()).map(String::from))
            .collect();
        self.status_saved_files = short_names.join(", ");
        self.status_key = "status_saved";
        self.status_kind = StatusKind::Ok;

        let full_list: Vec<String> = written.iter().map(|p| p.display().to_string()).collect();
        let st = &plan_snapshot.stats;
        let body = self.tf(
            "msg_saved_body",
            &[
                ("files", &full_list.join("\n")),
                ("w", &format!("{:.1}", st.width_mm)),
                ("h", &format!("{:.1}", st.height_mm)),
                ("strokes", &st.strokes.to_string()),
                ("ink", &format!("{:.2}", st.ink_mm / 1000.0)),
                ("fxy", &core::fmt_num_clean(plan_snapshot.cfg.feed_xy)),
                ("fz", &core::fmt_num_clean(plan_snapshot.cfg.feed_z)),
                ("z_dn", &core::fmt_num_clean(plan_snapshot.cfg.pen_down)),
                ("z_up", &core::fmt_num_clean(plan_snapshot.cfg.pen_up)),
            ],
        );
        let _ = rfd::MessageDialog::new()
            .set_level(rfd::MessageLevel::Info)
            .set_title(self.t("msg_saved_title"))
            .set_description(&body)
            .show();
    }

    fn clamp_pan(&mut self) {
        let Some(ref plan) = self.plan else {
            self.preview_pan = [0.0, 0.0];
            return;
        };
        let half_w = plan.cfg.page_w / 2.0 + 20.0;
        let half_h = plan.cfg.page_h / 2.0 + 20.0;
        self.preview_pan[0] = self.preview_pan[0].clamp(-half_w, half_w);
        self.preview_pan[1] = self.preview_pan[1].clamp(-half_h, half_h);
    }

    fn zoom_by(&mut self, factor: f64, anchor_offset_px: Option<Vec2>, base_ds: f64) {
        if self.plan.is_none() {
            return;
        }
        let old_zoom = self.preview_zoom;
        let new_zoom = (old_zoom * factor).clamp(0.5, 20.0);
        if (new_zoom - old_zoom).abs() < 1e-6 {
            return;
        }
        if let Some(off) = anchor_offset_px {
            if base_ds > 0.0 {
                let old_ds = base_ds * old_zoom;
                let new_ds = base_ds * new_zoom;
                self.preview_pan[0] += (off.x as f64) * (1.0 / old_ds - 1.0 / new_ds);
                self.preview_pan[1] += (off.y as f64) * (1.0 / old_ds - 1.0 / new_ds);
            }
        }
        self.preview_zoom = new_zoom;
        self.clamp_pan();
    }

    fn reset_zoom(&mut self) {
        self.preview_zoom = 1.0;
        self.preview_pan = [0.0, 0.0];
    }

    fn save_hint_text(&self) -> String {
        let z_up = if self.pen_up_s.trim().is_empty() {
            "?"
        } else {
            self.pen_up_s.trim()
        };
        let z_dn = if self.pen_down_s.trim().is_empty() {
            "?"
        } else {
            self.pen_down_s.trim()
        };
        let fxy = if self.feed_xy_s.trim().is_empty() {
            "?"
        } else {
            self.feed_xy_s.trim()
        };
        let fz = if self.feed_z_s.trim().is_empty() {
            "?"
        } else {
            self.feed_z_s.trim()
        };
        let mut axis = self
            .t(if self.y_flip { "axis_up" } else { "axis_down" })
            .to_string();
        if self.also_both_y {
            axis.push_str(self.t("axis_copy"));
        }
        let home = if self.return_home {
            self.t("home_tag")
        } else {
            ""
        };
        self.tf(
            "save_hint",
            &[
                ("z_up", z_up),
                ("z_dn", z_dn),
                ("fxy", fxy),
                ("fz", fz),
                ("axis", &axis),
                ("home", home),
            ],
        )
    }

    fn draw_card<R>(
        ui: &mut egui::Ui,
        title: &str,
        subtitle: Option<&str>,
        add_body: impl FnOnce(&mut egui::Ui) -> R,
    ) -> R {
        Frame::new()
            .fill(CARD)
            .stroke(Stroke::new(1.0_f32, BORDER))
            .corner_radius(CornerRadius::same(6))
            .inner_margin(Margin::symmetric(12, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(title)
                            .font(FontId::proportional(13.5))
                            .strong()
                            .color(TEXT_COL),
                    );
                    if let Some(sub) = subtitle {
                        ui.label(
                            RichText::new(sub)
                                .font(FontId::proportional(11.5))
                                .color(MUTED),
                        );
                    }
                });
                ui.add_space(4.0);
                add_body(ui)
            })
            .inner
    }

    fn ui_header(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("top_header")
            .frame(
                Frame::new()
                    .fill(HEADER_BG)
                    .inner_margin(Margin::symmetric(20, 10)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new("SVG2GCode")
                            .font(FontId::proportional(21.0))
                            .strong()
                            .color(Color32::WHITE),
                    );
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(self.t("hdr_sub"))
                            .font(FontId::proportional(13.5))
                            .color(Color32::from_rgb(0xe2, 0xe8, 0xf0)),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        // Переключатель языка RU | EN
                        Frame::new()
                            .fill(Color32::from_rgb(0x1e, 0x29, 0x3b))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(0x33, 0x41, 0x55)))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(2, 2))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.x = 2.0;
                                for &(code, label) in &[("en", "EN"), ("ru", "RU")] {
                                    let active = self.lang == code;
                                    let btn = egui::Button::new(
                                        RichText::new(label)
                                            .font(FontId::proportional(11.5))
                                            .strong()
                                            .color(if active {
                                                Color32::WHITE
                                            } else {
                                                Color32::from_rgb(0x94, 0xa3, 0xb8)
                                            }),
                                    )
                                    .fill(if active {
                                        ACCENT
                                    } else {
                                        Color32::TRANSPARENT
                                    })
                                    .stroke(Stroke::NONE)
                                    .corner_radius(CornerRadius::same(3));
                                    if ui.add(btn).clicked() {
                                        self.set_language(code, ctx);
                                    }
                                }
                            });

                        ui.add_space(10.0);
                        ui.label(
                            RichText::new(self.t("hdr_tags"))
                                .font(FontId::proportional(11.5))
                                .color(Color32::from_rgb(0x94, 0xa3, 0xb8)),
                        );
                    });
                });
            });
    }

    fn ui_status_bar(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("bottom_status")
            .frame(
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .inner_margin(Margin::symmetric(16, 6)),
            )
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    let (msg, col) = match self.status_kind {
                        StatusKind::Normal => (self.t(self.status_key).to_string(), MUTED),
                        StatusKind::Busy => (self.t("status_busy").to_string(), ACCENT),
                        StatusKind::Ok => {
                            let s = if self.status_key == "status_saved" {
                                self.tf("status_saved", &[("files", &self.status_saved_files)])
                            } else {
                                self.t(self.status_key).to_string()
                            };
                            (s, OK_COL)
                        }
                        StatusKind::Error => (self.last_error.clone(), ERROR_COL),
                    };
                    if self.status_kind == StatusKind::Busy {
                        ui.spinner();
                    }
                    ui.label(
                        RichText::new(msg)
                            .font(FontId::proportional(12.0))
                            .color(col),
                    );

                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("v{VERSION}"))
                                .font(FontId::proportional(11.5))
                                .color(Color32::from_rgb(0x94, 0xa3, 0xb8)),
                        );

                        if !self.update_dismissed {
                            if let Some(ref info) = self.update_info.clone() {
                                if info.update_available {
                                    ui.add_space(6.0);
                                    Frame::new()
                                        .fill(Color32::from_rgb(0xf1, 0xf5, 0xf9))
                                        .stroke(Stroke::new(
                                            1.0_f32,
                                            Color32::from_rgb(0xcb, 0xd5, 0xe1),
                                        ))
                                        .corner_radius(CornerRadius::same(4))
                                        .inner_margin(Margin::symmetric(8, 2))
                                        .show(ui, |ui| {
                                            if ui
                                                .add(
                                                    egui::Button::new(
                                                        RichText::new("×")
                                                            .font(FontId::proportional(12.0))
                                                            .color(MUTED),
                                                    )
                                                    .frame(false),
                                                )
                                                .clicked()
                                            {
                                                self.update_dismissed = true;
                                            }
                                            let badge_txt = self.tf(
                                                "update_badge",
                                                &[("latest", &info.latest)],
                                            );
                                            let link = ui.add(
                                                egui::Button::new(
                                                    RichText::new(badge_txt)
                                                        .font(FontId::proportional(11.5))
                                                        .color(ACCENT),
                                                )
                                                .frame(false),
                                            );
                                            if link.clicked() {
                                                open_url_in_browser(&info.url);
                                            }
                                        });
                                }
                            }
                        }
                    });
                });
            });
    }

    fn ui_left_panel(&mut self, ctx: &egui::Context) {
        let lang = self.lang;
        let tr = |k: &str| i18n::tr_raw(lang, k);
        egui::SidePanel::left("left_controls")
            .resizable(false)
            .exact_width(430.0)
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                // Закреплённая снизу кнопка «Сохранить G-code…»
                egui::TopBottomPanel::bottom("pinned_save_area")
                    .frame(
                        Frame::new()
                            .fill(BG)
                            .inner_margin(Margin::symmetric(4, 6)),
                    )
                    .show_inside(ui, |ui| {
                        let can_save = self.plan.is_some() && !self.worker_running;
                        let save_btn = egui::Button::new(
                            RichText::new(self.t("btn_save"))
                                .font(FontId::proportional(14.5))
                                .strong()
                                .color(Color32::WHITE),
                        )
                        .fill(if can_save {
                            ACCENT
                        } else {
                            Color32::from_rgb(0x93, 0xc5, 0xfd)
                        })
                        .min_size(Vec2::new(ui.available_width(), 38.0))
                        .corner_radius(CornerRadius::same(6));

                        if ui.add_enabled(can_save, save_btn).clicked() {
                            self.save_dialog();
                        }
                        ui.add_space(2.0);
                        ui.label(
                            RichText::new(self.save_hint_text())
                                .font(FontId::proportional(11.0))
                                .color(MUTED),
                        );
                    });

                // Прокручиваемые карточки 1..6
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 8.0;

                        // 1. Файл SVG
                        Self::draw_card(ui, self.t("card_file"), None, |ui| {
                            ui.horizontal(|ui| {
                                if ui.button(self.t("btn_open")).clicked() {
                                    self.open_dialog(ctx);
                                }
                                let fname = self
                                    .svg_path
                                    .as_ref()
                                    .and_then(|p| p.file_name())
                                    .and_then(|s| s.to_str())
                                    .unwrap_or_else(|| self.t("file_none"));
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(fname)
                                            .font(FontId::proportional(12.0))
                                            .color(if self.svg_path.is_some() {
                                                TEXT_COL
                                            } else {
                                                MUTED
                                            }),
                                    )
                                    .truncate(),
                                );
                            });
                        });

                        // 2. Режим векторизации и заливка
                        Self::draw_card(ui, tr("card_mode"), None, |ui| {
                            let mut changed = false;
                            if ui
                                .radio_value(&mut self.mode, "contour".into(), tr("mode_contour"))
                                .changed()
                            {
                                changed = true;
                            }
                            if ui
                                .radio_value(
                                    &mut self.mode,
                                    "centerline".into(),
                                    tr("mode_centerline"),
                                )
                                .changed()
                            {
                                changed = true;
                            }
                            let hint_key = if self.mode == "centerline" {
                                "hint_centerline"
                            } else {
                                "hint_contour"
                            };
                            ui.label(
                                RichText::new(self.t(hint_key))
                                    .font(FontId::proportional(11.5))
                                    .color(MUTED),
                            );

                            ui.separator();
                            let is_contour = self.mode == "contour";
                            ui.add_enabled_ui(is_contour, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(self.t("lbl_fill"));
                                    let cur_fill_lbl = FILL_MODES
                                        .iter()
                                        .find(|&&(_, c)| c == self.fill_mode)
                                        .map(|&(k, _)| self.t(k))
                                        .unwrap_or_else(|| self.t("fill_none"));
                                    egui::ComboBox::from_id_salt("cmb_fill_mode")
                                        .selected_text(cur_fill_lbl)
                                        .width(220.0)
                                        .show_ui(ui, |ui| {
                                            for &(lkey, code) in FILL_MODES {
                                                if ui
                                                    .selectable_value(
                                                        &mut self.fill_mode,
                                                        code.to_string(),
                                                        tr(lkey),
                                                    )
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
                                            }
                                        });
                                });

                                let has_fill = is_contour && self.fill_mode != "none";
                                let has_angle =
                                    has_fill && matches!(self.fill_mode.as_str(), "hatch" | "cross");
                                ui.horizontal(|ui| {
                                    ui.add_enabled_ui(has_fill, |ui| {
                                        ui.label(
                                            RichText::new(self.t("lbl_fill_step"))
                                                .font(FontId::proportional(11.5)),
                                        );
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut self.fill_step_s)
                                                    .desired_width(44.0),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    });
                                    ui.add_enabled_ui(has_angle, |ui| {
                                        ui.label(
                                            RichText::new(self.t("lbl_fill_angle"))
                                                .font(FontId::proportional(11.5)),
                                        );
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut self.fill_angle_s)
                                                    .desired_width(38.0),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    });
                                    ui.add_enabled_ui(has_fill, |ui| {
                                        ui.label(
                                            RichText::new(self.t("lbl_fill_inset"))
                                                .font(FontId::proportional(11.5)),
                                        );
                                        if ui
                                            .add(
                                                egui::TextEdit::singleline(&mut self.fill_inset_s)
                                                    .desired_width(44.0),
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                    });
                                });
                            });

                            if changed {
                                self.mark_changed(false);
                            }
                        });

                        // 3. Размер и поворот
                        Self::draw_card(ui, self.t("card_size"), None, |ui| {
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95.0, 20.0],
                                    egui::Label::new(self.t("lbl_size")),
                                );
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.size_s)
                                            .desired_width(64.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                let cur_sm_lbl = SIZE_MODES
                                    .iter()
                                    .find(|&&(_, c)| c == self.size_mode)
                                    .map(|&(k, _)| self.t(k))
                                    .unwrap_or_else(|| self.t("size_long"));
                                egui::ComboBox::from_id_salt("cmb_size_mode")
                                    .selected_text(cur_sm_lbl)
                                    .width(145.0)
                                    .show_ui(ui, |ui| {
                                        for &(lkey, code) in SIZE_MODES {
                                            if ui
                                                .selectable_value(
                                                    &mut self.size_mode,
                                                    code.to_string(),
                                                    tr(lkey),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                    });
                            });

                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95.0, 20.0],
                                    egui::Label::new(self.t("lbl_rotation")),
                                );
                                egui::ComboBox::from_id_salt("cmb_rotation")
                                    .selected_text(format!("{}°", self.rotation_deg))
                                    .width(80.0)
                                    .show_ui(ui, |ui| {
                                        for deg in [0, 90, 180, 270] {
                                            if ui
                                                .selectable_value(
                                                    &mut self.rotation_deg,
                                                    deg,
                                                    format!("{deg}°"),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                    });
                                ui.label(
                                    RichText::new(self.t("lbl_clockwise"))
                                        .font(FontId::proportional(11.5))
                                        .color(MUTED),
                                );
                            });

                            if changed {
                                self.mark_changed(false);
                            }
                        });

                        // 4. Поле / лист
                        Self::draw_card(ui, self.t("card_page"), None, |ui| {
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95.0, 20.0],
                                    egui::Label::new(self.t("lbl_preset")),
                                );
                                egui::ComboBox::from_id_salt("cmb_page_preset")
                                    .selected_text(self.t(self.preset_key))
                                    .width(210.0)
                                    .show_ui(ui, |ui| {
                                        for &(pkey, dims) in PAGE_PRESETS {
                                            if ui
                                                .selectable_value(
                                                    &mut self.preset_key,
                                                    pkey,
                                                    tr(pkey),
                                                )
                                                .changed()
                                            {
                                                if let Some((pw, ph)) = dims {
                                                    self.page_w_s = core::fmt_num_clean(pw);
                                                    self.page_h_s = core::fmt_num_clean(ph);
                                                }
                                                changed = true;
                                            }
                                        }
                                    });
                            });

                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95.0, 20.0],
                                    egui::Label::new(self.t("lbl_width")),
                                );
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.page_w_s)
                                            .desired_width(60.0),
                                    )
                                    .changed()
                                {
                                    self.preset_key = "preset_custom";
                                    changed = true;
                                }
                                ui.label(self.t("lbl_height"));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.page_h_s)
                                            .desired_width(60.0),
                                    )
                                    .changed()
                                {
                                    self.preset_key = "preset_custom";
                                    changed = true;
                                }
                            });

                            ui.label(
                                RichText::new(self.t("hint_center"))
                                    .font(FontId::proportional(11.5))
                                    .color(MUTED),
                            );

                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [95.0, 20.0],
                                    egui::Label::new(self.t("lbl_y_axis")),
                                );
                                let cur_y_lbl = self.t(if self.y_flip { "y_grbl" } else { "y_svg" });
                                egui::ComboBox::from_id_salt("cmb_y_axis")
                                    .selected_text(cur_y_lbl)
                                    .width(210.0)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut self.y_flip,
                                            false,
                                            tr("y_svg"),
                                        );
                                        ui.selectable_value(
                                            &mut self.y_flip,
                                            true,
                                            tr("y_grbl"),
                                        );
                                    });
                            });

                            ui.checkbox(&mut self.also_both_y, tr("chk_both_y"));

                            if changed {
                                self.mark_changed(false);
                            }
                        });

                        // 5. Настройки станка
                        Self::draw_card(
                            ui,
                            self.t("card_machine"),
                            Some(self.t("card_machine_sub")),
                            |ui| {
                                let mut changed = false;
                                egui::Grid::new("machine_grid")
                                    .num_columns(2)
                                    .spacing([18.0, 4.0])
                                    .show(ui, |ui| {
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(self.t("lbl_feed_xy"))
                                                    .font(FontId::proportional(11.5)),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut self.feed_xy_s)
                                                        .desired_width(110.0),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        });
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(self.t("lbl_feed_z"))
                                                    .font(FontId::proportional(11.5)),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut self.feed_z_s)
                                                        .desired_width(110.0),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        });
                                        ui.end_row();

                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(self.t("lbl_pen_down"))
                                                    .font(FontId::proportional(11.5)),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut self.pen_down_s)
                                                        .desired_width(110.0),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        });
                                        ui.vertical(|ui| {
                                            ui.label(
                                                RichText::new(self.t("lbl_pen_up"))
                                                    .font(FontId::proportional(11.5)),
                                            );
                                            if ui
                                                .add(
                                                    egui::TextEdit::singleline(&mut self.pen_up_s)
                                                        .desired_width(110.0),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        });
                                        ui.end_row();
                                    });

                                ui.add_space(2.0);
                                if ui
                                    .checkbox(&mut self.return_home, tr("chk_return_home"))
                                    .changed()
                                {
                                    if let Some(ref mut p) = self.plan {
                                        p.cfg.return_home = self.return_home;
                                    }
                                }

                                if changed {
                                    self.mark_changed(false);
                                }
                            },
                        );

                        // 6. Качество и упрощение
                        Self::draw_card(ui, self.t("card_quality"), None, |ui| {
                            let mut changed = false;
                            ui.horizontal(|ui| {
                                ui.label(self.t("lbl_eps"));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.eps_s)
                                            .desired_width(56.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                                ui.add_space(6.0);
                                ui.label(self.t("lbl_min_len"));
                                if ui
                                    .add(
                                        egui::TextEdit::singleline(&mut self.min_len_s)
                                            .desired_width(52.0),
                                    )
                                    .changed()
                                {
                                    changed = true;
                                }
                            });

                            let is_centerline = self.mode == "centerline";
                            ui.add_enabled_ui(is_centerline, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(self.t("lbl_raster"));
                                    if ui
                                        .add(
                                            egui::TextEdit::singleline(&mut self.raster_s)
                                                .desired_width(64.0),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    ui.label(
                                        RichText::new(self.t("lbl_long_side"))
                                            .font(FontId::proportional(11.5))
                                            .color(MUTED),
                                    );
                                });
                            });

                            if changed {
                                self.mark_changed(false);
                            }
                        });
                    });
            });
    }

    fn ui_preview_panel(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(BG)
                    .inner_margin(Margin {
                        left: 0,
                        right: 12,
                        top: 8,
                        bottom: 8,
                    }),
            )
            .show(ctx, |ui| {
                Frame::new()
                    .fill(CARD)
                    .stroke(Stroke::new(1.0_f32, BORDER))
                    .corner_radius(CornerRadius::same(6))
                    .inner_margin(Margin::symmetric(14, 10))
                    .show(ui, |ui| {
                        // Нижняя панель статистики и предупреждений
                        egui::TopBottomPanel::bottom("preview_stats_bottom")
                            .frame(
                                Frame::new()
                                    .fill(CARD)
                                    .inner_margin(Margin {
                                        left: 0,
                                        right: 0,
                                        top: 8,
                                        bottom: 2,
                                    }),
                            )
                            .show_inside(ui, |ui| {
                                if let Some(ref plan) = self.plan {
                                    let st = &plan.stats;
                                    let stats_txt = self.tf(
                                        "stats_fmt",
                                        &[
                                            ("w", &format!("{:.1}", st.width_mm)),
                                            ("h", &format!("{:.1}", st.height_mm)),
                                            ("strokes", &st.strokes.to_string()),
                                            ("vertices", &st.vertices.to_string()),
                                            ("ink", &format!("{:.2}", st.ink_mm / 1000.0)),
                                            ("travel", &format!("{:.2}", st.travel_mm / 1000.0)),
                                            (
                                                "mins",
                                                &format!("{:.1}", st.time_xy_min + st.time_z_min),
                                            ),
                                        ],
                                    );
                                    ui.label(
                                        RichText::new(stats_txt)
                                            .font(FontId::proportional(12.5))
                                            .color(TEXT_COL),
                                    );
                                    if !plan.warnings.is_empty() {
                                        ui.label(
                                            RichText::new(format!(
                                                "⚠ {}",
                                                plan.warnings.join(" ")
                                            ))
                                            .font(FontId::proportional(11.5))
                                            .color(WARN_COL),
                                        );
                                    }
                                } else {
                                    ui.label(
                                        RichText::new(self.t("file_none_cap"))
                                            .font(FontId::proportional(12.5))
                                            .color(MUTED),
                                    );
                                }
                            });

                        // Верхняя панель зума и размеров листа
                        let mut zoom_action: Option<f64> = None;
                        let mut do_reset = false;
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(self.t("preview_title"))
                                    .font(FontId::proportional(14.0))
                                    .strong()
                                    .color(TEXT_COL),
                            );
                            ui.add_space(10.0);
                            if ui.button("−").clicked() {
                                zoom_action = Some(1.0 / 1.25);
                            }
                            ui.label(
                                RichText::new(format!(
                                    "{}%",
                                    (self.preview_zoom * 100.0).round() as i32
                                ))
                                .font(FontId::proportional(12.0))
                                .color(TEXT_COL),
                            );
                            if ui.button("+").clicked() {
                                zoom_action = Some(1.25);
                            }
                            if ui.button(self.t("btn_fit")).clicked() {
                                do_reset = true;
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let pw = self.page_w_s.trim().replace(',', ".");
                                let ph = self.page_h_s.trim().replace(',', ".");
                                let w_disp = pw
                                    .parse::<f64>()
                                    .map(core::fmt_num_clean)
                                    .unwrap_or_else(|_| "203".into());
                                let h_disp = ph
                                    .parse::<f64>()
                                    .map(core::fmt_num_clean)
                                    .unwrap_or_else(|_| "282".into());
                                ui.label(
                                    RichText::new(self.tf(
                                        "page_info",
                                        &[("w", &w_disp), ("h", &h_disp)],
                                    ))
                                    .font(FontId::proportional(12.0))
                                    .color(MUTED),
                                );
                            });
                        });
                        ui.add_space(6.0);

                        // Интерактивный векторный холст предпросмотра
                        let avail = ui.available_size();
                        let (rect, response) = ui.allocate_exact_size(
                            Vec2::new(avail.x.max(80.0), avail.y.max(80.0)),
                            Sense::click_and_drag(),
                        );
                        let painter = ui.painter_at(rect);
                        painter.rect_filled(rect, CornerRadius::same(4), CANVAS_BG);

                        let Some(ref plan) = self.plan.clone() else {
                            let center = rect.center();
                            if !self.last_error.is_empty() {
                                painter.text(
                                    center,
                                    egui::Align2::CENTER_CENTER,
                                    format!("⚠  {}", self.last_error),
                                    FontId::proportional(14.0),
                                    ERROR_COL,
                                );
                            } else {
                                painter.text(
                                    Pos2::new(center.x, center.y - 14.0),
                                    egui::Align2::CENTER_CENTER,
                                    self.t("canvas_empty_title"),
                                    FontId::proportional(19.0),
                                    MUTED,
                                );
                                painter.text(
                                    Pos2::new(center.x, center.y + 16.0),
                                    egui::Align2::CENTER_CENTER,
                                    self.t("canvas_empty_hint"),
                                    FontId::proportional(12.5),
                                    Color32::from_rgb(0x94, 0xa3, 0xb8),
                                );
                            }
                            return;
                        };

                        let pad_px = 26.0f64;
                        let fit_w = (rect.width() as f64 - 2.0 * pad_px).max(40.0);
                        let fit_h = (rect.height() as f64 - 2.0 * pad_px).max(40.0);
                        let base_ds = (fit_w / plan.cfg.page_w).min(fit_h / plan.cfg.page_h);

                        if do_reset || response.double_clicked() {
                            self.reset_zoom();
                        }
                        if let Some(f) = zoom_action {
                            self.zoom_by(f, None, base_ds);
                        }

                        // Колесо мыши к курсору над холстом
                        if response.hovered() {
                            let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                            if scroll_y.abs() > 0.1 {
                                let factor = 1.2_f64.powf(scroll_y as f64 / 45.0);
                                let anchor = ctx
                                    .input(|i| i.pointer.hover_pos())
                                    .map(|p| p - rect.center());
                                self.zoom_by(factor, anchor, base_ds);
                            }
                        }

                        // Панорамирование перетаскиванием ЛКМ или СКМ
                        if response.dragged_by(egui::PointerButton::Primary)
                            || response.dragged_by(egui::PointerButton::Middle)
                        {
                            let delta = response.drag_delta();
                            let ds_cur = base_ds * self.preview_zoom;
                            if ds_cur > 0.0 {
                                self.preview_pan[0] -= delta.x as f64 / ds_cur;
                                self.preview_pan[1] -= delta.y as f64 / ds_cur;
                                self.clamp_pan();
                            }
                            ctx.set_cursor_icon(CursorIcon::Grabbing);
                        } else if response.hovered() && self.preview_zoom > 1.001 {
                            ctx.set_cursor_icon(CursorIcon::Grab);
                        }

                        let ds = base_ds * self.preview_zoom;
                        let cx_mm = plan.cfg.page_w / 2.0 + self.preview_pan[0];
                        let cy_mm = plan.cfg.page_h / 2.0 + self.preview_pan[1];
                        let ox = rect.center().x as f64 - cx_mm * ds;
                        let oy = rect.center().y as f64 - cy_mm * ds;

                        // Тень и лист бумаги
                        let page_min = Pos2::new(ox as f32, oy as f32);
                        let page_max = Pos2::new(
                            (ox + plan.cfg.page_w * ds) as f32,
                            (oy + plan.cfg.page_h * ds) as f32,
                        );
                        let page_rect = Rect::from_min_max(page_min, page_max);
                        painter.rect_filled(
                            page_rect.translate(Vec2::new(5.0, 5.0)),
                            CornerRadius::ZERO,
                            PAPER_SHADOW,
                        );
                        painter.rect_filled(page_rect, CornerRadius::ZERO, Color32::WHITE);
                        painter.rect_stroke(
                            page_rect,
                            CornerRadius::ZERO,
                            Stroke::new(1.0_f32, PAPER_BORDER),
                            egui::StrokeKind::Inside,
                        );

                        // Векторная отрисовка всех штрихов с отсечением по видимой области
                        let stroke_w = ((0.45 * ds) as f32).clamp(1.0, 14.0);
                        let dot_r = (stroke_w * 0.55).max(1.1);
                        let ink_stroke = Stroke::new(stroke_w, Color32::BLACK);

                        let margin_mm = (stroke_w as f64 + 4.0) / ds.max(1e-9);
                        let vx0 = (rect.min.x as f64 - ox) / ds - margin_mm;
                        let vy0 = (rect.min.y as f64 - oy) / ds - margin_mm;
                        let vx1 = (rect.max.x as f64 - ox) / ds + margin_mm;
                        let vy1 = (rect.max.y as f64 - oy) / ds + margin_mm;

                        for p in &plan.paths {
                            if p.len() < 2 {
                                continue;
                            }
                            let mut min_x = f64::INFINITY;
                            let mut max_x = f64::NEG_INFINITY;
                            let mut min_y = f64::INFINITY;
                            let mut max_y = f64::NEG_INFINITY;
                            for &(x, y) in p {
                                if x < min_x {
                                    min_x = x;
                                }
                                if x > max_x {
                                    max_x = x;
                                }
                                if y < min_y {
                                    min_y = y;
                                }
                                if y > max_y {
                                    max_y = y;
                                }
                            }
                            if max_x < vx0 || min_x > vx1 || max_y < vy0 || min_y > vy1 {
                                continue;
                            }
                            if p.len() == 2 && p[0] == p[1] {
                                let sp = Pos2::new(
                                    (ox + p[0].0 * ds) as f32,
                                    (oy + p[0].1 * ds) as f32,
                                );
                                painter.circle_filled(sp, dot_r, Color32::BLACK);
                            } else {
                                let pts: Vec<Pos2> = p
                                    .iter()
                                    .map(|&(x, y)| {
                                        Pos2::new((ox + x * ds) as f32, (oy + y * ds) as f32)
                                    })
                                    .collect();
                                painter.add(egui::Shape::line(pts, ink_stroke));
                            }
                        }
                    });
            });
    }

    fn handle_shortcuts_and_drop(&mut self, ctx: &egui::Context) {
        let mut do_open = false;
        let mut do_save = false;
        let mut zoom_f: Option<f64> = None;
        let mut do_fit = false;

        ctx.input(|i| {
            if i.modifiers.command {
                if i.key_pressed(Key::O) {
                    do_open = true;
                }
                if i.key_pressed(Key::S) {
                    do_save = true;
                }
                if i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals) {
                    zoom_f = Some(1.25);
                }
                if i.key_pressed(Key::Minus) {
                    zoom_f = Some(1.0 / 1.25);
                }
                if i.key_pressed(Key::Num0) {
                    do_fit = true;
                }
            }
        });

        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect()
        });
        if let Some(first) = dropped.into_iter().next() {
            self.open_path(first, ctx);
        }

        if do_open {
            self.open_dialog(ctx);
        }
        if do_save && self.plan.is_some() && !self.worker_running {
            self.save_dialog();
        }
        if do_fit {
            self.reset_zoom();
        }
        if let Some(f) = zoom_f {
            self.zoom_by(f, None, 2.5);
        }
    }
}

impl eframe::App for Svg2GcodeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_worker(ctx);
        self.handle_shortcuts_and_drop(ctx);
        self.ui_header(ctx);
        self.ui_status_bar(ctx);
        self.ui_left_panel(ctx);
        self.ui_preview_panel(ctx);
    }
}

pub fn run_gui(
    initial_file: Option<String>,
    initial_cfg: Option<Config>,
    initial_y_flip: Option<bool>,
    initial_also_yflip: Option<bool>,
    initial_lang: Option<String>,
) -> Result<(), String> {
    let lang = i18n::load_lang(initial_lang.as_deref());
    let title = i18n::tr_fmt(lang, "win_title", &[("version", VERSION)]);

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_app_id("SVG2GCode")
        .with_inner_size([1320.0, 860.0])
        .with_min_inner_size([960.0, 620.0]);
    if let Some(icon) = decode_embedded_icon() {
        viewport = viewport.with_icon(Arc::new(icon));
    }

    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "SVG2GCode",
        options,
        Box::new(move |cc| {
            Ok(Box::new(Svg2GcodeApp::new(
                cc,
                initial_file,
                initial_cfg,
                initial_y_flip,
                initial_also_yflip,
                initial_lang,
            )))
        }),
    )
    .map_err(|e| e.to_string())
}
