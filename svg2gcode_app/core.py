"""Ядро SVG2GCode: SVG -> полилинии -> масштаб/поворот -> G-code."""

from __future__ import annotations

import math
import os
import re
from dataclasses import dataclass

import numpy as np
from PIL import Image, ImageChops, ImageDraw

from . import fill, geometry, skeleton, skelvec


class PlotError(Exception):
    """Ошибка, понятная пользователю."""


@dataclass
class Config:
    mode: str = "contour"          # contour | centerline
    size_mm: float = 190.0         # размер по выбранной стороне (помещается на 203×282 при любой ориентации)
    size_mode: str = "long"        # long | height | width
    rotation: int = 0              # 0, 90, 180, 270 (по часовой)
    page_w: float = 203.0          # рабочее поле плоттера, мм
    page_h: float = 282.0
    eps_mm: float = 0.10           # упрощение (RDP), мм
    min_len_mm: float = 0.4        # отбрасывать штрихи короче, мм
    raster_px: int = 2200          # длинная сторона растра для осевых линий
    feed_xy: float = 5000.0
    feed_z: float = 8000.0
    pen_down: float = 5.0
    pen_up: float = 0.0
    return_home: bool = True       # возврат пера в X0 Y0 в конце (перо уже поднято)
    fill_mode: str = "none"        # none | hatch | cross | concentric
    fill_step_mm: float = 0.45     # шаг линий/колец заливки, мм
    fill_angle: float = 45.0       # угол штриховки, °
    fill_inset_mm: float = 0.20    # отступ внутрь от контура, мм

    def validate(self):
        if self.mode not in ("contour", "centerline"):
            raise PlotError("Неизвестный режим построения.")
        if not math.isfinite(self.size_mm) or self.size_mm <= 0:
            raise PlotError("Размер должен быть конечным положительным числом.")
        if self.size_mode not in ("long", "height", "width"):
            raise PlotError("Неизвестный способ задания размера.")
        if not isinstance(self.rotation, (int, float)) or not math.isfinite(self.rotation):
            raise PlotError("Поворот должен быть конечным числом, кратным 90°.")
        if abs(self.rotation - round(self.rotation)) > 1e-9 or round(self.rotation) % 90 != 0:
            raise PlotError("Поворот должен быть кратен 90°.")
        if not math.isfinite(self.page_w) or not math.isfinite(self.page_h) or self.page_w <= 0 or self.page_h <= 0:
            raise PlotError("Размеры поля должны быть конечными положительными числами.")
        if not math.isfinite(self.eps_mm) or self.eps_mm < 0:
            raise PlotError("Упрощение должно быть конечным неотрицательным числом.")
        if not math.isfinite(self.min_len_mm) or self.min_len_mm < 0:
            raise PlotError("Минимальная длина штриха должна быть конечным неотрицательным числом.")
        if not isinstance(self.raster_px, (int, float)) or not math.isfinite(self.raster_px):
            raise PlotError("Разрешение для осевых линий должно быть целым числом от 400 до 5000 px.")
        if self.mode == "centerline" and not (400 <= int(self.raster_px) <= 5000):
            raise PlotError("Разрешение для осевых линий: от 400 до 5000 px.")
        if not math.isfinite(self.feed_xy) or not math.isfinite(self.feed_z) or self.feed_xy <= 0 or self.feed_z <= 0:
            raise PlotError("Подачи должны быть конечными положительными числами.")
        if not math.isfinite(self.pen_down) or not math.isfinite(self.pen_up):
            raise PlotError("Значения Z пера должны быть конечными числами.")
        if abs(self.pen_down - self.pen_up) < 1e-4:
            raise PlotError("Z пера вниз и Z пера вверх не должны совпадать (разница ≥ 0.0001 мм).")
        if self.fill_mode not in ("none", "hatch", "cross", "concentric"):
            raise PlotError("Неизвестный режим заливки.")
        if not math.isfinite(self.fill_step_mm) or self.fill_step_mm < 0.05:
            raise PlotError("Шаг заливки должен быть конечным числом ≥ 0.05 мм.")
        if not math.isfinite(self.fill_angle):
            raise PlotError("Угол штриховки должен быть конечным числом.")
        if not math.isfinite(self.fill_inset_mm) or self.fill_inset_mm < 0:
            raise PlotError("Отступ заливки должен быть конечным неотрицательным числом.")


@dataclass
class Plan:
    paths: list[list[tuple[float, float]]]
    cfg: Config
    stats: dict
    warnings: list[str]
    fit: dict
    source: str = ""

    def gcode(self, y_flip=False):
        return render_gcode(self.paths, self.cfg, self.stats, self.source,
                            y_flip=y_flip, warnings=self.warnings)


class Engine:
    """Кэширует разбор SVG и скелет; сбрасывает кэш при изменении файла на диске."""

    def __init__(self):
        self.path = None
        self._mtime_ns = None
        self._file_size = None
        self._shapes = None
        self._warnings = []
        self._center = {}  # raster_px -> (paths, info)
        self._fill_masks = {}  # key -> (mask, px_per_mm, origin_mm, pad)

    def open(self, path, force=False):
        if not path or not os.path.isfile(path):
            raise PlotError("Файл SVG не найден.")
        st = os.stat(path)
        mtime_ns = st.st_mtime_ns
        file_size = st.st_size
        abs_path = os.path.abspath(path)
        if (
            force
            or self.path != abs_path
            or self._mtime_ns != mtime_ns
            or self._file_size != file_size
        ):
            self.path = abs_path
            self._mtime_ns = mtime_ns
            self._file_size = file_size
            self._shapes = None
            self._warnings = []
            self._center = {}
            self._fill_masks = {}

    def _get_shapes(self):
        if self._shapes is None:
            try:
                self._shapes, self._warnings = geometry.extract_svg(self.path)
            except Exception as exc:
                raise PlotError(f"Не удалось прочитать SVG: {exc}") from exc
        return self._shapes, self._warnings

    def _centerline(self, raster_px):
        raster_px = int(raster_px)
        if raster_px in self._center:
            return self._center[raster_px]
        shapes, _warnings = self._get_shapes()
        mask, info = rasterize_dark(shapes, raster_px)
        skel = skeleton.thin(mask)
        spur_px = max(4, int(round(14 * raster_px / 2400.0)))
        chains, n_edges, n_nodes = skelvec.skeleton_to_chains(skel, spur_px=spur_px)
        # скелет даёт (y, x) — переводим в пиксельные координаты (x, y)
        raw = []
        for chain in chains:
            pts = [(float(x) + 0.5, float(y) + 0.5) for y, x in chain]
            if len(pts) < 2:
                continue
            length = sum(math.dist(pts[i], pts[i + 1]) for i in range(len(pts) - 1))
            if length < 4.0:
                continue
            raw.append(pts)
        if not raw:
            raise PlotError("В изображении не найдено линий для построения осевых линий.")
        info = dict(info, nodes=n_nodes, edges=n_edges, chains=len(raw))
        self._center[raster_px] = (raw, info)
        return raw, info

    def compute(self, cfg: Config) -> Plan:
        cfg.validate()
        cfg = Config(**dict(cfg.__dict__))
        if not self.path:
            raise PlotError("Сначала откройте SVG-файл.")
        # Подхватываем правки файла на диске даже без повторного open()
        self.open(self.path)
        shapes, warnings = self._get_shapes()
        if cfg.mode == "contour":
            raw = geometry.contour_paths(shapes)
            if not raw:
                raise PlotError("В SVG не найдено видимых контуров для вывода. "
                                "Проверьте, что это векторный рисунок, а не встроенный растр.")
            src_info = {"mode": "contour", "shape_count": len(raw)}
        else:
            raw, src_info = self._centerline(cfg.raster_px)
            _, warnings = self._get_shapes()

        rotated = rotate_paths(raw, cfg.rotation)
        fitted, fit = fit_paths(rotated, cfg)
        if cfg.mode == "contour" and cfg.fill_mode != "none":
            fill_paths = self._compute_fill_paths(shapes, cfg, fit)
            if fill_paths:
                fitted = fitted + fill_paths
                src_info = dict(src_info, fill_mode=cfg.fill_mode, fill_strokes=len(fill_paths))
        if cfg.mode == "centerline":
            fitted = skelvec.bridge_chains(fitted, tol=0.30, passes=6)
        cleaned = clean_paths(fitted, cfg.eps_mm, cfg.min_len_mm)
        if not cleaned:
            raise PlotError("После упрощения не осталось штрихов. Увеличьте размер "
                            "или уменьшите минимальную длину/упрощение.")
        start_pt = (cfg.page_w / 2.0, cfg.page_h)  # старт: низ по центру (совпадает с compute_stats)
        ordered = order_strokes(cleaned, start_pt)
        stats = compute_stats(ordered, cfg)
        stats.update({"src": src_info})
        return Plan(ordered, cfg, stats, list(warnings), fit, os.path.basename(self.path))

    def _compute_fill_paths(self, shapes, cfg: Config, fit: dict):
        key = (
            int(round(cfg.rotation)) % 360,
            round(fit["width_mm"], 3),
            round(fit["height_mm"], 3),
            round(fit["x_margin"], 3),
            round(fit["y_margin"], 3),
        )
        if key not in self._fill_masks:
            self._fill_masks[key] = rasterize_fills_mm(shapes, cfg, fit)
        mask, px_per_mm, origin_mm, pad = self._fill_masks[key]
        if mask is None or not mask.any():
            return []
        raw_fill = fill.generate_fill_paths(
            mask, px_per_mm, origin_mm, pad,
            cfg.fill_mode, cfg.fill_step_mm, cfg.fill_angle, cfg.fill_inset_mm,
        )
        # Подрезаем возможный микро-выход за границы поля из-за округления пикселей
        pw, ph = cfg.page_w, cfg.page_h
        clamped = []
        for p in raw_fill:
            if len(p) < 2:
                continue
            clamped.append([(min(pw, max(0.0, x)), min(ph, max(0.0, y))) for x, y in p])
        return clamped


# ------------------------------------------------------------------ растеризация


def _bbox_of(paths):
    xs = [x for p in paths for x, _ in p]
    ys = [y for p in paths for _, y in p]
    if not xs:
        raise PlotError("В SVG не найдено геометрии.")
    return min(xs), min(ys), max(xs), max(ys)


def _rasterize_nonzero_polygon(subpaths_px, W, H):
    """Точная заливка по правилу nonzero на плотном bbox без полноразмерных буферов."""
    all_x = [x for pts in subpaths_px if len(pts) >= 3 for x, _ in pts]
    all_y = [y for pts in subpaths_px if len(pts) >= 3 for _, y in pts]
    if not all_x:
        return None
    y_min = max(0, int(math.floor(min(all_y))))
    y_max = min(H - 1, int(math.ceil(max(all_y))))
    if y_min > y_max:
        return None
    x_min = max(0, int(math.floor(min(all_x))))
    x_max = min(W - 1, int(math.ceil(max(all_x))))
    if x_min > x_max:
        return None

    # Собираем рёбра, пересекающие хотя бы одну строку
    crossings = {}
    for pts in subpaths_px:
        if len(pts) < 3:
            continue
        ring = pts if pts[0] == pts[-1] else pts + [pts[0]]
        for i in range(len(ring) - 1):
            x0, y0 = ring[i]
            x1, y1 = ring[i + 1]
            if y0 == y1:
                continue
            if y1 > y0:
                direction = 1
                ylo, yhi = y0, y1
            else:
                direction = -1
                ylo, yhi = y1, y0
            sy0 = max(y_min, int(math.ceil(ylo - 0.5)))
            sy1 = min(y_max, int(math.floor(yhi - 0.5)))
            if sy0 > sy1:
                continue
            inv_dy = (x1 - x0) / (y1 - y0)
            for y in range(sy0, sy1 + 1):
                yc = y + 0.5
                if ylo <= yc < yhi:
                    xc = x0 + (yc - y0) * inv_dy
                    crossings.setdefault(y, []).append((xc, direction))

    if not crossings:
        return None
    out = np.zeros((H, W), dtype=bool)
    for y, row in crossings.items():
        row.sort(key=lambda item: item[0])
        wind = 0
        start_x = None
        for xc, direction in row:
            prev = wind
            wind += direction
            if prev == 0 and wind != 0:
                start_x = xc
            elif prev != 0 and wind == 0 and start_x is not None:
                sx = max(0, int(math.ceil(start_x - 0.5)))
                ex = min(W, int(math.floor(xc - 0.5)) + 1)
                if ex > sx:
                    out[y, sx:ex] = True
                start_x = None
    return out


def _draw_subpaths_evenodd(arr, subpaths_px, value):
    """Заливка evenodd в буфер bool с аллокацией только по bbox фигуры."""
    H, W = arr.shape
    all_x = [x for pts in subpaths_px if len(pts) >= 3 for x, _ in pts]
    all_y = [y for pts in subpaths_px if len(pts) >= 3 for _, y in pts]
    if not all_x:
        return
    x0 = max(0, int(math.floor(min(all_x))) - 1)
    y0 = max(0, int(math.floor(min(all_y))) - 1)
    x1 = min(W, int(math.ceil(max(all_x))) + 2)
    y1 = min(H, int(math.ceil(max(all_y))) + 2)
    bw, bh = x1 - x0, y1 - y0
    if bw <= 0 or bh <= 0:
        return
    shape_mask = Image.new("1", (bw, bh), 0)
    tmp = Image.new("1", (bw, bh), 0)
    dr_tmp = ImageDraw.Draw(tmp)
    for pts in subpaths_px:
        if len(pts) < 3:
            continue
        dr_tmp.rectangle([0, 0, bw, bh], fill=0)
        shifted = [(x - x0, y - y0) for x, y in pts]
        dr_tmp.polygon(shifted, fill=1)
        shape_mask = ImageChops.logical_xor(shape_mask, tmp)
    local_bool = np.asarray(shape_mask, dtype=bool)
    if value:
        arr[y0:y1, x0:x1] |= local_bool
    else:
        arr[y0:y1, x0:x1] &= ~local_bool


def _draw_stroke(mask_img, pts_px, closed, width, fill_val, linecap):
    dr = ImageDraw.Draw(mask_img)
    if len(pts_px) == 2 and pts_px[0] == pts_px[1]:
        cx, cy = pts_px[0]
        r = max(0.5, width / 2.0)
        if linecap == "square":
            dr.rectangle([cx - r, cy - r, cx + r, cy + r], fill=fill_val)
        else:
            dr.ellipse([cx - r, cy - r, cx + r, cy + r], fill=fill_val)
        return
    p = list(pts_px)
    if closed and p[0] != p[-1]:
        p.append(p[0])
    dr.line(p, fill=fill_val, width=width, joint="curve")
    if linecap == "round" and width >= 3:
        r = width / 2.0
        for ex, ey in (p[0], p[-1]):
            dr.ellipse([ex - r, ey - r, ex + r, ey + r], fill=fill_val)


def rasterize_dark(shapes, raster_px, pad=8):
    """Растеризовать тёмные заливки/штрихи в bool-маску (учитывает fill-rule и белые вырезы)."""
    dark = [sh for sh in shapes if sh.dark_fill or sh.dark_stroke]
    if not dark:
        raise PlotError("Для осевых линий не найдено тёмных заливок/штрихов. "
                        "Используйте режим «Контур» или чёрно-белую трассировку.")
    all_pts = [p for sh in dark for sp, _ in sh.subpaths for p in sp]
    x0, y0, x1, y1 = _bbox_of([all_pts])
    bw, bh = x1 - x0, y1 - y0
    max_sw = max((sh.stroke_width for sh in dark if sh.dark_stroke), default=0.0)
    if bw <= 0 and bh <= 0 and max_sw <= 0:
        raise PlotError("Нулевой габарит изображения.")
    span = max(bw, bh, max_sw, 1e-6)
    target = int(raster_px)
    scale = max(1e-6, (target - 2 * pad) / span)
    W = max(16, int(round(bw * scale)) + 2 * pad)
    H = max(16, int(round(bh * scale)) + 2 * pad)

    def px(pts):
        return [((x - x0) * scale + pad, (y - y0) * scale + pad) for x, y in pts]

    arr = np.zeros((H, W), dtype=bool)
    mask_img = Image.fromarray(arr.astype(np.uint8) * 255, mode="L")

    for sh in shapes:
        if not (sh.dark_fill or sh.dark_stroke or sh.is_knockout):
            continue
        is_erase = sh.is_knockout and not (sh.dark_fill or sh.dark_stroke)
        do_fill = sh.dark_fill or (is_erase and sh.white_fill)
        do_stroke = sh.dark_stroke or (is_erase and sh.white_stroke)
        val = 0 if is_erase else 1

        if do_fill:
            subpaths_px = [px(pts) for pts, _closed in sh.subpaths if len(pts) >= 3]
            if subpaths_px:
                cur_arr = np.asarray(mask_img, dtype=bool)
                # numpy view read-only workaround: write to copy only when changed
                work = cur_arr.copy()
                if sh.fill_rule == "evenodd" or len(subpaths_px) == 1:
                    _draw_subpaths_evenodd(work, subpaths_px, bool(val))
                else:
                    nz = _rasterize_nonzero_polygon(subpaths_px, W, H)
                    if nz is not None:
                        if val:
                            work |= nz
                        else:
                            work &= ~nz
                mask_img = Image.fromarray(work.astype(np.uint8) * 255, mode="L")

        if do_stroke:
            width = max(1, int(round(sh.stroke_width * scale)))
            draw_val = 0 if is_erase else 255
            for pts, closed in sh.subpaths:
                if len(pts) < 2:
                    continue
                _draw_stroke(mask_img, px(pts), closed, width, draw_val, sh.stroke_linecap)

    arr = np.asarray(mask_img, dtype=np.uint8) > 127
    if not arr.any():
        raise PlotError("Тёмные элементы не дали пикселей на растре.")
    info = {"raster": (W, H), "px_per_unit": scale, "bbox_units": (x0, y0, x1, y1)}
    return arr, info


def rasterize_fills_mm(shapes, cfg: Config, fit: dict, max_px: int = 1600, pad: int = 8):
    """Растеризовать тёмные заливки (с вырезами и fill-rule) в координатах готового листа."""
    has_dark_fill = any(sh.dark_fill for sh in shapes)
    if not has_dark_fill:
        return None, 1.0, (fit["x_margin"], fit["y_margin"]), pad

    wmm = max(fit["width_mm"], 1e-3)
    hmm = max(fit["height_mm"], 1e-3)
    px_per_mm = min(10.0, max(4.0, (max_px - 2 * pad) / max(wmm, hmm)))
    W = max(16, int(round(wmm * px_per_mm)) + 2 * pad)
    H = max(16, int(round(hmm * px_per_mm)) + 2 * pad)

    x0, y0, _x1, _y1 = fit["src_bbox"]
    scale_mm = fit["scale"]
    k = int(round(cfg.rotation / 90.0)) % 4

    def to_px(pts):
        out = []
        for x, y in pts:
            if k == 1:
                rx, ry = -y, x
            elif k == 2:
                rx, ry = -x, -y
            elif k == 3:
                rx, ry = y, -x
            else:
                rx, ry = x, y
            out.append(((rx - x0) * scale_mm * px_per_mm + pad,
                        (ry - y0) * scale_mm * px_per_mm + pad))
        return out

    work = np.zeros((H, W), dtype=bool)
    for sh in shapes:
        is_erase = sh.is_knockout and not sh.dark_fill and sh.white_fill
        if not (sh.dark_fill or is_erase):
            continue
        subpaths_px = [to_px(pts) for pts, _closed in sh.subpaths if len(pts) >= 3]
        if not subpaths_px:
            continue
        val = not is_erase
        if sh.fill_rule == "evenodd" or len(subpaths_px) == 1:
            _draw_subpaths_evenodd(work, subpaths_px, val)
        else:
            nz = _rasterize_nonzero_polygon(subpaths_px, W, H)
            if nz is not None:
                if val:
                    work |= nz
                else:
                    work &= ~nz
    return work, px_per_mm, (fit["x_margin"], fit["y_margin"]), pad


# ------------------------------------------------------------------ геометрия


def rotate_paths(paths, angle):
    """Поворот по часовой стрелке на 0/90/180/270 (система координат SVG, Y вниз)."""
    k = int(round(angle / 90.0)) % 4
    if k == 0:
        return [list(p) for p in paths]
    out = []
    for p in paths:
        if k == 1:
            out.append([(-y, x) for x, y in p])
        elif k == 2:
            out.append([(-x, -y) for x, y in p])
        else:
            out.append([(y, -x) for x, y in p])
    return out


def fit_paths(paths, cfg):
    x0, y0, x1, y1 = _bbox_of(paths)
    w, h = x1 - x0, y1 - y0
    if w <= 0 and h <= 0:
        raise PlotError("Нулевая ширина и высота рисунка.")
    if cfg.size_mode == "width":
        base = w if w > 0 else h
    elif cfg.size_mode == "height":
        base = h if h > 0 else w
    else:
        base = max(w, h)
    scale = cfg.size_mm / base
    wmm, hmm = w * scale, h * scale
    if wmm > cfg.page_w + 1e-6 or hmm > cfg.page_h + 1e-6:
        raise PlotError(
            f"Рисунок {wmm:.1f} × {hmm:.1f} мм не помещается на поле "
            f"{cfg.page_w:.1f} × {cfg.page_h:.1f} мм. Уменьшите размер или "
            f"выберите другой лист/ориентацию.")
    ox = (cfg.page_w - wmm) / 2.0
    oy = (cfg.page_h - hmm) / 2.0
    fitted = [[((x - x0) * scale + ox, (y - y0) * scale + oy) for x, y in p]
              for p in paths]
    info = {
        "scale": scale, "width_mm": wmm, "height_mm": hmm,
        "x_margin": ox, "y_margin": oy,
        "src_bbox": (x0, y0, x1, y1),
    }
    return fitted, info


def _dedupe(points, eps=1e-9):
    out = []
    for p in points:
        if not out or math.dist(p, out[-1]) > eps:
            out.append(p)
    return out


def clean_paths(paths, eps_mm, min_len_mm):
    out = []
    for p in paths:
        if len(p) < 2:
            continue
        # Явная точка (stroke-linecap round/square): сохраняем как [p0, p0]
        if len(p) == 2 and p[0] == p[1]:
            out.append(list(p))
            continue
        p = _dedupe(p)
        if len(p) < 2:
            continue
        length = sum(math.dist(p[i], p[i + 1]) for i in range(len(p) - 1))
        if length < min_len_mm:
            continue
        r = skelvec.rdp(p, eps_mm) if eps_mm > 0 else p
        r = _dedupe(r)
        if len(r) >= 2:
            out.append(r)
    return out


def order_strokes(paths, start):
    """Жадный порядок «ближайший конец» для сокращения переездов без пера."""
    n = len(paths)
    if n <= 1 or n > 25000:
        return paths
    paths = list(paths)
    starts = np.array([p[0] for p in paths], dtype=float)
    ends = np.array([p[-1] for p in paths], dtype=float)
    sx, sy = starts[:, 0], starts[:, 1]
    ex, ey = ends[:, 0], ends[:, 1]
    alive = np.ones(n, dtype=bool)
    cx, cy = float(start[0]), float(start[1])
    ordered = []
    for _ in range(n):
        d0 = (sx - cx) ** 2 + (sy - cy) ** 2
        d1 = (ex - cx) ** 2 + (ey - cy) ** 2
        d0[~alive] = np.inf
        d1[~alive] = np.inf
        i0 = int(np.argmin(d0))
        i1 = int(np.argmin(d1))
        if d1[i1] < d0[i0]:
            i = i1
            stroke = paths[i][::-1]
        else:
            i = i0
            stroke = paths[i]
        alive[i] = False
        ordered.append(stroke)
        cx, cy = stroke[-1]
    return ordered


def compute_stats(paths, cfg):
    ink = 0.0
    travel = 0.0
    vertices = 0
    prev = (cfg.page_w / 2.0, cfg.page_h)  # старт: низ по центру
    for p in paths:
        vertices += len(p)
        ink += sum(math.dist(p[i], p[i + 1]) for i in range(len(p) - 1))
        travel += math.dist(prev, p[0])
        prev = p[-1]
    xs = [x for p in paths for x, _ in p]
    ys = [y for p in paths for _, y in p]
    bbox = (min(xs), min(ys), max(xs), max(ys))
    time_xy = (ink + travel) / cfg.feed_xy if cfg.feed_xy > 0 else 0.0
    time_z = len(paths) * (abs(cfg.pen_down - cfg.pen_up) * 2.0) / cfg.feed_z if cfg.feed_z > 0 else 0.0
    return {
        "strokes": len(paths),
        "vertices": vertices,
        "ink_mm": ink,
        "travel_mm": travel,
        "time_xy_min": time_xy,
        "time_z_min": time_z,
        "bbox": bbox,
        "width_mm": bbox[2] - bbox[0],
        "height_mm": bbox[3] - bbox[1],
    }


# ------------------------------------------------------------------ G-code


def _fmt_feed(v):
    return str(int(round(v))) if abs(v - round(v)) < 1e-9 else f"{v:.3f}"


def _fmt_coord(v):
    # Исключаем -0.000 на границе поля при y_flip (ложные soft-limits в GRBL)
    return f"{0.0 if abs(v) < 0.0005 else v:.3f}"


def _fmt_z(v):
    if abs(v) < 1e-12:
        return "0.00"
    s = f"{v:.4f}"
    # Сохраняем минимум 2 знака после запятой (0.00, 5.00), не теряя тысячные (1.255, 0.001)
    int_part, frac = s.split(".")
    frac = frac.rstrip("0")
    if len(frac) < 2:
        frac = frac.ljust(2, "0")
    return f"{int_part}.{frac}"


def render_gcode(paths, cfg, stats, source="", y_flip=False, warnings=None):
    def ty(y):
        return (cfg.page_h - y) if y_flip else y

    fx, fz = _fmt_feed(cfg.feed_xy), _fmt_feed(cfg.feed_z)
    z_up, z_dn = _fmt_z(cfg.pen_up), _fmt_z(cfg.pen_down)

    lines = [
        "; SVG2GCode — G-code для плоттера с ручкой",
        f"; source: {str(source).replace(chr(13), ' ').replace(chr(10), ' ')}",
        f"; mode: {cfg.mode}" + (" (осевые линии)" if cfg.mode == "centerline" else " (контур)"),
        *(
            [f"; fill: {cfg.fill_mode} (step {cfg.fill_step_mm:g} mm, angle {cfg.fill_angle:g} deg, inset {cfg.fill_inset_mm:g} mm)"]
            if cfg.mode == "contour" and cfg.fill_mode != "none" else []
        ),
        f"; art: {stats['width_mm']:.3f} x {stats['height_mm']:.3f} mm, "
        f"page {cfg.page_w:.1f} x {cfg.page_h:.1f} mm, rotation {cfg.rotation} deg",
        f"; strokes: {stats['strokes']}, vertices: {stats['vertices']}, "
        f"line: {stats['ink_mm'] / 1000.0:.2f} m",
        f"; coords: {'origin bottom-left, Y up (yflip)' if y_flip else 'origin top-left, Y down (SVG)'}",
        f"; feed XY {fx} mm/min, feed Z {fz} mm/min, "
        f"pen up Z {cfg.pen_up:g}, down Z {cfg.pen_down:g}",
        f"; return_home: {'yes' if cfg.return_home else 'no'}",
    ]
    for w in warnings or []:
        for wline in str(w).splitlines():
            wline = wline.strip()
            if wline:
                lines.append(f"; warning: {wline}")
    lines += [
        "G21 ; мм",
        "G90 ; абсолютные координаты",
        f"G0 Z{z_up} F{fz} ; перо поднято",
    ]
    for p in paths:
        if len(p) < 2:
            continue
        lines.append(f"G0 X{_fmt_coord(p[0][0])} Y{_fmt_coord(ty(p[0][1]))} F{fx}")
        lines.append(f"G1 Z{z_dn} F{fz} ; перо опущено")
        for x, y in p[1:]:
            lines.append(f"G1 X{_fmt_coord(x)} Y{_fmt_coord(ty(y))} F{fx}")
        lines.append(f"G0 Z{z_up} F{fz} ; перо поднято")
    lines.append(f"G0 Z{z_up} F{fz}")
    if cfg.return_home:
        lines.append(f"G0 X0.000 Y0.000 F{fx} ; return to origin")
    lines.append("M2")
    return "\n".join(lines) + "\n"


def check_gcode(text, cfg):
    """Проверка структуры/границ G-code; возвращает список проблем."""
    problems = []
    lines = [ln.strip() for ln in text.splitlines() if ln.strip()]
    if not lines or not lines[-1].startswith("M2"):
        problems.append("нет M2 в конце")
    pen_up = True
    downs = 0
    ups = 0
    xs, ys = [], []
    has_g21 = has_g90 = False
    cmd_re = re.compile(r"([A-Za-z])\s*(-?\d+(?:\.\d+)?)")
    bad_num_re = re.compile(r"[A-Za-z]\s*(?:[-+]?nan|[-+]?inf)\b", re.IGNORECASE)
    z_tol = 1e-4

    if not math.isfinite(cfg.pen_up) or not math.isfinite(cfg.pen_down):
        problems.append("неконечное значение Z в конфигурации")
    if not math.isfinite(cfg.page_w) or not math.isfinite(cfg.page_h):
        problems.append("неконечный размер поля в конфигурации")

    for ln in lines:
        code = ln.split(";", 1)[0].strip()
        if not code:
            continue
        if bad_num_re.search(code):
            problems.append(f"недопустимое число (NaN/Inf): {code}")
            continue
        words = cmd_re.findall(code)
        cmd = code.split()[0]
        if cmd in ("G21", "G90"):
            if cmd == "G21":
                has_g21 = True
            else:
                has_g90 = True
            continue
        if cmd == "M2":
            continue
        vals = {k.upper(): v for k, v in words if k.upper() in ("X", "Y", "Z")}
        if "Z" in vals and "X" not in vals and "Y" not in vals:
            z = float(vals["Z"])
            if not math.isfinite(z):
                problems.append(f"недопустимый Z={vals['Z']}")
            elif abs(z - cfg.pen_down) < z_tol:
                if not pen_up:
                    problems.append("перо опущено дважды подряд")
                pen_up = False
                downs += 1
            elif abs(z - cfg.pen_up) < z_tol:
                pen_up = True
                ups += 1
            else:
                problems.append(f"недопустимый Z={z}")
            continue
        if "X" in vals and "Y" in vals:
            x, y = float(vals["X"]), float(vals["Y"])
            xs.append(x)
            ys.append(y)
            if cmd == "G0 X" or cmd.startswith("G0 X") or cmd == "G0":
                if not pen_up:
                    problems.append("переезд G0 при опущенном пере")
            elif cmd.startswith("G1 X") or cmd == "G1":
                if pen_up:
                    problems.append("рисование G1 при поднятом пере")
    if not has_g21:
        problems.append("нет G21")
    if not has_g90:
        problems.append("нет G90")
    if xs and (min(xs) < -1e-6 or max(xs) > cfg.page_w + 1e-6):
        problems.append(f"X вне поля: {min(xs):.3f}..{max(xs):.3f}")
    if ys and (min(ys) < -1e-6 or max(ys) > cfg.page_h + 1e-6):
        problems.append(f"Y вне поля: {min(ys):.3f}..{max(ys):.3f}")
    return problems


# ------------------------------------------------------------------ превью


def render_preview(paths, cfg, max_w=900, max_h=1200, pen_mm=0.45):
    """Растровый предпросмотр на белом листе (PIL Image, режим L)."""
    ds = min(max_w / cfg.page_w, max_h / cfg.page_h)
    W = max(60, int(round(cfg.page_w * ds)))
    H = max(60, int(round(cfg.page_h * ds)))
    im = Image.new("L", (W, H), 255)
    dr = ImageDraw.Draw(im)
    dr.rectangle([0, 0, W - 1, H - 1], outline=190, width=1)
    if paths:
        w = max(1, int(round(pen_mm * ds)))
        r = max(1.0, w / 2.0)
        for p in paths:
            if len(p) < 2:
                continue
            if len(p) == 2 and p[0] == p[1]:
                cx, cy = p[0][0] * ds, p[0][1] * ds
                dr.ellipse([cx - r, cy - r, cx + r, cy + r], fill=0)
            else:
                dr.line([(x * ds, y * ds) for x, y in p], fill=0, width=w, joint="curve")
    return im


def render_preview_view(paths, cfg, view_w, view_h, zoom=1.0, pan_mm=(0.0, 0.0),
                        pad_px=28, pen_mm=0.45, bg=226, shadow=203):
    """Рендер видимой области предпросмотра с векторным масштабом и сдвигом.

    Возвращает PIL Image размера (view_w, view_h), режим L.
    Координаты экрана:
        sx = view_w / 2 + (x_mm - (page_w / 2 + pan_x)) * ds
        sy = view_h / 2 + (y_mm - (page_h / 2 + pan_y)) * ds
    где ds = base_ds * zoom.
    """
    view_w = max(50, int(view_w))
    view_h = max(50, int(view_h))
    zoom = max(0.25, min(32.0, float(zoom)))
    fit_w = max(40.0, view_w - 2.0 * pad_px)
    fit_h = max(40.0, view_h - 2.0 * pad_px)
    base_ds = min(fit_w / cfg.page_w, fit_h / cfg.page_h)
    ds = base_ds * zoom
    cx_mm = cfg.page_w / 2.0 + float(pan_mm[0])
    cy_mm = cfg.page_h / 2.0 + float(pan_mm[1])
    ox = view_w / 2.0 - cx_mm * ds
    oy = view_h / 2.0 - cy_mm * ds

    im = Image.new("L", (view_w, view_h), bg)
    dr = ImageDraw.Draw(im)

    # Тень и сам лист бумаги
    px0, py0 = ox, oy
    px1, py1 = ox + cfg.page_w * ds, oy + cfg.page_h * ds
    sh = max(4, int(round(5)))
    dr.rectangle([px0 + sh, py0 + sh, px1 + sh, py1 + sh], fill=shadow, outline=shadow)
    dr.rectangle([px0, py0, px1, py1], fill=255, outline=190, width=1)

    if paths:
        w = max(1, int(round(pen_mm * ds)))
        r = max(1.0, w / 2.0)
        # Отсекаем полилинии, полностью лежащие за пределами видимой области
        margin_mm = (w + 4.0) / max(ds, 1e-9)
        vx0 = -ox / ds - margin_mm
        vy0 = -oy / ds - margin_mm
        vx1 = (view_w - ox) / ds + margin_mm
        vy1 = (view_h - oy) / ds + margin_mm
        for p in paths:
            if len(p) < 2:
                continue
            xs = [pt[0] for pt in p]
            ys = [pt[1] for pt in p]
            if max(xs) < vx0 or min(xs) > vx1 or max(ys) < vy0 or min(ys) > vy1:
                continue
            if len(p) == 2 and p[0] == p[1]:
                sx = ox + p[0][0] * ds
                sy = oy + p[0][1] * ds
                dr.ellipse([sx - r, sy - r, sx + r, sy + r], fill=0)
            else:
                pts = [(ox + x * ds, oy + y * ds) for x, y in p]
                dr.line(pts, fill=0, width=w, joint="curve")
    return im


def config_to_dict(cfg: Config):
    return dict(cfg.__dict__)


def config_from_dict(d):
    cfg = Config()
    for k, v in d.items():
        if hasattr(cfg, k):
            setattr(cfg, k, v)
    return cfg
