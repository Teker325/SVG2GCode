//! Локализация интерфейса SVG2GCode (русский и английский языки).

use std::collections::HashSet;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub const SUPPORTED_LANGS: [&str; 2] = ["ru", "en"];

const RU_STRINGS: &[(&str, &str)] = &[
    ("win_title", "SVG2GCode {version} — SVG в G-code для плоттера"),
    ("hdr_sub", "SVG → G-code для плоттера с ручкой"),
    ("hdr_tags", "A4  •  поворот 90°  •  масштаб без искажений"),
    ("status_idle", "Откройте SVG-файл, чтобы начать"),
    ("status_busy", "Пересчёт…"),
    ("status_ready", "Готово — можно сохранять G-code"),
    ("status_saved", "Сохранено: {files}"),
    ("btn_save", "Сохранить G-code…"),
    ("btn_open", "Открыть SVG…"),
    ("btn_fit", "Вписать"),
    ("file_none", "файл не выбран"),
    ("file_none_cap", "Файл не выбран"),
    ("preview_title", "Предпросмотр"),
    ("page_info", "поле {w} × {h} мм"),
    ("canvas_empty_title", "Откройте SVG-файл"),
    ("canvas_empty_hint", "Нажмите «Открыть SVG…», перетащите файл в окно или нажмите Ctrl+O"),
    ("preview_err", "Ошибка предпросмотра: {err}"),
    ("card_file", "1 · Файл SVG"),
    ("card_mode", "2 · Режим векторизации"),
    ("mode_contour", "Контур (линии из SVG)"),
    ("mode_centerline", "Осевые линии (ч/б трассировка)"),
    (
        "hint_contour",
        "Рисует линии из самого SVG: подходит для обычных контурных рисунков, надписей в кривых и трассированных заливок.",
    ),
    (
        "hint_centerline",
        "Растеризует чёрно-белую трассировку и строит скелет — один штрих вместо двойной обводки. Тонкая штриховка и мелкие детали могут теряться.",
    ),
    ("lbl_fill", "Заливка"),
    ("fill_none", "Нет (только контур)"),
    ("fill_hatch", "Штриховка зигзагом"),
    ("fill_cross", "Перекрёстная штриховка"),
    ("fill_concentric", "Концентрическая («луковица»)"),
    ("lbl_fill_step", "Шаг, мм"),
    ("lbl_fill_angle", "Угол, °"),
    ("lbl_fill_inset", "Отступ"),
    ("card_size", "3 · Размер и поворот"),
    ("lbl_size", "Размер, мм"),
    ("size_long", "длинная сторона"),
    ("size_height", "высота"),
    ("size_width", "ширина"),
    ("lbl_rotation", "Поворот"),
    ("lbl_clockwise", "по часовой"),
    ("card_page", "4 · Поле / лист"),
    ("lbl_preset", "Пресет"),
    ("preset_plotter", "Плоттер 203 × 282 мм"),
    ("preset_a4p", "A4 книжная 210 × 297 мм"),
    ("preset_a4l", "A4 альбомная 297 × 210 мм"),
    ("preset_custom", "Пользовательский"),
    ("lbl_width", "Ширина, мм"),
    ("lbl_height", "Высота, мм"),
    ("hint_center", "Рисунок по центру; пропорции сохраняются автоматически."),
    ("lbl_y_axis", "Ось Y"),
    ("y_svg", "SVG: Y вниз (по умолчанию)"),
    ("y_grbl", "GRBL: Y вверх (Y-flip)"),
    ("chk_both_y", "Сохранять копию со второй осью Y"),
    ("card_machine", "5 · Настройки станка"),
    ("card_machine_sub", "handwriting-plotter"),
    ("lbl_feed_xy", "Подача XY, мм/мин"),
    ("lbl_feed_z", "Подача Z, мм/мин"),
    ("lbl_pen_down", "Z вниз (перо)"),
    ("lbl_pen_up", "Z вверх"),
    ("chk_return_home", "Возврат в X0 Y0 в конце (перо поднято)"),
    ("card_quality", "6 · Качество и упрощение"),
    ("lbl_eps", "Упрощение, мм"),
    ("lbl_min_len", "Мин. штрих, мм"),
    ("lbl_raster", "Растр осевых, px"),
    ("lbl_long_side", "длинная сторона"),
    ("save_hint", "G0 Z{z_up} вверх, G1 Z{z_dn} вниз • XY F{fxy} / Z F{fz} • {axis}{home} • M2"),
    ("home_tag", " • X0 Y0"),
    ("axis_up", "Y вверх"),
    ("axis_down", "Y вниз"),
    ("axis_copy", " + копия"),
    (
        "stats_fmt",
        "Габарит: {w} × {h} мм   •   {strokes} штрихов   •   {vertices} точек\nЛиния: {ink} м   •   переезды: {travel} м   •   ~{mins} мин",
    ),
    ("update_badge", "Доступна v{latest} · Обновить на GitHub ↗"),
    ("dlg_open_title", "Открыть SVG"),
    ("dlg_svg_files", "SVG-файлы"),
    ("dlg_all_files", "Все файлы"),
    ("dlg_save_title", "Сохранить G-code"),
    ("dlg_gcode_files", "G-code"),
    ("msg_err_title", "Ошибка"),
    ("msg_not_found", "Файл не найден:\n{path}"),
    ("msg_save_err_title", "Ошибка сохранения"),
    ("msg_saved_title", "G-code сохранён"),
    (
        "msg_saved_body",
        "Сохранено:\n{files}\n\nГабарит: {w} × {h} мм, штрихов: {strokes}, линия: {ink} м\nПодача XY {fxy}, Z {fz}; Z вниз {z_dn}, вверх {z_up}.",
    ),
    ("err_field_num", "Поле «{name}»: введите число."),
    ("err_rotation", "Некорректный угол поворота."),
    ("err_raster", "Поле «Растр осевых»: введите целое число."),
    ("err_svg_proc", "Ошибка обработки SVG: {err}"),
    ("err_gcode_check", "Проверка G-code не пройдена: {probs}"),
    ("field_size", "Размер"),
    ("field_page_w", "Ширина поля"),
    ("field_page_h", "Высота поля"),
    ("field_eps", "Упрощение"),
    ("field_min_len", "Мин. штрих"),
    ("field_feed_xy", "Подача XY"),
    ("field_feed_z", "Подача Z"),
    ("field_pen_down", "Z вниз"),
    ("field_pen_up", "Z вверх"),
    ("field_fill_step", "Шаг заливки"),
    ("field_fill_angle", "Угол заливки"),
    ("field_fill_inset", "Отступ заливки"),
];

const EN_STRINGS: &[(&str, &str)] = &[
    ("win_title", "SVG2GCode {version} — SVG to Pen-Plotter G-code"),
    ("hdr_sub", "SVG → G-code for pen plotters"),
    ("hdr_tags", "A4  •  90° rotation  •  aspect-preserving scale"),
    ("status_idle", "Open an SVG file to begin"),
    ("status_busy", "Computing…"),
    ("status_ready", "Ready — you can save G-code"),
    ("status_saved", "Saved: {files}"),
    ("btn_save", "Save G-code…"),
    ("btn_open", "Open SVG…"),
    ("btn_fit", "Fit"),
    ("file_none", "no file selected"),
    ("file_none_cap", "No file selected"),
    ("preview_title", "Preview"),
    ("page_info", "area {w} × {h} mm"),
    ("canvas_empty_title", "Open an SVG file"),
    ("canvas_empty_hint", "Click «Open SVG…», drop a file here, or press Ctrl+O"),
    ("preview_err", "Preview error: {err}"),
    ("card_file", "1 · SVG File"),
    ("card_mode", "2 · Vectorization Mode"),
    ("mode_contour", "Contour (SVG paths)"),
    ("mode_centerline", "Centerline (B&W trace)"),
    (
        "hint_contour",
        "Uses paths directly from the SVG: ideal for line art, outlined text, and traced vector fills.",
    ),
    (
        "hint_centerline",
        "Rasterizes black-and-white artwork and extracts a 1-px skeleton — one stroke instead of double outlines. Very fine hatching may be lost.",
    ),
    ("lbl_fill", "Dark fill"),
    ("fill_none", "None (contour only)"),
    ("fill_hatch", "Zig-zag hatch"),
    ("fill_cross", "Cross-hatch"),
    ("fill_concentric", "Concentric (onion)"),
    ("lbl_fill_step", "Step, mm"),
    ("lbl_fill_angle", "Angle, °"),
    ("lbl_fill_inset", "Inset"),
    ("card_size", "3 · Size & Rotation"),
    ("lbl_size", "Size, mm"),
    ("size_long", "long side"),
    ("size_height", "height"),
    ("size_width", "width"),
    ("lbl_rotation", "Rotation"),
    ("lbl_clockwise", "clockwise"),
    ("card_page", "4 · Work Area / Sheet"),
    ("lbl_preset", "Preset"),
    ("preset_plotter", "Plotter 203 × 282 mm"),
    ("preset_a4p", "A4 portrait 210 × 297 mm"),
    ("preset_a4l", "A4 landscape 297 × 210 mm"),
    ("preset_custom", "Custom"),
    ("lbl_width", "Width, mm"),
    ("lbl_height", "Height, mm"),
    ("hint_center", "Centered automatically; aspect ratio is preserved."),
    ("lbl_y_axis", "Y axis"),
    ("y_svg", "SVG: Y down (default)"),
    ("y_grbl", "GRBL: Y up (Y-flip)"),
    ("chk_both_y", "Also save copy with opposite Y axis"),
    ("card_machine", "5 · Plotter Settings"),
    ("card_machine_sub", "handwriting-plotter"),
    ("lbl_feed_xy", "XY feed, mm/min"),
    ("lbl_feed_z", "Z feed, mm/min"),
    ("lbl_pen_down", "Z down (pen)"),
    ("lbl_pen_up", "Z up"),
    ("chk_return_home", "Return to X0 Y0 at end (pen up)"),
    ("card_quality", "6 · Quality & Simplification"),
    ("lbl_eps", "Simplify, mm"),
    ("lbl_min_len", "Min stroke, mm"),
    ("lbl_raster", "Centerline px"),
    ("lbl_long_side", "long side"),
    ("save_hint", "G0 Z{z_up} up, G1 Z{z_dn} down • XY F{fxy} / Z F{fz} • {axis}{home} • M2"),
    ("home_tag", " • X0 Y0"),
    ("axis_up", "Y up"),
    ("axis_down", "Y down"),
    ("axis_copy", " + copy"),
    (
        "stats_fmt",
        "Size: {w} × {h} mm   •   {strokes} strokes   •   {vertices} vertices\nInk: {ink} m   •   travel: {travel} m   •   ~{mins} min",
    ),
    ("update_badge", "v{latest} available · Update on GitHub ↗"),
    ("dlg_open_title", "Open SVG"),
    ("dlg_svg_files", "SVG files"),
    ("dlg_all_files", "All files"),
    ("dlg_save_title", "Save G-code"),
    ("dlg_gcode_files", "G-code"),
    ("msg_err_title", "Error"),
    ("msg_not_found", "File not found:\n{path}"),
    ("msg_save_err_title", "Save error"),
    ("msg_saved_title", "G-code saved"),
    (
        "msg_saved_body",
        "Saved:\n{files}\n\nSize: {w} × {h} mm, strokes: {strokes}, ink: {ink} m\nFeed XY {fxy}, Z {fz}; Z down {z_dn}, up {z_up}.",
    ),
    ("err_field_num", "Field «{name}»: enter a number."),
    ("err_rotation", "Invalid rotation angle."),
    ("err_raster", "Field «Centerline px»: enter an integer."),
    ("err_svg_proc", "SVG processing error: {err}"),
    ("err_gcode_check", "G-code validation failed: {probs}"),
    ("field_size", "Size"),
    ("field_page_w", "Work area width"),
    ("field_page_h", "Work area height"),
    ("field_eps", "Simplify"),
    ("field_min_len", "Min stroke"),
    ("field_feed_xy", "XY feed"),
    ("field_feed_z", "Z feed"),
    ("field_pen_down", "Z down"),
    ("field_pen_up", "Z up"),
    ("field_fill_step", "Fill step"),
    ("field_fill_angle", "Fill angle"),
    ("field_fill_inset", "Fill inset"),
];

pub fn keys_for(lang: &str) -> HashSet<&'static str> {
    let table = if lang == "en" { EN_STRINGS } else { RU_STRINGS };
    table.iter().map(|&(k, _)| k).collect()
}

pub fn tr_raw(lang: &str, key: &str) -> &'static str {
    let table = if lang == "en" { EN_STRINGS } else { RU_STRINGS };
    if let Some(&(_, v)) = table.iter().find(|&&(k, _)| k == key) {
        return v;
    }
    if let Some(&(_, v)) = RU_STRINGS.iter().find(|&&(k, _)| k == key) {
        return v;
    }
    ""
}

pub fn tr_fmt(lang: &str, key: &str, args: &[(&str, &str)]) -> String {
    let mut s = tr_raw(lang, key).to_string();
    for &(k, v) in args {
        let pat = format!("{{{k}}}");
        s = s.replace(&pat, v);
    }
    s
}

#[derive(Serialize, Deserialize, Default)]
struct SettingsFile {
    lang: Option<String>,
}

fn settings_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        let base = std::env::var_os("APPDATA")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("SVG2GCode").join("settings.json")
    }
    #[cfg(not(target_os = "windows"))]
    {
        let base = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .unwrap_or_else(|| PathBuf::from("."));
        base.join("svg2gcode").join("settings.json")
    }
}

pub fn detect_system_lang() -> &'static str {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(var) {
            let low = val.trim().to_ascii_lowercase();
            if !low.is_empty() {
                if low.starts_with("ru")
                    || low.starts_with("be")
                    || low.starts_with("uk")
                    || low.starts_with("kk")
                {
                    return "ru";
                }
                return "en";
            }
        }
    }
    "ru"
}

pub fn load_lang(override_lang: Option<&str>) -> &'static str {
    if let Some(ov) = override_lang {
        let low = ov.trim().to_ascii_lowercase();
        if low == "en" {
            return "en";
        }
        if low == "ru" {
            return "ru";
        }
    }
    if let Ok(env_l) = std::env::var("SVG2GCODE_LANG") {
        let low = env_l.trim().to_ascii_lowercase();
        if low == "en" {
            return "en";
        }
        if low == "ru" {
            return "ru";
        }
    }
    let path = settings_path();
    if let Ok(text) = std::fs::read_to_string(&path) {
        if let Ok(data) = serde_json::from_str::<SettingsFile>(&text) {
            if let Some(saved) = data.lang {
                let low = saved.trim().to_ascii_lowercase();
                if low == "en" {
                    return "en";
                }
                if low == "ru" {
                    return "ru";
                }
            }
        }
    }
    detect_system_lang()
}

pub fn save_lang(lang: &str) {
    if !SUPPORTED_LANGS.contains(&lang) {
        return;
    }
    let path = settings_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut obj = serde_json::Map::new();
    if let Ok(existing) = std::fs::read_to_string(&path) {
        if let Ok(serde_json::Value::Object(map)) = serde_json::from_str(&existing) {
            obj = map;
        }
    }
    obj.insert("lang".to_string(), serde_json::Value::String(lang.to_string()));
    if let Ok(json) = serde_json::to_string_pretty(&serde_json::Value::Object(obj)) {
        let _ = std::fs::write(&path, json);
    }
}
