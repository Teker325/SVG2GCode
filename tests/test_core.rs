//! Полный набор интеграционных тестов SVG2GCode на Rust (36+ тестов, 1-в-1 порт Python-тестов).

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use flate2::write::GzEncoder;
use flate2::Compression;

use svg2gcode_app::{
    cli, core, geometry, i18n, pathparse,
    skeleton::{self, Mask},
    skelvec::{self, Edge},
    updater,
};

static TMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_svg_file(svg_text: &str, name: &str) -> PathBuf {
    let n = TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "svg2gcode_rust_test_{}_{}",
        std::process::id(),
        n
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    if name.ends_with(".svgz") {
        let f = std::fs::File::create(&p).unwrap();
        let mut enc = GzEncoder::new(f, Compression::default());
        enc.write_all(svg_text.as_bytes()).unwrap();
        enc.finish().unwrap();
    } else {
        std::fs::write(&p, svg_text.as_bytes()).unwrap();
    }
    p
}

fn assert_near(a: f64, b: f64, tol: f64) {
    assert!(
        (a - b).abs() <= tol,
        "expected {a} ≈ {b} (tol {tol}, diff {})",
        (a - b).abs()
    );
}

// ===================================================================== PathParseTests

#[test]
fn test_lines_and_close() {
    let sp = pathparse::parse("M 0 0 L 10 0 L 10 10 Z", 1.0).unwrap();
    assert_eq!(sp.len(), 1);
    let (pts, closed) = &sp[0];
    assert!(*closed);
    assert_eq!(pts[0], (0.0, 0.0));
    assert_eq!(*pts.last().unwrap(), (0.0, 0.0));
}

#[test]
fn test_relative_and_multiple_subpaths() {
    let sp = pathparse::parse("M0 0 l10 0 l0 10 z m20 0 h10 v10 z", 1.0).unwrap();
    assert_eq!(sp.len(), 2);
    assert!(sp.iter().all(|(_, closed)| *closed));
}

#[test]
fn test_cubic_and_smooth() {
    let sp = pathparse::parse("M0 0 C 10 20 20 20 30 0 S 50 -20 60 0", 1.0).unwrap();
    let (pts, closed) = &sp[0];
    assert!(!*closed);
    assert_eq!(pts[0], (0.0, 0.0));
    assert_eq!(*pts.last().unwrap(), (60.0, 0.0));
    assert!(pts.len() > 10);
}

#[test]
fn test_arc() {
    let sp = pathparse::parse("M 10 10 A 20 20 0 0 1 50 10 Z", 1.0).unwrap();
    let (pts, closed) = &sp[0];
    assert!(*closed);
    assert_eq!(pts[0], (10.0, 10.0));
    assert_eq!(*pts.last().unwrap(), (10.0, 10.0));
    let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    assert!(min_y < -5.0);
}

#[test]
fn test_multi_arc() {
    let sp = pathparse::parse("M0 0 A 10 10 0 0 1 20 0 A 10 10 0 0 1 0 0 Z", 1.0).unwrap();
    let (pts, _) = &sp[0];
    assert!(pts.len() > 20);
    let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    assert!(min_y < -8.0);
    assert!(max_y > -0.1);
}

#[test]
fn test_compressed_arc_flags() {
    let sp1 = pathparse::parse("M0 0a10 10 0 0120 0", 1.0).unwrap();
    assert_eq!(sp1.len(), 1);
    assert_near(sp1[0].0.last().unwrap().0, 20.0, 1e-6);

    let sp2 = pathparse::parse("M10 10A20 20 0 1050 10Z", 1.0).unwrap();
    assert_eq!(sp2.len(), 1);
    assert!(sp2[0].1);

    let sp3 = pathparse::parse("M20 20a10 10 0 01-10 10 10 10 0 01-10-10", 1.0).unwrap();
    assert_near(sp3[0].0.last().unwrap().0, 0.0, 1e-6);
    assert_near(sp3[0].0.last().unwrap().1, 20.0, 1e-6);
}

#[test]
fn test_unknown_command_raises() {
    assert!(pathparse::parse("M 0 0 R 10 20 30 40", 1.0).is_err());
}

#[test]
fn test_dot_subpaths_preserved() {
    let sp_z = pathparse::parse("M 10 10 z", 1.0).unwrap();
    assert_eq!(sp_z, vec![(vec![(10.0, 10.0), (10.0, 10.0)], true)]);
    let sp_l = pathparse::parse("M 10 10 L 10 10", 1.0).unwrap();
    assert_eq!(sp_l, vec![(vec![(10.0, 10.0), (10.0, 10.0)], false)]);
}

// ===================================================================== GeometryTests

#[test]
fn test_basic_shapes_and_visibility() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">"##,
        r##"<rect width="200" height="100" fill="#ffffff"/>"##,
        r##"<g transform="translate(10 5)">"##,
        r##"<rect x="0" y="0" width="50" height="30" fill="none" stroke="#000" stroke-width="2"/>"##,
        r##"<circle cx="100" cy="50" r="20" fill="#000"/>"##,
        r##"<path d="M 0 0 L 10 10" fill="none" stroke="none"/>"##,
        r##"<line x1="0" y1="0" x2="30" y2="30" stroke="#000" stroke-width="1" display="none"/>"##,
        r##"</g>"##,
        r##"<g opacity="0"><circle cx="20" cy="20" r="5" fill="#000"/></g>"##,
        r##"<text x="0" y="10">Hi</text>"##,
        r##"<image width="10" height="10" href="x.png"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "basic.svg");
    let (shapes, warnings) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 2);
    assert!(warnings.iter().any(|w| w.contains("Текст")));
    assert!(warnings.iter().any(|w| w.contains("Растровые")));
    let paths: Vec<Vec<(f64, f64)>> = shapes
        .iter()
        .flat_map(|s| s.subpaths.iter().map(|(sp, _)| sp.clone()))
        .collect();
    let bbox = core::bbox_of(&paths).unwrap();
    assert_near(bbox.0, 10.0, 1e-3);
    assert_near(bbox.2, 130.0, 1e-2);
    assert_near(bbox.1, 5.0, 1e-3);
    assert_near(bbox.3, 75.0, 1e-2);
}

#[test]
fn test_use_and_css_class() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<style>.ink { fill: none; stroke: #000; stroke-width: 3 }</style>"##,
        r##"<defs><path id="p" class="ink" d="M 0 0 L 20 0 L 20 20"/></defs>"##,
        r##"<use href="#p" x="30" y="40"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "use_css.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 1);
    let pts = &shapes[0].subpaths[0].0;
    assert_eq!(pts[0], (30.0, 40.0));
    assert_eq!(*pts.last().unwrap(), (50.0, 60.0));
}

#[test]
fn test_symbol_not_drawn_directly() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<defs><symbol id="s"><circle cx="10" cy="10" r="5" fill="#000"/></symbol></defs>"##,
        r##"<use href="#s" x="40" y="30"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "sym.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 1);
    let bbox = core::bbox_of(&[shapes[0].subpaths[0].0.clone()]).unwrap();
    assert_near(bbox.0, 45.0, 1e-2);
    assert_near(bbox.2, 55.0, 1e-2);
}

#[test]
fn test_gradient_or_white_fill_skipped() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<rect width="100" height="100" fill="#fff"/>"##,
        r##"<path d="M0 0 L10 0 L10 10" fill="none" stroke="#111" stroke-width="1"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "white.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 1);
}

#[test]
fn test_scaled_group_arc_tessellation() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">"##,
        r##"<g transform="scale(500)">"##,
        r##"<path d="M 0 1 A 1 1 0 0 1 2 1" fill="none" stroke="#000" stroke-width="0.01"/>"##,
        r##"</g></svg>"##
    );
    let p = temp_svg_file(svg, "scaled_arc.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert!(shapes[0].subpaths[0].0.len() > 100);
}

#[test]
fn test_css_specificity_and_compound() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<style>"##,
        r##"path { stroke: #000; stroke-width: 2; }"##,
        r##"rect.st0 { stroke: #000; fill: none; }"##,
        r##"#hide_me { stroke: none; fill: none; }"##,
        r##".show_cls { stroke: #000; }"##,
        r##"</style>"##,
        r##"<path fill="none" d="M0 0 L50 50"/>"##,
        r##"<rect class="st0" x="10" y="10" width="30" height="30" fill="none"/>"##,
        r##"<line id="hide_me" class="show_cls" x1="0" y1="10" x2="50" y2="10" fill="none"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "css_spec.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 2);
}

#[test]
fn test_units_and_percentages() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 500">"##,
        r##"<rect x="0" y="0" width="100%" height="100%" fill="none" stroke="#000"/>"##,
        r##"<rect x="0" y="0" width="10cm" height="100mm" fill="none" stroke="#000"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "units.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    let bb0 = core::bbox_of(&[shapes[0].subpaths[0].0.clone()]).unwrap();
    assert_near(bb0.2, 1000.0, 1e-2);
    assert_near(bb0.3, 500.0, 1e-2);
    let bb1 = core::bbox_of(&[shapes[1].subpaths[0].0.clone()]).unwrap();
    assert_near(bb1.2, bb1.3, 1e-3);
}

#[test]
fn test_alpha_colors_and_knockouts() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<rect x="0" y="0" width="20" height="20" fill="rgba(0, 0, 0, 0)"/>"##,
        r##"<rect x="30" y="0" width="20" height="20" fill="#00000000"/>"##,
        r##"<path d="M0 80 L90 80" fill="none" stroke="rgba(0, 0, 0, 0.9)" stroke-width="4"/>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "alpha.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 1);
    assert!(shapes[0].dark_stroke());

    let donut = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
        r##"<circle cx="50" cy="50" r="40" fill="#000000"/>"##,
        r##"<circle cx="50" cy="50" r="25" fill="#ffffff"/>"##,
        r##"</svg>"##
    );
    let pd = temp_svg_file(donut, "donut.svg");
    let (sh_d, _) = geometry::extract_svg(&pd).unwrap();
    assert_eq!(sh_d.len(), 2);
    let mask = core::rasterize_dark(&sh_d, 400, 8).unwrap();
    assert!(!mask.get(mask.width / 2, mask.height / 2));
}

#[test]
fn test_use_symbol_viewbox_defs_group_and_switch() {
    let svg = concat!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">"##,
        r##"<defs>"##,
        r##"  <symbol id="sym" viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="none" stroke="#000"/></symbol>"##,
        r##"  <g stroke="#000" stroke-width="2"><path id="in_g" fill="none" d="M0 0 L20 20"/></g>"##,
        r##"</defs>"##,
        r##"<use href="#sym" x="0" y="0" width="100" height="100"/>"##,
        r##"<use href="#in_g" x="50" y="50"/>"##,
        r##"<switch>"##,
        r##"  <rect x="0" y="0" width="10" height="10" fill="none" stroke="#000"/>"##,
        r##"  <rect x="0" y="0" width="50" height="50" fill="none" stroke="#000"/>"##,
        r##"</switch>"##,
        r##"</svg>"##
    );
    let p = temp_svg_file(svg, "use_sym_switch.svg");
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    assert_eq!(shapes.len(), 3);
    let bb0 = core::bbox_of(&[shapes[0].subpaths[0].0.clone()]).unwrap();
    assert_near(bb0.2, 100.0, 1e-2);
    assert_near(bb0.3, 100.0, 1e-2);
}

#[test]
fn test_svgz_and_xml_entity_blocked() {
    let svg = r##"<svg xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="0" x2="10" y2="10" stroke="#000"/></svg>"##;
    let p_gz = temp_svg_file(svg, "test.svgz");
    let (shapes, _) = geometry::extract_svg(&p_gz).unwrap();
    assert_eq!(shapes.len(), 1);

    let evil = r##"<!DOCTYPE svg [<!ENTITY a "x">]><svg xmlns="http://www.w3.org/2000/svg"><path d="&a;"/></svg>"##;
    let p_evil = temp_svg_file(evil, "evil.svg");
    assert!(geometry::extract_svg(&p_evil).is_err());
}

// ===================================================================== CoreTests

#[test]
fn test_scale_rotate_and_fit() {
    let p = temp_svg_file(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">"##,
            r##"<rect x="0" y="0" width="100" height="50" fill="none" stroke="#000" stroke-width="1"/>"##,
            r##"<line x1="10" y1="10" x2="90" y2="40" stroke="#000" stroke-width="2"/>"##,
            r##"</svg>"##
        ),
        "rot_fit.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        mode: "contour".into(),
        size_mm: 120.0,
        size_mode: "long".into(),
        rotation: 90,
        page_w: 203.0,
        page_h: 282.0,
        eps_mm: 0.0,
        ..Default::default()
    };
    let plan = eng.compute(&cfg).unwrap();
    assert_near(plan.stats.width_mm, 60.0, 1e-3);
    assert_near(plan.stats.height_mm, 120.0, 1e-3);
    assert_near(plan.fit.x_margin, (203.0 - 60.0) / 2.0, 1e-3);
    assert_near(plan.fit.y_margin, (282.0 - 120.0) / 2.0, 1e-3);
    assert!(core::check_gcode(&plan.gcode(false), &cfg).is_empty());
}

#[test]
fn test_too_big_raises() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><line x1="0" y1="0" x2="100" y2="100" stroke="#000" stroke-width="2"/></svg>"##,
        "too_big.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        size_mm: 300.0,
        page_w: 203.0,
        page_h: 282.0,
        ..Default::default()
    };
    assert!(eng.compute(&cfg).is_err());
}

#[test]
fn test_default_size_fits_square() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><rect x="0" y="0" width="100" height="100" fill="none" stroke="#000"/></svg>"##,
        "sq.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let plan = eng.compute(&core::Config::default()).unwrap();
    assert!(core::check_gcode(&plan.gcode(false), &plan.cfg).is_empty());
}

#[test]
fn test_1d_line_supported() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><line x1="10" y1="50" x2="90" y2="50" stroke="#000" stroke-width="6"/></svg>"##,
        "1d.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    for mode in ["contour", "centerline"] {
        let cfg = core::Config {
            mode: mode.into(),
            size_mm: 100.0,
            raster_px: 400,
            ..Default::default()
        };
        let plan = eng.compute(&cfg).unwrap();
        assert!(core::check_gcode(&plan.gcode(false), &cfg).is_empty());
    }
}

#[test]
fn test_nonzero_fill_rule_no_hole() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><path fill="#000" fill-rule="nonzero" d="M10 40 H90 V60 H10 Z M40 10 H60 V90 H40 Z"/></svg>"##,
        "nonzero.svg",
    );
    let (shapes, _) = geometry::extract_svg(&p).unwrap();
    let mask = core::rasterize_dark(&shapes, 400, 8).unwrap();
    assert!(mask.get(mask.width / 2, mask.height / 2));
}

#[test]
fn test_z_precision_and_nan_validation() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><line x1="0" y1="0" x2="10" y2="20" stroke="#000"/></svg>"##,
        "zprec.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    for (pd, pu) in [(1.255, 0.0), (0.001, 0.0)] {
        let cfg = core::Config {
            size_mm: 100.0,
            pen_down: pd,
            pen_up: pu,
            ..Default::default()
        };
        let plan = eng.compute(&cfg).unwrap();
        assert!(core::check_gcode(&plan.gcode(false), &cfg).is_empty());
    }

    assert!(core::Config { pen_up: f64::NAN, ..Default::default() }.validate().is_err());
    assert!(core::Config { pen_down: f64::INFINITY, ..Default::default() }.validate().is_err());
    assert!(core::Config { rotation: 45, ..Default::default() }.validate().is_err());
    assert!(core::Config { feed_xy: f64::INFINITY, ..Default::default() }.validate().is_err());
    assert!(core::Config { page_w: f64::NAN, ..Default::default() }.validate().is_err());
    assert!(core::Config { eps_mm: f64::NAN, ..Default::default() }.validate().is_err());
    assert!(core::Config { min_len_mm: f64::NAN, ..Default::default() }.validate().is_err());
}

#[test]
fn test_engine_cache_invalidates_on_file_edit() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="0" x2="10" y2="10" stroke="#000"/></svg>"##,
        "cache_edit.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        size_mm: 100.0,
        ..Default::default()
    };
    let p1 = eng.compute(&cfg).unwrap();
    std::fs::write(
        &p,
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg">"##,
            r##"<line x1="0" y1="0" x2="10" y2="10" stroke="#000"/>"##,
            r##"<line x1="0" y1="10" x2="10" y2="0" stroke="#000"/></svg>"##
        ),
    )
    .unwrap();
    eng.open(&p, false).unwrap();
    let p2 = eng.compute(&cfg).unwrap();
    assert_eq!(p1.stats.strokes, 1);
    assert_eq!(p2.stats.strokes, 2);
}

#[test]
fn test_skeleton_converges_on_thick_shape() {
    let mut disk = Mask::new(500, 500);
    for y in 0..500 {
        for x in 0..500 {
            let dx = x as i32 - 250;
            let dy = y as i32 - 250;
            if dx * dx + dy * dy <= 220 * 220 {
                disk.set(x, y, true);
            }
        }
    }
    let skel = skeleton::thin(&disk, None);
    assert!(skel.count() < 50, "expected < 50 skeleton px, got {}", skel.count());
}

#[test]
fn test_skelvec_joins_closed_edge_cycle() {
    let e0: Vec<(i32, i32)> = (0..=10).map(|x| (x, 0)).collect();
    let mut e1: Vec<(i32, i32)> = Vec::new();
    e1.extend((10..20).map(|x| (x, 0)));
    e1.extend((0..20).map(|y| (20, y)));
    e1.extend((-9..=20).rev().map(|x| (x, 20)));
    e1.extend((1..=20).rev().map(|y| (-10, y)));
    e1.extend((-10..=0).map(|x| (x, 0)));

    let chains = skelvec::join_edges(
        &[
            Edge { a: 0, b: 1, pts: e0, is_loop: false },
            Edge { a: 1, b: 0, pts: e1, is_loop: false },
        ],
        -0.35,
    );
    assert_eq!(chains.len(), 1);
    assert_eq!(chains[0].first(), chains[0].last());
}

#[test]
fn test_gcode_structure_yflip() {
    let p = temp_svg_file(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200">"##,
            r##"<path d="M10 10 L90 10 L50 190 Z" fill="none" stroke="#000" stroke-width="2"/>"##,
            r##"<circle cx="50" cy="100" r="20" fill="none" stroke="#000" stroke-width="2"/>"##,
            r##"</svg>"##
        ),
        "yflip.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        mode: "contour".into(),
        size_mm: 150.0,
        size_mode: "height".into(),
        page_w: 203.0,
        page_h: 282.0,
        eps_mm: 0.01,
        ..Default::default()
    };
    let plan = eng.compute(&cfg).unwrap();
    let g = plan.gcode(false);
    assert!(g.contains("G21"));
    assert!(g.contains("G90"));
    assert!(g.contains("G0 Z0.00 F8000"));
    assert!(g.contains("G1 Z5.00 F8000"));
    assert!(core::check_gcode(&g, &cfg).is_empty());
    assert_near(plan.stats.height_mm, 150.0, 1e-2);

    let gy = plan.gcode(true);
    assert!(core::check_gcode(&gy, &cfg).is_empty());
    let first_xy = g.lines().find(|l| l.starts_with("G0 X")).unwrap();
    let first_xy_flip = gy.lines().find(|l| l.starts_with("G0 X")).unwrap();
    let y_top: f64 = first_xy
        .split_whitespace()
        .nth(2)
        .unwrap()
        .trim_start_matches('Y')
        .parse()
        .unwrap();
    let y_flipped: f64 = first_xy_flip
        .split_whitespace()
        .nth(2)
        .unwrap()
        .trim_start_matches('Y')
        .parse()
        .unwrap();
    assert_near(y_top + y_flipped, cfg.page_h, 1e-3);
}

#[test]
fn test_gcode_multiline_warning_and_neg_zero() {
    let p = temp_svg_file(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100"><line x1="0" y1="0" x2="100" y2="100" stroke="#000"/></svg>"##,
        "negzero.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        size_mm: 282.0,
        size_mode: "height".into(),
        page_w: 300.0,
        page_h: 282.0,
        ..Default::default()
    };
    let mut plan = eng.compute(&cfg).unwrap();
    plan.warnings = vec!["line1\nG0 X999 Y999".into()];
    let last_pt = plan.paths[0].last_mut().unwrap();
    last_pt.1 = 282.0 + 4e-7;
    let g = plan.gcode(true);
    assert!(!g.contains("-0.000"));
    assert!(core::check_gcode(&g, &cfg).is_empty());
}

#[test]
fn test_centerline_mode() {
    let p = temp_svg_file(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120">"##,
            r##"<rect width="200" height="120" fill="#fff"/>"##,
            r##"<path d="M20 60 C 60 10, 140 110, 180 60" fill="none" stroke="#000" stroke-width="8" stroke-linecap="round"/>"##,
            r##"</svg>"##
        ),
        "centerline.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let cfg = core::Config {
        mode: "centerline".into(),
        size_mm: 180.0,
        size_mode: "long".into(),
        raster_px: 1000,
        page_w: 203.0,
        page_h: 282.0,
        eps_mm: 0.1,
        ..Default::default()
    };
    let plan = eng.compute(&cfg).unwrap();
    assert!(plan.stats.strokes > 0);
    assert_near(plan.stats.width_mm, 180.0, 1e-2);
    assert!(core::check_gcode(&plan.gcode(false), &cfg).is_empty());
    let plan_again = eng.compute(&cfg).unwrap();
    assert_eq!(plan.stats.strokes, plan_again.stats.strokes);
}

#[test]
fn test_preview_view_zoom_and_pan() {
    let cfg = core::Config {
        page_w: 200.0,
        page_h: 200.0,
        ..Default::default()
    };
    let paths = vec![
        vec![(50.0, 50.0), (150.0, 150.0)],
        vec![(100.0, 100.0), (100.0, 100.0)],
    ];
    let im1 = core::render_preview_view(&paths, &cfg, 400, 400, 1.0, (0.0, 0.0), 28, 0.45);
    let im2 = core::render_preview_view(&paths, &cfg, 400, 400, 4.0, (0.0, 0.0), 28, 0.45);
    let im_out = core::render_preview_view(&paths, &cfg, 400, 400, 4.0, (120.0, 120.0), 28, 0.45);
    assert_eq!((im1.width, im1.height), (400, 400));
    assert_eq!((im2.width, im2.height), (400, 400));
    let dark1 = im1.pixels.iter().filter(|&&v| v < 100).count();
    let dark2 = im2.pixels.iter().filter(|&&v| v < 100).count();
    let dark_out = im_out.pixels.iter().filter(|&&v| v < 100).count();
    assert!(dark2 > dark1);
    assert_eq!(dark_out, 0);
}

#[test]
fn test_fill_modes_hatch_cross_concentric() {
    let p = temp_svg_file(
        concat!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">"##,
            r##"<circle cx="50" cy="50" r="40" fill="#000000"/>"##,
            r##"<circle cx="50" cy="50" r="15" fill="#ffffff"/>"##,
            r##"</svg>"##
        ),
        "fill_donut.svg",
    );
    let mut eng = core::Engine::new();
    eng.open(&p, false).unwrap();
    let base_plan = eng
        .compute(&core::Config {
            size_mm: 100.0,
            fill_mode: "none".into(),
            ..Default::default()
        })
        .unwrap();

    for fmode in ["hatch", "cross", "concentric"] {
        let cfg = core::Config {
            size_mm: 100.0,
            fill_mode: fmode.into(),
            fill_step_mm: 1.5,
            fill_angle: 45.0,
            fill_inset_mm: 0.3,
            ..Default::default()
        };
        let plan = eng.compute(&cfg).unwrap();
        assert!(
            plan.stats.ink_mm > base_plan.stats.ink_mm * 1.5,
            "fill mode {fmode} did not add expected ink"
        );
        assert!(core::check_gcode(&plan.gcode(false), &cfg).is_empty());
        assert!(core::check_gcode(&plan.gcode(true), &cfg).is_empty());
    }

    assert!(core::Config {
        fill_mode: "hatch".into(),
        fill_step_mm: 0.01,
        ..Default::default()
    }
    .validate()
    .is_err());
    assert!(core::Config {
        fill_mode: "bad".into(),
        ..Default::default()
    }
    .validate()
    .is_err());
}

// ===================================================================== Updater, I18n, ReturnHome

#[test]
fn test_version_comparison() {
    assert_eq!(updater::parse_version("v1.0.3"), vec![1, 0, 3]);
    assert_eq!(updater::parse_version("1.2.10-beta"), vec![1, 2, 10]);
    assert!(updater::is_newer_version("v1.0.4", "1.0.3"));
    assert!(updater::is_newer_version("1.0.10", "1.0.2"));
    assert!(updater::is_newer_version("1.1", "1.0.9"));
    assert!(updater::is_newer_version("v2.0.0", "1.0.4"));
    assert!(!updater::is_newer_version("2.0.0", "2.0.0"));
    assert!(!updater::is_newer_version("1.0.4", "2.0.0"));
}

#[test]
fn test_check_for_update_payload_and_disabled() {
    std::env::set_var("SVG2GCODE_NO_UPDATE_CHECK", "1");
    let off = updater::check_for_update("2.0.0", 1.0);
    assert!(!off.update_available);
    std::env::remove_var("SVG2GCODE_NO_UPDATE_CHECK");

    let good_json = r##"{"tag_name":"v2.1.0","html_url":"https://github.com/Teker325/SVG2GCode/releases/tag/v2.1.0"}"##;
    let res = updater::parse_release_payload(good_json, "2.0.0");
    assert!(res.update_available);
    assert_eq!(res.latest, "2.1.0");
    assert_eq!(res.url, "https://github.com/Teker325/SVG2GCode/releases/tag/v2.1.0");

    let bad_url = r##"{"tag_name":"v2.2.0","html_url":"https://evil.example/x"}"##;
    let res_bad = updater::parse_release_payload(bad_url, "2.0.0");
    assert_eq!(res_bad.url, updater::GITHUB_RELEASES_URL);
}

#[test]
fn test_ru_en_keys_match() {
    assert_eq!(i18n::keys_for("ru"), i18n::keys_for("en"));
    assert!(i18n::tr_fmt("en", "win_title", &[("version", "2.0.0")]).contains("SVG to Pen-Plotter"));
    assert!(i18n::tr_fmt("ru", "win_title", &[("version", "2.0.0")]).contains("SVG в G-code"));
}

#[test]
fn test_return_home_on_and_off() {
    let paths = vec![vec![(20.0, 30.0), (50.0, 60.0)]];
    let cfg_on = core::Config {
        return_home: true,
        ..Default::default()
    };
    let stats = core::compute_stats(&paths, &cfg_on);
    for yflip in [false, true] {
        let gc = core::render_gcode(&paths, &cfg_on, &stats, "test.svg", yflip, &[]);
        assert!(core::check_gcode(&gc, &cfg_on).is_empty());
        assert!(gc.contains("; return_home: yes"));
        let lines: Vec<&str> = gc.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
        assert_eq!(*lines.last().unwrap(), "M2");
        assert!(lines[lines.len() - 2].starts_with("G0 X0.000 Y0.000 F5000"));
        assert_eq!(lines[lines.len() - 3], "G0 Z0.00 F8000");
    }

    let cfg_off = core::Config {
        return_home: false,
        ..Default::default()
    };
    let gc_off = core::render_gcode(&paths, &cfg_off, &stats, "test.svg", false, &[]);
    assert!(core::check_gcode(&gc_off, &cfg_off).is_empty());
    assert!(gc_off.contains("; return_home: no"));
    assert!(!gc_off.contains("G0 X0.000 Y0.000"));
    let lines_off: Vec<&str> = gc_off.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    assert_eq!(*lines_off.last().unwrap(), "M2");
    assert_eq!(lines_off[lines_off.len() - 2], "G0 Z0.00 F8000");

    let a_def = cli::parse_args::<_, &str>([]).unwrap();
    assert!(cli::args_to_cfg(&a_def).unwrap().return_home);
    let a_off = cli::parse_args(["--no-return-home"]).unwrap();
    assert!(!cli::args_to_cfg(&a_off).unwrap().return_home);
    let a_on = cli::parse_args(["--return-home"]).unwrap();
    assert!(cli::args_to_cfg(&a_on).unwrap().return_home);
}
