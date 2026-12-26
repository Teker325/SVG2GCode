//! Извлечение видимой геометрии из SVG / SVGZ (без внешних векторных библиотек).
//!
//! Поддерживает `<path>`, базовые фигуры, вложенные `<g>` / `<svg>`, `transform`,
//! наследование стилей, CSS-селекторы со специфичностью и `!important`,
//! `<use>` / `<symbol viewBox>`, `<switch>`, физические единицы и проценты,
//! цвета с альфой, аппроксимацию градиентов, белые вырезы (knockouts), `.svgz`
//! и защиту от XML `<!ENTITY>`.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;
use std::io::Read;
use std::path::Path;

use flate2::read::GzDecoder;
use roxmltree::{Document, Node, NodeId, ParsingOptions};

use crate::pathparse::{self, Point, Subpath};

pub type Mat = [f64; 6];
pub type BBox = (f64, f64, f64, f64);

const PRESENTATION: &[&str] = &[
    "fill",
    "stroke",
    "fill-opacity",
    "stroke-opacity",
    "fill-rule",
    "stroke-width",
    "visibility",
    "color",
    "display",
    "opacity",
    "stroke-linecap",
    "stroke-linejoin",
    "stop-color",
    "stop-opacity",
];

const INHERITED: &[&str] = &[
    "fill",
    "stroke",
    "fill-opacity",
    "stroke-opacity",
    "fill-rule",
    "stroke-width",
    "visibility",
    "color",
    "stroke-linecap",
    "stroke-linejoin",
];

fn default_style() -> HashMap<String, String> {
    let mut m = HashMap::with_capacity(12);
    m.insert("fill".into(), "#000000".into());
    m.insert("stroke".into(), "none".into());
    m.insert("fill-opacity".into(), "1".into());
    m.insert("stroke-opacity".into(), "1".into());
    m.insert("fill-rule".into(), "nonzero".into());
    m.insert("stroke-width".into(), "1".into());
    m.insert("visibility".into(), "visible".into());
    m.insert("color".into(), "#000000".into());
    m.insert("stroke-linecap".into(), "butt".into());
    m.insert("stroke-linejoin".into(), "miter".into());
    m
}

fn is_shape_tag(tag: &str) -> bool {
    matches!(
        tag,
        "path" | "rect" | "circle" | "ellipse" | "line" | "polyline" | "polygon"
    )
}

fn is_skip_tag(tag: &str) -> bool {
    matches!(
        tag,
        "defs"
            | "clipPath"
            | "mask"
            | "pattern"
            | "marker"
            | "symbol"
            | "title"
            | "desc"
            | "metadata"
            | "style"
            | "script"
            | "filter"
            | "linearGradient"
            | "radialGradient"
            | "stop"
    )
}

#[derive(Clone, Debug)]
pub struct Shape {
    pub subpaths: Vec<Subpath>,
    pub fill: String,
    pub stroke: String,
    pub fill_opacity: f64,
    pub stroke_opacity: f64,
    pub stroke_width: f64,
    pub fill_rule: String,
    pub stroke_linecap: String,
    pub is_knockout: bool,
}

impl Shape {
    pub fn fill_visible(&self) -> bool {
        is_paintable(&self.fill, self.fill_opacity)
            && (!is_white(&self.fill) || self.is_knockout)
    }

    pub fn stroke_visible(&self) -> bool {
        is_paintable(&self.stroke, self.stroke_opacity)
            && self.stroke_width > 0.0
            && (!is_white(&self.stroke) || self.is_knockout)
    }

    pub fn contour_visible(&self) -> bool {
        self.fill_visible() || self.stroke_visible()
    }

    pub fn dark_fill(&self) -> bool {
        is_paintable(&self.fill, self.fill_opacity) && is_dark(&self.fill)
    }

    pub fn dark_stroke(&self) -> bool {
        is_paintable(&self.stroke, self.stroke_opacity)
            && self.stroke_width > 0.0
            && is_dark(&self.stroke)
    }

    pub fn white_fill(&self) -> bool {
        is_paintable(&self.fill, self.fill_opacity) && is_white(&self.fill)
    }

    pub fn white_stroke(&self) -> bool {
        is_paintable(&self.stroke, self.stroke_opacity)
            && self.stroke_width > 0.0
            && is_white(&self.stroke)
    }
}

#[inline]
pub fn mat_identity() -> Mat {
    [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
}

#[inline]
pub fn mat_mul(m1: Mat, m2: Mat) -> Mat {
    let [a1, b1, c1, d1, e1, f1] = m1;
    let [a2, b2, c2, d2, e2, f2] = m2;
    [
        a1 * a2 + c1 * b2,
        b1 * a2 + d1 * b2,
        a1 * c2 + c1 * d2,
        b1 * c2 + d1 * d2,
        a1 * e2 + c1 * f2 + e1,
        b1 * e2 + d1 * f2 + f1,
    ]
}

#[inline]
pub fn mat_point(m: Mat, p: Point) -> Point {
    let [a, b, c, d, e, f] = m;
    (a * p.0 + c * p.1 + e, b * p.0 + d * p.1 + f)
}

/// Извлечь все числа с плавающей точкой из строки (включая сжатую запись SVG `10-20` / `.5.5`).
pub fn extract_numbers(s: &str) -> Vec<f64> {
    let bytes = s.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < n {
        let b = bytes[i];
        if !(b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')) {
            i += 1;
            continue;
        }
        let start = i;
        let mut p = i;
        if matches!(bytes[p], b'+' | b'-') {
            p += 1;
        }
        let mut has_digits = false;
        while p < n && bytes[p].is_ascii_digit() {
            p += 1;
            has_digits = true;
        }
        if p < n && bytes[p] == b'.' {
            p += 1;
            while p < n && bytes[p].is_ascii_digit() {
                p += 1;
                has_digits = true;
            }
        }
        if !has_digits {
            i += 1;
            continue;
        }
        if p < n && matches!(bytes[p], b'e' | b'E') {
            let mut ep = p + 1;
            if ep < n && matches!(bytes[ep], b'+' | b'-') {
                ep += 1;
            }
            let es = ep;
            while ep < n && bytes[ep].is_ascii_digit() {
                ep += 1;
            }
            if ep > es {
                p = ep;
            }
        }
        if let Ok(v) = s[start..p].parse::<f64>() {
            if v.is_finite() {
                out.push(v);
            }
        }
        i = p;
    }
    out
}

pub fn parse_transform(text: Option<&str>) -> Mat {
    let Some(t) = text else {
        return mat_identity();
    };
    let mut final_m = mat_identity();
    let mut rest = t;
    while let Some(open) = rest.find('(') {
        let name_part = rest[..open].trim();
        let name = name_part
            .rsplit(|c: char| !c.is_ascii_alphabetic())
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find(')') else {
            break;
        };
        let args = &after_open[..close];
        rest = &after_open[close + 1..];

        let vals = extract_numbers(args);
        let m = match name.as_str() {
            "matrix" if vals.len() >= 6 => [vals[0], vals[1], vals[2], vals[3], vals[4], vals[5]],
            "translate" if !vals.is_empty() => {
                let ty = if vals.len() > 1 { vals[1] } else { 0.0 };
                [1.0, 0.0, 0.0, 1.0, vals[0], ty]
            }
            "scale" if !vals.is_empty() => {
                let sy = if vals.len() > 1 { vals[1] } else { vals[0] };
                [vals[0], 0.0, 0.0, sy, 0.0, 0.0]
            }
            "rotate" if !vals.is_empty() => {
                let ang = vals[0].to_radians();
                let (si, co) = ang.sin_cos();
                let r = [co, si, -si, co, 0.0, 0.0];
                if vals.len() >= 3 {
                    let (cx, cy) = (vals[1], vals[2]);
                    let t1 = [1.0, 0.0, 0.0, 1.0, cx, cy];
                    let t2 = [1.0, 0.0, 0.0, 1.0, -cx, -cy];
                    mat_mul(mat_mul(t1, r), t2)
                } else {
                    r
                }
            }
            "skewx" if !vals.is_empty() => [1.0, 0.0, vals[0].to_radians().tan(), 1.0, 0.0, 0.0],
            "skewy" if !vals.is_empty() => [1.0, vals[0].to_radians().tan(), 0.0, 1.0, 0.0, 0.0],
            _ => continue,
        };
        final_m = mat_mul(final_m, m);
    }
    final_m
}

// ------------------------------------------------------------------ CSS

#[derive(Clone, Debug)]
struct SimpleSelector {
    tag: Option<String>,
    ids: Vec<String>,
    classes: Vec<String>,
}

#[derive(Clone, Debug)]
struct CssRule {
    spec: (usize, usize, usize),
    order: usize,
    parts: Vec<(Option<char>, SimpleSelector)>,
    normal: Vec<(String, String)>,
    important: Vec<(String, String)>,
}

fn parse_decls(text: &str) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let mut normal = Vec::new();
    let mut important = Vec::new();
    for part in text.split(';') {
        let Some((k_raw, v_raw)) = part.split_once(':') else {
            continue;
        };
        let k = k_raw.trim().to_ascii_lowercase();
        let mut v = v_raw.trim().to_string();
        if k.is_empty() || v.is_empty() {
            continue;
        }
        let mut is_imp = false;
        if let Some(bang_idx) = v.rfind('!') {
            if v[bang_idx + 1..].trim().eq_ignore_ascii_case("important") {
                v = v[..bang_idx].trim().to_string();
                is_imp = true;
            }
        }
        if v.is_empty() {
            continue;
        }
        if is_imp {
            important.push((k, v));
        } else {
            normal.push((k, v));
        }
    }
    (normal, important)
}

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_' || c == '-'
}

fn parse_simple_selector(sel: &str) -> Option<SimpleSelector> {
    let sel = sel.trim();
    if sel.is_empty() || sel.chars().any(|c| matches!(c, '[' | ']' | ':' | '+' | '~')) {
        return None;
    }
    let mut chars = sel.char_indices().peekable();
    let mut tag: Option<String> = None;

    if let Some(&(_, first)) = chars.peek() {
        if first == '*' {
            chars.next();
            tag = Some("*".into());
        } else if first.is_ascii_alphabetic() || first == '_' {
            let mut end = 0usize;
            while let Some(&(idx, c)) = chars.peek() {
                if is_ident_char(c) {
                    end = idx + c.len_utf8();
                    chars.next();
                } else {
                    break;
                }
            }
            tag = Some(sel[..end].to_ascii_lowercase());
        }
    }

    let mut ids = Vec::new();
    let mut classes = Vec::new();

    while let Some((_, ch)) = chars.next() {
        if ch != '.' && ch != '#' {
            return None;
        }
        let mut ident = String::new();
        while let Some(&(_, c)) = chars.peek() {
            if is_ident_char(c) {
                ident.push(c);
                chars.next();
            } else {
                break;
            }
        }
        if ident.is_empty() {
            return None;
        }
        if ch == '.' {
            classes.push(ident);
        } else {
            ids.push(ident);
        }
    }

    if tag.is_none() && ids.is_empty() && classes.is_empty() {
        return None;
    }
    let norm_tag = match tag.as_deref() {
        Some("*") | None => None,
        Some(t) => Some(t.to_string()),
    };
    Some(SimpleSelector {
        tag: norm_tag,
        ids,
        classes,
    })
}

fn tokenize_selector(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for ch in raw.chars() {
        if ch == '>' {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(">".into());
        } else if ch.is_whitespace() {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(ch);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn compile_selector(
    raw: &str,
) -> Option<(Vec<(Option<char>, SimpleSelector)>, (usize, usize, usize))> {
    let raw = raw.trim();
    if raw.is_empty() || raw.starts_with('@') {
        return None;
    }
    let tokens = tokenize_selector(raw);
    let mut parts: Vec<(Option<char>, SimpleSelector)> = Vec::new();
    let mut comb = ' ';
    let (mut spec_id, mut spec_cls, mut spec_tag) = (0usize, 0usize, 0usize);

    for tok in tokens {
        if tok == ">" {
            comb = '>';
            continue;
        }
        let simple = parse_simple_selector(&tok)?;
        spec_id += simple.ids.len();
        spec_cls += simple.classes.len();
        if simple.tag.is_some() {
            spec_tag += 1;
        }
        let c = if parts.is_empty() { None } else { Some(comb) };
        parts.push((c, simple));
        comb = ' ';
    }
    if parts.is_empty() {
        return None;
    }
    Some((parts, (spec_id, spec_cls, spec_tag)))
}

fn match_simple(node: Node<'_, '_>, simple: &SimpleSelector) -> bool {
    if let Some(ref t) = simple.tag {
        if !node.tag_name().name().eq_ignore_ascii_case(t) {
            return false;
        }
    }
    if !simple.ids.is_empty() {
        let Some(el_id) = node.attribute("id") else {
            return false;
        };
        if simple.ids.iter().any(|id| id != el_id) {
            return false;
        }
    }
    if !simple.classes.is_empty() {
        let cls_attr = node.attribute("class").unwrap_or("");
        for req in &simple.classes {
            if !cls_attr.split_whitespace().any(|c| c == req) {
                return false;
            }
        }
    }
    true
}

fn match_selector(
    ancestors: &[Node<'_, '_>],
    node: Node<'_, '_>,
    parts: &[(Option<char>, SimpleSelector)],
) -> bool {
    if !match_simple(node, &parts.last().unwrap().1) {
        return false;
    }
    if parts.len() == 1 {
        return true;
    }
    let mut idx: isize = ancestors.len() as isize - 1;
    for p_i in (0..parts.len() - 1).rev() {
        let comb = parts[p_i + 1].0.unwrap_or(' ');
        let target = &parts[p_i].1;
        if comb == '>' {
            if idx < 0 || !match_simple(ancestors[idx as usize], target) {
                return false;
            }
            idx -= 1;
        } else {
            let mut found = false;
            while idx >= 0 {
                if match_simple(ancestors[idx as usize], target) {
                    found = true;
                    idx -= 1;
                    break;
                }
                idx -= 1;
            }
            if !found {
                return false;
            }
        }
    }
    true
}

fn strip_css_comments(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(s) = rest.find("/*") {
        out.push_str(&rest[..s]);
        if let Some(e) = rest[s + 2..].find("*/") {
            rest = &rest[s + 2 + e + 2..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

fn iter_css_blocks(raw_text: &str) -> Vec<(String, String)> {
    let clean = strip_css_comments(raw_text);
    let bytes = clean.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut blocks = Vec::new();
    while i < n {
        let Some(rel_brace) = clean[i..].find('{') else {
            break;
        };
        let brace = i + rel_brace;
        let sel = clean[i..brace].trim().to_string();
        let mut depth = 1usize;
        let mut j = brace + 1;
        while j < n && depth > 0 {
            if bytes[j] == b'{' {
                depth += 1;
            } else if bytes[j] == b'}' {
                depth -= 1;
            }
            j += 1;
        }
        let end_body = if depth == 0 { j - 1 } else { n };
        let body = clean[brace + 1..end_body].to_string();
        i = j;
        if sel.starts_with('@') {
            continue;
        }
        if !sel.is_empty() && !body.is_empty() {
            blocks.push((sel, body));
        }
    }
    blocks
}

fn collect_css_rules(doc: &Document<'_>) -> Vec<CssRule> {
    let mut rules = Vec::new();
    let mut order = 0usize;
    for node in doc.descendants() {
        if !node.is_element() || node.tag_name().name() != "style" {
            continue;
        }
        let mut css_text = String::new();
        for ch in node.children() {
            if let Some(t) = ch.text() {
                css_text.push_str(t);
            }
        }
        if css_text.is_empty() {
            continue;
        }
        for (sel_group, body) in iter_css_blocks(&css_text) {
            let (normal, important) = parse_decls(&body);
            if normal.is_empty() && important.is_empty() {
                continue;
            }
            for sel in sel_group.split(',') {
                let Some((parts, spec)) = compile_selector(sel) else {
                    continue;
                };
                order += 1;
                rules.push(CssRule {
                    spec,
                    order,
                    parts,
                    normal: normal.clone(),
                    important: important.clone(),
                });
            }
        }
    }
    rules
}

fn own_props(
    ancestors: &[Node<'_, '_>],
    node: Node<'_, '_>,
    rules: &[CssRule],
) -> HashMap<String, String> {
    let mut own: HashMap<String, String> = HashMap::new();
    for &k in PRESENTATION {
        if let Some(v) = node.attribute(k) {
            own.insert(k.to_string(), v.to_string());
        }
    }

    let mut normal_hits: Vec<((usize, usize, usize), usize, &[(String, String)])> = Vec::new();
    let mut imp_hits: Vec<((usize, usize, usize), usize, &[(String, String)])> = Vec::new();
    for rule in rules {
        if match_selector(ancestors, node, &rule.parts) {
            if !rule.normal.is_empty() {
                normal_hits.push((rule.spec, rule.order, &rule.normal));
            }
            if !rule.important.is_empty() {
                imp_hits.push((rule.spec, rule.order, &rule.important));
            }
        }
    }
    normal_hits.sort_by_key(|h| (h.0, h.1));
    imp_hits.sort_by_key(|h| (h.0, h.1));

    for (_, _, decls) in normal_hits {
        for (k, v) in decls {
            own.insert(k.clone(), v.clone());
        }
    }
    if let Some(inline_style) = node.attribute("style") {
        let (st_norm, st_imp) = parse_decls(inline_style);
        for (k, v) in st_norm {
            own.insert(k, v);
        }
        for (_, _, decls) in imp_hits {
            for (k, v) in decls {
                own.insert(k.clone(), v.clone());
            }
        }
        for (k, v) in st_imp {
            own.insert(k, v);
        }
    } else {
        for (_, _, decls) in imp_hits {
            for (k, v) in decls {
                own.insert(k.clone(), v.clone());
            }
        }
    }
    own
}

// ------------------------------------------------------------------ Числа, единицы, цвета

fn parse_float(v: Option<&str>, default: f64) -> f64 {
    let Some(s) = v else {
        return default;
    };
    match s.trim().parse::<f64>() {
        Ok(val) if val.is_finite() => val,
        _ => default,
    }
}

pub fn parse_length(v: Option<&str>, default: f64, percent_base: f64) -> f64 {
    let Some(raw) = v else {
        return default;
    };
    let s = raw.trim();
    if s.is_empty() {
        return default;
    }
    let split_idx = s
        .find(|c: char| c.is_ascii_alphabetic() || c == '%')
        .unwrap_or(s.len());
    // Учитываем научную нотацию 1e-3px
    let mut num_end = split_idx;
    if split_idx < s.len() && matches!(s.as_bytes()[split_idx], b'e' | b'E') {
        let after_e = &s[split_idx + 1..];
        let mut off = 0usize;
        if after_e.starts_with(['+', '-']) {
            off += 1;
        }
        let digits: usize = after_e[off..]
            .chars()
            .take_while(|c| c.is_ascii_digit())
            .map(|c| c.len_utf8())
            .sum();
        if digits > 0 {
            num_end = split_idx + 1 + off + digits;
        }
    }

    let Ok(val) = s[..num_end].trim().parse::<f64>() else {
        return default;
    };
    if !val.is_finite() {
        return default;
    }
    let unit = s[num_end..].trim().to_ascii_lowercase();
    match unit.as_str() {
        "" | "px" => val,
        "%" => val * percent_base / 100.0,
        "in" => val * 96.0,
        "cm" => val * (96.0 / 2.54),
        "mm" => val * (96.0 / 25.4),
        "pt" => val * (96.0 / 72.0),
        "pc" => val * 16.0,
        _ => val,
    }
}

fn parse_alpha_token(tok: &str) -> Option<f64> {
    let t = tok.trim();
    if let Some(pct) = t.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        return Some((v / 100.0).clamp(0.0, 1.0));
    }
    let v: f64 = t.parse().ok()?;
    Some(v.clamp(0.0, 1.0))
}

fn parse_rgb_channel(tok: &str) -> Option<u8> {
    let t = tok.trim();
    if let Some(pct) = t.strip_suffix('%') {
        let v: f64 = pct.trim().parse().ok()?;
        return Some((v * 2.55).round().clamp(0.0, 255.0) as u8);
    }
    let v: f64 = t.parse().ok()?;
    Some(v.round().clamp(0.0, 255.0) as u8)
}

fn hsl_to_rgb(h_deg: f64, s: f64, l: f64) -> (u8, u8, u8) {
    let h = h_deg.rem_euclid(360.0) / 360.0;
    if s <= 0.0 {
        let gray = (l * 255.0).round().clamp(0.0, 255.0) as u8;
        return (gray, gray, gray);
    }
    let q = if l < 0.5 {
        l * (1.0 + s)
    } else {
        l + s - l * s
    };
    let p = 2.0 * l - q;
    let hue2rgb = |mut t: f64| -> f64 {
        if t < 0.0 {
            t += 1.0;
        }
        if t > 1.0 {
            t -= 1.0;
        }
        if t < 1.0 / 6.0 {
            return p + (q - p) * 6.0 * t;
        }
        if t < 0.5 {
            return q;
        }
        if t < 2.0 / 3.0 {
            return p + (q - p) * (2.0 / 3.0 - t) * 6.0;
        }
        p
    };
    let r = (hue2rgb(h + 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    let g = (hue2rgb(h) * 255.0).round().clamp(0.0, 255.0) as u8;
    let b = (hue2rgb(h - 1.0 / 3.0) * 255.0).round().clamp(0.0, 255.0) as u8;
    (r, g, b)
}

fn named_color_rgb(low: &str) -> Option<(u8, u8, u8)> {
    Some(match low {
        "black" => (0, 0, 0),
        "white" => (255, 255, 255),
        "red" => (255, 0, 0),
        "lime" => (0, 255, 0),
        "blue" => (0, 0, 255),
        "yellow" => (255, 255, 0),
        "cyan" | "aqua" => (0, 255, 255),
        "magenta" | "fuchsia" => (255, 0, 255),
        "silver" => (192, 192, 192),
        "gray" | "grey" => (128, 128, 128),
        "maroon" => (128, 0, 0),
        "olive" => (128, 128, 0),
        "green" => (0, 128, 0),
        "purple" => (128, 0, 128),
        "teal" => (0, 128, 128),
        "navy" => (0, 0, 128),
        "orange" => (255, 165, 0),
        "darkgray" | "darkgrey" => (169, 169, 169),
        "dimgray" | "dimgrey" => (105, 105, 105),
        "lightgray" | "lightgrey" => (211, 211, 211),
        "gainsboro" => (220, 220, 220),
        "whitesmoke" => (245, 245, 245),
        "snow" => (255, 250, 250),
        "ivory" => (255, 255, 240),
        "floralwhite" => (255, 250, 240),
        "ghostwhite" => (248, 248, 255),
        "aliceblue" => (240, 248, 255),
        "azure" => (240, 255, 255),
        "mintcream" => (245, 255, 250),
        "honeydew" => (240, 255, 240),
        "seashell" => (255, 245, 238),
        "beige" => (245, 245, 220),
        "oldlace" => (253, 245, 230),
        "linen" => (250, 240, 230),
        "antiquewhite" => (250, 235, 215),
        "brown" => (165, 42, 42),
        "darkred" => (139, 0, 0),
        "firebrick" => (178, 34, 34),
        "crimson" => (220, 20, 60),
        "tomato" => (255, 99, 71),
        "coral" => (255, 127, 80),
        "indianred" => (205, 92, 92),
        "orangered" => (255, 69, 0),
        "darkorange" => (255, 140, 0),
        "gold" => (255, 215, 0),
        "darkgreen" => (0, 100, 0),
        "forestgreen" => (34, 139, 34),
        "seagreen" => (46, 139, 87),
        "darkslategray" | "darkslategrey" => (47, 79, 79),
        "slategray" | "slategrey" => (112, 128, 144),
        "midnightblue" => (25, 25, 112),
        "darkblue" => (0, 0, 139),
        "mediumblue" => (0, 0, 205),
        "royalblue" => (65, 105, 225),
        "steelblue" => (70, 130, 180),
        "dodgerblue" => (30, 144, 255),
        "deepskyblue" => (0, 191, 255),
        "indigo" => (75, 0, 130),
        "darkslateblue" => (72, 61, 139),
        "darkviolet" => (148, 0, 211),
        "darkmagenta" => (139, 0, 139),
        "rebeccapurple" => (102, 51, 153),
        "saddlebrown" => (139, 69, 19),
        "sienna" => (160, 82, 45),
        "chocolate" => (210, 105, 30),
        "peru" => (205, 133, 63),
        "pink" => (255, 192, 203),
        "hotpink" => (255, 105, 180),
        "deeppink" => (255, 20, 147),
        _ => return None,
    })
}

pub fn color_rgba(color: &str) -> Option<(u8, u8, u8, f64)> {
    let c = color.trim();
    if c.is_empty() {
        return None;
    }
    let low = c.to_ascii_lowercase();
    if low == "none" || low == "transparent" || low.starts_with("url(") {
        return None;
    }
    if let Some(hex) = c.strip_prefix('#') {
        if hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
            match hex.len() {
                3 => {
                    let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                    let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                    let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                    return Some((r, g, b, 1.0));
                }
                4 => {
                    let r = u8::from_str_radix(&hex[0..1], 16).ok()? * 17;
                    let g = u8::from_str_radix(&hex[1..2], 16).ok()? * 17;
                    let b = u8::from_str_radix(&hex[2..3], 16).ok()? * 17;
                    let a = u8::from_str_radix(&hex[3..4], 16).ok()? * 17;
                    return Some((r, g, b, a as f64 / 255.0));
                }
                6 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    return Some((r, g, b, 1.0));
                }
                8 => {
                    let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                    let a = u8::from_str_radix(&hex[6..8], 16).ok()?;
                    return Some((r, g, b, a as f64 / 255.0));
                }
                _ => return None,
            }
        }
    }

    if let (Some(open), Some( stripped )) = (c.find('('), c.strip_suffix(')')) {
        let fn_name = stripped[..open].trim().to_ascii_lowercase();
        let raw_args = stripped[open + 1..].trim();
        let mut alpha = 1.0f64;
        let parts: Vec<&str> = if let Some((main_p, alpha_p)) = raw_args.split_once('/') {
            alpha = parse_alpha_token(alpha_p)?;
            main_p
                .split(|ch: char| ch.is_whitespace() || ch == ',')
                .filter(|s| !s.is_empty())
                .collect()
        } else if raw_args.contains(',') {
            raw_args.split(',').map(|s| s.trim()).collect()
        } else {
            raw_args.split_whitespace().collect()
        };

        if matches!(fn_name.as_str(), "rgb" | "rgba") {
            if parts.len() < 3 {
                return None;
            }
            let r = parse_rgb_channel(parts[0])?;
            let g = parse_rgb_channel(parts[1])?;
            let b = parse_rgb_channel(parts[2])?;
            if parts.len() >= 4 {
                alpha = parse_alpha_token(parts[3])?;
            }
            return Some((r, g, b, alpha));
        }
        if matches!(fn_name.as_str(), "hsl" | "hsla") {
            if parts.len() < 3 {
                return None;
            }
            let h_str = parts[0].trim().to_ascii_lowercase();
            let h_deg: f64 = if let Some(v) = h_str.strip_suffix("deg") {
                v.trim().parse().ok()?
            } else if let Some(v) = h_str.strip_suffix("rad") {
                v.trim().parse::<f64>().ok()?.to_degrees()
            } else if let Some(v) = h_str.strip_suffix("turn") {
                v.trim().parse::<f64>().ok()? * 360.0
            } else if let Some(v) = h_str.strip_suffix("grad") {
                v.trim().parse::<f64>().ok()? * 0.9
            } else {
                h_str.parse().ok()?
            };
            let s = (parts[1].trim().trim_end_matches('%').parse::<f64>().ok()? / 100.0)
                .clamp(0.0, 1.0);
            let l = (parts[2].trim().trim_end_matches('%').parse::<f64>().ok()? / 100.0)
                .clamp(0.0, 1.0);
            if parts.len() >= 4 {
                alpha = parse_alpha_token(parts[3])?;
            }
            let (r, g, b) = hsl_to_rgb(h_deg, s, l);
            return Some((r, g, b, alpha));
        }
    }

    if let Some((r, g, b)) = named_color_rgb(&low) {
        return Some((r, g, b, 1.0));
    }
    None
}

pub fn color_rgb(color: &str) -> Option<(u8, u8, u8)> {
    let (r, g, b, a) = color_rgba(color)?;
    if a <= 0.005 {
        return None;
    }
    Some((r, g, b))
}

pub fn is_paintable(color: &str, opacity: f64) -> bool {
    if opacity <= 0.005 {
        return false;
    }
    let Some((_, _, _, a)) = color_rgba(color) else {
        return false;
    };
    (a * opacity) > 0.005
}

pub fn is_white(color: &str) -> bool {
    let Some((r, g, b)) = color_rgb(color) else {
        return false;
    };
    r.min(g).min(b) >= 250
}

pub fn is_dark(color: &str) -> bool {
    let Some((r, g, b)) = color_rgb(color) else {
        return false;
    };
    let lum = 0.299 * (r as f64) + 0.587 * (g as f64) + 0.114 * (b as f64);
    lum < 160.0
}

pub fn shape_bbox(subpaths: &[Subpath]) -> Option<BBox> {
    let mut x0 = f64::INFINITY;
    let mut y0 = f64::INFINITY;
    let mut x1 = f64::NEG_INFINITY;
    let mut y1 = f64::NEG_INFINITY;
    let mut any = false;
    for (pts, _) in subpaths {
        for &(x, y) in pts {
            any = true;
            if x < x0 {
                x0 = x;
            }
            if y < y0 {
                y0 = y;
            }
            if x > x1 {
                x1 = x;
            }
            if y > y1 {
                y1 = y;
            }
        }
    }
    if any {
        Some((x0, y0, x1, y1))
    } else {
        None
    }
}

fn bboxes_overlap(b1: BBox, b2: BBox) -> bool {
    !(b1.2 < b2.0 || b2.2 < b1.0 || b1.3 < b2.1 || b2.3 < b1.1)
}

// ------------------------------------------------------------------ Загрузка XML / SVGZ

fn read_svg_bytes(svg_path: &Path) -> Result<Vec<u8>, String> {
    let raw = std::fs::read(svg_path).map_err(|e| format!("Не удалось открыть файл: {e}"))?;
    let is_svgz = svg_path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("svgz"))
        || (raw.len() >= 2 && raw[0] == 0x1f && raw[1] == 0x8b);
    if is_svgz {
        let mut dec = GzDecoder::new(&raw[..]);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)
            .map_err(|e| format!("Ошибка распаковки SVGZ: {e}"))?;
        Ok(out)
    } else {
        Ok(raw)
    }
}

fn check_xml_safe(xml_text: &str) -> Result<(), String> {
    // Запрещаем любые декларации <!ENTITY> (защита от Billion Laughs / XXE)
    let bytes = xml_text.as_bytes();
    let needle = b"<!entity";
    if bytes.len() >= needle.len() {
        for win in bytes.windows(needle.len()) {
            if win.eq_ignore_ascii_case(needle) {
                return Err("Обнаружены запрещённые XML-сущности (<!ENTITY>).".to_string());
            }
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ Extractor

fn viewbox_matrix(
    vb_str: Option<&str>,
    x: f64,
    y: f64,
    w: Option<f64>,
    h: Option<f64>,
    par: Option<&str>,
) -> (Mat, Option<(f64, f64)>) {
    let Some(vbs) = vb_str else {
        return ([1.0, 0.0, 0.0, 1.0, x, y], None);
    };
    let nums = extract_numbers(vbs);
    if nums.len() != 4 || nums[2] <= 0.0 || nums[3] <= 0.0 {
        return ([1.0, 0.0, 0.0, 1.0, x, y], None);
    }
    let (vx, vy, vw, vh) = (nums[0], nums[1], nums[2], nums[3]);
    let (Some(w), Some(h)) = (w, h) else {
        return ([1.0, 0.0, 0.0, 1.0, x - vx, y - vy], Some((vw, vh)));
    };
    if w <= 0.0 || h <= 0.0 {
        return ([1.0, 0.0, 0.0, 1.0, x - vx, y - vy], Some((vw, vh)));
    }
    let par_str = par.unwrap_or("xMidYMid meet").trim();
    let mut toks = par_str.split_whitespace();
    let align = toks.next().unwrap_or("xMidYMid").to_ascii_lowercase();
    if align == "none" {
        let (sx, sy) = (w / vw, h / vh);
        return (
            [sx, 0.0, 0.0, sy, x - vx * sx, y - vy * sy],
            Some((vw, vh)),
        );
    }
    let mode = toks.next().unwrap_or("meet").to_ascii_lowercase();
    let s = if mode == "slice" {
        (w / vw).max(h / vh)
    } else {
        (w / vw).min(h / vh)
    };
    let dx = w - vw * s;
    let dy = h - vh * s;
    let ox = if align.contains("xmin") {
        0.0
    } else if align.contains("xmax") {
        dx
    } else {
        dx / 2.0
    };
    let oy = if align.contains("ymin") {
        0.0
    } else if align.contains("ymax") {
        dy
    } else {
        dy / 2.0
    };
    (
        [s, 0.0, 0.0, s, x + ox - vx * s, y + oy - vy * s],
        Some((vw, vh)),
    )
}

fn node_href<'a>(node: Node<'a, '_>) -> Option<&'a str> {
    node.attribute("href")
        .or_else(|| node.attribute(("http://www.w3.org/1999/xlink", "href")))
}

fn parse_url_id(url_str: &str) -> Option<&str> {
    let s = url_str.trim();
    if !s.get(..4)?.eq_ignore_ascii_case("url(") {
        return None;
    }
    let inner = s[4..].strip_suffix(')')?.trim();
    let unquoted = inner.trim_matches(['\'', '"']).trim();
    unquoted.strip_prefix('#')
}

struct Extractor<'a, 'input> {
    rules: Vec<CssRule>,
    ids: HashMap<String, Node<'a, 'input>>,
    shapes: Vec<Shape>,
    warnings: Vec<String>,
    seen_warn: HashSet<String>,
    vb_w: f64,
    vb_h: f64,
    unit: f64,
}

impl<'a, 'input> Extractor<'a, 'input> {
    fn new(doc: &'a Document<'input>) -> Self {
        let root = doc.root_element();
        let rules = collect_css_rules(doc);
        let mut ids = HashMap::new();
        for node in doc.descendants() {
            if node.is_element() {
                if let Some(id) = node.attribute("id") {
                    if !id.is_empty() {
                        ids.insert(id.to_string(), node);
                    }
                }
            }
        }

        let (vb_w, vb_h) = if let Some(vb) = root.attribute("viewBox") {
            let vals = extract_numbers(vb);
            if vals.len() == 4 && vals[2] > 0.0 && vals[3] > 0.0 {
                (vals[2].abs(), vals[3].abs())
            } else {
                (
                    parse_length(root.attribute("width"), 300.0, 100.0).max(1.0),
                    parse_length(root.attribute("height"), 300.0, 100.0).max(1.0),
                )
            }
        } else {
            (
                parse_length(root.attribute("width"), 300.0, 100.0).max(1.0),
                parse_length(root.attribute("height"), 300.0, 100.0).max(1.0),
            )
        };
        let mut unit = vb_w.max(vb_h) / 1000.0;
        if unit <= 1e-9 {
            unit = 1.0;
        }

        Self {
            rules,
            ids,
            shapes: Vec::new(),
            warnings: Vec::new(),
            seen_warn: HashSet::new(),
            vb_w,
            vb_h,
            unit,
        }
    }

    fn warn_once(&mut self, msg: impl Into<String>) {
        let s = msg.into();
        if self.seen_warn.insert(s.clone()) {
            self.warnings.push(s);
        }
    }

    fn ancestors_of(node: Node<'a, 'input>) -> Vec<Node<'a, 'input>> {
        let mut chain: Vec<Node<'a, 'input>> = node
            .ancestors()
            .skip(1)
            .filter(|n| n.is_element())
            .collect();
        chain.reverse();
        chain
    }

    fn resolve_gradient_color(
        &self,
        url_str: &str,
        visited: &mut HashSet<String>,
    ) -> Option<String> {
        let gid = parse_url_id(url_str)?;
        if !visited.insert(gid.to_string()) {
            return None;
        }
        let &el = self.ids.get(gid)?;
        let tag = el.tag_name().name();
        if !matches!(tag, "linearGradient" | "radialGradient") {
            return None;
        }
        let stops: Vec<Node<'a, 'input>> = el
            .children()
            .filter(|ch| ch.is_element() && ch.tag_name().name() == "stop")
            .collect();
        if stops.is_empty() {
            if let Some(href) = node_href(el) {
                if href.starts_with('#') {
                    return self.resolve_gradient_color(&format!("url({href})"), visited);
                }
            }
            return None;
        }
        let mut r_sum = 0.0;
        let mut g_sum = 0.0;
        let mut b_sum = 0.0;
        let mut w_sum = 0.0;
        let mut a_max = 0.0f64;
        for st in stops {
            let anc = Self::ancestors_of(st);
            let props = own_props(&anc, st, &self.rules);
            let sc = props
                .get("stop-color")
                .map(|s| s.as_str())
                .unwrap_or("#000000");
            let so = parse_float(props.get("stop-opacity").map(|s| s.as_str()), 1.0)
                .clamp(0.0, 1.0);
            let Some((r, g, b, a)) = color_rgba(sc) else {
                continue;
            };
            let eff_a = a * so;
            if eff_a > a_max {
                a_max = eff_a;
            }
            r_sum += (r as f64) * eff_a;
            g_sum += (g as f64) * eff_a;
            b_sum += (b as f64) * eff_a;
            w_sum += eff_a;
        }
        if w_sum <= 0.005 {
            return None;
        }
        Some(format!(
            "rgba({},{},{},{:.3})",
            (r_sum / w_sum).round() as u8,
            (g_sum / w_sum).round() as u8,
            (b_sum / w_sum).round() as u8,
            a_max
        ))
    }

    fn defs_default_style(&self, el: Node<'a, 'input>) -> HashMap<String, String> {
        let mut style = HashMap::new();
        for anc in Self::ancestors_of(el) {
            let tag = anc.tag_name().name();
            if matches!(tag, "svg" | "defs") {
                continue;
            }
            let anc_anc = Self::ancestors_of(anc);
            let own = own_props(&anc_anc, anc, &self.rules);
            for &k in INHERITED {
                if let Some(v) = own.get(k) {
                    style.insert(k.to_string(), v.clone());
                }
            }
        }
        style
    }

    fn resolve_color(&mut self, color: Option<&str>, style: &HashMap<String, String>) -> String {
        let Some(raw) = color else {
            return "none".into();
        };
        let c = raw.trim();
        if c.eq_ignore_ascii_case("currentcolor") {
            return style
                .get("color")
                .cloned()
                .unwrap_or_else(|| "#000000".into());
        }
        if c.len() >= 4 && c[..4].eq_ignore_ascii_case("url(") {
            let mut visited = HashSet::new();
            if let Some(approx) = self.resolve_gradient_color(c, &mut visited) {
                self.warn_once("Градиенты (url(#...)) аппроксимированы средним цветом.");
                return approx;
            }
            self.warn_once("Градиенты/паттерны (url(#...)) не поддерживаются — пропущены.");
            return "none".into();
        }
        c.to_string()
    }

    fn check_switch_child(child: Node<'a, 'input>) -> bool {
        let tag = child.tag_name().name();
        if matches!(
            tag,
            "foreignObject" | "script" | "style" | "title" | "desc" | "metadata"
        ) {
            return false;
        }
        if child.attribute("requiredFeatures").is_some()
            || child.attribute("requiredExtensions").is_some()
        {
            return false;
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn visit(
        &mut self,
        el: Node<'a, 'input>,
        parent_mat: Mat,
        parent_style: &HashMap<String, String>,
        parent_opacity: f64,
        use_stack: &HashSet<NodeId>,
        mut vp_size: (f64, f64),
        ancestors: &[Node<'a, 'input>],
        allow_symbol: bool,
    ) {
        if !el.is_element() {
            return;
        }
        let tag = el.tag_name().name();
        if tag == "style" || (is_skip_tag(tag) && !(tag == "symbol" && allow_symbol)) {
            return;
        }
        if matches!(
            tag,
            "image" | "text" | "tspan" | "textPath" | "foreignObject"
        ) {
            if tag == "image" {
                self.warn_once(
                    "Растровые изображения (image) не переводятся — нужна трассировка в вектор.",
                );
            } else if tag == "foreignObject" {
                self.warn_once("Элементы foreignObject не поддерживаются.");
            } else {
                self.warn_once(
                    "Текст (text) не переводится — переведите его в кривые (Object to Path) или удалите.",
                );
            }
            return;
        }

        let is_root = ancestors.is_empty() && tag == "svg";
        let own = own_props(ancestors, el, &self.rules);
        let mut style = parent_style.clone();
        for &k in INHERITED {
            if let Some(v) = own.get(k) {
                style.insert(k.to_string(), v.clone());
            }
        }
        if own
            .get("display")
            .is_some_and(|d| d.trim().eq_ignore_ascii_case("none"))
        {
            return;
        }
        let own_op = parse_float(own.get("opacity").map(|s| s.as_str()), 1.0).clamp(0.0, 1.0);
        let op = parent_opacity * own_op;
        if op <= 0.005 {
            return;
        }

        let (vw, vh) = vp_size;
        let local_mat = parse_transform(el.attribute("transform"));
        let mut mat = mat_mul(parent_mat, local_mat);

        if tag == "svg" && !is_root {
            let sx = parse_length(el.attribute("x"), 0.0, vw);
            let sy = parse_length(el.attribute("y"), 0.0, vh);
            let sw = el.attribute("width").map(|w| parse_length(Some(w), vw, vw));
            let sh = el.attribute("height").map(|h| parse_length(Some(h), vh, vh));
            let (vb_m, inner_vp) = viewbox_matrix(
                el.attribute("viewBox"),
                sx,
                sy,
                sw,
                sh,
                el.attribute("preserveAspectRatio"),
            );
            mat = mat_mul(mat, vb_m);
            if let Some(ivp) = inner_vp {
                vp_size = ivp;
            } else if let (Some(w), Some(h)) = (sw, sh) {
                if w > 0.0 && h > 0.0 {
                    vp_size = (w, h);
                }
            }
        }

        let mut next_anc = Vec::with_capacity(ancestors.len() + 1);
        next_anc.extend_from_slice(ancestors);
        next_anc.push(el);

        if tag == "switch" {
            for child in el.children().filter(|n| n.is_element()) {
                if Self::check_switch_child(child) {
                    self.visit(child, mat, &style, op, use_stack, vp_size, &next_anc, false);
                    break;
                }
            }
            return;
        }

        if matches!(tag, "g" | "svg" | "a" | "symbol") {
            for child in el.children().filter(|n| n.is_element()) {
                self.visit(child, mat, &style, op, use_stack, vp_size, &next_anc, false);
            }
            return;
        }

        if tag == "use" {
            let href = node_href(el).unwrap_or("");
            if let Some(ref_id) = href.strip_prefix('#') {
                if let Some(&ref_node) = self.ids.get(ref_id) {
                    if !use_stack.contains(&ref_node.id()) {
                        let tx = parse_length(el.attribute("x"), 0.0, vw);
                        let ty = parse_length(el.attribute("y"), 0.0, vh);
                        let uw = el.attribute("width").map(|w| parse_length(Some(w), 0.0, vw));
                        let uh = el.attribute("height").map(|h| parse_length(Some(h), 0.0, vh));
                        let mut m2 = mat_mul(mat, [1.0, 0.0, 0.0, 1.0, tx, ty]);
                        let mut ref_vp = vp_size;
                        if ref_node.tag_name().name() == "symbol"
                            && ref_node.attribute("viewBox").is_some()
                        {
                            let (vb_m, inner_vp) = viewbox_matrix(
                                ref_node.attribute("viewBox"),
                                0.0,
                                0.0,
                                uw,
                                uh,
                                ref_node.attribute("preserveAspectRatio"),
                            );
                            m2 = mat_mul(m2, vb_m);
                            if let Some(ivp) = inner_vp {
                                ref_vp = ivp;
                            }
                        } else if let (Some(w), Some(h)) = (uw, uh) {
                            if w > 0.0 && h > 0.0 {
                                ref_vp = (w, h);
                            }
                        }

                        let mut merged_style = style.clone();
                        for (k, v) in self.defs_default_style(ref_node) {
                            if !own.contains_key(&k) {
                                merged_style.insert(k, v);
                            }
                        }
                        let mut next_stack = use_stack.clone();
                        next_stack.insert(ref_node.id());
                        self.visit(
                            ref_node,
                            m2,
                            &merged_style,
                            op,
                            &next_stack,
                            ref_vp,
                            &next_anc,
                            true,
                        );
                    }
                }
            } else {
                self.warn_once("Внешние ссылки <use> не поддерживаются.");
            }
            return;
        }

        if is_shape_tag(tag) {
            let [a, b, c, d, _, _] = mat;
            let mut local_scale = a.hypot(b).max(c.hypot(d));
            if !local_scale.is_finite() || local_scale <= 1e-9 {
                local_scale = 1.0;
            }
            let local_unit = self.unit / local_scale;
            let subpaths = self.shape_subpaths(el, tag, local_unit, vp_size);
            if subpaths.is_empty() {
                return;
            }

            let linecap = style
                .get("stroke-linecap")
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "butt".into());
            let mut transformed: Vec<Subpath> = Vec::new();
            for (pts, closed) in subpaths {
                let is_raw_dot = pts.len() == 2 && pts[0] == pts[1];
                let mut out: Vec<Point> = Vec::with_capacity(pts.len() + 1);
                for p in pts {
                    let q = mat_point(mat, p);
                    if out.last() != Some(&q) {
                        out.push(q);
                    }
                }
                if out.len() > 1 {
                    if closed && out.first() != out.last() {
                        let p0 = out[0];
                        out.push(p0);
                    }
                    transformed.push((out, closed));
                } else if is_raw_dot && out.len() == 1 && matches!(linecap.as_str(), "round" | "square") {
                    transformed.push((vec![out[0], out[0]], closed));
                }
            }
            if transformed.is_empty() {
                return;
            }

            if style
                .get("visibility")
                .is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "hidden" | "collapse"))
            {
                return;
            }

            let fill_raw = style.get("fill").cloned();
            let stroke_raw = style.get("stroke").cloned();
            let fill = self.resolve_color(fill_raw.as_deref(), &style);
            let stroke = self.resolve_color(stroke_raw.as_deref(), &style);
            let fill_op = parse_float(style.get("fill-opacity").map(|s| s.as_str()), 1.0)
                .clamp(0.0, 1.0)
                * op;
            let stroke_op = parse_float(style.get("stroke-opacity").map(|s| s.as_str()), 1.0)
                .clamp(0.0, 1.0)
                * op;
            let diag = vp_size.0.hypot(vp_size.1) / std::f64::consts::SQRT_2;
            let sw = parse_length(style.get("stroke-width").map(|s| s.as_str()), 1.0, diag);
            let det_scale = (a * d - b * c).abs().sqrt();
            let mscale = if det_scale > 1e-12 {
                det_scale
            } else {
                local_scale
            };
            let fill_rule = style
                .get("fill-rule")
                .map(|s| s.trim().to_ascii_lowercase())
                .unwrap_or_else(|| "nonzero".into());

            self.shapes.push(Shape {
                subpaths: transformed,
                fill,
                stroke,
                fill_opacity: fill_op,
                stroke_opacity: stroke_op,
                stroke_width: sw * mscale,
                fill_rule,
                stroke_linecap: linecap,
                is_knockout: false,
            });
            return;
        }

        for child in el.children().filter(|n| n.is_element()) {
            self.visit(child, mat, &style, op, use_stack, vp_size, &next_anc, false);
        }
    }

    fn shape_subpaths(
        &mut self,
        el: Node<'a, 'input>,
        tag: &str,
        unit: f64,
        vp_size: (f64, f64),
    ) -> Vec<Subpath> {
        let (vw, vh) = vp_size;
        let diag = vw.hypot(vh) / std::f64::consts::SQRT_2;
        match tag {
            "path" => {
                let d = el.attribute("d").unwrap_or("").trim();
                if d.is_empty() {
                    return Vec::new();
                }
                match pathparse::parse(d, unit) {
                    Ok(sp) => sp,
                    Err(err) => {
                        self.warn_once(format!("Не удалось разобрать path: {err}"));
                        Vec::new()
                    }
                }
            }
            "rect" => {
                let x = parse_length(el.attribute("x"), 0.0, vw);
                let y = parse_length(el.attribute("y"), 0.0, vh);
                let w = parse_length(el.attribute("width"), 0.0, vw);
                let h = parse_length(el.attribute("height"), 0.0, vh);
                if w <= 0.0 || h <= 0.0 {
                    return Vec::new();
                }
                let mut rx = parse_length(el.attribute("rx"), 0.0, vw);
                let mut ry = parse_length(el.attribute("ry"), 0.0, vh);
                if rx <= 0.0 && ry <= 0.0 {
                    return vec![(
                        vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h), (x, y)],
                        true,
                    )];
                }
                if rx <= 0.0 {
                    rx = ry;
                }
                if ry <= 0.0 {
                    ry = rx;
                }
                rx = rx.min(w / 2.0);
                ry = ry.min(h / 2.0);
                let d = format!(
                    "M {} {} H {} A {} {} 0 0 1 {} {} V {} A {} {} 0 0 1 {} {} H {} A {} {} 0 0 1 {} {} V {} A {} {} 0 0 1 {} {} Z",
                    x + rx,
                    y,
                    x + w - rx,
                    rx,
                    ry,
                    x + w,
                    y + ry,
                    y + h - ry,
                    rx,
                    ry,
                    x + w - rx,
                    y + h,
                    x + rx,
                    rx,
                    ry,
                    x,
                    y + h - ry,
                    y + ry,
                    rx,
                    ry,
                    x + rx,
                    y
                );
                pathparse::parse(&d, unit).unwrap_or_default()
            }
            "circle" | "ellipse" => {
                let cx = parse_length(el.attribute("cx"), 0.0, vw);
                let cy = parse_length(el.attribute("cy"), 0.0, vh);
                let (rx, ry) = if tag == "circle" {
                    let r = parse_length(el.attribute("r"), 0.0, diag);
                    (r, r)
                } else {
                    (
                        parse_length(el.attribute("rx"), 0.0, vw),
                        parse_length(el.attribute("ry"), 0.0, vh),
                    )
                };
                if rx <= 0.0 || ry <= 0.0 {
                    return Vec::new();
                }
                let circ = PI * (3.0 * (rx + ry) - ((3.0 * rx + ry) * (rx + 3.0 * ry)).sqrt());
                let n = ((circ / (unit.max(1e-9) * 1.2)) as usize + 4).clamp(24, 720);
                let mut pts = Vec::with_capacity(n + 1);
                for k in 0..n {
                    let ang = 2.0 * PI * (k as f64) / (n as f64);
                    let (si, co) = ang.sin_cos();
                    pts.push((cx + rx * co, cy + ry * si));
                }
                pts.push(pts[0]);
                vec![(pts, true)]
            }
            "line" => {
                let p1 = (
                    parse_length(el.attribute("x1"), 0.0, vw),
                    parse_length(el.attribute("y1"), 0.0, vh),
                );
                let p2 = (
                    parse_length(el.attribute("x2"), 0.0, vw),
                    parse_length(el.attribute("y2"), 0.0, vh),
                );
                if p1 != p2 {
                    vec![(vec![p1, p2], false)]
                } else {
                    Vec::new()
                }
            }
            "polyline" | "polygon" => {
                let nums = extract_numbers(el.attribute("points").unwrap_or(""));
                let mut pts: Vec<Point> = nums
                    .chunks_exact(2)
                    .map(|ch| (ch[0], ch[1]))
                    .collect();
                if pts.len() < 2 {
                    return Vec::new();
                }
                let closed = tag == "polygon";
                if closed && pts.first() != pts.last() {
                    let p0 = pts[0];
                    pts.push(p0);
                }
                vec![(pts, closed)]
            }
            _ => Vec::new(),
        }
    }
}

/// Прочитать SVG/SVGZ и вернуть `(список видимых Shape с учётом вырезов, предупреждения)`.
pub fn extract_svg(svg_path: &Path) -> Result<(Vec<Shape>, Vec<String>), String> {
    let raw = read_svg_bytes(svg_path)?;
    let xml_str = std::str::from_utf8(&raw)
        .map_err(|e| format!("SVG не в кодировке UTF-8: {e}"))?;
    let xml_str = xml_str.strip_prefix('\u{feff}').unwrap_or(xml_str);
    check_xml_safe(xml_str)?;

    let doc = Document::parse_with_options(
        xml_str,
        ParsingOptions {
            allow_dtd: true,
            nodes_limit: u32::MAX,
        },
    )
    .map_err(|e| format!("Ошибка разбора XML: {e}"))?;

    let mut ex = Extractor::new(&doc);
    let root = doc.root_element();
    let style0 = default_style();
    let stack0 = HashSet::new();
    ex.visit(
        root,
        mat_identity(),
        &style0,
        1.0,
        &stack0,
        (ex.vb_w, ex.vb_h),
        &[],
        false,
    );

    let mut visible: Vec<Shape> = Vec::new();
    let mut prior_dark_bboxes: Vec<BBox> = Vec::new();
    for mut sh in ex.shapes {
        let Some(bb) = shape_bbox(&sh.subpaths) else {
            continue;
        };
        if sh.contour_visible() || sh.dark_fill() || sh.dark_stroke() {
            prior_dark_bboxes.push(bb);
            visible.push(sh);
        } else if (sh.white_fill() || sh.white_stroke())
            && prior_dark_bboxes.iter().any(|&pb| bboxes_overlap(bb, pb))
        {
            sh.is_knockout = true;
            visible.push(sh);
        }
    }
    Ok((visible, ex.warnings))
}

/// Полилинии для режима «Контур» (включая белые вырезы поверх тёмных фигур).
pub fn contour_paths(shapes: &[Shape]) -> Vec<Vec<Point>> {
    let mut out = Vec::new();
    for sh in shapes {
        if !sh.contour_visible() {
            continue;
        }
        for (pts, _) in &sh.subpaths {
            if pts.len() > 1 {
                out.push(pts.clone());
            }
        }
    }
    out
}
