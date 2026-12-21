"""Извлечение видимой геометрии из SVG (без внешних зависимостей).

Возвращает фигуры, развёрнутые в полилинии и уже с применёнными
преобразованиями (transform). Понимает пути, базовые фигуры, группы,
наследование fill/stroke, CSS-селекторы со специфичностью, <use>/<symbol>,
<switch>, вложенные <svg>, физические единицы/проценты, цвета с альфой,
градиенты (приблизительно), белые вырезы (knockouts) и сжатый формат .svgz.
"""

from __future__ import annotations

import colorsys
import gzip
import math
import re
import xml.etree.ElementTree as ET
import xml.parsers.expat as expat
from dataclasses import dataclass
from typing import Iterable

from PIL import ImageColor

from . import pathparse

NS_XLINK = "{http://www.w3.org/1999/xlink}href"
PRESENTATION = {
    "fill", "stroke", "fill-opacity", "stroke-opacity", "fill-rule",
    "stroke-width", "visibility", "color", "display", "opacity",
    "stroke-linecap", "stroke-linejoin",
}
INHERITED = {
    "fill", "stroke", "fill-opacity", "stroke-opacity", "fill-rule",
    "stroke-width", "visibility", "color", "stroke-linecap", "stroke-linejoin",
}
DEFAULT_STYLE = {
    "fill": "#000000",
    "stroke": "none",
    "fill-opacity": "1",
    "stroke-opacity": "1",
    "fill-rule": "nonzero",
    "stroke-width": "1",
    "visibility": "visible",
    "color": "#000000",
    "stroke-linecap": "butt",
    "stroke-linejoin": "miter",
}
SHAPES = {"path", "rect", "circle", "ellipse", "line", "polyline", "polygon"}
CONTAINERS = {"g", "svg", "a"}
SKIP_TAGS = {
    "defs", "clipPath", "mask", "pattern", "marker", "symbol", "title",
    "desc", "metadata", "style", "script", "filter",
    "linearGradient", "radialGradient", "stop",
}
_TRANSFORM_RE = re.compile(r"([a-zA-Z]+)\s*\(([^)]*)\)")
_NUM_RE = re.compile(r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?")
_LENGTH_RE = re.compile(r"^\s*([-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?)\s*([a-zA-Z%]*)\s*$")
_HEX_RE = re.compile(r"^#([0-9a-fA-F]{3,4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$")
_FUNC_COLOR_RE = re.compile(r"^(rgba?|hsla?)\s*\(([^)]*)\)$", re.IGNORECASE)
_URL_RE = re.compile(r"^url\(\s*['\"]?#([^)'\"\s]+)['\"]?\s*\)", re.IGNORECASE)

_UNIT_TO_PX = {
    "": 1.0,
    "px": 1.0,
    "in": 96.0,
    "cm": 96.0 / 2.54,
    "mm": 96.0 / 25.4,
    "pt": 96.0 / 72.0,
    "pc": 16.0,
}


@dataclass
class Shape:
    subpaths: list[tuple[list[tuple[float, float]], bool]]
    fill: str
    stroke: str
    fill_opacity: float
    stroke_opacity: float
    stroke_width: float
    fill_rule: str = "nonzero"
    stroke_linecap: str = "butt"
    is_knockout: bool = False

    @property
    def fill_visible(self) -> bool:
        return paint_visible(self.fill, self.fill_opacity) and (
            not is_white(self.fill) or self.is_knockout
        )

    @property
    def stroke_visible(self) -> bool:
        return (
            paint_visible(self.stroke, self.stroke_opacity)
            and self.stroke_width > 0
            and (not is_white(self.stroke) or self.is_knockout)
        )

    @property
    def contour_visible(self) -> bool:
        return self.fill_visible or self.stroke_visible

    @property
    def dark_fill(self) -> bool:
        return is_paintable(self.fill, self.fill_opacity) and is_dark(self.fill)

    @property
    def dark_stroke(self) -> bool:
        return (
            is_paintable(self.stroke, self.stroke_opacity)
            and self.stroke_width > 0
            and is_dark(self.stroke)
        )

    @property
    def white_fill(self) -> bool:
        return is_paintable(self.fill, self.fill_opacity) and is_white(self.fill)

    @property
    def white_stroke(self) -> bool:
        return (
            is_paintable(self.stroke, self.stroke_opacity)
            and self.stroke_width > 0
            and is_white(self.stroke)
        )


def local(tag: str) -> str:
    return tag.rsplit("}", 1)[-1] if "}" in tag else tag


def mat_identity():
    return (1.0, 0.0, 0.0, 1.0, 0.0, 0.0)


def mat_mul(m1, m2):
    a1, b1, c1, d1, e1, f1 = m1
    a2, b2, c2, d2, e2, f2 = m2
    return (
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    )


def mat_point(m, p):
    a, b, c, d, e, f = m
    x, y = p
    return (a * x + c * y + e, b * x + d * y + f)


def parse_transform(text: str | None):
    if not text:
        return mat_identity()
    final = mat_identity()
    for name, args in _TRANSFORM_RE.findall(text):
        vals = [float(v) for v in _NUM_RE.findall(args)]
        name = name.lower()
        if name == "matrix" and len(vals) >= 6:
            m = tuple(vals[:6])
        elif name == "translate" and vals:
            m = (1.0, 0.0, 0.0, 1.0, vals[0], vals[1] if len(vals) > 1 else 0.0)
        elif name == "scale" and vals:
            m = (vals[0], 0.0, 0.0, vals[1] if len(vals) > 1 else vals[0], 0.0, 0.0)
        elif name == "rotate" and vals:
            ang = math.radians(vals[0])
            co, si = math.cos(ang), math.sin(ang)
            r = (co, si, -si, co, 0.0, 0.0)
            if len(vals) >= 3:
                cx, cy = vals[1], vals[2]
                t1 = (1.0, 0.0, 0.0, 1.0, cx, cy)
                t2 = (1.0, 0.0, 0.0, 1.0, -cx, -cy)
                m = mat_mul(mat_mul(t1, r), t2)
            else:
                m = r
        elif name == "skewx" and vals:
            m = (1.0, 0.0, math.tan(math.radians(vals[0])), 1.0, 0.0, 0.0)
        elif name == "skewy" and vals:
            m = (1.0, math.tan(math.radians(vals[0])), 0.0, 1.0, 0.0, 0.0)
        else:
            continue
        final = mat_mul(final, m)
    return final


# ------------------------------------------------------------------ CSS


def _parse_decls(text: str) -> tuple[dict[str, str], dict[str, str]]:
    normal: dict[str, str] = {}
    important: dict[str, str] = {}
    for part in text.split(";"):
        if ":" not in part:
            continue
        k, v = part.split(":", 1)
        k = k.strip().lower()
        v = v.strip()
        if not k or not v:
            continue
        if re.search(r"!\s*important\s*$", v, flags=re.IGNORECASE):
            v = re.sub(r"\s*!\s*important\s*$", "", v, flags=re.IGNORECASE).strip()
            if v:
                important[k] = v
        else:
            normal[k] = v
    return normal, important


def _parse_simple_selector(sel: str):
    """Разобрать один простой селектор вида `rect#id.cls1.cls2` или `*`."""
    sel = sel.strip()
    if not sel:
        return None
    # отклоняем неподдерживаемые псевдоселекторы/атрибутные селекторы
    if any(ch in sel for ch in "[]:+~"):
        return None
    tag = None
    m = re.match(r"^([a-zA-Z_*][\w-]*)", sel)
    rest = sel
    if m:
        tag = m.group(1)
        rest = sel[m.end():]
    ids = []
    classes = []
    pos = 0
    while pos < len(rest):
        ch = rest[pos]
        if ch in ".#":
            m2 = re.match(r"([a-zA-Z0-9_-]+)", rest[pos + 1:])
            if not m2:
                return None
            if ch == ".":
                classes.append(m2.group(1))
            else:
                ids.append(m2.group(1))
            pos += 1 + m2.end()
        else:
            return None
    if tag is None and not ids and not classes:
        return None
    return (tag if tag != "*" else None, ids, classes)


def _compile_selector(raw: str):
    """Разобрать селектор (в т.ч. `g.layer path`, `g > path`) -> (parts, spec)."""
    raw = raw.strip()
    if not raw or raw.startswith("@"):
        return None
    tokens = re.findall(r">|[^\s>]+", raw)
    parts = []  # список (combinator, simple_tuple) где combinator None|' '|' >'
    comb = " "
    spec_id = spec_cls = spec_tag = 0
    for tok in tokens:
        if tok == ">":
            comb = ">"
            continue
        simple = _parse_simple_selector(tok)
        if simple is None:
            return None
        tag, ids, classes = simple
        spec_id += len(ids)
        spec_cls += len(classes)
        spec_tag += 1 if tag else 0
        parts.append((comb if parts else None, simple))
        comb = " "
    if not parts:
        return None
    return parts, (spec_id, spec_cls, spec_tag)


def _match_simple(el, simple) -> bool:
    tag, ids, classes = simple
    if tag is not None and local(el.tag).lower() != tag.lower():
        return False
    if ids:
        el_id = el.get("id")
        if not el_id or any(i != el_id for i in ids):
            return False
    if classes:
        el_cls = set((el.get("class") or "").split())
        if any(c not in el_cls for c in classes):
            return False
    return True


def _match_selector(ancestors: list, el, parts) -> bool:
    if not _match_simple(el, parts[-1][1]):
        return False
    if len(parts) == 1:
        return True
    idx = len(ancestors) - 1
    for p_i in range(len(parts) - 2, -1, -1):
        comb = parts[p_i + 1][0]
        target = parts[p_i][1]
        if comb == ">":
            if idx < 0 or not _match_simple(ancestors[idx], target):
                return False
            idx -= 1
        else:
            found = False
            while idx >= 0:
                if _match_simple(ancestors[idx], target):
                    found = True
                    idx -= 1
                    break
                idx -= 1
            if not found:
                return False
    return True


def _iter_css_blocks(text: str):
    """Итератор блоков (selector_text, decl_text), корректно пропускающий @-правила."""
    text = re.sub(r"/\*.*?\*/", "", text, flags=re.S)
    i = 0
    n = len(text)
    while i < n:
        brace = text.find("{", i)
        if brace == -1:
            break
        sel = text[i:brace].strip()
        depth = 1
        j = brace + 1
        while j < n and depth > 0:
            if text[j] == "{":
                depth += 1
            elif text[j] == "}":
                depth -= 1
            j += 1
        body = text[brace + 1:j - 1]
        i = j
        if sel.startswith("@"):
            # @media / @supports / @keyframes — пропускаем вложенные блоки без поломки парсера
            continue
        if sel and body:
            yield sel, body


def _css_rules(root):
    rules = []
    order = 0
    for el in root.iter():
        if local(el.tag) != "style" or not el.text:
            continue
        for sel_group, body in _iter_css_blocks(el.text):
            normal, important = _parse_decls(body)
            if not normal and not important:
                continue
            for sel in sel_group.split(","):
                compiled = _compile_selector(sel)
                if compiled is None:
                    continue
                parts, spec = compiled
                order += 1
                rules.append((spec, order, parts, normal, important))
    return rules


def _css_for(ancestors, el, rules):
    normal_hits = []
    important_hits = []
    for spec, order, parts, normal, important in rules:
        if _match_selector(ancestors, el, parts):
            if normal:
                normal_hits.append((spec, order, normal))
            if important:
                important_hits.append((spec, order, important))
    normal_hits.sort(key=lambda item: (item[0], item[1]))
    important_hits.sort(key=lambda item: (item[0], item[1]))
    out_norm = {}
    out_imp = {}
    for _, _, props in normal_hits:
        out_norm.update(props)
    for _, _, props in important_hits:
        out_imp.update(props)
    return out_norm, out_imp


def _own_props(ancestors, el, rules):
    own = {}
    for k in PRESENTATION:
        v = el.get(k)
        if v is not None:
            own[k] = v
    css_norm, css_imp = _css_for(ancestors, el, rules)
    own.update(css_norm)
    if el.get("style"):
        st_norm, st_imp = _parse_decls(el.get("style"))
        own.update(st_norm)
        own.update(css_imp)
        own.update(st_imp)
    else:
        own.update(css_imp)
    return own


# ------------------------------------------------------------------ числа и цвета


def _float(v, default=0.0):
    try:
        val = float(v)
        return val if math.isfinite(val) else default
    except (TypeError, ValueError):
        return default


def _length(v, default=0.0, percent_base=100.0):
    """Разбор SVG-длины с переводом mm/cm/in/pt/pc/px и процентов."""
    if v is None:
        return default
    m = _LENGTH_RE.match(str(v))
    if not m:
        return default
    val = float(m.group(1))
    if not math.isfinite(val):
        return default
    unit = m.group(2).lower()
    if unit == "%":
        return val * percent_base / 100.0
    factor = _UNIT_TO_PX.get(unit)
    if factor is None:
        return val
    return val * factor


def _parse_alpha_token(tok: str) -> float:
    tok = tok.strip()
    if tok.endswith("%"):
        return max(0.0, min(1.0, float(tok[:-1]) / 100.0))
    return max(0.0, min(1.0, float(tok)))


def _parse_rgb_channel(tok: str) -> int:
    tok = tok.strip()
    if tok.endswith("%"):
        return max(0, min(255, int(round(float(tok[:-1]) * 2.55))))
    return max(0, min(255, int(round(float(tok)))))


def _color_rgba(color: str | None) -> tuple[int, int, int, float] | None:
    if color is None:
        return None
    c = color.strip()
    low = c.lower()
    if not c or low in ("none", "transparent") or low.startswith("url("):
        return None

    m_hex = _HEX_RE.match(c)
    if m_hex:
        h = m_hex.group(1)
        if len(h) == 3:
            r, g, b = (int(ch * 2, 16) for ch in h)
            return (r, g, b, 1.0)
        if len(h) == 4:
            r, g, b, a = (int(ch * 2, 16) for ch in h)
            return (r, g, b, a / 255.0)
        if len(h) == 6:
            return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), 1.0)
        if len(h) == 8:
            return (int(h[0:2], 16), int(h[2:4], 16), int(h[4:6], 16), int(h[6:8], 16) / 255.0)

    m_fn = _FUNC_COLOR_RE.match(c)
    if m_fn:
        fn = m_fn.group(1).lower()
        raw_args = m_fn.group(2).strip()
        alpha = 1.0
        if "/" in raw_args:
            main_part, alpha_part = raw_args.split("/", 1)
            try:
                alpha = _parse_alpha_token(alpha_part)
            except ValueError:
                return None
            parts = [p for p in re.split(r"[\s,]+", main_part.strip()) if p]
        else:
            parts = [p.strip() for p in raw_args.split(",")] if "," in raw_args else raw_args.split()
        try:
            if fn in ("rgb", "rgba"):
                if len(parts) < 3:
                    return None
                r = _parse_rgb_channel(parts[0])
                g = _parse_rgb_channel(parts[1])
                b = _parse_rgb_channel(parts[2])
                if len(parts) >= 4:
                    alpha = _parse_alpha_token(parts[3])
                return (r, g, b, alpha)
            if fn in ("hsl", "hsla"):
                if len(parts) < 3:
                    return None
                h_str = parts[0].strip().lower()
                if h_str.endswith("deg"):
                    h_deg = float(h_str[:-3])
                elif h_str.endswith("rad"):
                    h_deg = math.degrees(float(h_str[:-3]))
                elif h_str.endswith("turn"):
                    h_deg = float(h_str[:-4]) * 360.0
                elif h_str.endswith("grad"):
                    h_deg = float(h_str[:-4]) * 0.9
                else:
                    h_deg = float(h_str)
                s = max(0.0, min(1.0, float(parts[1].rstrip("%")) / 100.0))
                l_val = max(0.0, min(1.0, float(parts[2].rstrip("%")) / 100.0))
                if len(parts) >= 4:
                    alpha = _parse_alpha_token(parts[3])
                rf, gf, bf = colorsys.hls_to_rgb((h_deg % 360.0) / 360.0, l_val, s)
                return (int(round(rf * 255)), int(round(gf * 255)), int(round(bf * 255)), alpha)
        except ValueError:
            return None

    try:
        rgb = ImageColor.getrgb(c)
        if len(rgb) == 4:
            return (rgb[0], rgb[1], rgb[2], rgb[3] / 255.0)
        return (rgb[0], rgb[1], rgb[2], 1.0)
    except Exception:
        return None


def _color_rgb(color: str | None):
    rgba = _color_rgba(color)
    if rgba is None or rgba[3] <= 0.005:
        return None
    return rgba[:3]


def is_paintable(color: str | None, opacity: float) -> bool:
    if opacity <= 0.005 or color is None:
        return False
    c = color.strip().lower()
    if c in ("none", "transparent", ""):
        return False
    if c.startswith("url("):
        return False
    rgba = _color_rgba(color)
    if rgba is None:
        return False
    return (rgba[3] * opacity) > 0.005


def paint_visible(color: str | None, opacity: float) -> bool:
    return is_paintable(color, opacity)


def is_white(color: str | None) -> bool:
    rgb = _color_rgb(color)
    return rgb is not None and min(rgb) >= 250


def is_dark(color: str | None) -> bool:
    rgb = _color_rgb(color)
    if rgb is None:
        return False
    r, g, b = rgb
    lum = 0.299 * r + 0.587 * g + 0.114 * b
    return lum < 160


def _shape_bbox(subpaths):
    xs = [x for pts, _ in subpaths for x, _ in pts]
    ys = [y for pts, _ in subpaths for _, y in pts]
    if not xs:
        return None
    return (min(xs), min(ys), max(xs), max(ys))


def _bboxes_overlap(b1, b2) -> bool:
    return not (b1[2] < b2[0] or b2[2] < b1[0] or b1[3] < b2[1] or b2[3] < b1[1])


# ------------------------------------------------------------------ XML load


def _read_svg_bytes(svg_path: str) -> bytes:
    with open(svg_path, "rb") as fh:
        raw = fh.read()
    if svg_path.lower().endswith(".svgz") or raw[:2] == b"\x1f\x8b":
        raw = gzip.decompress(raw)
    return raw


def _check_xml_safe(raw: bytes):
    """Запрет деклараций <!ENTITY> (защита от Billion Laughs / XXE без сторонних либ)."""
    parser = expat.ParserCreate()
    parser.SetParamEntityParsing(expat.XML_PARAM_ENTITY_PARSING_NEVER)

    def _reject_entity(*_args, **_kwargs):
        raise ValueError("Обнаружены запрещённые XML-сущности (<!ENTITY>).")

    def _reject_external(*_args, **_kwargs):
        return 0

    parser.EntityDeclHandler = _reject_entity
    parser.ExternalEntityRefHandler = _reject_external
    parser.Parse(raw, True)


# ------------------------------------------------------------------ Extractor


def _viewbox_matrix(vb_str: str | None, x: float, y: float, w: float | None, h: float | None,
                    par: str | None = None):
    if not vb_str:
        return (1.0, 0.0, 0.0, 1.0, x, y), None
    nums = [float(v) for v in _NUM_RE.findall(vb_str)]
    if len(nums) != 4 or nums[2] <= 0 or nums[3] <= 0:
        return (1.0, 0.0, 0.0, 1.0, x, y), None
    vx, vy, vw, vh = nums
    if w is None or h is None or w <= 0 or h <= 0:
        return (1.0, 0.0, 0.0, 1.0, x - vx, y - vy), (vw, vh)
    par_tok = (par or "xMidYMid meet").strip().split()
    align = par_tok[0].lower() if par_tok else "xmidymid"
    if align == "none":
        sx, sy = w / vw, h / vh
        tx, ty = x - vx * sx, y - vy * sy
    else:
        mode = par_tok[1].lower() if len(par_tok) > 1 else "meet"
        sx = sy = (max(w / vw, h / vh) if mode == "slice" else min(w / vw, h / vh))
        dx = w - vw * sx
        dy = h - vh * sy
        if "xmin" in align:
            ox = 0.0
        elif "xmax" in align:
            ox = dx
        else:
            ox = dx / 2.0
        if "ymin" in align:
            oy = 0.0
        elif "ymax" in align:
            oy = dy
        else:
            oy = dy / 2.0
        tx = x + ox - vx * sx
        ty = y + oy - vy * sy
    return (sx, 0.0, 0.0, sy, tx, ty), (vw, vh)


class _Extractor:
    def __init__(self, root):
        self.root = root
        self.shapes: list[Shape] = []
        self.warnings: list[str] = []
        self._seen_warn = set()
        self.rules = _css_rules(root)
        self.ids = {}
        self.parent_map = {}
        for parent in root.iter():
            eid = parent.get("id")
            if eid:
                self.ids[eid] = parent
            for child in parent:
                self.parent_map[child] = parent

        vb = root.get("viewBox")
        if vb:
            vals = [float(v) for v in _NUM_RE.findall(vb)]
            if len(vals) == 4 and vals[2] > 0 and vals[3] > 0:
                self.vb_w, self.vb_h = abs(vals[2]), abs(vals[3])
            else:
                self.vb_w = max(1.0, _length(root.get("width"), 300.0))
                self.vb_h = max(1.0, _length(root.get("height"), 300.0))
        else:
            self.vb_w = max(1.0, _length(root.get("width"), 300.0))
            self.vb_h = max(1.0, _length(root.get("height"), 300.0))
        self.unit = max(self.vb_w, self.vb_h) / 1000.0
        if self.unit <= 1e-9:
            self.unit = 1.0

    def warn_once(self, text):
        if text not in self._seen_warn:
            self._seen_warn.add(text)
            self.warnings.append(text)

    def _resolve_gradient_color(self, url_str: str, visited=None):
        m = _URL_RE.match(url_str.strip())
        if not m:
            return None
        gid = m.group(1)
        if visited is None:
            visited = set()
        if gid in visited:
            return None
        visited.add(gid)
        el = self.ids.get(gid)
        if el is None:
            return None
        tag = local(el.tag)
        if tag not in ("linearGradient", "radialGradient"):
            return None
        stops = [ch for ch in el if local(ch.tag) == "stop"]
        if not stops:
            href = el.get("href") or el.get(NS_XLINK) or ""
            if href.startswith("#"):
                return self._resolve_gradient_color(f"url({href})", visited)
            return None
        r_sum = g_sum = b_sum = w_sum = 0.0
        a_max = 0.0
        for st in stops:
            props = _own_props(self._ancestors(st), st, self.rules)
            sc = props.get("stop-color", "#000000")
            so = max(0.0, min(1.0, _float(props.get("stop-opacity"), 1.0)))
            rgba = _color_rgba(sc)
            if rgba is None:
                continue
            eff_a = rgba[3] * so
            a_max = max(a_max, eff_a)
            r_sum += rgba[0] * eff_a
            g_sum += rgba[1] * eff_a
            b_sum += rgba[2] * eff_a
            w_sum += eff_a
        if w_sum <= 0.005:
            return None
        return f"rgba({int(round(r_sum / w_sum))},{int(round(g_sum / w_sum))},{int(round(b_sum / w_sum))},{a_max:.3f})"

    def _ancestors(self, el):
        chain = []
        cur = self.parent_map.get(el)
        while cur is not None:
            chain.append(cur)
            cur = self.parent_map.get(cur)
        chain.reverse()
        return chain

    def _defs_default_style(self, el):
        """Собирает стили с родительских групп <g> внутри <defs>, чтобы <use href='#id'> их не терял."""
        style = {}
        for anc in self._ancestors(el):
            tag = local(anc.tag)
            if tag in ("svg", "defs"):
                continue
            own = _own_props(self._ancestors(anc), anc, self.rules)
            for k in INHERITED:
                if k in own:
                    style[k] = own[k]
        return style

    def resolve_color(self, color: str | None, style: dict):
        if color is None:
            return None
        c = color.strip()
        low = c.lower()
        if low == "currentcolor":
            return style.get("color", "#000000")
        if low.startswith("url("):
            approx = self._resolve_gradient_color(c)
            if approx is not None:
                self.warn_once("Градиенты (url(#...)) аппроксимированы средним цветом.")
                return approx
            self.warn_once("Градиенты/паттерны (url(#...)) не поддерживаются — пропущены.")
            return "none"
        return c

    def extract(self):
        self._visit(self.root, mat_identity(), dict(DEFAULT_STYLE), 1.0, set(),
                    (self.vb_w, self.vb_h), [])
        return self.shapes, self.warnings

    def _check_switch_child(self, child) -> bool:
        if local(child.tag) in ("foreignObject", "script", "style", "title", "desc", "metadata"):
            return False
        if child.get("requiredFeatures") or child.get("requiredExtensions"):
            return False
        return True

    def _visit(self, el, parent_mat, parent_style, parent_opacity, use_stack,
               vp_size, ancestors, allow_symbol=False, is_root=False):
        tag = local(el.tag)
        if tag == "style" or (tag in SKIP_TAGS and not (tag == "symbol" and allow_symbol)):
            return
        if tag in ("image", "text", "tspan", "textPath", "foreignObject"):
            if tag == "image":
                self.warn_once("Растровые изображения (image) не переводятся — нужна трассировка в вектор.")
            elif tag in ("text", "tspan", "textPath"):
                self.warn_once("Текст (text) не переводится — переведите его в кривые (Object to Path) или удалите.")
            else:
                self.warn_once("Элементы foreignObject не поддерживаются.")
            return

        # Для корневого <svg> is_root уже определяется через ancestors == []
        if not ancestors and tag == "svg":
            is_root = True

        own = _own_props(ancestors, el, self.rules)
        style = dict(parent_style)
        for k in INHERITED:
            if k in own:
                style[k] = own[k]
        if own.get("display", "inline").strip().lower() == "none":
            return
        op = parent_opacity * max(0.0, min(1.0, _float(own.get("opacity"), 1.0)))
        if op <= 0.005:
            return

        vw, vh = vp_size
        local_mat = parse_transform(el.get("transform"))
        mat = mat_mul(parent_mat, local_mat)

        if tag == "svg" and not is_root:
            sx = _length(el.get("x"), 0.0, vw)
            sy = _length(el.get("y"), 0.0, vh)
            sw = _length(el.get("width"), vw, vw) if el.get("width") is not None else None
            sh = _length(el.get("height"), vh, vh) if el.get("height") is not None else None
            vb_m, inner_vp = _viewbox_matrix(el.get("viewBox"), sx, sy, sw, sh,
                                             el.get("preserveAspectRatio"))
            mat = mat_mul(mat, vb_m)
            if inner_vp is not None:
                vp_size = inner_vp
            elif sw is not None and sh is not None and sw > 0 and sh > 0:
                vp_size = (sw, sh)

        next_anc = ancestors + [el]

        if tag == "switch":
            for child in el:
                if self._check_switch_child(child):
                    self._visit(child, mat, style, op, use_stack, vp_size, next_anc)
                    break
            return

        if tag in CONTAINERS:
            for child in el:
                self._visit(child, mat, style, op, use_stack, vp_size, next_anc)
            return

        if tag == "use":
            href = el.get("href") or el.get(NS_XLINK) or ""
            if href.startswith("#"):
                ref_id = href[1:]
                ref = self.ids.get(ref_id)
                if ref is not None and ref_id not in use_stack:
                    tx = _length(el.get("x"), 0.0, vw)
                    ty = _length(el.get("y"), 0.0, vh)
                    uw = _length(el.get("width"), 0.0, vw) if el.get("width") is not None else None
                    uh = _length(el.get("height"), 0.0, vh) if el.get("height") is not None else None
                    m2 = mat_mul(mat, (1.0, 0.0, 0.0, 1.0, tx, ty))
                    ref_vp = vp_size
                    if local(ref.tag) == "symbol" and ref.get("viewBox"):
                        vb_m, inner_vp = _viewbox_matrix(
                            ref.get("viewBox"), 0.0, 0.0, uw, uh,
                            ref.get("preserveAspectRatio"))
                        m2 = mat_mul(m2, vb_m)
                        if inner_vp is not None:
                            ref_vp = inner_vp
                    elif uw and uh and uw > 0 and uh > 0:
                        ref_vp = (uw, uh)

                    # Применяем наследуемые стили предков <defs><g>, если <use> не переопределил их явно
                    merged_style = dict(style)
                    defs_style = self._defs_default_style(ref)
                    for k, v in defs_style.items():
                        if k not in own:
                            merged_style[k] = v

                    self._visit(ref, m2, merged_style, op, use_stack | {ref_id},
                                ref_vp, next_anc, allow_symbol=True)
            else:
                self.warn_once("Внешние ссылки <use> не поддерживаются.")
            return

        if tag == "symbol":
            for child in el:
                self._visit(child, mat, style, op, use_stack, vp_size, next_anc)
            return

        if tag in SHAPES:
            a, b, c, d, _, _ = mat
            # Для кривых внутри <g transform="scale(500)"> используем реальный масштаб матрицы
            local_scale = max(math.hypot(a, b), math.hypot(c, d))
            if not math.isfinite(local_scale) or local_scale <= 1e-9:
                local_scale = 1.0
            local_unit = self.unit / local_scale

            subpaths = self._shape_subpaths(el, tag, local_unit, vp_size)
            if not subpaths:
                return

            linecap = style.get("stroke-linecap", "butt").strip().lower()
            transformed = []
            for pts, closed in subpaths:
                is_raw_dot = (len(pts) == 2 and pts[0] == pts[1])
                out = []
                for p in pts:
                    q = mat_point(mat, p)
                    if not out or q != out[-1]:
                        out.append(q)
                if len(out) > 1:
                    if closed and out[0] != out[-1]:
                        out.append(out[0])
                    transformed.append((out, closed))
                elif is_raw_dot and len(out) == 1 and linecap in ("round", "square"):
                    transformed.append(([out[0], out[0]], closed))
            if not transformed:
                return

            if style.get("visibility", "visible").strip().lower() in ("hidden", "collapse"):
                return
            fill = self.resolve_color(style.get("fill"), style)
            stroke = self.resolve_color(style.get("stroke"), style)
            fill_op = max(0.0, min(1.0, _float(style.get("fill-opacity"), 1.0))) * op
            stroke_op = max(0.0, min(1.0, _float(style.get("stroke-opacity"), 1.0))) * op
            diag = math.hypot(vw, vh) / math.sqrt(2.0)
            sw = _length(style.get("stroke-width"), 1.0, diag)
            mscale = math.sqrt(abs(a * d - b * c)) or local_scale
            shape = Shape(
                transformed, fill, stroke, fill_op, stroke_op, sw * mscale,
                style.get("fill-rule", "nonzero").strip().lower(),
                linecap,
            )
            self.shapes.append(shape)
            return

        for child in el:
            self._visit(child, mat, style, op, use_stack, vp_size, next_anc)

    def _shape_subpaths(self, el, tag, unit, vp_size):
        vw, vh = vp_size
        diag = math.hypot(vw, vh) / math.sqrt(2.0)
        if tag == "path":
            d = el.get("d") or ""
            if not d.strip():
                return []
            try:
                return pathparse.parse(d, unit=unit)
            except Exception as exc:
                self.warn_once(f"Не удалось разобрать path: {exc}")
                return []
        if tag == "rect":
            x = _length(el.get("x"), 0.0, vw)
            y = _length(el.get("y"), 0.0, vh)
            w = _length(el.get("width"), 0.0, vw)
            h = _length(el.get("height"), 0.0, vh)
            if w <= 0 or h <= 0:
                return []
            rx = _length(el.get("rx"), 0.0, vw)
            ry = _length(el.get("ry"), 0.0, vh)
            if rx <= 0 and ry <= 0:
                pts = [(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)]
                return [(pts, True)]
            if rx <= 0:
                rx = ry
            if ry <= 0:
                ry = rx
            rx = min(rx, w / 2.0)
            ry = min(ry, h / 2.0)
            d = (
                f"M {x + rx} {y} H {x + w - rx} "
                f"A {rx} {ry} 0 0 1 {x + w} {y + ry} V {y + h - ry} "
                f"A {rx} {ry} 0 0 1 {x + w - rx} {y + h} H {x + rx} "
                f"A {rx} {ry} 0 0 1 {x} {y + h - ry} V {y + ry} "
                f"A {rx} {ry} 0 0 1 {x + rx} {y} Z"
            )
            return pathparse.parse(d, unit=unit)
        if tag in ("circle", "ellipse"):
            cx = _length(el.get("cx"), 0.0, vw)
            cy = _length(el.get("cy"), 0.0, vh)
            if tag == "circle":
                rx = ry = _length(el.get("r"), 0.0, diag)
            else:
                rx = _length(el.get("rx"), 0.0, vw)
                ry = _length(el.get("ry"), 0.0, vh)
            if rx <= 0 or ry <= 0:
                return []
            circ = math.pi * (3 * (rx + ry) - math.sqrt((3 * rx + ry) * (rx + 3 * ry)))
            n = max(24, min(720, int(circ / (max(unit, 1e-9) * 1.2)) + 4))
            pts = [(cx + rx * math.cos(2 * math.pi * k / n),
                    cy + ry * math.sin(2 * math.pi * k / n)) for k in range(n)]
            pts.append(pts[0])
            return [(pts, True)]
        if tag == "line":
            p1 = (_length(el.get("x1"), 0.0, vw), _length(el.get("y1"), 0.0, vh))
            p2 = (_length(el.get("x2"), 0.0, vw), _length(el.get("y2"), 0.0, vh))
            return [([p1, p2], False)] if p1 != p2 else []
        if tag in ("polyline", "polygon"):
            nums = [float(v) for v in _NUM_RE.findall(el.get("points") or "")]
            pts = [(nums[i], nums[i + 1]) for i in range(0, len(nums) - 1, 2)]
            if len(pts) < 2:
                return []
            closed = tag == "polygon"
            if closed and pts[0] != pts[-1]:
                pts.append(pts[0])
            return [(pts, closed)]
        return []


def extract_svg(svg_path: str):
    """Прочитать SVG/SVGZ и вернуть (список Shape, предупреждения)."""
    raw = _read_svg_bytes(svg_path)
    _check_xml_safe(raw)
    root = ET.fromstring(raw)
    ex = _Extractor(root)
    shapes, warnings = ex.extract()

    # Сохраняем порядок наложения (Z-order) и помечаем белые «выворотки» (knockouts),
    # лежащие поверх уже нарисованных цветных/тёмных фигур; белый фон до них отбрасываем.
    visible: list[Shape] = []
    prior_dark_bboxes = []
    for sh in shapes:
        bb = _shape_bbox(sh.subpaths)
        if bb is None:
            continue
        if sh.contour_visible or sh.dark_fill or sh.dark_stroke:
            visible.append(sh)
            if sh.dark_fill or sh.dark_stroke or sh.contour_visible:
                prior_dark_bboxes.append(bb)
        elif (sh.white_fill or sh.white_stroke) and prior_dark_bboxes:
            if any(_bboxes_overlap(bb, pb) for pb in prior_dark_bboxes):
                sh.is_knockout = True
                visible.append(sh)
    return visible, warnings


def contour_paths(shapes: Iterable[Shape]):
    """Полилинии для режима «Контур»: каждая видимая фигура/подпуть (включая вырезы)."""
    out = []
    for sh in shapes:
        if not sh.contour_visible:
            continue
        for pts, _closed in sh.subpaths:
            if len(pts) > 1:
                out.append([tuple(p) for p in pts])
    return out
