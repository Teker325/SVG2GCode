//! Преобразование 1-пиксельного скелета в непрерывные полилинии через граф
//! (кластеризация узлов, обрезка «шпор», сшивка по углу на развилках, RDP).

use std::collections::{HashMap, HashSet};

use crate::pathparse::Point;
use crate::skeleton::Mask;

const N8: [(i32, i32); 8] = [
    (-1, -1),
    (-1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (1, 0),
    (1, -1),
    (0, -1),
];

pub type Pix = (i32, i32);

#[derive(Clone, Debug)]
pub struct Edge {
    pub a: i32,
    pub b: i32,
    pub pts: Vec<Pix>,
    pub is_loop: bool,
}

pub fn pixel_set(skel: &Mask) -> HashSet<Pix> {
    let mut set = HashSet::new();
    for y in 0..skel.height {
        let row = &skel.data[y * skel.width..(y + 1) * skel.width];
        for (x, &v) in row.iter().enumerate() {
            if v != 0 {
                set.insert((y as i32, x as i32));
            }
        }
    }
    set
}

#[inline]
fn neighbors(p: Pix, pts: &HashSet<Pix>) -> Vec<Pix> {
    let mut out = Vec::with_capacity(8);
    for (dy, dx) in N8 {
        let q = (p.0 + dy, p.1 + dx);
        if pts.contains(&q) {
            out.push(q);
        }
    }
    out
}

/// Удаление тупиковых отростков короче `max_len` пикселей, упирающихся в развилку.
pub fn prune_spurs(mut pts: HashSet<Pix>, max_len: usize, rounds: usize) -> HashSet<Pix> {
    for _ in 0..rounds {
        let mut deg: HashMap<Pix, usize> = HashMap::with_capacity(pts.len());
        for &p in &pts {
            deg.insert(p, neighbors(p, &pts).len());
        }
        let mut removed: HashSet<Pix> = HashSet::new();
        let mut leaves: Vec<Pix> = deg
            .iter()
            .filter_map(|(&p, &d)| if d == 1 { Some(p) } else { None })
            .collect();
        leaves.sort_unstable();

        for p in leaves {
            if removed.contains(&p) {
                continue;
            }
            let mut path = vec![p];
            let mut prev: Option<Pix> = None;
            let mut cur = p;
            let mut junction: Option<Pix> = None;
            while path.len() <= max_len {
                let step: Vec<Pix> = neighbors(cur, &pts)
                    .into_iter()
                    .filter(|&q| Some(q) != prev && !removed.contains(&q))
                    .collect();
                if step.is_empty() {
                    break;
                }
                if step.len() > 1 {
                    junction = Some(cur);
                    break;
                }
                let nxt = step[0];
                if deg.get(&nxt).copied().unwrap_or(0) >= 3 {
                    junction = Some(nxt);
                    break;
                }
                path.push(nxt);
                prev = Some(cur);
                cur = nxt;
            }
            if junction.is_some() && path.len() < max_len {
                for px in path {
                    removed.insert(px);
                }
            }
        }
        if removed.is_empty() {
            break;
        }
        for r in removed {
            pts.remove(&r);
        }
    }
    pts
}

pub fn cluster_nodes(
    pts: &HashSet<Pix>,
) -> (Vec<Vec<Pix>>, HashMap<Pix, i32>, HashMap<Pix, usize>) {
    let mut deg: HashMap<Pix, usize> = HashMap::with_capacity(pts.len());
    let mut node_px: HashSet<Pix> = HashSet::new();
    for &p in pts {
        let d = neighbors(p, pts).len();
        deg.insert(p, d);
        if d != 2 {
            node_px.insert(p);
        }
    }
    let mut sorted_node_px: Vec<Pix> = node_px.iter().copied().collect();
    sorted_node_px.sort_unstable();

    let mut pix2node: HashMap<Pix, i32> = HashMap::new();
    let mut nodes: Vec<Vec<Pix>> = Vec::new();
    for p in sorted_node_px {
        if pix2node.contains_key(&p) {
            continue;
        }
        let nid = nodes.len() as i32;
        let mut comp = vec![p];
        pix2node.insert(p, nid);
        let mut stack = vec![p];
        while let Some(q) = stack.pop() {
            for r in neighbors(q, &node_px) {
                if !pix2node.contains_key(&r) {
                    pix2node.insert(r, nid);
                    comp.push(r);
                    stack.push(r);
                }
            }
        }
        nodes.push(comp);
    }
    (nodes, pix2node, deg)
}

pub fn build_edges(
    pts: &HashSet<Pix>,
    pix2node: &HashMap<Pix, i32>,
) -> Vec<Edge> {
    let mut used: HashSet<(Pix, Pix)> = HashSet::new();
    let mut edges: Vec<Edge> = Vec::new();

    let mut node_keys: Vec<Pix> = pix2node.keys().copied().collect();
    node_keys.sort_unstable();

    for p in node_keys {
        for q in neighbors(p, pts) {
            if pix2node.contains_key(&q) || used.contains(&(p, q)) {
                continue;
            }
            let mut path = vec![p, q];
            used.insert((p, q));
            used.insert((q, p));
            let mut prev = p;
            let mut cur = q;
            let mut end_node: Option<i32> = None;
            loop {
                let step: Vec<Pix> = neighbors(cur, pts)
                    .into_iter()
                    .filter(|&nb| nb != prev)
                    .collect();
                if step.len() != 1 {
                    break;
                }
                let nxt = step[0];
                used.insert((cur, nxt));
                used.insert((nxt, cur));
                path.push(nxt);
                if let Some(&nid) = pix2node.get(&nxt) {
                    end_node = Some(nid);
                    break;
                }
                prev = cur;
                cur = nxt;
            }
            if let Some(b_id) = end_node {
                edges.push(Edge {
                    a: pix2node[&p],
                    b: b_id,
                    pts: path,
                    is_loop: false,
                });
            }
        }
    }

    // Замкнутые петли без единого узла (все пиксели степени 2)
    let mut covered: HashSet<Pix> = HashSet::new();
    for e in &edges {
        for &pt in &e.pts {
            covered.insert(pt);
        }
    }
    let mut rem: Vec<Pix> = pts
        .iter()
        .copied()
        .filter(|p| !covered.contains(p) && !pix2node.contains_key(p))
        .collect();
    rem.sort_unstable();

    for p in rem {
        if covered.contains(&p) {
            continue;
        }
        let mut lp = vec![p];
        covered.insert(p);
        let mut prev: Option<Pix> = None;
        let mut cur = p;
        loop {
            let step: Vec<Pix> = neighbors(cur, pts)
                .into_iter()
                .filter(|&q| Some(q) != prev)
                .collect();
            let Some(&nxt) = step.first() else {
                break;
            };
            if covered.contains(&nxt) {
                break;
            }
            lp.push(nxt);
            covered.insert(nxt);
            prev = Some(cur);
            cur = nxt;
        }
        if lp.len() > 2 {
            let neg_id = -1 - (edges.len() as i32);
            edges.push(Edge {
                a: neg_id,
                b: neg_id,
                pts: lp,
                is_loop: true,
            });
        }
    }

    edges
}

fn edge_dir(path: &[Pix], side: usize, look: usize) -> (f64, f64) {
    let (p, q) = if side == 0 {
        (path[0], path[look.min(path.len() - 1)])
    } else {
        let last = path.len() - 1;
        (path[last], path[last.saturating_sub(look)])
    };
    let vx = (q.0 - p.0) as f64;
    let vy = (q.1 - p.1) as f64;
    let n = vx.hypot(vy);
    if n == 0.0 {
        (0.0, 0.0)
    } else {
        (vx / n, vy / n)
    }
}

/// Сшивка рёбер графа через узлы по наиболее прямому направлению (`dot <= min_dot`).
pub fn join_edges(edges: &[Edge], min_dot: f64) -> Vec<Vec<Pix>> {
    let mut by_node: HashMap<i32, Vec<(usize, usize, (f64, f64))>> = HashMap::new();
    for (i, e) in edges.iter().enumerate() {
        if e.is_loop || e.pts.is_empty() {
            continue;
        }
        by_node
            .entry(e.a)
            .or_default()
            .push((i, 0, edge_dir(&e.pts, 0, 8)));
        by_node
            .entry(e.b)
            .or_default()
            .push((i, 1, edge_dir(&e.pts, 1, 8)));
    }

    let mut pair: HashMap<(usize, usize), (usize, usize)> = HashMap::new();
    for ends in by_node.values() {
        let mut free = ends.clone();
        while free.len() >= 2 {
            let mut best: Option<(f64, usize, usize)> = None;
            for x in 0..free.len() {
                for y in (x + 1)..free.len() {
                    if free[x].0 == free[y].0 {
                        continue;
                    }
                    let d = free[x].2 .0 * free[y].2 .0 + free[x].2 .1 * free[y].2 .1;
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, x, y));
                    }
                }
            }
            let Some((dot, x, y)) = best else {
                break;
            };
            if dot > min_dot {
                break;
            }
            let (ea, sa, _) = free[x];
            let (eb, sb, _) = free[y];
            pair.insert((ea, sa), (eb, sb));
            pair.insert((eb, sb), (ea, sa));
            free.remove(y);
            free.remove(x);
        }
    }

    let mut visited = vec![false; edges.len()];
    let mut chains: Vec<Vec<Pix>> = Vec::new();

    // Открытые цепочки и одиночные петли
    for (i, e) in edges.iter().enumerate() {
        if visited[i] {
            continue;
        }
        if e.is_loop {
            visited[i] = true;
            let mut lp = e.pts.clone();
            if let Some(&first) = lp.first() {
                lp.push(first);
            }
            chains.push(lp);
            continue;
        }
        let open_side = [0usize, 1usize]
            .into_iter()
            .find(|&s| !pair.contains_key(&(i, s)));
        let Some(start_side) = open_side else {
            continue;
        };

        let mut out: Vec<Pix> = Vec::new();
        let mut cur_e = i;
        let mut cur_side = start_side;
        loop {
            visited[cur_e] = true;
            let pts = &edges[cur_e].pts;
            if cur_side == 0 {
                if out.is_empty() {
                    out.extend_from_slice(pts);
                } else {
                    out.extend_from_slice(&pts[1..]);
                }
            } else if out.is_empty() {
                out.extend(pts.iter().rev().copied());
            } else {
                out.extend(pts.iter().rev().skip(1).copied());
            }
            let other = 1 - cur_side;
            let Some(&(nxt_e, nxt_side)) = pair.get(&(cur_e, other)) else {
                break;
            };
            if visited[nxt_e] {
                break;
            }
            cur_e = nxt_e;
            cur_side = nxt_side;
        }
        chains.push(out);
    }

    // Замкнутые циклы из нескольких сшитых рёбер
    for i in 0..edges.len() {
        if visited[i] {
            continue;
        }
        let mut out: Vec<Pix> = Vec::new();
        let mut cur_e = i;
        let mut cur_side = 0usize;
        while !visited[cur_e] {
            visited[cur_e] = true;
            let pts = &edges[cur_e].pts;
            if cur_side == 0 {
                if out.is_empty() {
                    out.extend_from_slice(pts);
                } else {
                    out.extend_from_slice(&pts[1..]);
                }
            } else if out.is_empty() {
                out.extend(pts.iter().rev().copied());
            } else {
                out.extend(pts.iter().rev().skip(1).copied());
            }
            let other = 1 - cur_side;
            let Some(&(nxt_e, nxt_side)) = pair.get(&(cur_e, other)) else {
                break;
            };
            if nxt_e == i && nxt_side == 0 {
                if let (Some(&first), Some(&last)) = (out.first(), out.last()) {
                    if last != first {
                        out.push(first);
                    }
                }
                break;
            }
            if visited[nxt_e] {
                break;
            }
            cur_e = nxt_e;
            cur_side = nxt_side;
        }
        if out.len() > 1 {
            chains.push(out);
        }
    }

    chains
}

pub fn dedupe_pix(points: Vec<Pix>) -> Vec<Pix> {
    let mut out = Vec::with_capacity(points.len());
    for p in points {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

pub fn dedupe_pts(points: Vec<Point>) -> Vec<Point> {
    let mut out = Vec::with_capacity(points.len());
    for p in points {
        if out.last() != Some(&p) {
            out.push(p);
        }
    }
    out
}

fn outward(path: &[Point], side: usize, look: usize) -> (f64, f64) {
    let (a, b) = if side == 0 {
        (path[0], path[look.min(path.len() - 1)])
    } else {
        let last = path.len() - 1;
        (path[last], path[last.saturating_sub(look)])
    };
    let vx = a.0 - b.0;
    let vy = a.1 - b.1;
    let n = vx.hypot(vy);
    if n == 0.0 {
        (0.0, 0.0)
    } else {
        (vx / n, vy / n)
    }
}

/// Замыкание мелких 1–3 пикс. разрывов между концами цепочек, направленными друг на друга.
pub fn bridge_chains(
    chains: Vec<Vec<Point>>,
    tol: f64,
    passes: usize,
) -> Vec<Vec<Point>> {
    let mut chains: Vec<Vec<Point>> = chains.into_iter().filter(|c| c.len() > 1).collect();
    if tol <= 0.0 {
        return chains;
    }

    for _ in 0..passes {
        let mut ends: Vec<(Point, usize, usize)> = Vec::with_capacity(chains.len() * 2);
        for (i, c) in chains.iter().enumerate() {
            ends.push((c[0], i, 0));
            ends.push((*c.last().unwrap(), i, 1));
        }

        let mut grid: HashMap<(i64, i64), Vec<(Point, usize, usize)>> = HashMap::new();
        for &(pt, i, side) in &ends {
            let key = ((pt.0 / tol).floor() as i64, (pt.1 / tol).floor() as i64);
            grid.entry(key).or_default().push((pt, i, side));
        }

        let mut used: HashSet<usize> = HashSet::new();
        let mut skip: HashSet<usize> = HashSet::new();
        for &(pt, i, side) in &ends {
            if used.contains(&i) || skip.contains(&i) {
                continue;
            }
            let gx = (pt.0 / tol).floor() as i64;
            let gy = (pt.1 / tol).floor() as i64;
            let mut best: Option<(f64, usize, usize)> = None;
            for dx in -1..=1 {
                for dy in -1..=1 {
                    let Some(cell) = grid.get(&(gx + dx, gy + dy)) else {
                        continue;
                    };
                    for &(qt, j, jside) in cell {
                        if j == i || used.contains(&j) {
                            continue;
                        }
                        let d = (qt.0 - pt.0).hypot(qt.1 - pt.1);
                        if d > tol || d == 0.0 {
                            continue;
                        }
                        let dvec = ((qt.0 - pt.0) / d, (qt.1 - pt.1) / d);
                        let oi = outward(&chains[i], side, 6);
                        let oj = outward(&chains[j], jside, 6);
                        let a1 = oi.0 * dvec.0 + oi.1 * dvec.1;
                        let a2 = -(oj.0 * dvec.0 + oj.1 * dvec.1);
                        if a1 < 0.35 || a2 < 0.35 {
                            continue;
                        }
                        let score = d - 0.5 * (a1 + a2);
                        if best.is_none_or(|b| score < b.0) {
                            best = Some((score, j, jside));
                        }
                    }
                }
            }
            let Some((_, j, jside)) = best else {
                continue;
            };
            let mut a = if side == 1 {
                chains[i].clone()
            } else {
                chains[i].iter().rev().copied().collect()
            };
            if jside == 0 {
                a.extend_from_slice(&chains[j]);
            } else {
                a.extend(chains[j].iter().rev().copied());
            }
            chains[i] = a;
            used.insert(j);
            skip.insert(i);
        }

        if used.is_empty() {
            break;
        }
        chains = chains
            .into_iter()
            .enumerate()
            .filter_map(|(k, c)| if used.contains(&k) { None } else { Some(c) })
            .collect();
    }

    chains.into_iter().map(dedupe_pts).collect()
}

/// Итеративное упрощение полилинии алгоритмом Рамера — Дугласа — Пейкера.
pub fn rdp(points: &[Point], eps: f64) -> Vec<Point> {
    let n = points.len();
    if n < 3 {
        return points.to_vec();
    }
    let mut keep = vec![false; n];
    keep[0] = true;
    keep[n - 1] = true;
    let mut stack = vec![(0usize, n - 1)];

    while let Some((i, j)) = stack.pop() {
        if j <= i + 1 {
            continue;
        }
        let p0 = points[i];
        let p1 = points[j];
        let dx = p1.0 - p0.0;
        let dy = p1.1 - p0.1;
        let norm = dx.hypot(dy);

        let mut max_d = -1.0f64;
        let mut max_idx = i + 1;
        for (m, &pm) in points.iter().enumerate().take(j).skip(i + 1) {
            let d = if norm == 0.0 {
                (pm.0 - p0.0).hypot(pm.1 - p0.1)
            } else {
                (dx * (p0.1 - pm.1) - (p0.0 - pm.0) * dy).abs() / norm
            };
            if d > max_d {
                max_d = d;
                max_idx = m;
            }
        }
        if max_d > eps {
            keep[max_idx] = true;
            stack.push((i, max_idx));
            stack.push((max_idx, j));
        }
    }

    points
        .iter()
        .enumerate()
        .filter_map(|(idx, &pt)| if keep[idx] { Some(pt) } else { None })
        .collect()
}

pub fn skeleton_to_chains(skel: &Mask, spur_px: usize) -> (Vec<Vec<Pix>>, usize, usize) {
    let pts = prune_spurs(pixel_set(skel), spur_px, 6);
    let (nodes, pix2node, _deg) = cluster_nodes(&pts);
    let edges = build_edges(&pts, &pix2node);
    let chains = join_edges(&edges, -0.35);
    let clean: Vec<Vec<Pix>> = chains
        .into_iter()
        .map(dedupe_pix)
        .filter(|c| c.len() > 1)
        .collect();
    (clean, edges.len(), nodes.len())
}
