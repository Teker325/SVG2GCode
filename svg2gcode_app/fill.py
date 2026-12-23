"""Заполнение тёмных залитых областей для перьевого плоттера.

Поддерживает три режима (все работают поверх точной маски заливок с учётом
fill-rule="nonzero"/evenodd и белых вырезов):
  - ``hatch``      — параллельная штриховка «зигзагом» под заданным углом;
  - ``cross``      — перекрёстная штриховка (угол и угол + 90°);
  - ``concentric`` — концентрические вложенные контуры («луковица»).

Перед генерацией выполняется отступ внутрь (``inset_mm``), благодаря чему
штриховка не вылезает за векторный контур, а тонкие линии (волосы, мелкая
штриховка) автоматически отсекаются и рисуются только контуром.
"""

from __future__ import annotations

import math

import numpy as np
from PIL import Image

from . import skelvec

_N8 = [(-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1), (-1, -1)]


def _erode_circle(mask: np.ndarray, radius_px: float) -> np.ndarray:
    """Быстрая векторизованная эрозия на заданный радиус (в пикселях)."""
    if radius_px <= 0.25 or not mask.any():
        return mask.copy()
    r = int(round(radius_px))
    if r <= 0:
        return mask.copy()

    # Разбиваем на шаги 4-связной и 8-связной эрозии (чередование даёт почти круг).
    cur = mask.copy()
    # На каждом шаге 8-связная снимает ~1.0 по осям и ~1.41 по диагонали,
    # 4-связная снимает 1.0 по осям и ~0.71 по диагонали -> чередование ≈ круг!
    for step in range(r):
        if not cur.any():
            return cur
        p = np.pad(cur, 1, mode="constant", constant_values=False)
        nxt = p[1:-1, 1:-1] & p[0:-2, 1:-1] & p[2:, 1:-1] & p[1:-1, 0:-2] & p[1:-1, 2:]
        if step % 2 == 1:
            nxt &= p[0:-2, 0:-2] & p[0:-2, 2:] & p[2:, 0:-2] & p[2:, 2:]
        cur = nxt
    return cur


def _erode_step(mask: np.ndarray, step_idx: int) -> np.ndarray:
    p = np.pad(mask, 1, mode="constant", constant_values=False)
    nxt = p[1:-1, 1:-1] & p[0:-2, 1:-1] & p[2:, 1:-1] & p[1:-1, 0:-2] & p[1:-1, 2:]
    if step_idx % 2 == 1:
        nxt &= p[0:-2, 0:-2] & p[0:-2, 2:] & p[2:, 0:-2] & p[2:, 2:]
    return nxt


def _erode4(mask: np.ndarray) -> np.ndarray:
    p = np.pad(mask, 1, mode="constant", constant_values=False)
    return p[1:-1, 1:-1] & p[0:-2, 1:-1] & p[2:, 1:-1] & p[1:-1, 0:-2] & p[1:-1, 2:]


def _sample_mask(mask: np.ndarray, x: float, y: float) -> bool:
    h, w = mask.shape
    ix = int(round(x))
    iy = int(round(y))
    if 0 <= ix < w and 0 <= iy < h:
        return bool(mask[iy, ix])
    return False


def _hatch_single_angle(mask: np.ndarray, step_px: float, angle_deg: float,
                        px_to_mm) -> list[list[tuple[float, float]]]:
    """Параллельная штриховка под одним углом со связыванием соседних отрезков зигзагом."""
    if not mask.any():
        return []
    h, w = mask.shape
    step_px = max(1.0, float(step_px))
    ang = float(angle_deg) % 180.0

    # Поворачиваем маску так, чтобы линии штриховки стали горизонтальными.
    # PIL.Image.rotate(angle, expand=True) поворачивает против часовой стрелки.
    im = Image.fromarray(mask.astype(np.uint8) * 255, mode="L")
    rot_im = im.rotate(ang, resample=Image.NEAREST, expand=True, fillcolor=0)
    rot = np.asarray(rot_im, dtype=np.uint8) > 127
    rh, rw = rot.shape

    # Обратное преобразование из координат rot (rx, ry) в исходную маску (x, y)
    cx, cy = w / 2.0, h / 2.0
    rcx, rcy = rw / 2.0, rh / 2.0
    rad = math.radians(ang)
    ca, sa = math.cos(rad), math.sin(rad)

    def to_orig(rx: float, ry: float) -> tuple[float, float]:
        dx = rx - rcx
        dy = ry - rcy
        return (cx + dx * ca - dy * sa, cy + dx * sa + dy * ca)

    # Извлекаем горизонтальные отрезки с шагом step_px
    rows: list[list[tuple[tuple[float, float], tuple[float, float]]]] = []
    y_val = step_px * 0.5
    while y_val < rh:
        yi = int(round(y_val))
        if 0 <= yi < rh:
            row = rot[yi]
            if row.any():
                padded = np.empty(rw + 2, dtype=np.int8)
                padded[0] = 0
                padded[1:-1] = row.view(np.int8)
                padded[-1] = 0
                diff = np.diff(padded)
                starts = np.nonzero(diff == 1)[0]
                ends = np.nonzero(diff == -1)[0] - 1
                segs = []
                for s, e in zip(starts, ends):
                    if e - s >= 1:
                        segs.append((to_orig(float(s), float(yi)), to_orig(float(e), float(yi))))
                if segs:
                    rows.append(segs)
        y_val += step_px

    if not rows:
        return []

    max_bridge_px = step_px * 2.6

    def can_connect(a: tuple[float, float], b: tuple[float, float]) -> bool:
        d = math.hypot(b[0] - a[0], b[1] - a[1])
        if d > max_bridge_px:
            return False
        steps = max(2, int(math.ceil(d / 1.5)))
        for k in range(1, steps):
            t = k / steps
            if not _sample_mask(mask, a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t):
                return False
        return True

    # Связываем соседние строки в непрерывный зигзаг (меньше подъёмов пера Z)
    used = [[False] * len(r) for r in rows]
    chains_px: list[list[tuple[float, float]]] = []
    for r_idx, row_segs in enumerate(rows):
        for s_idx, seg in enumerate(row_segs):
            if used[r_idx][s_idx]:
                continue
            used[r_idx][s_idx] = True
            chain = [seg[0], seg[1]]
            cur_r = r_idx
            while cur_r + 1 < len(rows):
                tail = chain[-1]
                best_j = -1
                best_d = max_bridge_px + 1.0
                best_rev = False
                nxt_row = rows[cur_r + 1]
                for j, nseg in enumerate(nxt_row):
                    if used[cur_r + 1][j]:
                        continue
                    d0 = math.hypot(nseg[0][0] - tail[0], nseg[0][1] - tail[1])
                    if d0 < best_d and can_connect(tail, nseg[0]):
                        best_d = d0
                        best_j = j
                        best_rev = False
                    d1 = math.hypot(nseg[1][0] - tail[0], nseg[1][1] - tail[1])
                    if d1 < best_d and can_connect(tail, nseg[1]):
                        best_d = d1
                        best_j = j
                        best_rev = True
                if best_j == -1:
                    break
                used[cur_r + 1][best_j] = True
                nseg = nxt_row[best_j]
                if best_rev:
                    chain.append(nseg[1])
                    chain.append(nseg[0])
                else:
                    chain.append(nseg[0])
                    chain.append(nseg[1])
                cur_r += 1
            chains_px.append(chain)

    return [[px_to_mm(x, y) for x, y in ch] for ch in chains_px]


def _trace_boundary_loops(boundary: np.ndarray) -> list[list[tuple[float, float]]]:
    """Трассировка 8-связных контуров границы маски в упорядоченные полилинии."""
    ys, xs = np.nonzero(boundary)
    if len(ys) == 0:
        return []
    pts = {(int(y), int(x)) for y, x in zip(ys, xs)}
    visited: set[tuple[int, int]] = set()
    loops: list[list[tuple[float, float]]] = []

    for start in sorted(pts):
        if start in visited:
            continue
        chain = [start]
        visited.add(start)
        cur = start
        prev_dir = 0
        while True:
            cy, cx = cur
            nxt = None
            # Ищем соседа, начиная с направления, близкого к предыдущему (плавный обход)
            for off in range(8):
                di = (prev_dir + 6 + off) % 8
                dy, dx = _N8[di]
                cand = (cy + dy, cx + dx)
                if cand in pts and cand not in visited:
                    nxt = cand
                    prev_dir = di
                    break
            if nxt is None:
                break
            visited.add(nxt)
            chain.append(nxt)
            cur = nxt
        if len(chain) >= 3:
            # Замыкаем кольцо, если конец рядом с началом
            if max(abs(chain[0][0] - chain[-1][0]), abs(chain[0][1] - chain[-1][1])) <= 2:
                chain.append(chain[0])
            loops.append([(float(x) + 0.5, float(y) + 0.5) for y, x in chain])
    return loops


def _concentric_fill(mask: np.ndarray, step_px: float,
                     px_to_mm) -> list[list[tuple[float, float]]]:
    """Концентрическая заливка («луковица»): послойная эрозия маски с обводкой каждого слоя."""
    if not mask.any():
        return []
    cur = mask.copy()
    step_px = max(1.0, float(step_px))
    out: list[list[tuple[float, float]]] = []
    erode_idx = 0
    accum = 0.0
    max_rings = 500

    for _ in range(max_rings):
        if not cur.any():
            break
        boundary = cur & ~_erode4(cur)
        loops = _trace_boundary_loops(boundary)
        for loop in loops:
            mm_pts = [px_to_mm(x, y) for x, y in loop]
            if len(mm_pts) >= 2:
                out.append(mm_pts)

        # Сдвигаем границу внутрь ровно на step_px (с учётом дробной части через accum)
        accum += step_px
        n_steps = int(math.floor(accum))
        accum -= n_steps
        for _s in range(max(1, n_steps)):
            cur = _erode_step(cur, erode_idx)
            erode_idx += 1
            if not cur.any():
                break
    return out


def generate_fill_paths(mask: np.ndarray, px_per_mm: float, origin_mm: tuple[float, float],
                        pad_px: int, fill_mode: str, step_mm: float,
                        angle_deg: float, inset_mm: float) -> list[list[tuple[float, float]]]:
    """Построить штрихи заполнения в координатах листа (мм) по bool-маске заливок."""
    if fill_mode == "none" or not mask.any():
        return []

    ox_mm, oy_mm = origin_mm
    inv_scale = 1.0 / max(px_per_mm, 1e-9)

    def px_to_mm(x: float, y: float) -> tuple[float, float]:
        return (ox_mm + (x - pad_px) * inv_scale, oy_mm + (y - pad_px) * inv_scale)

    inset_px = max(0.0, float(inset_mm) * px_per_mm)
    work = _erode_circle(mask, inset_px)
    if not work.any():
        return []

    step_px = max(1.0, float(step_mm) * px_per_mm)

    if fill_mode == "hatch":
        return _hatch_single_angle(work, step_px, angle_deg, px_to_mm)
    if fill_mode == "cross":
        p1 = _hatch_single_angle(work, step_px, angle_deg, px_to_mm)
        p2 = _hatch_single_angle(work, step_px, (angle_deg + 90.0) % 180.0, px_to_mm)
        return p1 + p2
    if fill_mode == "concentric":
        return _concentric_fill(work, step_px, px_to_mm)
    return []
