//! Заполнение тёмных залитых областей для перьевого плоттера:
//! `hatch` (зигзаг), `cross` (перекрёстная), `concentric` («луковица»).

use std::collections::HashSet;

use crate::pathparse::Point;
use crate::skeleton::Mask;

const N8: [(i32, i32); 8] = [
    (-1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
    (-1, -1),
];

fn erode_step(mask: &Mask, step_idx: usize) -> Mask {
    let w = mask.width;
    let h = mask.height;
    let mut out = Mask::new(w, h);
    if w < 3 || h < 3 {
        return out;
    }
    let diag = step_idx % 2 == 1;
    for y in 1..(h - 1) {
        let up = (y - 1) * w;
        let cur = y * w;
        let dn = (y + 1) * w;
        for x in 1..(w - 1) {
            if mask.data[cur + x] == 0
                || mask.data[up + x] == 0
                || mask.data[dn + x] == 0
                || mask.data[cur + x - 1] == 0
                || mask.data[cur + x + 1] == 0
            {
                continue;
            }
            if diag
                && (mask.data[up + x - 1] == 0
                    || mask.data[up + x + 1] == 0
                    || mask.data[dn + x - 1] == 0
                    || mask.data[dn + x + 1] == 0)
            {
                continue;
            }
            out.data[cur + x] = 1;
        }
    }
    out
}

fn erode4(mask: &Mask) -> Mask {
    erode_step(mask, 0)
}

fn erode_circle(mask: &Mask, radius_px: f64) -> Mask {
    if radius_px <= 0.25 || !mask.any() {
        return mask.clone();
    }
    let r = radius_px.round() as isize;
    if r <= 0 {
        return mask.clone();
    }
    let mut cur = mask.clone();
    for step in 0..(r as usize) {
        if !cur.any() {
            return cur;
        }
        cur = erode_step(&cur, step);
    }
    cur
}

#[inline]
fn sample_mask(mask: &Mask, x: f64, y: f64) -> bool {
    let ix = x.round() as isize;
    let iy = y.round() as isize;
    if ix >= 0 && (ix as usize) < mask.width && iy >= 0 && (iy as usize) < mask.height {
        mask.get(ix as usize, iy as usize)
    } else {
        false
    }
}

/// Поворот маски против часовой стрелки на `ang_deg` с расширением холста (`expand=True`, `NEAREST`).
fn rotate_mask_ccw(mask: &Mask, ang_deg: f64) -> (Mask, f64, f64) {
    let w = mask.width as f64;
    let h = mask.height as f64;
    let rad = ang_deg.to_radians();
    let (sa, ca) = rad.sin_cos();

    let rw = ((w * ca.abs() + h * sa.abs()).ceil() as usize).max(1);
    let rh = ((w * sa.abs() + h * ca.abs()).ceil() as usize).max(1);
    let cx = w / 2.0;
    let cy = h / 2.0;
    let rcx = rw as f64 / 2.0;
    let rcy = rh as f64 / 2.0;

    let mut rot = Mask::new(rw, rh);
    for ry in 0..rh {
        let dy = ry as f64 - rcy;
        for rx in 0..rw {
            let dx = rx as f64 - rcx;
            let ox = (cx + dx * ca - dy * sa).round() as isize;
            let oy = (cy + dx * sa + dy * ca).round() as isize;
            if ox >= 0
                && (ox as usize) < mask.width
                && oy >= 0
                && (oy as usize) < mask.height
                && mask.get(ox as usize, oy as usize)
            {
                rot.set(rx, ry, true);
            }
        }
    }
    (rot, rcx, rcy)
}

fn hatch_single_angle<F>(
    mask: &Mask,
    step_px: f64,
    angle_deg: f64,
    px_to_mm: &F,
) -> Vec<Vec<Point>>
where
    F: Fn(f64, f64) -> Point,
{
    if !mask.any() {
        return Vec::new();
    }
    let w = mask.width as f64;
    let h = mask.height as f64;
    let step_px = step_px.max(1.0);
    let ang = angle_deg.rem_euclid(180.0);
    let (rot, rcx, rcy) = rotate_mask_ccw(mask, ang);
    let (rw, rh) = (rot.width, rot.height);

    let cx = w / 2.0;
    let cy = h / 2.0;
    let rad = ang.to_radians();
    let (sa, ca) = rad.sin_cos();
    let to_orig = |rx: f64, ry: f64| -> Point {
        let dx = rx - rcx;
        let dy = ry - rcy;
        (cx + dx * ca - dy * sa, cy + dx * sa + dy * ca)
    };

    let mut rows: Vec<Vec<(Point, Point)>> = Vec::new();
    let mut y_val = step_px * 0.5;
    while y_val < rh as f64 {
        let yi = y_val.round() as isize;
        if yi >= 0 && (yi as usize) < rh {
            let row = &rot.data[(yi as usize) * rw..(yi as usize + 1) * rw];
            let mut segs: Vec<(Point, Point)> = Vec::new();
            let mut x = 0usize;
            while x < rw {
                while x < rw && row[x] == 0 {
                    x += 1;
                }
                if x >= rw {
                    break;
                }
                let s = x;
                while x < rw && row[x] != 0 {
                    x += 1;
                }
                let e = x - 1;
                if e > s {
                    segs.push((to_orig(s as f64, yi as f64), to_orig(e as f64, yi as f64)));
                }
            }
            if !segs.is_empty() {
                rows.push(segs);
            }
        }
        y_val += step_px;
    }

    if rows.is_empty() {
        return Vec::new();
    }

    let max_bridge_px = step_px * 2.6;
    let can_connect = |a: Point, b: Point| -> bool {
        let d = (b.0 - a.0).hypot(b.1 - a.1);
        if d > max_bridge_px {
            return false;
        }
        let steps = ((d / 1.5).ceil() as usize).max(2);
        for k in 1..steps {
            let t = k as f64 / steps as f64;
            if !sample_mask(mask, a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t) {
                return false;
            }
        }
        true
    };

    let mut used: Vec<Vec<bool>> = rows.iter().map(|r| vec![false; r.len()]).collect();
    let mut chains_px: Vec<Vec<Point>> = Vec::new();

    for r_idx in 0..rows.len() {
        for s_idx in 0..rows[r_idx].len() {
            if used[r_idx][s_idx] {
                continue;
            }
            used[r_idx][s_idx] = true;
            let seg = rows[r_idx][s_idx];
            let mut chain = vec![seg.0, seg.1];
            let mut cur_r = r_idx;
            while cur_r + 1 < rows.len() {
                let tail = *chain.last().unwrap();
                let mut best_j: Option<(usize, bool, f64)> = None;
                for (j, &nseg) in rows[cur_r + 1].iter().enumerate() {
                    if used[cur_r + 1][j] {
                        continue;
                    }
                    let d0 = (nseg.0 .0 - tail.0).hypot(nseg.0 .1 - tail.1);
                    if best_j.is_none_or(|b| d0 < b.2) && can_connect(tail, nseg.0) {
                        best_j = Some((j, false, d0));
                    }
                    let d1 = (nseg.1 .0 - tail.0).hypot(nseg.1 .1 - tail.1);
                    if best_j.is_none_or(|b| d1 < b.2) && can_connect(tail, nseg.1) {
                        best_j = Some((j, true, d1));
                    }
                }
                let Some((j, rev, _)) = best_j else {
                    break;
                };
                used[cur_r + 1][j] = true;
                let nseg = rows[cur_r + 1][j];
                if rev {
                    chain.push(nseg.1);
                    chain.push(nseg.0);
                } else {
                    chain.push(nseg.0);
                    chain.push(nseg.1);
                }
                cur_r += 1;
            }
            chains_px.push(chain);
        }
    }

    chains_px
        .into_iter()
        .map(|ch| ch.into_iter().map(|(x, y)| px_to_mm(x, y)).collect())
        .collect()
}

fn trace_boundary_loops(boundary: &Mask) -> Vec<Vec<Point>> {
    let mut pts: HashSet<(i32, i32)> = HashSet::new();
    let mut sorted_pts: Vec<(i32, i32)> = Vec::new();
    for y in 0..boundary.height {
        let row = &boundary.data[y * boundary.width..(y + 1) * boundary.width];
        for (x, &v) in row.iter().enumerate() {
            if v != 0 {
                let p = (y as i32, x as i32);
                pts.insert(p);
                sorted_pts.push(p);
            }
        }
    }
    if sorted_pts.is_empty() {
        return Vec::new();
    }

    let mut visited: HashSet<(i32, i32)> = HashSet::new();
    let mut loops: Vec<Vec<Point>> = Vec::new();

    for start in sorted_pts {
        if visited.contains(&start) {
            continue;
        }
        let mut chain = vec![start];
        visited.insert(start);
        let mut cur = start;
        let mut prev_dir = 0usize;

        loop {
            let (cy, cx) = cur;
            let mut nxt: Option<(i32, i32)> = None;
            for off in 0..8 {
                let di = (prev_dir + 6 + off) % 8;
                let (dy, dx) = N8[di];
                let cand = (cy + dy, cx + dx);
                if pts.contains(&cand) && !visited.contains(&cand) {
                    nxt = Some(cand);
                    prev_dir = di;
                    break;
                }
            }
            let Some(n) = nxt else {
                break;
            };
            visited.insert(n);
            chain.push(n);
            cur = n;
        }

        if chain.len() >= 3 {
            let first = chain[0];
            let last = *chain.last().unwrap();
            if (first.0 - last.0).abs().max((first.1 - last.1).abs()) <= 2 {
                chain.push(first);
            }
            loops.push(
                chain
                    .into_iter()
                    .map(|(y, x)| (x as f64 + 0.5, y as f64 + 0.5))
                    .collect(),
            );
        }
    }
    loops
}

fn concentric_fill<F>(mask: &Mask, step_px: f64, px_to_mm: &F) -> Vec<Vec<Point>>
where
    F: Fn(f64, f64) -> Point,
{
    if !mask.any() {
        return Vec::new();
    }
    let mut cur = mask.clone();
    let step_px = step_px.max(1.0);
    let mut out: Vec<Vec<Point>> = Vec::new();
    let mut erode_idx = 0usize;
    let mut accum = 0.0f64;

    for _ in 0..500 {
        if !cur.any() {
            break;
        }
        let inner = erode4(&cur);
        let mut boundary = Mask::new(cur.width, cur.height);
        for i in 0..cur.data.len() {
            boundary.data[i] = u8::from(cur.data[i] != 0 && inner.data[i] == 0);
        }
        for lp in trace_boundary_loops(&boundary) {
            let mm_pts: Vec<Point> = lp.into_iter().map(|(x, y)| px_to_mm(x, y)).collect();
            if mm_pts.len() >= 2 {
                out.push(mm_pts);
            }
        }
        accum += step_px;
        let n_steps = accum.floor() as usize;
        accum -= n_steps as f64;
        for _ in 0..n_steps.max(1) {
            cur = erode_step(&cur, erode_idx);
            erode_idx += 1;
            if !cur.any() {
                break;
            }
        }
    }
    out
}

/// Построить штрихи заполнения в координатах листа (мм) по булевой маске тёмных заливок.
#[allow(clippy::too_many_arguments)]
pub fn generate_fill_paths(
    mask: &Mask,
    px_per_mm: f64,
    origin_mm: Point,
    pad_px: usize,
    fill_mode: &str,
    step_mm: f64,
    angle_deg: f64,
    inset_mm: f64,
) -> Vec<Vec<Point>> {
    if fill_mode == "none" || !mask.any() {
        return Vec::new();
    }
    let inv_scale = 1.0 / px_per_mm.max(1e-9);
    let pad_f = pad_px as f64;
    let px_to_mm = |x: f64, y: f64| -> Point {
        (
            origin_mm.0 + (x - pad_f) * inv_scale,
            origin_mm.1 + (y - pad_f) * inv_scale,
        )
    };

    let inset_px = (inset_mm * px_per_mm).max(0.0);
    let work = erode_circle(mask, inset_px);
    if !work.any() {
        return Vec::new();
    }

    let step_px = (step_mm * px_per_mm).max(1.0);
    match fill_mode {
        "hatch" => hatch_single_angle(&work, step_px, angle_deg, &px_to_mm),
        "cross" => {
            let mut p1 = hatch_single_angle(&work, step_px, angle_deg, &px_to_mm);
            let p2 = hatch_single_angle(&work, step_px, (angle_deg + 90.0).rem_euclid(180.0), &px_to_mm);
            p1.extend(p2);
            p1
        }
        "concentric" => concentric_fill(&work, step_px, &px_to_mm),
        _ => Vec::new(),
    }
}
