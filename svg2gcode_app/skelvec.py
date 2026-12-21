"""Skeleton -> polylines via graph decomposition (no 1px gaps at junctions).

A Zhang-Suen skeleton is a 1 px graph.  Naive walking stops at junctions and
the stroke gets a 1-2 px gap, which shows as a dash on paper.  Here:

1. junction pixels (degree != 2) are clustered into single nodes;
2. chains of degree-2 pixels between node clusters become graph edges;
3. edges are stitched through every node by choosing the straightest pair,
   so a stroke that passes a junction stays one continuous stroke.
"""

import math
from collections import defaultdict

import numpy as np

N8 = [(-1, -1), (-1, 0), (-1, 1), (0, 1), (1, 1), (1, 0), (1, -1), (0, -1)]


def pixel_set(skel):
    ys, xs = np.nonzero(skel)
    return {(int(y), int(x)) for y, x in zip(ys, xs)}


def neighbors(p, pts):
    y, x = p
    return [(y + dy, x + dx) for dy, dx in N8 if (y + dy, x + dx) in pts]


def prune_spurs(pts, max_len=14, rounds=6):
    """Delete dead-end branches shorter than max_len pixels.

    Only spurs that run into a junction are cut, so isolated short strokes
    (dots, hatch ticks) survive.
    """
    for _ in range(rounds):
        deg = {p: len(neighbors(p, pts)) for p in pts}
        removed = set()
        for p, d in deg.items():
            if d != 1 or p in removed:
                continue
            path = [p]
            prev, cur = None, p
            junction = None
            while len(path) <= max_len:
                step = [q for q in neighbors(cur, pts) if q != prev and q not in removed]
                if not step:
                    break
                if len(step) > 1:
                    junction = cur
                    break
                nxt = step[0]
                if deg.get(nxt, 0) >= 3:
                    junction = nxt
                    break
                path.append(nxt)
                prev, cur = cur, nxt
            if junction is not None and len(path) < max_len:
                removed.update(path)
        if not removed:
            break
        pts = pts - removed
    return pts


def cluster_nodes(pts):
    """Group 8-connected junction/leaf pixels into single nodes."""
    deg = {p: len(neighbors(p, pts)) for p in pts}
    node_px = {p for p in pts if deg[p] != 2}
    pix2node = {}
    nodes = []
    for p in node_px:
        if p in pix2node:
            continue
        comp = [p]
        pix2node[p] = len(nodes)
        stack = [p]
        while stack:
            q = stack.pop()
            for r in neighbors(q, node_px):
                if r not in pix2node:
                    pix2node[r] = len(nodes)
                    comp.append(r)
                    stack.append(r)
        nodes.append(comp)
    return nodes, pix2node, deg


def build_edges(pts, nodes, pix2node, deg):
    used = set()
    edges = []

    def walk(start, first):
        path = [start, first]
        used.add((start, first))
        used.add((first, start))
        prev, cur = start, first
        while True:
            step = [q for q in neighbors(cur, pts) if q != prev]
            if len(step) != 1:
                return path, None
            nxt = step[0]
            used.add((cur, nxt))
            used.add((nxt, cur))
            path.append(nxt)
            if nxt in pix2node:
                return path, pix2node[nxt]
            prev, cur = cur, nxt

    for p in pix2node:
        for q in neighbors(p, pts):
            if q in pix2node or (p, q) in used:
                continue
            path, end_node = walk(p, q)
            if end_node is None:
                continue
            edges.append({"a": pix2node[p], "b": end_node, "pts": path})

    # closed loops with no junction at all
    covered = {pt for e in edges for pt in e["pts"]}
    for p in pts - covered - set(pix2node):
        if p in covered:
            continue
        loop = [p]
        covered.add(p)
        prev, cur = None, p
        while True:
            step = [q for q in neighbors(cur, pts) if q != prev]
            nxt = step[0] if step else None
            if nxt is None or nxt in covered:
                break
            loop.append(nxt)
            covered.add(nxt)
            prev, cur = cur, nxt
        if len(loop) > 2:
            edges.append({"a": -1 - len(edges), "b": -1 - len(edges), "pts": loop,
                          "loop": True})
    return edges


def _dir(path, side, look=8):
    if side == 0:
        p, q = path[0], path[min(look, len(path) - 1)]
    else:
        p, q = path[-1], path[max(0, len(path) - 1 - look)]
    v = (q[0] - p[0], q[1] - p[1])
    n = math.hypot(*v) or 1.0
    return (v[0] / n, v[1] / n)


def join_edges(edges, min_dot=-0.35):
    by_node = defaultdict(list)
    for i, e in enumerate(edges):
        if e.get("loop"):
            continue
        by_node[e["a"]].append((i, 0, _dir(e["pts"], 0)))
        by_node[e["b"]].append((i, 1, _dir(e["pts"], 1)))

    pair = {}
    for node, ends in by_node.items():
        free = ends[:]
        while len(free) >= 2:
            best = None
            for x in range(len(free)):
                for y in range(x + 1, len(free)):
                    if free[x][0] == free[y][0]:
                        continue  # same edge: a short loop, don't eat it
                    d = (free[x][2][0] * free[y][2][0] + free[x][2][1] * free[y][2][1])
                    if best is None or d < best[0]:
                        best = (d, x, y)
            if best is None or best[0] > min_dot:
                break
            _, x, y = best
            ea, sa, _ = free[x]
            eb, sb, _ = free[y]
            pair[(ea, sa)] = (eb, sb)
            pair[(eb, sb)] = (ea, sa)
            for k in sorted((x, y), reverse=True):
                free.pop(k)

    visited = [False] * len(edges)
    chains = []
    for i, e in enumerate(edges):
        if visited[i]:
            continue
        if e.get("loop"):
            visited[i] = True
            chains.append(e["pts"] + [e["pts"][0]])
            continue
        sides = [s for s in (0, 1) if (i, s) not in pair]
        if not sides:
            continue
        out = []
        cur_e, cur_side = i, sides[0]
        while True:
            visited[cur_e] = True
            seg = edges[cur_e]["pts"]
            seg = seg if cur_side == 0 else seg[::-1]
            out.extend(seg if not out else seg[1:])
            other = 1 - cur_side
            if (cur_e, other) not in pair:
                break
            nxt_e, nxt_side = pair[(cur_e, other)]
            if visited[nxt_e]:
                break
            cur_e, cur_side = nxt_e, nxt_side
        chains.append(out)

    for i, e in enumerate(edges):  # closed loops of joined edges
        if visited[i]:
            continue
        out = []
        cur_e, cur_side = i, 0
        while not visited[cur_e]:
            visited[cur_e] = True
            seg = edges[cur_e]["pts"]
            seg = seg if cur_side == 0 else seg[::-1]
            out.extend(seg if not out else seg[1:])
            other = 1 - cur_side
            if (cur_e, other) not in pair:
                break
            nxt_e, nxt_side = pair[(cur_e, other)]
            if nxt_e == i and nxt_side == 0:
                if out and out[-1] != out[0]:
                    out.append(out[0])
                break
            if visited[nxt_e]:
                break
            cur_e, cur_side = nxt_e, nxt_side
        if len(out) > 1:
            chains.append(out)
    return chains


def dedupe(points):
    out = [points[0]]
    for p in points[1:]:
        if p != out[-1]:
            out.append(p)
    return out


def _outward(path, side, look=6):
    """Unit vector leaving the chain at the given end."""
    if side == 0:
        a, b = path[0], path[min(look, len(path) - 1)]
    else:
        a, b = path[-1], path[max(0, len(path) - 1 - look)]
    v = (a[0] - b[0], a[1] - b[1])
    n = math.hypot(*v) or 1.0
    return (v[0] / n, v[1] / n)


def bridge_chains(chains, tol=3.0, passes=6):
    """Join chain ends that are closer than tol px and point at each other.

    Stitching leaves a few 1-3 px gaps between chains that could not be paired
    at a junction; on paper they read as dashes, so they are closed here.
    """
    chains = [list(c) for c in chains if len(c) > 1]
    for _ in range(passes):
        ends = []
        for i, c in enumerate(chains):
            ends.append((c[0], i, 0))
            ends.append((c[-1], i, 1))
        grid = {}
        for pt, i, side in ends:
            key = (int(pt[0] // tol), int(pt[1] // tol))
            grid.setdefault(key, []).append((pt, i, side))

        used = set()
        skip = set()
        for pt, i, side in ends:
            if i in used or i in skip:
                continue
            best = None
            gx, gy = int(pt[0] // tol), int(pt[1] // tol)
            for dx in (-1, 0, 1):
                for dy in (-1, 0, 1):
                    for qt, j, jside in grid.get((gx + dx, gy + dy), ()):
                        if j == i or j in used:
                            continue
                        d = math.dist(pt, qt)
                        if d > tol or d == 0:
                            continue
                        dvec = ((qt[0] - pt[0]) / d, (qt[1] - pt[1]) / d)
                        oi = _outward(chains[i], side)
                        oj = _outward(chains[j], jside)
                        a1 = oi[0] * dvec[0] + oi[1] * dvec[1]
                        a2 = -(oj[0] * dvec[0] + oj[1] * dvec[1])
                        if a1 < 0.35 or a2 < 0.35:
                            continue
                        score = d - 0.5 * (a1 + a2)
                        if best is None or score < best[0]:
                            best = (score, j, jside)
            if best is None:
                continue
            _, j, jside = best
            a = chains[i] if side == 1 else chains[i][::-1]
            b = chains[j] if jside == 0 else chains[j][::-1]
            chains[i] = a + b
            used.add(j)
            skip.add(i)
        chains = [c for k, c in enumerate(chains) if k not in used]
        if not used:
            break
    return [dedupe(c) for c in chains]


def rdp(points, eps):
    """Iterative Ramer-Douglas-Peucker; points are (x, y)."""
    pts = np.asarray(points, dtype=float)
    if len(pts) < 3:
        return [tuple(p) for p in pts]
    keep = np.zeros(len(pts), dtype=bool)
    keep[0] = keep[-1] = True
    stack = [(0, len(pts) - 1)]
    while stack:
        i, j = stack.pop()
        if j <= i + 1:
            continue
        p0, p1 = pts[i], pts[j]
        d = p1 - p0
        n = math.hypot(d[0], d[1])
        seg = pts[i + 1:j]
        if n == 0:
            dist = np.hypot(seg[:, 0] - p0[0], seg[:, 1] - p0[1])
        else:
            dist = np.abs(d[0] * (p0[1] - seg[:, 1]) - (p0[0] - seg[:, 0]) * d[1]) / n
        k = int(np.argmax(dist))
        if dist[k] > eps:
            m = i + 1 + k
            keep[m] = True
            stack.append((i, m))
            stack.append((m, j))
    return [tuple(p) for p in pts[keep]]


def skeleton_to_chains(skel, spur_px=14):
    pts = prune_spurs(pixel_set(skel), max_len=spur_px)
    nodes, pix2node, deg = cluster_nodes(pts)
    edges = build_edges(pts, nodes, pix2node, deg)
    chains = join_edges(edges)
    return [dedupe(c) for c in chains if len(c) > 1], len(edges), len(nodes)
