"""Локализация интерфейса SVG2GCode (русский и английский языки)."""

from __future__ import annotations

import json
import locale
import os
import sys

SUPPORTED_LANGS = ("ru", "en")

STRINGS: dict[str, dict[str, str]] = {
    "ru": {
        "win_title": "SVG2GCode {version} — SVG в G-code для плоттера",
        "hdr_sub": "SVG → G-code для плоттера с ручкой",
        "hdr_tags": "A4  •  поворот 90°  •  масштаб без искажений",
        "status_idle": "Откройте SVG-файл, чтобы начать",
        "status_busy": "Пересчёт…",
        "status_ready": "Готово — можно сохранять G-code",
        "status_saved": "Сохранено: {files}",
        "btn_save": "Сохранить G-code…",
        "btn_open": "Открыть SVG…",
        "btn_fit": "Вписать",
        "file_none": "файл не выбран",
        "file_none_cap": "Файл не выбран",
        "preview_title": "Предпросмотр",
        "page_info": "поле {w:g} × {h:g} мм",
        "canvas_empty_title": "Откройте SVG-файл",
        "canvas_empty_hint": "Нажмите «Открыть SVG…» или нажмите Ctrl+O",
        "preview_err": "Ошибка предпросмотра: {err}",
        "card_file": "1 · Файл SVG",
        "card_mode": "2 · Режим векторизации",
        "mode_contour": "Контур (линии из SVG)",
        "mode_centerline": "Осевые линии (ч/б трассировка)",
        "hint_contour": (
            "Рисует линии из самого SVG: подходит для обычных контурных рисунков, "
            "надписей в кривых и трассированных заливок."
        ),
        "hint_centerline": (
            "Растеризует чёрно-белую трассировку и строит скелет — один штрих "
            "вместо двойной обводки. Тонкая штриховка и мелкие детали могут теряться."
        ),
        "lbl_fill": "Заливка",
        "fill_none": "Нет (только контур)",
        "fill_hatch": "Штриховка зигзагом",
        "fill_cross": "Перекрёстная штриховка",
        "fill_concentric": "Концентрическая («луковица»)",
        "lbl_fill_step": "Шаг, мм",
        "lbl_fill_angle": "Угол, °",
        "lbl_fill_inset": "Отступ",
        "card_size": "3 · Размер и поворот",
        "lbl_size": "Размер, мм",
        "size_long": "длинная сторона",
        "size_height": "высота",
        "size_width": "ширина",
        "lbl_rotation": "Поворот",
        "lbl_clockwise": "по часовой",
        "card_page": "4 · Поле / лист",
        "lbl_preset": "Пресет",
        "preset_plotter": "Плоттер 203 × 282 мм",
        "preset_a4p": "A4 книжная 210 × 297 мм",
        "preset_a4l": "A4 альбомная 297 × 210 мм",
        "preset_custom": "Пользовательский",
        "lbl_width": "Ширина, мм",
        "lbl_height": "Высота, мм",
        "hint_center": "Рисунок по центру; пропорции сохраняются автоматически.",
        "lbl_y_axis": "Ось Y",
        "y_svg": "SVG: Y вниз (по умолчанию)",
        "y_grbl": "GRBL: Y вверх (Y-flip)",
        "chk_both_y": "Сохранять копию со второй осью Y",
        "card_machine": "5 · Настройки станка",
        "card_machine_sub": "handwriting-plotter",
        "lbl_feed_xy": "Подача XY, мм/мин",
        "lbl_feed_z": "Подача Z, мм/мин",
        "lbl_pen_down": "Z вниз (перо)",
        "lbl_pen_up": "Z вверх",
        "chk_return_home": "Возврат в X0 Y0 в конце (перо поднято)",
        "card_quality": "6 · Качество и упрощение",
        "lbl_eps": "Упрощение, мм",
        "lbl_min_len": "Мин. штрих, мм",
        "lbl_raster": "Растр осевых, px",
        "lbl_long_side": "длинная сторона",
        "save_hint": "G0 Z{z_up} вверх, G1 Z{z_dn} вниз • XY F{fxy} / Z F{fz} • {axis}{home} • M2",
        "home_tag": " • X0 Y0",
        "axis_up": "Y вверх",
        "axis_down": "Y вниз",
        "axis_copy": " + копия",
        "stats_fmt": (
            "Габарит: {w:.1f} × {h:.1f} мм   •   {strokes} штрихов   •   {vertices} точек\n"
            "Линия: {ink:.2f} м   •   переезды: {travel:.2f} м   •   ~{mins:.1f} мин"
        ),
        "update_badge": "Доступна v{latest} · Обновить на GitHub ↗",
        "dlg_open_title": "Открыть SVG",
        "dlg_svg_files": "SVG-файлы",
        "dlg_all_files": "Все файлы",
        "dlg_save_title": "Сохранить G-code",
        "dlg_gcode_files": "G-code",
        "msg_err_title": "Ошибка",
        "msg_not_found": "Файл не найден:\n{path}",
        "msg_save_err_title": "Ошибка сохранения",
        "msg_saved_title": "G-code сохранён",
        "msg_saved_body": (
            "Сохранено:\n{files}\n\n"
            "Габарит: {w:.1f} × {h:.1f} мм, штрихов: {strokes}, линия: {ink:.2f} м\n"
            "Подача XY {fxy:g}, Z {fz:g}; Z вниз {z_dn:g}, вверх {z_up:g}."
        ),
        "err_field_num": "Поле «{name}»: введите число.",
        "err_rotation": "Некорректный угол поворота.",
        "err_raster": "Поле «Растр осевых»: введите целое число.",
        "err_svg_proc": "Ошибка обработки SVG: {err}",
        "err_gcode_check": "Проверка G-code не пройдена: {probs}",
        "field_size": "Размер",
        "field_page_w": "Ширина поля",
        "field_page_h": "Высота поля",
        "field_eps": "Упрощение",
        "field_min_len": "Мин. штрих",
        "field_feed_xy": "Подача XY",
        "field_feed_z": "Подача Z",
        "field_pen_down": "Z вниз",
        "field_pen_up": "Z вверх",
        "field_fill_step": "Шаг заливки",
        "field_fill_angle": "Угол заливки",
        "field_fill_inset": "Отступ заливки",
    },
    "en": {
        "win_title": "SVG2GCode {version} — SVG to Pen-Plotter G-code",
        "hdr_sub": "SVG → G-code for pen plotters",
        "hdr_tags": "A4  •  90° rotation  •  aspect-preserving scale",
        "status_idle": "Open an SVG file to begin",
        "status_busy": "Computing…",
        "status_ready": "Ready — you can save G-code",
        "status_saved": "Saved: {files}",
        "btn_save": "Save G-code…",
        "btn_open": "Open SVG…",
        "btn_fit": "Fit",
        "file_none": "no file selected",
        "file_none_cap": "No file selected",
        "preview_title": "Preview",
        "page_info": "area {w:g} × {h:g} mm",
        "canvas_empty_title": "Open an SVG file",
        "canvas_empty_hint": "Click «Open SVG…» or press Ctrl+O",
        "preview_err": "Preview error: {err}",
        "card_file": "1 · SVG File",
        "card_mode": "2 · Vectorization Mode",
        "mode_contour": "Contour (SVG paths)",
        "mode_centerline": "Centerline (B&W trace)",
        "hint_contour": (
            "Uses paths directly from the SVG: ideal for line art, "
            "outlined text, and traced vector fills."
        ),
        "hint_centerline": (
            "Rasterizes black-and-white artwork and extracts a 1-px skeleton — "
            "one stroke instead of double outlines. Very fine hatching may be lost."
        ),
        "lbl_fill": "Dark fill",
        "fill_none": "None (contour only)",
        "fill_hatch": "Zig-zag hatch",
        "fill_cross": "Cross-hatch",
        "fill_concentric": "Concentric (onion)",
        "lbl_fill_step": "Step, mm",
        "lbl_fill_angle": "Angle, °",
        "lbl_fill_inset": "Inset",
        "card_size": "3 · Size & Rotation",
        "lbl_size": "Size, mm",
        "size_long": "long side",
        "size_height": "height",
        "size_width": "width",
        "lbl_rotation": "Rotation",
        "lbl_clockwise": "clockwise",
        "card_page": "4 · Work Area / Sheet",
        "lbl_preset": "Preset",
        "preset_plotter": "Plotter 203 × 282 mm",
        "preset_a4p": "A4 portrait 210 × 297 mm",
        "preset_a4l": "A4 landscape 297 × 210 mm",
        "preset_custom": "Custom",
        "lbl_width": "Width, mm",
        "lbl_height": "Height, mm",
        "hint_center": "Centered automatically; aspect ratio is preserved.",
        "lbl_y_axis": "Y axis",
        "y_svg": "SVG: Y down (default)",
        "y_grbl": "GRBL: Y up (Y-flip)",
        "chk_both_y": "Also save copy with opposite Y axis",
        "card_machine": "5 · Plotter Settings",
        "card_machine_sub": "handwriting-plotter",
        "lbl_feed_xy": "XY feed, mm/min",
        "lbl_feed_z": "Z feed, mm/min",
        "lbl_pen_down": "Z down (pen)",
        "lbl_pen_up": "Z up",
        "chk_return_home": "Return to X0 Y0 at end (pen up)",
        "card_quality": "6 · Quality & Simplification",
        "lbl_eps": "Simplify, mm",
        "lbl_min_len": "Min stroke, mm",
        "lbl_raster": "Centerline px",
        "lbl_long_side": "long side",
        "save_hint": "G0 Z{z_up} up, G1 Z{z_dn} down • XY F{fxy} / Z F{fz} • {axis}{home} • M2",
        "home_tag": " • X0 Y0",
        "axis_up": "Y up",
        "axis_down": "Y down",
        "axis_copy": " + copy",
        "stats_fmt": (
            "Size: {w:.1f} × {h:.1f} mm   •   {strokes} strokes   •   {vertices} vertices\n"
            "Ink: {ink:.2f} m   •   travel: {travel:.2f} m   •   ~{mins:.1f} min"
        ),
        "update_badge": "v{latest} available · Update on GitHub ↗",
        "dlg_open_title": "Open SVG",
        "dlg_svg_files": "SVG files",
        "dlg_all_files": "All files",
        "dlg_save_title": "Save G-code",
        "dlg_gcode_files": "G-code",
        "msg_err_title": "Error",
        "msg_not_found": "File not found:\n{path}",
        "msg_save_err_title": "Save error",
        "msg_saved_title": "G-code saved",
        "msg_saved_body": (
            "Saved:\n{files}\n\n"
            "Size: {w:.1f} × {h:.1f} mm, strokes: {strokes}, ink: {ink:.2f} m\n"
            "Feed XY {fxy:g}, Z {fz:g}; Z down {z_dn:g}, up {z_up:g}."
        ),
        "err_field_num": "Field «{name}»: enter a number.",
        "err_rotation": "Invalid rotation angle.",
        "err_raster": "Field «Centerline px»: enter an integer.",
        "err_svg_proc": "SVG processing error: {err}",
        "err_gcode_check": "G-code validation failed: {probs}",
        "field_size": "Size",
        "field_page_w": "Work area width",
        "field_page_h": "Work area height",
        "field_eps": "Simplify",
        "field_min_len": "Min stroke",
        "field_feed_xy": "XY feed",
        "field_feed_z": "Z feed",
        "field_pen_down": "Z down",
        "field_pen_up": "Z up",
        "field_fill_step": "Fill step",
        "field_fill_angle": "Fill angle",
        "field_fill_inset": "Fill inset",
    },
}


def tr(lang: str, key: str, **kwargs) -> str:
    table = STRINGS.get(lang, STRINGS["ru"])
    text = table.get(key, STRINGS["ru"].get(key, key))
    return text.format(**kwargs) if kwargs else text


def _settings_path() -> str:
    if sys.platform == "win32":
        base = os.environ.get("APPDATA") or os.path.expanduser("~")
        return os.path.join(base, "SVG2GCode", "settings.json")
    base = os.environ.get("XDG_CONFIG_HOME") or os.path.join(os.path.expanduser("~"), ".config")
    return os.path.join(base, "svg2gcode", "settings.json")


def detect_system_lang() -> str:
    try:
        loc = (locale.getlocale()[0] or "").lower()
    except Exception:
        loc = ""
    if not loc:
        loc = (os.environ.get("LANG") or os.environ.get("LC_ALL") or "").lower()
    if loc.startswith(("ru", "be", "uk", "kk")):
        return "ru"
    return "en" if loc else "ru"


def load_lang(override: str | None = None) -> str:
    if override and override.lower() in SUPPORTED_LANGS:
        return override.lower()
    env_lang = os.environ.get("SVG2GCODE_LANG", "").strip().lower()
    if env_lang in SUPPORTED_LANGS:
        return env_lang
    try:
        p = _settings_path()
        if os.path.isfile(p):
            with open(p, encoding="utf-8") as fh:
                data = json.load(fh)
            saved = str(data.get("lang") or "").strip().lower()
            if saved in SUPPORTED_LANGS:
                return saved
    except Exception:
        pass
    return detect_system_lang()


def save_lang(lang: str) -> None:
    if lang not in SUPPORTED_LANGS:
        return
    try:
        p = _settings_path()
        os.makedirs(os.path.dirname(p), exist_ok=True)
        data = {}
        if os.path.isfile(p):
            try:
                with open(p, encoding="utf-8") as fh:
                    data = json.load(fh)
            except Exception:
                data = {}
        data["lang"] = lang
        with open(p, "w", encoding="utf-8") as fh:
            json.dump(data, fh, ensure_ascii=False, indent=2)
    except Exception:
        pass
