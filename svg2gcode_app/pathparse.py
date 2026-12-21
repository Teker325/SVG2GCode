"""Полный разбор SVG path `d` по спецификации SVG 1.1 / SVG 2.

Поддерживает M/m, L/l, H/h, V/v, C/c, S/s, Q/q, T/t, A/a, Z/z, включая
сжатые флаги дуг (`0120`, `01-10`, `10.5`), научную нотацию и явные ошибки
на неизвестных командах.
Кривые и дуги разворачиваются в полилинии с шагом, заданным параметром
``unit`` (в локальных единицах). Возвращает список подпутей:
``[(points, closed), ...]``, где points — список (x, y).
"""

import math
import re

_NUM_RE = re.compile(r"[-+]?(?:\d*\.\d+|\d+\.?)(?:[eE][-+]?\d+)?")
_CMD_CHARS = set("MmZzLlHhVvCcSsQqTtAa")
_WS_COMMA = set(" \t\r\n\f,")


class _Scanner:
    """Контекстно-зависимый лексер для SVG path `d`."""

    def __init__(self, d: str):
        self.d = d
        self.n = len(d)
        self.i = 0

    def skip_ws(self):
        while self.i < self.n and self.d[self.i] in _WS_COMMA:
            self.i += 1

    def eof(self) -> bool:
        self.skip_ws()
        return self.i >= self.n

    def peek_cmd(self):
        self.skip_ws()
        if self.i < self.n and self.d[self.i].isalpha():
            ch = self.d[self.i]
            if ch not in _CMD_CHARS:
                raise ValueError(f"unsupported SVG path command: {ch}")
            return ch
        return None

    def read_cmd(self):
        ch = self.peek_cmd()
        if ch is not None:
            self.i += 1
        return ch

    def has_number(self) -> bool:
        self.skip_ws()
        if self.i >= self.n:
            return False
        ch = self.d[self.i]
        return ch.isdigit() or ch in "+-."

    def read_number(self) -> float:
        self.skip_ws()
        m = _NUM_RE.match(self.d, self.i)
        if not m:
            if self.i < self.n and self.d[self.i].isalpha():
                ch = self.d[self.i]
                if ch not in _CMD_CHARS:
                    raise ValueError(f"unsupported SVG path command: {ch}")
            raise ValueError("SVG path data truncated")
        self.i = m.end()
        val = float(m.group(0))
        if not math.isfinite(val):
            raise ValueError(f"non-finite SVG path coordinate: {m.group(0)}")
        return val

    def read_flag(self) -> bool:
        """Флаг дуги SVG: строго один символ '0' или '1' без требования пробела."""
        self.skip_ws()
        if self.i >= self.n:
            raise ValueError("SVG path data truncated")
        ch = self.d[self.i]
        if ch == "0":
            self.i += 1
            return False
        if ch == "1":
            self.i += 1
            return True
        raise ValueError(f"invalid SVG arc flag: {ch!r}")


def _cubic(p0, p1, p2, p3, steps):
    pts = []
    for k in range(1, steps + 1):
        t = k / steps
        mt = 1.0 - t
        pts.append((
            mt**3 * p0[0] + 3 * mt**2 * t * p1[0] + 3 * mt * t**2 * p2[0] + t**3 * p3[0],
            mt**3 * p0[1] + 3 * mt**2 * t * p1[1] + 3 * mt * t**2 * p2[1] + t**3 * p3[1],
        ))
    return pts


def _quad(p0, p1, p2, steps):
    pts = []
    for k in range(1, steps + 1):
        t = k / steps
        mt = 1.0 - t
        pts.append((
            mt**2 * p0[0] + 2 * mt * t * p1[0] + t**2 * p2[0],
            mt**2 * p0[1] + 2 * mt * t * p1[1] + t**2 * p2[1],
        ))
    return pts


def _curve_steps(p0, p1, p2, p3, unit):
    approx = math.dist(p0, p1) + math.dist(p1, p2) + math.dist(p2, p3)
    if not math.isfinite(unit) or unit <= 1e-12:
        unit = max(approx / 64.0, 1e-6)
    return max(3, min(96, int(approx / (unit * 1.2)) + 2))


def _arc_to_points(p0, rx, ry, phi_deg, large_arc, sweep, p1, unit):
    """Преобразование эллиптической дуги SVG в точки (без p0)."""
    x1, y1 = p0
    x2, y2 = p1
    if x1 == x2 and y1 == y2:
        return []
    if rx == 0 or ry == 0:
        return [p1]
    rx = abs(rx)
    ry = abs(ry)
    phi = math.radians(phi_deg % 360.0)
    cphi, sphi = math.cos(phi), math.sin(phi)
    dx2 = (x1 - x2) / 2.0
    dy2 = (y1 - y2) / 2.0
    x1p = cphi * dx2 + sphi * dy2
    y1p = -sphi * dx2 + cphi * dy2
    lam = x1p * x1p / (rx * rx) + y1p * y1p / (ry * ry)
    if lam > 1.0:
        s = math.sqrt(lam)
        rx *= s
        ry *= s
    rx2, ry2 = rx * rx, ry * ry
    x1p2, y1p2 = x1p * x1p, y1p * y1p
    num = rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2
    den = rx2 * y1p2 + ry2 * x1p2
    coef = 0.0
    if den > 1e-18:
        coef = math.sqrt(max(0.0, num / den))
    if bool(large_arc) == bool(sweep):
        coef = -coef
    cxp = coef * rx * y1p / ry
    cyp = -coef * ry * x1p / rx
    cx = cphi * cxp - sphi * cyp + (x1 + x2) / 2.0
    cy = sphi * cxp + cphi * cyp + (y1 + y2) / 2.0

    def angle(ux, uy, vx, vy):
        dot = ux * vx + uy * vy
        n = math.hypot(ux, uy) * math.hypot(vx, vy)
        if n == 0:
            return 0.0
        c = max(-1.0, min(1.0, dot / n))
        a = math.acos(c)
        if ux * vy - uy * vx < 0:
            a = -a
        return a

    ux, uy = (x1p - cxp) / rx, (y1p - cyp) / ry
    vx, vy = (-x1p - cxp) / rx, (-y1p - cyp) / ry
    theta1 = angle(1.0, 0.0, ux, uy)
    dtheta = angle(ux, uy, vx, vy)
    if not sweep and dtheta > 0:
        dtheta -= 2 * math.pi
    elif sweep and dtheta < 0:
        dtheta += 2 * math.pi

    approx_len = abs(dtheta) * max(rx, ry)
    if not math.isfinite(unit) or unit <= 1e-12:
        unit = max(approx_len / 64.0, 1e-6)
    steps = max(4, min(256, int(approx_len / (unit * 1.5)) + 2))
    pts = []
    for k in range(1, steps + 1):
        th = theta1 + dtheta * (k / steps)
        ct, st = math.cos(th), math.sin(th)
        px = cx + rx * ct * cphi - ry * st * sphi
        py = cy + rx * ct * sphi + ry * st * cphi
        pts.append((px, py))
    if pts:
        pts[-1] = (x2, y2)
    return pts


def parse(d, unit=1.0):
    """Разобрать d, вернуть [(points, closed), ...]."""
    sc = _Scanner(d or "")
    subpaths = []
    cur = []
    pos = (0.0, 0.0)
    start = (0.0, 0.0)
    ctrl = None
    qctrl = None
    cmd = None
    has_draw = False

    def flush(close=False):
        nonlocal cur, has_draw
        if cur:
            if close and len(cur) > 1 and cur[-1] != start:
                cur.append(start)
            elif close and len(cur) == 1:
                # Явная точка вида «M x y Z»
                cur.append(cur[0])
            if len(cur) > 1:
                subpaths.append((cur, close))
            elif has_draw and len(cur) == 1:
                subpaths.append(([cur[0], cur[0]], close))
            cur = []
        has_draw = False

    while not sc.eof():
        next_cmd = sc.read_cmd()
        if next_cmd is not None:
            cmd = next_cmd
            if cmd in "Zz":
                flush(True)
                pos = start
                ctrl = qctrl = None
                cmd = None
                continue
        elif cmd is None:
            # После Z или в начале строки нет команды — проверяем букву/символ
            bad = sc.d[sc.i]
            if bad.isalpha():
                raise ValueError(f"unsupported SVG path command: {bad}")
            raise ValueError("SVG path data must start with a command")

        rel = cmd.islower()
        c = cmd.upper()

        if c == "M":
            x, y = sc.read_number(), sc.read_number()
            p = (pos[0] + x, pos[1] + y) if rel else (x, y)
            if cur:
                flush(False)
            cur = [p]
            pos = start = p
            ctrl = qctrl = None
            has_draw = False
            # повторные пары после M — это lineto
            cmd = "l" if rel else "L"
        elif c == "L":
            x, y = sc.read_number(), sc.read_number()
            p = (pos[0] + x, pos[1] + y) if rel else (x, y)
            cur.append(p)
            pos = p
            ctrl = qctrl = None
            has_draw = True
        elif c == "H":
            x = sc.read_number()
            p = (pos[0] + x, pos[1]) if rel else (x, pos[1])
            cur.append(p)
            pos = p
            ctrl = qctrl = None
            has_draw = True
        elif c == "V":
            y = sc.read_number()
            p = (pos[0], pos[1] + y) if rel else (pos[0], y)
            cur.append(p)
            pos = p
            ctrl = qctrl = None
            has_draw = True
        elif c == "C":
            x1, y1 = sc.read_number(), sc.read_number()
            x2, y2 = sc.read_number(), sc.read_number()
            x, y = sc.read_number(), sc.read_number()
            if rel:
                p1 = (pos[0] + x1, pos[1] + y1)
                p2 = (pos[0] + x2, pos[1] + y2)
                p3 = (pos[0] + x, pos[1] + y)
            else:
                p1, p2, p3 = (x1, y1), (x2, y2), (x, y)
            cur.extend(_cubic(pos, p1, p2, p3, _curve_steps(pos, p1, p2, p3, unit)))
            ctrl = p2
            qctrl = None
            pos = p3
            has_draw = True
        elif c == "S":
            x2, y2 = sc.read_number(), sc.read_number()
            x, y = sc.read_number(), sc.read_number()
            if rel:
                p2 = (pos[0] + x2, pos[1] + y2)
                p3 = (pos[0] + x, pos[1] + y)
            else:
                p2, p3 = (x2, y2), (x, y)
            p1 = (2 * pos[0] - ctrl[0], 2 * pos[1] - ctrl[1]) if ctrl else pos
            cur.extend(_cubic(pos, p1, p2, p3, _curve_steps(pos, p1, p2, p3, unit)))
            ctrl = p2
            qctrl = None
            pos = p3
            has_draw = True
        elif c == "Q":
            x1, y1 = sc.read_number(), sc.read_number()
            x, y = sc.read_number(), sc.read_number()
            if rel:
                p1 = (pos[0] + x1, pos[1] + y1)
                p2 = (pos[0] + x, pos[1] + y)
            else:
                p1, p2 = (x1, y1), (x, y)
            cur.extend(_quad(pos, p1, p2, _curve_steps(pos, p1, p1, p2, unit)))
            qctrl = p1
            ctrl = None
            pos = p2
            has_draw = True
        elif c == "T":
            x, y = sc.read_number(), sc.read_number()
            p2 = (pos[0] + x, pos[1] + y) if rel else (x, y)
            p1 = (2 * pos[0] - qctrl[0], 2 * pos[1] - qctrl[1]) if qctrl else pos
            cur.extend(_quad(pos, p1, p2, _curve_steps(pos, p1, p1, p2, unit)))
            qctrl = p1
            ctrl = None
            pos = p2
            has_draw = True
        elif c == "A":
            rx = sc.read_number()
            ry = sc.read_number()
            phi = sc.read_number()
            large = sc.read_flag()
            sweep = sc.read_flag()
            x = sc.read_number()
            y = sc.read_number()
            p = (pos[0] + x, pos[1] + y) if rel else (x, y)
            pts = _arc_to_points(pos, rx, ry, phi, large, sweep, p, unit)
            if pts:
                cur.extend(pts)
            pos = p
            ctrl = qctrl = None
            has_draw = True
        else:
            raise ValueError(f"unsupported SVG path command: {cmd}")

    if cur:
        flush(False)
    return subpaths
