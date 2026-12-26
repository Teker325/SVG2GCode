//! Ядро SVG2GCode: SVG -> полилинии -> масштаб/поворот -> заливка/скелет -> G-code.

use std::collections::HashMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Rect, Stroke,
    Transform,
};

use crate::fill;
use crate::geometry::{self, BBox, Shape};
use crate::pathparse::Point;
use crate::skeleton::{self, Mask};
use crate::skelvec;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlotError(pub String);

impl fmt::Display for PlotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlotError {}

#[derive(Clone, Debug)]
pub struct Config {
    pub mode: String,          // "contour" | "centerline"
    pub size_mm: f64,          // целевой размер по выбранной стороне
    pub size_mode: String,     // "long" | "height" | "width"
    pub rotation: i32,         // 0, 90, 180, 270 (по часовой)
    pub page_w: f64,           // рабочее поле плоттера, мм
    pub page_h: f64,
    pub eps_mm: f64,           // упрощение (RDP), мм
    pub min_len_mm: f64,       // отбрасывать штрихи короче, мм
    pub raster_px: usize,      // длинная сторона растра для осевых линий
    pub feed_xy: f64,
    pub feed_z: f64,
    pub pen_down: f64,
    pub pen_up: f64,
    pub return_home: bool,     // возврат пера в X0 Y0 в конце (перо поднято)
    pub fill_mode: String,     // "none" | "hatch" | "cross" | "concentric"
    pub fill_step_mm: f64,     // шаг линий/колец заливки, мм
    pub fill_angle: f64,       // угол штриховки, °
    pub fill_inset_mm: f64,    // отступ внутрь от контура, мм
}

impl Default for Config {
    fn default() -> Self {
        Self {
            mode: "contour".into(),
            size_mm: 190.0,
            size_mode: "long".into(),
            rotation: 0,
            page_w: 203.0,
            page_h: 282.0,
            eps_mm: 0.10,
            min_len_mm: 0.4,
            raster_px: 2200,
            feed_xy: 5000.0,
            feed_z: 8000.0,
            pen_down: 5.0,
            pen_up: 0.0,
            return_home: true,
            fill_mode: "none".into(),
            fill_step_mm: 0.45,
            fill_angle: 45.0,
            fill_inset_mm: 0.20,
        }
    }
}

impl Config {
    pub fn validate(&self) -> Result<(), PlotError> {
        if !matches!(self.mode.as_str(), "contour" | "centerline") {
            return Err(PlotError("Неизвестный режим построения.".into()));
        }
        if !self.size_mm.is_finite() || self.size_mm <= 0.0 {
            return Err(PlotError("Размер должен быть конечным положительным числом.".into()));
        }
        if !matches!(self.size_mode.as_str(), "long" | "height" | "width") {
            return Err(PlotError("Неизвестный способ задания размера.".into()));
        }
        if self.rotation.rem_euclid(90) != 0 {
            return Err(PlotError("Поворот должен быть кратен 90°.".into()));
        }
        if !self.page_w.is_finite()
            || !self.page_h.is_finite()
            || self.page_w <= 0.0
            || self.page_h <= 0.0
        {
            return Err(PlotError(
                "Размеры поля должны быть конечными положительными числами.".into(),
            ));
        }
        if !self.eps_mm.is_finite() || self.eps_mm < 0.0 {
            return Err(PlotError(
                "Упрощение должно быть конечным неотрицательным числом.".into(),
            ));
        }
        if !self.min_len_mm.is_finite() || self.min_len_mm < 0.0 {
            return Err(PlotError(
                "Минимальная длина штриха должна быть конечным неотрицательным числом.".into(),
            ));
        }
        if self.mode == "centerline" && !(400..=5000).contains(&self.raster_px) {
            return Err(PlotError(
                "Разрешение для осевых линий: от 400 до 5000 px.".into(),
            ));
        }
        if !self.feed_xy.is_finite()
            || !self.feed_z.is_finite()
            || self.feed_xy <= 0.0
            || self.feed_z <= 0.0
        {
            return Err(PlotError(
                "Подачи должны быть конечными положительными числами.".into(),
            ));
        }
        if !self.pen_down.is_finite() || !self.pen_up.is_finite() {
            return Err(PlotError("Значения Z пера должны быть конечными числами.".into()));
        }
        if (self.pen_down - self.pen_up).abs() < 1e-4 {
            return Err(PlotError(
                "Z пера вниз и Z пера вверх не должны совпадать (разница ≥ 0.0001 мм).".into(),
            ));
        }
        if !matches!(
            self.fill_mode.as_str(),
            "none" | "hatch" | "cross" | "concentric"
        ) {
            return Err(PlotError("Неизвестный режим заливки.".into()));
        }
        if !self.fill_step_mm.is_finite() || self.fill_step_mm < 0.05 {
            return Err(PlotError(
                "Шаг заливки должен быть конечным числом ≥ 0.05 мм.".into(),
            ));
        }
        if !self.fill_angle.is_finite() {
            return Err(PlotError("Угол штриховки должен быть конечным числом.".into()));
        }
        if !self.fill_inset_mm.is_finite() || self.fill_inset_mm < 0.0 {
            return Err(PlotError(
                "Отступ заливки должен быть конечным неотрицательным числом.".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct FitInfo {
    pub scale: f64,
    pub width_mm: f64,
    pub height_mm: f64,
    pub x_margin: f64,
    pub y_margin: f64,
    pub src_bbox: BBox,
}

#[derive(Clone, Debug)]
pub struct Stats {
    pub strokes: usize,
    pub vertices: usize,
    pub ink_mm: f64,
    pub travel_mm: f64,
    pub time_xy_min: f64,
    pub time_z_min: f64,
    pub bbox: BBox,
    pub width_mm: f64,
    pub height_mm: f64,
}

#[derive(Clone, Debug)]
pub struct Plan {
    pub paths: Vec<Vec<Point>>,
    pub cfg: Config,
    pub stats: Stats,
    pub warnings: Vec<String>,
    pub fit: FitInfo,
    pub source: String,
}

impl Plan {
    pub fn gcode(&self, y_flip: bool) -> String {
        render_gcode(
            &self.paths,
            &self.cfg,
            &self.stats,
            &self.source,
            y_flip,
            &self.warnings,
        )
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct FillCacheKey {
    rot: i32,
    w_um: i64,
    h_um: i64,
    ox_um: i64,
    oy_um: i64,
}

type CachedFillMask = (Option<Mask>, f64, Point, usize);

pub struct Engine {
    pub path: Option<PathBuf>,
    mtime: Option<SystemTime>,
    file_size: Option<u64>,
    shapes: Option<Vec<Shape>>,
    warnings: Vec<String>,
    center_cache: HashMap<usize, Vec<Vec<Point>>>,
    fill_masks: HashMap<FillCacheKey, CachedFillMask>,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            path: None,
            mtime: None,
            file_size: None,
            shapes: None,
            warnings: Vec::new(),
            center_cache: HashMap::new(),
            fill_masks: HashMap::new(),
        }
    }

    pub fn open<P: AsRef<Path>>(&mut self, path: P, force: bool) -> Result<(), PlotError> {
        let p = path.as_ref();
        if !p.is_file() {
            return Err(PlotError("Файл SVG не найден.".into()));
        }
        let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let meta = std::fs::metadata(&abs)
            .map_err(|e| PlotError(format!("Не удалось прочитать метаданные файла: {e}")))?;
        let mtime = meta.modified().ok();
        let fsize = Some(meta.len());

        if force
            || self.path.as_ref() != Some(&abs)
            || self.mtime != mtime
            || self.file_size != fsize
        {
            self.path = Some(abs);
            self.mtime = mtime;
            self.file_size = fsize;
            self.shapes = None;
            self.warnings.clear();
            self.center_cache.clear();
            self.fill_masks.clear();
        }
        Ok(())
    }

    fn ensure_shapes(&mut self) -> Result<(), PlotError> {
        if self.shapes.is_none() {
            let Some(ref p) = self.path else {
                return Err(PlotError("Сначала откройте SVG-файл.".into()));
            };
            let (shapes, warnings) = geometry::extract_svg(p)
                .map_err(|e| PlotError(format!("Не удалось прочитать SVG: {e}")))?;
            self.shapes = Some(shapes);
            self.warnings = warnings;
        }
        Ok(())
    }

    fn centerline(&mut self, raster_px: usize) -> Result<Vec<Vec<Point>>, PlotError> {
        if let Some(cached) = self.center_cache.get(&raster_px) {
            return Ok(cached.clone());
        }
        self.ensure_shapes()?;
        let shapes = self.shapes.as_ref().unwrap();
        let mask = rasterize_dark(shapes, raster_px, 8)?;
        let skel = skeleton::thin(&mask, None);
        let spur_px = ((14.0 * raster_px as f64 / 2400.0).round() as usize).max(4);
        let (chains, _n_edges, _n_nodes) = skelvec::skeleton_to_chains(&skel, spur_px);

        let mut raw: Vec<Vec<Point>> = Vec::new();
        for chain in chains {
            let pts: Vec<Point> = chain
                .into_iter()
                .map(|(y, x)| (x as f64 + 0.5, y as f64 + 0.5))
                .collect();
            if pts.len() < 2 {
                continue;
            }
            let len: f64 = pts
                .windows(2)
                .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
                .sum();
            if len < 4.0 {
                continue;
            }
            raw.push(pts);
        }
        if raw.is_empty() {
            return Err(PlotError(
                "В изображении не найдено линий для построения осевых линий.".into(),
            ));
        }
        self.center_cache.insert(raster_px, raw.clone());
        Ok(raw)
    }

    pub fn compute(&mut self, cfg: &Config) -> Result<Plan, PlotError> {
        cfg.validate()?;
        let cfg = cfg.clone();
        let Some(cur_path) = self.path.clone() else {
            return Err(PlotError("Сначала откройте SVG-файл.".into()));
        };
        // Автоматический сброс кэша, если открытый SVG изменился на диске
        self.open(&cur_path, false)?;
        self.ensure_shapes()?;

        let raw = if cfg.mode == "contour" {
            let r = geometry::contour_paths(self.shapes.as_ref().unwrap());
            if r.is_empty() {
                return Err(PlotError(
                    "В SVG не найдено видимых контуров для вывода. Проверьте, что это векторный рисунок, а не встроенный растр."
                        .into(),
                ));
            }
            r
        } else {
            self.centerline(cfg.raster_px)?
        };

        let rotated = rotate_paths(&raw, cfg.rotation);
        let (mut fitted, fit) = fit_paths(&rotated, &cfg)?;

        if cfg.mode == "contour" && cfg.fill_mode != "none" {
            let fill_paths = self.compute_fill_paths(&cfg, &fit);
            if !fill_paths.is_empty() {
                fitted.extend(fill_paths);
            }
        }
        if cfg.mode == "centerline" {
            fitted = skelvec::bridge_chains(fitted, 0.30, 6);
        }

        let cleaned = clean_paths(&fitted, cfg.eps_mm, cfg.min_len_mm);
        if cleaned.is_empty() {
            return Err(PlotError(
                "После упрощения не осталось штрихов. Увеличьте размер или уменьшите минимальную длину/упрощение."
                    .into(),
            ));
        }

        let start_pt = (cfg.page_w / 2.0, cfg.page_h);
        let ordered = order_strokes(cleaned, start_pt);
        let stats = compute_stats(&ordered, &cfg);
        let source = cur_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        Ok(Plan {
            paths: ordered,
            cfg,
            stats,
            warnings: self.warnings.clone(),
            fit,
            source,
        })
    }

    fn compute_fill_paths(&mut self, cfg: &Config, fit: &FitInfo) -> Vec<Vec<Point>> {
        let key = FillCacheKey {
            rot: cfg.rotation.rem_euclid(360),
            w_um: (fit.width_mm * 1000.0).round() as i64,
            h_um: (fit.height_mm * 1000.0).round() as i64,
            ox_um: (fit.x_margin * 1000.0).round() as i64,
            oy_um: (fit.y_margin * 1000.0).round() as i64,
        };
        if !self.fill_masks.contains_key(&key) {
            let shapes = self.shapes.as_ref().unwrap();
            let entry = rasterize_fills_mm(shapes, cfg, fit, 1600, 8);
            self.fill_masks.insert(key.clone(), entry);
        }
        let (ref mask_opt, px_per_mm, origin_mm, pad) = self.fill_masks[&key];
        let Some(ref mask) = mask_opt else {
            return Vec::new();
        };
        if !mask.any() {
            return Vec::new();
        }
        let raw_fill = fill::generate_fill_paths(
            mask,
            px_per_mm,
            origin_mm,
            pad,
            &cfg.fill_mode,
            cfg.fill_step_mm,
            cfg.fill_angle,
            cfg.fill_inset_mm,
        );
        let (pw, ph) = (cfg.page_w, cfg.page_h);
        raw_fill
            .into_iter()
            .filter(|p| p.len() >= 2)
            .map(|p| {
                p.into_iter()
                    .map(|(x, y)| (x.clamp(0.0, pw), y.clamp(0.0, ph)))
                    .collect()
            })
            .collect()
    }
}

// ------------------------------------------------------------------ Растеризация (tiny-skia)

pub fn bbox_of(paths: &[Vec<Point>]) -> Result<BBox, PlotError> {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    let mut any = false;
    for p in paths {
        for &(x, y) in p {
            any = true;
            if x < x0 {
                x0 = x;
            }
            if y < y0 {
                y0 = y;
            }
            if x > x1 {
                x1 = x;
            }
            if y > y1 {
                y1 = y;
            }
        }
    }
    if !any {
        return Err(PlotError("В SVG не найдено геометрии.".into()));
    }
    Ok((x0, y0, x1, y1))
}

fn paint_for_mask(is_erase: bool) -> Paint<'static> {
    let mut paint = Paint::default();
    paint.anti_alias = false;
    if is_erase {
        paint.set_color(Color::TRANSPARENT);
        paint.blend_mode = BlendMode::Clear;
    } else {
        paint.set_color(Color::WHITE);
        paint.blend_mode = BlendMode::SourceOver;
    }
    paint
}

fn draw_fill_on_pixmap<F>(pixmap: &mut Pixmap, sh: &Shape, is_erase: bool, map_pt: &F)
where
    F: Fn(Point) -> (f32, f32),
{
    let mut pb = PathBuilder::new();
    let mut has_ring = false;
    for (pts, _) in &sh.subpaths {
        if pts.len() < 3 {
            continue;
        }
        has_ring = true;
        let (x0, y0) = map_pt(pts[0]);
        pb.move_to(x0, y0);
        for &pt in &pts[1..] {
            let (x, y) = map_pt(pt);
            pb.line_to(x, y);
        }
        pb.close();
    }
    if !has_ring {
        return;
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let rule = if sh.fill_rule == "evenodd" {
        FillRule::EvenOdd
    } else {
        FillRule::Winding
    };
    let paint = paint_for_mask(is_erase);
    pixmap.fill_path(&path, &paint, rule, Transform::identity(), None);
}

fn draw_stroke_on_pixmap<F>(
    pixmap: &mut Pixmap,
    sh: &Shape,
    width_px: f32,
    is_erase: bool,
    map_pt: &F,
) where
    F: Fn(Point) -> (f32, f32),
{
    let paint = paint_for_mask(is_erase);
    let w = width_px.max(1.0);
    let cap = match sh.stroke_linecap.as_str() {
        "round" => LineCap::Round,
        "square" => LineCap::Square,
        _ => LineCap::Butt,
    };
    let stroke = Stroke {
        width: w,
        line_cap: cap,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    for (pts, closed) in &sh.subpaths {
        if pts.len() < 2 {
            continue;
        }
        if pts.len() == 2 && pts[0] == pts[1] {
            let (cx, cy) = map_pt(pts[0]);
            let r = (w / 2.0).max(0.5);
            if sh.stroke_linecap == "square" {
                if let Some(rect) = Rect::from_ltrb(cx - r, cy - r, cx + r, cy + r) {
                    pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                }
            } else if let Some(circle) = PathBuilder::from_circle(cx, cy, r) {
                pixmap.fill_path(&circle, &paint, FillRule::Winding, Transform::identity(), None);
            }
            continue;
        }

        let mut pb = PathBuilder::new();
        let (x0, y0) = map_pt(pts[0]);
        pb.move_to(x0, y0);
        for &pt in &pts[1..] {
            let (x, y) = map_pt(pt);
            pb.line_to(x, y);
        }
        if *closed {
            pb.close();
        }
        if let Some(path) = pb.finish() {
            pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
        }
    }
}

fn pixmap_to_mask(pixmap: &Pixmap) -> Mask {
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    let mut mask = Mask::new(w, h);
    for (i, px) in pixmap.pixels().iter().enumerate() {
        mask.data[i] = u8::from(px.alpha() > 127);
    }
    mask
}

/// Растеризовать тёмные заливки и штрихи в булеву маску (учитывает `fill-rule` и белые вырезы).
pub fn rasterize_dark(shapes: &[Shape], raster_px: usize, pad: usize) -> Result<Mask, PlotError> {
    let dark: Vec<&Shape> = shapes
        .iter()
        .filter(|sh| sh.dark_fill() || sh.dark_stroke())
        .collect();
    if dark.is_empty() {
        return Err(PlotError(
            "Для осевых линий не найдено тёмных заливок/штрихов. Используйте режим «Контур» или чёрно-белую трассировку."
                .into(),
        ));
    }

    let mut all_pts: Vec<Point> = Vec::new();
    let mut max_sw = 0.0f64;
    for sh in &dark {
        if sh.dark_stroke() && sh.stroke_width > max_sw {
            max_sw = sh.stroke_width;
        }
        for (sp, _) in &sh.subpaths {
            all_pts.extend_from_slice(sp);
        }
    }
    let (x0, y0, x1, y1) = bbox_of(&[all_pts])?;
    let (bw, bh) = (x1 - x0, y1 - y0);
    if bw <= 0.0 && bh <= 0.0 && max_sw <= 0.0 {
        return Err(PlotError("Нулевой габарит изображения.".into()));
    }
    let span = bw.max(bh).max(max_sw).max(1e-6);
    let scale = ((raster_px as f64 - 2.0 * pad as f64) / span).max(1e-6);
    let w = ((bw * scale).round() as usize + 2 * pad).max(16);
    let h = ((bh * scale).round() as usize + 2 * pad).max(16);

    let mut pixmap = Pixmap::new(w as u32, h as u32)
        .ok_or_else(|| PlotError("Не удалось выделить буфер растра.".into()))?;
    let pad_f = pad as f64;
    let map_pt = |p: Point| -> (f32, f32) {
        (
            ((p.0 - x0) * scale + pad_f) as f32,
            ((p.1 - y0) * scale + pad_f) as f32,
        )
    };

    for sh in shapes {
        if !(sh.dark_fill() || sh.dark_stroke() || sh.is_knockout) {
            continue;
        }
        let is_erase = sh.is_knockout && !(sh.dark_fill() || sh.dark_stroke());
        let do_fill = sh.dark_fill() || (is_erase && sh.white_fill());
        let do_stroke = sh.dark_stroke() || (is_erase && sh.white_stroke());

        if do_fill {
            draw_fill_on_pixmap(&mut pixmap, sh, is_erase, &map_pt);
        }
        if do_stroke {
            let width_px = (sh.stroke_width * scale).round().max(1.0) as f32;
            draw_stroke_on_pixmap(&mut pixmap, sh, width_px, is_erase, &map_pt);
        }
    }

    let mask = pixmap_to_mask(&pixmap);
    if !mask.any() {
        return Err(PlotError("Тёмные элементы не дали пикселей на растре.".into()));
    }
    Ok(mask)
}

/// Растеризовать тёмные заливки (с вырезами и `fill-rule`) в координатах готового листа.
pub fn rasterize_fills_mm(
    shapes: &[Shape],
    cfg: &Config,
    fit: &FitInfo,
    max_px: usize,
    pad: usize,
) -> (Option<Mask>, f64, Point, usize) {
    if !shapes.iter().any(|sh| sh.dark_fill()) {
        return (None, 1.0, (fit.x_margin, fit.y_margin), pad);
    }
    let wmm = fit.width_mm.max(1e-3);
    let hmm = fit.height_mm.max(1e-3);
    let px_per_mm = ((max_px as f64 - 2.0 * pad as f64) / wmm.max(hmm)).clamp(4.0, 10.0);
    let w = ((wmm * px_per_mm).round() as usize + 2 * pad).max(16);
    let h = ((hmm * px_per_mm).round() as usize + 2 * pad).max(16);

    let Some(mut pixmap) = Pixmap::new(w as u32, h as u32) else {
        return (None, px_per_mm, (fit.x_margin, fit.y_margin), pad);
    };
    let (x0, y0, _, _) = fit.src_bbox;
    let scale_mm = fit.scale;
    let k = (cfg.rotation / 90).rem_euclid(4);
    let pad_f = pad as f64;
    let map_pt = |p: Point| -> (f32, f32) {
        let (rx, ry) = match k {
            1 => (-p.1, p.0),
            2 => (-p.0, -p.1),
            3 => (p.1, -p.0),
            _ => (p.0, p.1),
        };
        (
            ((rx - x0) * scale_mm * px_per_mm + pad_f) as f32,
            ((ry - y0) * scale_mm * px_per_mm + pad_f) as f32,
        )
    };

    for sh in shapes {
        let is_erase = sh.is_knockout && !sh.dark_fill() && sh.white_fill();
        if !(sh.dark_fill() || is_erase) {
            continue;
        }
        draw_fill_on_pixmap(&mut pixmap, sh, is_erase, &map_pt);
    }

    (
        Some(pixmap_to_mask(&pixmap)),
        px_per_mm,
        (fit.x_margin, fit.y_margin),
        pad,
    )
}

// ------------------------------------------------------------------ Геометрия и сортировка

pub fn rotate_paths(paths: &[Vec<Point>], angle: i32) -> Vec<Vec<Point>> {
    let k = (angle / 90).rem_euclid(4);
    if k == 0 {
        return paths.to_vec();
    }
    paths
        .iter()
        .map(|p| {
            p.iter()
                .map(|&(x, y)| match k {
                    1 => (-y, x),
                    2 => (-x, -y),
                    _ => (y, -x),
                })
                .collect()
        })
        .collect()
}

pub fn fit_paths(paths: &[Vec<Point>], cfg: &Config) -> Result<(Vec<Vec<Point>>, FitInfo), PlotError> {
    let (x0, y0, x1, y1) = bbox_of(paths)?;
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 && h <= 0.0 {
        return Err(PlotError("Нулевая ширина и высота рисунка.".into()));
    }
    let base = match cfg.size_mode.as_str() {
        "width" => {
            if w > 0.0 {
                w
            } else {
                h
            }
        }
        "height" => {
            if h > 0.0 {
                h
            } else {
                w
            }
        }
        _ => w.max(h),
    };
    let scale = cfg.size_mm / base;
    let (wmm, hmm) = (w * scale, h * scale);
    if wmm > cfg.page_w + 1e-6 || hmm > cfg.page_h + 1e-6 {
        return Err(PlotError(format!(
            "Рисунок {wmm:.1} × {hmm:.1} мм не помещается на поле {:.1} × {:.1} мм. Уменьшите размер или выберите другой лист/ориентацию.",
            cfg.page_w, cfg.page_h
        )));
    }
    let ox = (cfg.page_w - wmm) / 2.0;
    let oy = (cfg.page_h - hmm) / 2.0;
    let fitted = paths
        .iter()
        .map(|p| {
            p.iter()
                .map(|&(x, y)| ((x - x0) * scale + ox, (y - y0) * scale + oy))
                .collect()
        })
        .collect();
    let info = FitInfo {
        scale,
        width_mm: wmm,
        height_mm: hmm,
        x_margin: ox,
        y_margin: oy,
        src_bbox: (x0, y0, x1, y1),
    };
    Ok((fitted, info))
}

fn dedupe_eps(points: &[Point], eps: f64) -> Vec<Point> {
    let mut out: Vec<Point> = Vec::with_capacity(points.len());
    for &p in points {
        if out
            .last()
            .is_none_or(|&last| (p.0 - last.0).hypot(p.1 - last.1) > eps)
        {
            out.push(p);
        }
    }
    out
}

pub fn clean_paths(paths: &[Vec<Point>], eps_mm: f64, min_len_mm: f64) -> Vec<Vec<Point>> {
    let mut out = Vec::with_capacity(paths.len());
    for p in paths {
        if p.len() < 2 {
            continue;
        }
        if p.len() == 2 && p[0] == p[1] {
            out.push(p.clone());
            continue;
        }
        let dedup = dedupe_eps(p, 1e-9);
        if dedup.len() < 2 {
            continue;
        }
        let len: f64 = dedup
            .windows(2)
            .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
            .sum();
        if len < min_len_mm {
            continue;
        }
        let simp = if eps_mm > 0.0 {
            skelvec::rdp(&dedup, eps_mm)
        } else {
            dedup
        };
        let simp = dedupe_eps(&simp, 1e-9);
        if simp.len() >= 2 {
            out.push(simp);
        }
    }
    out
}

/// Жадный порядок «ближайший конец» для сокращения переездов без пера.
pub fn order_strokes(paths: Vec<Vec<Point>>, start: Point) -> Vec<Vec<Point>> {
    let n = paths.len();
    if n <= 1 || n > 25000 {
        return paths;
    }
    let starts: Vec<Point> = paths.iter().map(|p| p[0]).collect();
    let ends: Vec<Point> = paths.iter().map(|p| *p.last().unwrap()).collect();
    let mut alive = vec![true; n];
    let mut paths_opt: Vec<Option<Vec<Point>>> = paths.into_iter().map(Some).collect();
    let (mut cx, mut cy) = start;
    let mut ordered = Vec::with_capacity(n);

    for _ in 0..n {
        let mut best_d = f64::INFINITY;
        let mut best_idx = 0usize;
        let mut best_rev = false;
        for i in 0..n {
            if !alive[i] {
                continue;
            }
            let s = starts[i];
            let d0 = (s.0 - cx) * (s.0 - cx) + (s.1 - cy) * (s.1 - cy);
            if d0 < best_d {
                best_d = d0;
                best_idx = i;
                best_rev = false;
            }
            let e = ends[i];
            let d1 = (e.0 - cx) * (e.0 - cx) + (e.1 - cy) * (e.1 - cy);
            if d1 < best_d {
                best_d = d1;
                best_idx = i;
                best_rev = true;
            }
        }
        alive[best_idx] = false;
        let mut stroke = paths_opt[best_idx].take().unwrap();
        if best_rev {
            stroke.reverse();
        }
        let last = *stroke.last().unwrap();
        cx = last.0;
        cy = last.1;
        ordered.push(stroke);
    }
    ordered
}

pub fn compute_stats(paths: &[Vec<Point>], cfg: &Config) -> Stats {
    let mut ink = 0.0;
    let mut travel = 0.0;
    let mut vertices = 0usize;
    let mut prev = (cfg.page_w / 2.0, cfg.page_h);
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;

    for p in paths {
        vertices += p.len();
        ink += p
            .windows(2)
            .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
            .sum::<f64>();
        travel += (p[0].0 - prev.0).hypot(p[0].1 - prev.1);
        prev = *p.last().unwrap();
        for &(x, y) in p {
            if x < x0 {
                x0 = x;
            }
            if y < y0 {
                y0 = y;
            }
            if x > x1 {
                x1 = x;
            }
            if y > y1 {
                y1 = y;
            }
        }
    }
    if !x0.is_finite() {
        x0 = 0.0;
        y0 = 0.0;
        x1 = 0.0;
        y1 = 0.0;
    }
    let time_xy = if cfg.feed_xy > 0.0 {
        (ink + travel) / cfg.feed_xy
    } else {
        0.0
    };
    let time_z = if cfg.feed_z > 0.0 {
        (paths.len() as f64) * ((cfg.pen_down - cfg.pen_up).abs() * 2.0) / cfg.feed_z
    } else {
        0.0
    };
    Stats {
        strokes: paths.len(),
        vertices,
        ink_mm: ink,
        travel_mm: travel,
        time_xy_min: time_xy,
        time_z_min: time_z,
        bbox: (x0, y0, x1, y1),
        width_mm: x1 - x0,
        height_mm: y1 - y0,
    }
}

// ------------------------------------------------------------------ G-code

pub fn fmt_num_clean(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        let s = format!("{v:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

fn fmt_feed(v: f64) -> String {
    if (v - v.round()).abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v:.3}")
    }
}

fn fmt_coord(v: f64) -> String {
    let clean = if v.abs() < 0.0005 { 0.0 } else { v };
    format!("{clean:.3}")
}

fn fmt_z(v: f64) -> String {
    if v.abs() < 1e-12 {
        return "0.00".into();
    }
    let s = format!("{v:.4}");
    let (int_part, frac_raw) = s.split_once('.').unwrap_or((&s, "00"));
    let mut frac = frac_raw.trim_end_matches('0').to_string();
    while frac.len() < 2 {
        frac.push('0');
    }
    format!("{int_part}.{frac}")
}

pub fn render_gcode(
    paths: &[Vec<Point>],
    cfg: &Config,
    stats: &Stats,
    source: &str,
    y_flip: bool,
    warnings: &[String],
) -> String {
    let ty = |y: f64| -> f64 {
        if y_flip {
            cfg.page_h - y
        } else {
            y
        }
    };
    let fx = fmt_feed(cfg.feed_xy);
    let fz = fmt_feed(cfg.feed_z);
    let z_up = fmt_z(cfg.pen_up);
    let z_dn = fmt_z(cfg.pen_down);
    let clean_src = source.replace(['\r', '\n'], " ");

    let mut lines: Vec<String> = Vec::with_capacity(stats.vertices + stats.strokes * 3 + 20);
    lines.push("; SVG2GCode — G-code для плоттера с ручкой".into());
    lines.push(format!("; source: {clean_src}"));
    lines.push(format!(
        "; mode: {}{}",
        cfg.mode,
        if cfg.mode == "centerline" {
            " (осевые линии)"
        } else {
            " (контур)"
        }
    ));
    if cfg.mode == "contour" && cfg.fill_mode != "none" {
        lines.push(format!(
            "; fill: {} (step {} mm, angle {} deg, inset {} mm)",
            cfg.fill_mode,
            fmt_num_clean(cfg.fill_step_mm),
            fmt_num_clean(cfg.fill_angle),
            fmt_num_clean(cfg.fill_inset_mm)
        ));
    }
    lines.push(format!(
        "; art: {:.3} x {:.3} mm, page {:.1} x {:.1} mm, rotation {} deg",
        stats.width_mm, stats.height_mm, cfg.page_w, cfg.page_h, cfg.rotation
    ));
    lines.push(format!(
        "; strokes: {}, vertices: {}, line: {:.2} m",
        stats.strokes,
        stats.vertices,
        stats.ink_mm / 1000.0
    ));
    lines.push(format!(
        "; coords: {}",
        if y_flip {
            "origin bottom-left, Y up (yflip)"
        } else {
            "origin top-left, Y down (SVG)"
        }
    ));
    lines.push(format!(
        "; feed XY {fx} mm/min, feed Z {fz} mm/min, pen up Z {}, down Z {}",
        fmt_num_clean(cfg.pen_up),
        fmt_num_clean(cfg.pen_down)
    ));
    lines.push(format!(
        "; return_home: {}",
        if cfg.return_home { "yes" } else { "no" }
    ));

    for w in warnings {
        for wline in w.lines() {
            let trimmed = wline.trim();
            if !trimmed.is_empty() {
                lines.push(format!("; warning: {trimmed}"));
            }
        }
    }

    lines.push("G21 ; мм".into());
    lines.push("G90 ; абсолютные координаты".into());
    lines.push(format!("G0 Z{z_up} F{fz} ; перо поднято"));

    for p in paths {
        if p.len() < 2 {
            continue;
        }
        lines.push(format!(
            "G0 X{} Y{} F{fx}",
            fmt_coord(p[0].0),
            fmt_coord(ty(p[0].1))
        ));
        lines.push(format!("G1 Z{z_dn} F{fz} ; перо опущено"));
        for &(x, y) in &p[1..] {
            lines.push(format!("G1 X{} Y{} F{fx}", fmt_coord(x), fmt_coord(ty(y))));
        }
        lines.push(format!("G0 Z{z_up} F{fz} ; перо поднято"));
    }

    lines.push(format!("G0 Z{z_up} F{fz}"));
    if cfg.return_home {
        lines.push(format!("G0 X0.000 Y0.000 F{fx} ; return to origin"));
    }
    lines.push("M2".into());
    let mut out = lines.join("\n");
    out.push('\n');
    out
}

/// Проверка структуры и границ G-code; возвращает список обнаруженных проблем.
pub fn check_gcode(text: &str, cfg: &Config) -> Vec<String> {
    let mut problems = Vec::new();
    let lines: Vec<&str> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .collect();
    if lines.is_empty() || !lines.last().unwrap().starts_with("M2") {
        problems.push("нет M2 в конце".into());
    }

    let mut pen_up = true;
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    let mut has_g21 = false;
    let mut has_g90 = false;
    let z_tol = 1e-4;

    if !cfg.pen_up.is_finite() || !cfg.pen_down.is_finite() {
        problems.push("неконечное значение Z в конфигурации".into());
    }
    if !cfg.page_w.is_finite() || !cfg.page_h.is_finite() {
        problems.push("неконечный размер поля в конфигурации".into());
    }

    for ln in lines {
        let code = ln.split(';').next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        let low = code.to_ascii_lowercase();
        if low.contains("nan") || low.contains("inf") {
            problems.push(format!("недопустимое число (NaN/Inf): {code}"));
            continue;
        }
        let mut toks = code.split_whitespace();
        let Some(cmd) = toks.next() else {
            continue;
        };
        if cmd == "G21" {
            has_g21 = true;
            continue;
        }
        if cmd == "G90" {
            has_g90 = true;
            continue;
        }
        if cmd == "M2" {
            continue;
        }

        let mut x_val: Option<f64> = None;
        let mut y_val: Option<f64> = None;
        let mut z_val: Option<f64> = None;
        for tok in toks {
            let Some(first) = tok.chars().next() else {
                continue;
            };
            let rest = &tok[first.len_utf8()..];
            match first.to_ascii_uppercase() {
                'X' => x_val = rest.parse::<f64>().ok(),
                'Y' => y_val = rest.parse::<f64>().ok(),
                'Z' => z_val = rest.parse::<f64>().ok(),
                _ => {}
            }
        }

        if let Some(z) = z_val {
            if x_val.is_none() && y_val.is_none() {
                if !z.is_finite() {
                    problems.push(format!("недопустимый Z={z}"));
                } else if (z - cfg.pen_down).abs() < z_tol {
                    if !pen_up {
                        problems.push("перо опущено дважды подряд".into());
                    }
                    pen_up = false;
                } else if (z - cfg.pen_up).abs() < z_tol {
                    pen_up = true;
                } else {
                    problems.push(format!("недопустимый Z={z}"));
                }
                continue;
            }
        }

        if let (Some(x), Some(y)) = (x_val, y_val) {
            xs.push(x);
            ys.push(y);
            if cmd == "G0" && !pen_up {
                problems.push("переезд G0 при опущенном пере".into());
            } else if cmd == "G1" && pen_up {
                problems.push("рисование G1 при поднятом пере".into());
            }
        }
    }

    if !has_g21 {
        problems.push("нет G21".into());
    }
    if !has_g90 {
        problems.push("нет G90".into());
    }
    if !xs.is_empty() {
        let min_x = xs.iter().copied().fold(f64::INFINITY, f64::min);
        let max_x = xs.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if min_x < -1e-6 || max_x > cfg.page_w + 1e-6 {
            problems.push(format!("X вне поля: {min_x:.3}..{max_x:.3}"));
        }
    }
    if !ys.is_empty() {
        let min_y = ys.iter().copied().fold(f64::INFINITY, f64::min);
        let max_y = ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        if min_y < -1e-6 || max_y > cfg.page_h + 1e-6 {
            problems.push(format!("Y вне поля: {min_y:.3}..{max_y:.3}"));
        }
    }
    problems
}

// ------------------------------------------------------------------ Растровый предпросмотр (PNG + тесты)

/// Серое изображение (1 байт на пиксель, `0` = чёрный, `255` = белый).
#[derive(Clone, Debug)]
pub struct GrayImage {
    pub width: usize,
    pub height: usize,
    pub pixels: Vec<u8>,
}

impl GrayImage {
    pub fn save_png(&self, path: &Path) -> Result<(), String> {
        let file = std::fs::File::create(path)
            .map_err(|e| format!("Не удалось создать PNG {}: {e}", path.display()))?;
        let w = std::io::BufWriter::new(file);
        let mut encoder = png::Encoder::new(w, self.width as u32, self.height as u32);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("Ошибка заголовка PNG: {e}"))?;
        writer
            .write_image_data(&self.pixels)
            .map_err(|e| format!("Ошибка записи PNG: {e}"))?;
        Ok(())
    }
}

pub fn render_preview(
    paths: &[Vec<Point>],
    cfg: &Config,
    max_w: usize,
    max_h: usize,
    pen_mm: f64,
) -> GrayImage {
    let ds = (max_w as f64 / cfg.page_w).min(max_h as f64 / cfg.page_h);
    let w = ((cfg.page_w * ds).round() as usize).max(60);
    let h = ((cfg.page_h * ds).round() as usize).max(60);
    let mut pixmap = Pixmap::new(w as u32, h as u32).unwrap();
    pixmap.fill(Color::WHITE);

    draw_rect_outline(&mut pixmap, 0.0, 0.0, (w - 1) as f32, (h - 1) as f32, 190);
    draw_paths_on_preview(&mut pixmap, paths, 0.0, 0.0, ds, pen_mm, w, h);
    pixmap_to_gray(&pixmap)
}

#[allow(clippy::too_many_arguments)]
pub fn render_preview_view(
    paths: &[Vec<Point>],
    cfg: &Config,
    view_w: usize,
    view_h: usize,
    zoom: f64,
    pan_mm: Point,
    pad_px: usize,
    pen_mm: f64,
) -> GrayImage {
    let vw = view_w.max(50);
    let vh = view_h.max(50);
    let zoom = zoom.clamp(0.25, 32.0);
    let fit_w = (vw as f64 - 2.0 * pad_px as f64).max(40.0);
    let fit_h = (vh as f64 - 2.0 * pad_px as f64).max(40.0);
    let base_ds = (fit_w / cfg.page_w).min(fit_h / cfg.page_h);
    let ds = base_ds * zoom;
    let cx_mm = cfg.page_w / 2.0 + pan_mm.0;
    let cy_mm = cfg.page_h / 2.0 + pan_mm.1;
    let ox = vw as f64 / 2.0 - cx_mm * ds;
    let oy = vh as f64 / 2.0 - cy_mm * ds;

    let mut pixmap = Pixmap::new(vw as u32, vh as u32).unwrap();
    pixmap.fill(Color::from_rgba8(226, 226, 226, 255));

    let px0 = ox as f32;
    let py0 = oy as f32;
    let px1 = (ox + cfg.page_w * ds) as f32;
    let py1 = (oy + cfg.page_h * ds) as f32;
    let sh = 5.0f32;

    if let Some(sh_rect) = Rect::from_ltrb(px0 + sh, py0 + sh, px1 + sh, py1 + sh) {
        let mut p = Paint::default();
        p.set_color_rgba8(203, 203, 203, 255);
        pixmap.fill_rect(sh_rect, &p, Transform::identity(), None);
    }
    if let Some(page_rect) = Rect::from_ltrb(px0, py0, px1, py1) {
        let mut p = Paint::default();
        p.set_color(Color::WHITE);
        pixmap.fill_rect(page_rect, &p, Transform::identity(), None);
    }
    draw_rect_outline(&mut pixmap, px0, py0, px1, py1, 190);
    draw_paths_on_preview(&mut pixmap, paths, ox, oy, ds, pen_mm, vw, vh);
    pixmap_to_gray(&pixmap)
}

fn draw_rect_outline(pixmap: &mut Pixmap, x0: f32, y0: f32, x1: f32, y1: f32, gray: u8) {
    let mut pb = PathBuilder::new();
    pb.move_to(x0, y0);
    pb.line_to(x1, y0);
    pb.line_to(x1, y1);
    pb.line_to(x0, y1);
    pb.close();
    if let Some(path) = pb.finish() {
        let mut paint = Paint::default();
        paint.set_color_rgba8(gray, gray, gray, 255);
        let stroke = Stroke {
            width: 1.0,
            ..Stroke::default()
        };
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_paths_on_preview(
    pixmap: &mut Pixmap,
    paths: &[Vec<Point>],
    ox: f64,
    oy: f64,
    ds: f64,
    pen_mm: f64,
    view_w: usize,
    view_h: usize,
) {
    if paths.is_empty() {
        return;
    }
    let w = (pen_mm * ds).round().max(1.0) as f32;
    let r = (w / 2.0).max(1.0);
    let margin_mm = (w as f64 + 4.0) / ds.max(1e-9);
    let vx0 = -ox / ds - margin_mm;
    let vy0 = -oy / ds - margin_mm;
    let vx1 = (view_w as f64 - ox) / ds + margin_mm;
    let vy1 = (view_h as f64 - oy) / ds + margin_mm;

    let mut paint = Paint::default();
    paint.set_color(Color::BLACK);
    paint.anti_alias = true;
    let stroke = Stroke {
        width: w,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Stroke::default()
    };

    for p in paths {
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
            let sx = (ox + p[0].0 * ds) as f32;
            let sy = (oy + p[0].1 * ds) as f32;
            if let Some(circle) = PathBuilder::from_circle(sx, sy, r) {
                pixmap.fill_path(&circle, &paint, FillRule::Winding, Transform::identity(), None);
            }
        } else {
            let mut pb = PathBuilder::new();
            pb.move_to((ox + p[0].0 * ds) as f32, (oy + p[0].1 * ds) as f32);
            for &(x, y) in &p[1..] {
                pb.line_to((ox + x * ds) as f32, (oy + y * ds) as f32);
            }
            if let Some(path) = pb.finish() {
                pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
            }
        }
    }
}

fn pixmap_to_gray(pixmap: &Pixmap) -> GrayImage {
    let w = pixmap.width() as usize;
    let h = pixmap.height() as usize;
    let pixels = pixmap.pixels().iter().map(|px| px.red()).collect();
    GrayImage {
        width: w,
        height: h,
        pixels,
    }
}
