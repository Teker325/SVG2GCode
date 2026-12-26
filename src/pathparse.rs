//! Полный разбор SVG path `d` по спецификации SVG 1.1 / SVG 2.
//!
//! Поддерживает M/m, L/l, H/h, V/v, C/c, S/s, Q/q, T/t, A/a, Z/z, включая
//! сжатые флаги дуг (`0120`, `01-10`, `10.5`), научную нотацию и явные ошибки
//! на неизвестных командах.

use std::f64::consts::PI;

pub type Point = (f64, f64);
pub type Subpath = (Vec<Point>, bool);

fn is_cmd_char(c: u8) -> bool {
    matches!(
        c,
        b'M' | b'm'
            | b'Z'
            | b'z'
            | b'L'
            | b'l'
            | b'H'
            | b'h'
            | b'V'
            | b'v'
            | b'C'
            | b'c'
            | b'S'
            | b's'
            | b'Q'
            | b'q'
            | b'T'
            | b't'
            | b'A'
            | b'a'
    )
}

fn is_ws_comma(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\r' | b'\n' | 0x0c | b',')
}

struct Scanner<'a> {
    bytes: &'a [u8],
    src: &'a str,
    i: usize,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            bytes: src.as_bytes(),
            src,
            i: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.i < self.bytes.len() && is_ws_comma(self.bytes[self.i]) {
            self.i += 1;
        }
    }

    fn eof(&mut self) -> bool {
        self.skip_ws();
        self.i >= self.bytes.len()
    }

    fn peek_cmd(&mut self) -> Result<Option<char>, String> {
        self.skip_ws();
        if self.i < self.bytes.len() {
            let b = self.bytes[self.i];
            if b.is_ascii_alphabetic() {
                if !is_cmd_char(b) {
                    return Err(format!("unsupported SVG path command: {}", b as char));
                }
                return Ok(Some(b as char));
            }
            if b >= 0x80 {
                let ch = self.src[self.i..].chars().next().unwrap_or('?');
                if ch.is_alphabetic() {
                    return Err(format!("unsupported SVG path command: {ch}"));
                }
            }
        }
        Ok(None)
    }

    fn read_cmd(&mut self) -> Result<Option<char>, String> {
        let ch = self.peek_cmd()?;
        if ch.is_some() {
            self.i += 1;
        }
        Ok(ch)
    }

    fn read_number(&mut self) -> Result<f64, String> {
        self.skip_ws();
        let n = self.bytes.len();
        if self.i >= n {
            return Err("SVG path data truncated".to_string());
        }
        let start = self.i;
        let mut p = start;

        if matches!(self.bytes[p], b'+' | b'-') {
            p += 1;
        }
        let mut has_digits = false;
        while p < n && self.bytes[p].is_ascii_digit() {
            p += 1;
            has_digits = true;
        }
        if p < n && self.bytes[p] == b'.' {
            p += 1;
            while p < n && self.bytes[p].is_ascii_digit() {
                p += 1;
                has_digits = true;
            }
        }
        if !has_digits {
            if self.i < n {
                let b = self.bytes[self.i];
                if b.is_ascii_alphabetic() && !is_cmd_char(b) {
                    return Err(format!("unsupported SVG path command: {}", b as char));
                }
            }
            return Err("SVG path data truncated".to_string());
        }

        // Опциональная экспонента e/E[+-]?\d+
        if p < n && matches!(self.bytes[p], b'e' | b'E') {
            let mut ep = p + 1;
            if ep < n && matches!(self.bytes[ep], b'+' | b'-') {
                ep += 1;
            }
            let exp_start = ep;
            while ep < n && self.bytes[ep].is_ascii_digit() {
                ep += 1;
            }
            if ep > exp_start {
                p = ep;
            }
        }

        let slice = &self.src[start..p];
        self.i = p;
        let val: f64 = slice
            .parse()
            .map_err(|_| format!("invalid SVG path number: {slice}"))?;
        if !val.is_finite() {
            return Err(format!("non-finite SVG path coordinate: {slice}"));
        }
        Ok(val)
    }

    fn read_flag(&mut self) -> Result<bool, String> {
        self.skip_ws();
        if self.i >= self.bytes.len() {
            return Err("SVG path data truncated".to_string());
        }
        match self.bytes[self.i] {
            b'0' => {
                self.i += 1;
                Ok(false)
            }
            b'1' => {
                self.i += 1;
                Ok(true)
            }
            other => Err(format!("invalid SVG arc flag: {:?}", other as char)),
        }
    }
}

#[inline]
fn dist(a: Point, b: Point) -> f64 {
    (b.0 - a.0).hypot(b.1 - a.1)
}

fn cubic(p0: Point, p1: Point, p2: Point, p3: Point, steps: usize) -> Vec<Point> {
    let mut pts = Vec::with_capacity(steps);
    for k in 1..=steps {
        let t = k as f64 / steps as f64;
        let mt = 1.0 - t;
        let mt2 = mt * mt;
        let t2 = t * t;
        pts.push((
            mt2 * mt * p0.0 + 3.0 * mt2 * t * p1.0 + 3.0 * mt * t2 * p2.0 + t2 * t * p3.0,
            mt2 * mt * p0.1 + 3.0 * mt2 * t * p1.1 + 3.0 * mt * t2 * p2.1 + t2 * t * p3.1,
        ));
    }
    pts
}

fn quad(p0: Point, p1: Point, p2: Point, steps: usize) -> Vec<Point> {
    let mut pts = Vec::with_capacity(steps);
    for k in 1..=steps {
        let t = k as f64 / steps as f64;
        let mt = 1.0 - t;
        pts.push((
            mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0,
            mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1,
        ));
    }
    pts
}

fn curve_steps(p0: Point, p1: Point, p2: Point, p3: Point, mut unit: f64) -> usize {
    let approx = dist(p0, p1) + dist(p1, p2) + dist(p2, p3);
    if !unit.is_finite() || unit <= 1e-12 {
        unit = (approx / 64.0).max(1e-6);
    }
    let raw = (approx / (unit * 1.2)) as usize + 2;
    raw.clamp(3, 96)
}

fn arc_to_points(
    p0: Point,
    mut rx: f64,
    mut ry: f64,
    phi_deg: f64,
    large_arc: bool,
    sweep: bool,
    p1: Point,
    mut unit: f64,
) -> Vec<Point> {
    let (x1, y1) = p0;
    let (x2, y2) = p1;
    if x1 == x2 && y1 == y2 {
        return Vec::new();
    }
    if rx == 0.0 || ry == 0.0 {
        return vec![p1];
    }
    rx = rx.abs();
    ry = ry.abs();
    let phi = (phi_deg.rem_euclid(360.0)).to_radians();
    let (sphi, cphi) = phi.sin_cos();
    let dx2 = (x1 - x2) / 2.0;
    let dy2 = (y1 - y2) / 2.0;
    let x1p = cphi * dx2 + sphi * dy2;
    let y1p = -sphi * dx2 + cphi * dy2;
    let lam = (x1p * x1p) / (rx * rx) + (y1p * y1p) / (ry * ry);
    if lam > 1.0 {
        let s = lam.sqrt();
        rx *= s;
        ry *= s;
    }
    let (rx2, ry2) = (rx * rx, ry * ry);
    let (x1p2, y1p2) = (x1p * x1p, y1p * y1p);
    let num = rx2 * ry2 - rx2 * y1p2 - ry2 * x1p2;
    let den = rx2 * y1p2 + ry2 * x1p2;
    let mut coef = if den > 1e-18 {
        (num / den).max(0.0).sqrt()
    } else {
        0.0
    };
    if large_arc == sweep {
        coef = -coef;
    }
    let cxp = coef * rx * y1p / ry;
    let cyp = -coef * ry * x1p / rx;
    let cx = cphi * cxp - sphi * cyp + (x1 + x2) / 2.0;
    let cy = sphi * cxp + cphi * cyp + (y1 + y2) / 2.0;

    let angle = |ux: f64, uy: f64, vx: f64, vy: f64| -> f64 {
        let dot = ux * vx + uy * vy;
        let n = ux.hypot(uy) * vx.hypot(vy);
        if n == 0.0 {
            return 0.0;
        }
        let c = (dot / n).clamp(-1.0, 1.0);
        let mut a = c.acos();
        if ux * vy - uy * vx < 0.0 {
            a = -a;
        }
        a
    };

    let (ux, uy) = ((x1p - cxp) / rx, (y1p - cyp) / ry);
    let (vx, vy) = ((-x1p - cxp) / rx, (-y1p - cyp) / ry);
    let theta1 = angle(1.0, 0.0, ux, uy);
    let mut dtheta = angle(ux, uy, vx, vy);
    if !sweep && dtheta > 0.0 {
        dtheta -= 2.0 * PI;
    } else if sweep && dtheta < 0.0 {
        dtheta += 2.0 * PI;
    }

    let approx_len = dtheta.abs() * rx.max(ry);
    if !unit.is_finite() || unit <= 1e-12 {
        unit = (approx_len / 64.0).max(1e-6);
    }
    let steps = ((approx_len / (unit * 1.5)) as usize + 2).clamp(4, 256);
    let mut pts = Vec::with_capacity(steps);
    for k in 1..=steps {
        let th = theta1 + dtheta * (k as f64 / steps as f64);
        let (st, ct) = th.sin_cos();
        let px = cx + rx * ct * cphi - ry * st * sphi;
        let py = cy + rx * ct * sphi + ry * st * cphi;
        pts.push((px, py));
    }
    if let Some(last) = pts.last_mut() {
        *last = (x2, y2);
    }
    pts
}

fn flush_subpath(
    subpaths: &mut Vec<Subpath>,
    cur: &mut Vec<Point>,
    start: Point,
    has_draw: &mut bool,
    close: bool,
) {
    if !cur.is_empty() {
        if close && cur.len() > 1 && *cur.last().unwrap() != start {
            cur.push(start);
        } else if close && cur.len() == 1 {
            let p0 = cur[0];
            cur.push(p0);
        }
        if cur.len() > 1 {
            subpaths.push((std::mem::take(cur), close));
        } else if *has_draw && cur.len() == 1 {
            let p0 = cur[0];
            cur.clear();
            subpaths.push((vec![p0, p0], close));
        } else {
            cur.clear();
        }
    }
    *has_draw = false;
}

/// Разобрать атрибут `d` элемента `<path>`, вернуть `Vec<(points, closed)>`.
pub fn parse(d: &str, unit: f64) -> Result<Vec<Subpath>, String> {
    let mut sc = Scanner::new(d);
    let mut subpaths: Vec<Subpath> = Vec::new();
    let mut cur: Vec<Point> = Vec::new();
    let mut pos: Point = (0.0, 0.0);
    let mut start: Point = (0.0, 0.0);
    let mut ctrl: Option<Point> = None;
    let mut qctrl: Option<Point> = None;
    let mut cmd: Option<char> = None;
    let mut has_draw = false;

    while !sc.eof() {
        if let Some(next_cmd) = sc.read_cmd()? {
            cmd = Some(next_cmd);
            if matches!(next_cmd, 'Z' | 'z') {
                flush_subpath(&mut subpaths, &mut cur, start, &mut has_draw, true);
                pos = start;
                ctrl = None;
                qctrl = None;
                cmd = None;
                continue;
            }
        } else if cmd.is_none() {
            let ch = sc.src[sc.i..].chars().next().unwrap_or('?');
            if ch.is_alphabetic() {
                return Err(format!("unsupported SVG path command: {ch}"));
            }
            return Err("SVG path data must start with a command".to_string());
        }

        let active = cmd.unwrap();
        let rel = active.is_ascii_lowercase();
        let c = active.to_ascii_uppercase();

        match c {
            'M' => {
                let x = sc.read_number()?;
                let y = sc.read_number()?;
                let p = if rel { (pos.0 + x, pos.1 + y) } else { (x, y) };
                if !cur.is_empty() {
                    flush_subpath(&mut subpaths, &mut cur, start, &mut has_draw, false);
                }
                cur.push(p);
                pos = p;
                start = p;
                ctrl = None;
                qctrl = None;
                has_draw = false;
                cmd = Some(if rel { 'l' } else { 'L' });
            }
            'L' => {
                let x = sc.read_number()?;
                let y = sc.read_number()?;
                let p = if rel { (pos.0 + x, pos.1 + y) } else { (x, y) };
                cur.push(p);
                pos = p;
                ctrl = None;
                qctrl = None;
                has_draw = true;
            }
            'H' => {
                let x = sc.read_number()?;
                let p = if rel { (pos.0 + x, pos.1) } else { (x, pos.1) };
                cur.push(p);
                pos = p;
                ctrl = None;
                qctrl = None;
                has_draw = true;
            }
            'V' => {
                let y = sc.read_number()?;
                let p = if rel { (pos.0, pos.1 + y) } else { (pos.0, y) };
                cur.push(p);
                pos = p;
                ctrl = None;
                qctrl = None;
                has_draw = true;
            }
            'C' => {
                let (x1, y1) = (sc.read_number()?, sc.read_number()?);
                let (x2, y2) = (sc.read_number()?, sc.read_number()?);
                let (x, y) = (sc.read_number()?, sc.read_number()?);
                let (p1, p2, p3) = if rel {
                    (
                        (pos.0 + x1, pos.1 + y1),
                        (pos.0 + x2, pos.1 + y2),
                        (pos.0 + x, pos.1 + y),
                    )
                } else {
                    ((x1, y1), (x2, y2), (x, y))
                };
                let steps = curve_steps(pos, p1, p2, p3, unit);
                cur.extend(cubic(pos, p1, p2, p3, steps));
                ctrl = Some(p2);
                qctrl = None;
                pos = p3;
                has_draw = true;
            }
            'S' => {
                let (x2, y2) = (sc.read_number()?, sc.read_number()?);
                let (x, y) = (sc.read_number()?, sc.read_number()?);
                let (p2, p3) = if rel {
                    ((pos.0 + x2, pos.1 + y2), (pos.0 + x, pos.1 + y))
                } else {
                    ((x2, y2), (x, y))
                };
                let p1 = match ctrl {
                    Some(c0) => (2.0 * pos.0 - c0.0, 2.0 * pos.1 - c0.1),
                    None => pos,
                };
                let steps = curve_steps(pos, p1, p2, p3, unit);
                cur.extend(cubic(pos, p1, p2, p3, steps));
                ctrl = Some(p2);
                qctrl = None;
                pos = p3;
                has_draw = true;
            }
            'Q' => {
                let (x1, y1) = (sc.read_number()?, sc.read_number()?);
                let (x, y) = (sc.read_number()?, sc.read_number()?);
                let (p1, p2) = if rel {
                    ((pos.0 + x1, pos.1 + y1), (pos.0 + x, pos.1 + y))
                } else {
                    ((x1, y1), (x, y))
                };
                let steps = curve_steps(pos, p1, p1, p2, unit);
                cur.extend(quad(pos, p1, p2, steps));
                qctrl = Some(p1);
                ctrl = None;
                pos = p2;
                has_draw = true;
            }
            'T' => {
                let (x, y) = (sc.read_number()?, sc.read_number()?);
                let p2 = if rel { (pos.0 + x, pos.1 + y) } else { (x, y) };
                let p1 = match qctrl {
                    Some(q0) => (2.0 * pos.0 - q0.0, 2.0 * pos.1 - q0.1),
                    None => pos,
                };
                let steps = curve_steps(pos, p1, p1, p2, unit);
                cur.extend(quad(pos, p1, p2, steps));
                qctrl = Some(p1);
                ctrl = None;
                pos = p2;
                has_draw = true;
            }
            'A' => {
                let rx = sc.read_number()?;
                let ry = sc.read_number()?;
                let phi = sc.read_number()?;
                let large = sc.read_flag()?;
                let sweep = sc.read_flag()?;
                let x = sc.read_number()?;
                let y = sc.read_number()?;
                let p = if rel { (pos.0 + x, pos.1 + y) } else { (x, y) };
                let pts = arc_to_points(pos, rx, ry, phi, large, sweep, p, unit);
                if !pts.is_empty() {
                    cur.extend(pts);
                }
                pos = p;
                ctrl = None;
                qctrl = None;
                has_draw = true;
            }
            _ => return Err(format!("unsupported SVG path command: {active}")),
        }
    }

    if !cur.is_empty() {
        flush_subpath(&mut subpaths, &mut cur, start, &mut has_draw, false);
    }
    Ok(subpaths)
}
