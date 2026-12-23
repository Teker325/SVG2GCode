import gzip
import math
import os
import tempfile
import unittest

import numpy as np

from svg2gcode_app import core, geometry, i18n, pathparse, skeleton, skelvec, updater


class PathParseTests(unittest.TestCase):
    def test_lines_and_close(self):
        sp = pathparse.parse("M 0 0 L 10 0 L 10 10 Z", unit=1.0)
        self.assertEqual(len(sp), 1)
        pts, closed = sp[0]
        self.assertTrue(closed)
        self.assertEqual(pts[0], (0.0, 0.0))
        self.assertEqual(pts[-1], (0.0, 0.0))

    def test_relative_and_multiple_subpaths(self):
        sp = pathparse.parse("M0 0 l10 0 l0 10 z m20 0 h10 v10 z", unit=1.0)
        self.assertEqual(len(sp), 2)
        self.assertTrue(all(closed for _, closed in sp))

    def test_cubic_and_smooth(self):
        sp = pathparse.parse("M0 0 C 10 20 20 20 30 0 S 50 -20 60 0", unit=1.0)
        pts, closed = sp[0]
        self.assertFalse(closed)
        self.assertEqual(pts[0], (0.0, 0.0))
        self.assertEqual(pts[-1], (60.0, 0.0))
        self.assertGreater(len(pts), 10)

    def test_arc(self):
        sp = pathparse.parse("M 10 10 A 20 20 0 0 1 50 10 Z", unit=1.0)
        pts, closed = sp[0]
        self.assertTrue(closed)
        self.assertEqual(pts[0], (10.0, 10.0))
        self.assertEqual(pts[-1], (10.0, 10.0))
        self.assertLess(min(y for _, y in pts), -5.0)

    def test_multi_arc(self):
        sp = pathparse.parse("M0 0 A 10 10 0 0 1 20 0 A 10 10 0 0 1 0 0 Z", unit=1.0)
        pts, _ = sp[0]
        self.assertGreater(len(pts), 20)
        self.assertLess(min(y for _, y in pts), -8.0)
        self.assertGreater(max(y for _, y in pts), -0.1)

    def test_compressed_arc_flags(self):
        sp1 = pathparse.parse("M0 0a10 10 0 0120 0", unit=1.0)
        self.assertEqual(len(sp1), 1)
        self.assertAlmostEqual(sp1[0][0][-1][0], 20.0)
        sp2 = pathparse.parse("M10 10A20 20 0 1050 10Z", unit=1.0)
        self.assertEqual(len(sp2), 1)
        self.assertTrue(sp2[0][1])
        sp3 = pathparse.parse("M20 20a10 10 0 01-10 10 10 10 0 01-10-10", unit=1.0)
        self.assertAlmostEqual(sp3[0][0][-1][0], 0.0)
        self.assertAlmostEqual(sp3[0][0][-1][1], 20.0)

    def test_unknown_command_raises(self):
        with self.assertRaises(ValueError):
            pathparse.parse("M 0 0 R 10 20 30 40", unit=1.0)

    def test_dot_subpaths_preserved(self):
        sp_z = pathparse.parse("M 10 10 z", unit=1.0)
        self.assertEqual(sp_z, [([(10.0, 10.0), (10.0, 10.0)], True)])
        sp_l = pathparse.parse("M 10 10 L 10 10", unit=1.0)
        self.assertEqual(sp_l, [([(10.0, 10.0), (10.0, 10.0)], False)])


class GeometryTests(unittest.TestCase):
    def _extract(self, svg_text, name="t.svg"):
        d = tempfile.mkdtemp(prefix="svg2gcode_test_")
        p = os.path.join(d, name)
        if name.endswith(".svgz"):
            with gzip.open(p, "wt", encoding="utf-8") as fh:
                fh.write(svg_text)
        else:
            with open(p, "w", encoding="utf-8") as fh:
                fh.write(svg_text)
        return geometry.extract_svg(p)

    def test_basic_shapes_and_visibility(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 100">'
            '<rect width="200" height="100" fill="#ffffff"/>'
            '<g transform="translate(10 5)">'
            '<rect x="0" y="0" width="50" height="30" fill="none" stroke="#000" stroke-width="2"/>'
            '<circle cx="100" cy="50" r="20" fill="#000"/>'
            '<path d="M 0 0 L 10 10" fill="none" stroke="none"/>'
            '<line x1="0" y1="0" x2="30" y2="30" stroke="#000" stroke-width="1" display="none"/>'
            '</g>'
            '<g opacity="0"><circle cx="20" cy="20" r="5" fill="#000"/></g>'
            '<text x="0" y="10">Hi</text>'
            '<image width="10" height="10" href="x.png"/>'
            '</svg>'
        )
        shapes, warnings = self._extract(svg)
        self.assertEqual(len(shapes), 2)
        self.assertTrue(any("Текст" in w for w in warnings))
        self.assertTrue(any("Растровые" in w for w in warnings))
        bbox = core._bbox_of([sp for sh in shapes for sp, _ in sh.subpaths])
        self.assertAlmostEqual(bbox[0], 10.0)
        self.assertAlmostEqual(bbox[2], 130.0)
        self.assertAlmostEqual(bbox[1], 5.0)
        self.assertAlmostEqual(bbox[3], 75.0, places=2)

    def test_use_and_css_class(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<style>.ink { fill: none; stroke: #000; stroke-width: 3 }</style>'
            '<defs><path id="p" class="ink" d="M 0 0 L 20 0 L 20 20"/></defs>'
            '<use href="#p" x="30" y="40"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 1)
        pts = shapes[0].subpaths[0][0]
        self.assertEqual(pts[0], (30.0, 40.0))
        self.assertEqual(pts[-1], (50.0, 60.0))

    def test_symbol_not_drawn_directly(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<defs><symbol id="s"><circle cx="10" cy="10" r="5" fill="#000"/></symbol></defs>'
            '<use href="#s" x="40" y="30"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 1)
        bbox = core._bbox_of([sp for sh in shapes for sp, _ in sh.subpaths])
        self.assertAlmostEqual(bbox[0], 45.0, places=2)
        self.assertAlmostEqual(bbox[2], 55.0, places=2)

    def test_gradient_or_white_fill_skipped(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<rect width="100" height="100" fill="#fff"/>'
            '<path d="M0 0 L10 0 L10 10" fill="none" stroke="#111" stroke-width="1"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 1)

    def test_scaled_group_arc_tessellation(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 1000">'
            '<g transform="scale(500)">'
            '<path d="M 0 1 A 1 1 0 0 1 2 1" fill="none" stroke="#000" stroke-width="0.01"/>'
            '</g></svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertGreater(len(shapes[0].subpaths[0][0]), 100)

    def test_css_specificity_and_compound(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<style>'
            'path { stroke: #000; stroke-width: 2; }'
            'rect.st0 { stroke: #000; fill: none; }'
            '#hide_me { stroke: none; fill: none; }'
            '.show_cls { stroke: #000; }'
            '</style>'
            '<path fill="none" d="M0 0 L50 50"/>'
            '<rect class="st0" x="10" y="10" width="30" height="30" fill="none"/>'
            '<line id="hide_me" class="show_cls" x1="0" y1="10" x2="50" y2="10" fill="none"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 2)

    def test_units_and_percentages(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 1000 500">'
            '<rect x="0" y="0" width="100%" height="100%" fill="none" stroke="#000"/>'
            '<rect x="0" y="0" width="10cm" height="100mm" fill="none" stroke="#000"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        bb0 = core._bbox_of([shapes[0].subpaths[0][0]])
        self.assertAlmostEqual(bb0[2], 1000.0, places=2)
        self.assertAlmostEqual(bb0[3], 500.0, places=2)
        bb1 = core._bbox_of([shapes[1].subpaths[0][0]])
        self.assertAlmostEqual(bb1[2], bb1[3], places=3)

    def test_alpha_colors_and_knockouts(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<rect x="0" y="0" width="20" height="20" fill="rgba(0, 0, 0, 0)"/>'
            '<rect x="30" y="0" width="20" height="20" fill="#00000000"/>'
            '<path d="M0 80 L90 80" fill="none" stroke="rgba(0, 0, 0, 0.9)" stroke-width="4"/>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 1)
        self.assertTrue(shapes[0].dark_stroke)

        donut = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<circle cx="50" cy="50" r="40" fill="#000000"/>'
            '<circle cx="50" cy="50" r="25" fill="#ffffff"/>'
            '</svg>'
        )
        sh_d, _ = self._extract(donut)
        self.assertEqual(len(sh_d), 2)
        mask, _ = core.rasterize_dark(sh_d, 400)
        self.assertFalse(mask[mask.shape[0] // 2, mask.shape[1] // 2])

    def test_use_symbol_viewbox_defs_group_and_switch(self):
        svg = (
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200">'
            '<defs>'
            '  <symbol id="sym" viewBox="0 0 10 10"><rect x="0" y="0" width="10" height="10" fill="none" stroke="#000"/></symbol>'
            '  <g stroke="#000" stroke-width="2"><path id="in_g" fill="none" d="M0 0 L20 20"/></g>'
            '</defs>'
            '<use href="#sym" x="0" y="0" width="100" height="100"/>'
            '<use href="#in_g" x="50" y="50"/>'
            '<switch>'
            '  <rect x="0" y="0" width="10" height="10" fill="none" stroke="#000"/>'
            '  <rect x="0" y="0" width="50" height="50" fill="none" stroke="#000"/>'
            '</switch>'
            '</svg>'
        )
        shapes, _ = self._extract(svg)
        self.assertEqual(len(shapes), 3)
        bb0 = core._bbox_of([shapes[0].subpaths[0][0]])
        self.assertAlmostEqual(bb0[2], 100.0, places=2)
        self.assertAlmostEqual(bb0[3], 100.0, places=2)

    def test_svgz_and_xml_entity_blocked(self):
        svg = '<svg xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="0" x2="10" y2="10" stroke="#000"/></svg>'
        shapes, _ = self._extract(svg, name="test.svgz")
        self.assertEqual(len(shapes), 1)
        evil = '<!DOCTYPE svg [<!ENTITY a "x">]><svg xmlns="http://www.w3.org/2000/svg"><path d="&a;"/></svg>'
        with self.assertRaises(ValueError):
            self._extract(evil)


class CoreTests(unittest.TestCase):
    def _svg_file(self, text):
        d = tempfile.mkdtemp(prefix="svg2gcode_core_")
        p = os.path.join(d, "test.svg")
        with open(p, "w", encoding="utf-8") as fh:
            fh.write(text)
        return p

    def test_scale_rotate_and_fit(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 50">'
            '<rect x="0" y="0" width="100" height="50" fill="none" stroke="#000" stroke-width="1"/>'
            '<line x1="10" y1="10" x2="90" y2="40" stroke="#000" stroke-width="2"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        cfg = core.Config(mode="contour", size_mm=120, size_mode="long", rotation=90,
                          page_w=203, page_h=282, eps_mm=0.0)
        plan = eng.compute(cfg)
        self.assertAlmostEqual(plan.stats["width_mm"], 60.0, places=3)
        self.assertAlmostEqual(plan.stats["height_mm"], 120.0, places=3)
        self.assertAlmostEqual(plan.fit["x_margin"], (203 - 60) / 2, places=3)
        self.assertAlmostEqual(plan.fit["y_margin"], (282 - 120) / 2, places=3)
        self.assertEqual(core.check_gcode(plan.gcode(), cfg), [])

    def test_too_big_raises(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<line x1="0" y1="0" x2="100" y2="100" stroke="#000" stroke-width="2"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        cfg = core.Config(mode="contour", size_mm=300, rotation=0, page_w=203, page_h=282)
        with self.assertRaises(core.PlotError):
            eng.compute(cfg)

    def test_default_size_fits_square(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<rect x="0" y="0" width="100" height="100" fill="none" stroke="#000"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        plan = eng.compute(core.Config())
        self.assertEqual(core.check_gcode(plan.gcode(), plan.cfg), [])

    def test_1d_line_supported(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<line x1="10" y1="50" x2="90" y2="50" stroke="#000" stroke-width="6"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        for mode in ("contour", "centerline"):
            cfg = core.Config(mode=mode, size_mm=100, raster_px=400)
            plan = eng.compute(cfg)
            self.assertEqual(core.check_gcode(plan.gcode(), cfg), [])

    def test_nonzero_fill_rule_no_hole(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<path fill="#000" fill-rule="nonzero" d="M10 40 H90 V60 H10 Z M40 10 H60 V90 H40 Z"/>'
            '</svg>'
        )
        shapes, _ = geometry.extract_svg(svg)
        mask, _ = core.rasterize_dark(shapes, 400)
        self.assertTrue(mask[mask.shape[0] // 2, mask.shape[1] // 2])

    def test_z_precision_and_nan_validation(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<line x1="0" y1="0" x2="10" y2="20" stroke="#000"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        for pd, pu in ((1.255, 0.0), (0.001, 0.0)):
            cfg = core.Config(size_mm=100, pen_down=pd, pen_up=pu)
            plan = eng.compute(cfg)
            self.assertEqual(core.check_gcode(plan.gcode(), cfg), [])
        for bad_kw in (
            {"pen_up": float("nan")},
            {"pen_down": float("inf")},
            {"rotation": float("nan")},
            {"feed_xy": float("inf")},
            {"page_w": float("nan")},
            {"eps_mm": float("nan")},
            {"min_len_mm": float("nan")},
        ):
            with self.assertRaises(core.PlotError):
                core.Config(**bad_kw).validate()

    def test_engine_cache_invalidates_on_file_edit(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg"><line x1="0" y1="0" x2="10" y2="10" stroke="#000"/></svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        p1 = eng.compute(core.Config(size_mm=100))
        with open(svg, "w", encoding="utf-8") as fh:
            fh.write(
                '<svg xmlns="http://www.w3.org/2000/svg">'
                '<line x1="0" y1="0" x2="10" y2="10" stroke="#000"/>'
                '<line x1="0" y1="10" x2="10" y2="0" stroke="#000"/></svg>'
            )
        eng.open(svg)
        p2 = eng.compute(core.Config(size_mm=100))
        self.assertEqual(p1.stats["strokes"], 1)
        self.assertEqual(p2.stats["strokes"], 2)

    def test_skeleton_converges_on_thick_shape(self):
        yy, xx = np.ogrid[:500, :500]
        disk = (xx - 250) ** 2 + (yy - 250) ** 2 <= 220 ** 2
        skel = skeleton.thin(disk)
        self.assertLess(int(skel.sum()), 50)

    def test_skelvec_joins_closed_edge_cycle(self):
        # Гладкий замкнутый цикл из двух рёбер через узлы 0=(0,0) и 1=(10,0),
        # на обоих узлах касательные противоположны (dot = -1.0).
        e0 = [(x, 0) for x in range(0, 11)]
        e1 = ([(x, 0) for x in range(10, 20)]
              + [(20, y) for y in range(0, 20)]
              + [(x, 20) for x in range(20, -10, -1)]
              + [(-10, y) for y in range(20, 0, -1)]
              + [(x, 0) for x in range(-10, 1)])
        chains = skelvec.join_edges([
            {"a": 0, "b": 1, "pts": e0},
            {"a": 1, "b": 0, "pts": e1},
        ])
        self.assertEqual(len(chains), 1)
        self.assertEqual(chains[0][0], chains[0][-1])

    def test_gcode_structure_yflip(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 200">'
            '<path d="M10 10 L90 10 L50 190 Z" fill="none" stroke="#000" stroke-width="2"/>'
            '<circle cx="50" cy="100" r="20" fill="none" stroke="#000" stroke-width="2"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        cfg = core.Config(mode="contour", size_mm=150, size_mode="height",
                          page_w=203, page_h=282, eps_mm=0.01)
        plan = eng.compute(cfg)
        g = plan.gcode()
        self.assertIn("G21", g)
        self.assertIn("G90", g)
        self.assertIn("G0 Z0.00 F8000", g)
        self.assertIn("G1 Z5.00 F8000", g)
        self.assertEqual(core.check_gcode(g, cfg), [])
        self.assertAlmostEqual(plan.stats["height_mm"], 150.0, places=2)
        gy = plan.gcode(y_flip=True)
        self.assertEqual(core.check_gcode(gy, cfg), [])
        first_xy = next(l for l in g.splitlines() if l.startswith("G0 X"))
        first_xy_flip = next(l for l in gy.splitlines() if l.startswith("G0 X"))
        y_top = float(first_xy.split()[2].lstrip("Y"))
        y_flipped = float(first_xy_flip.split()[2].lstrip("Y"))
        self.assertAlmostEqual(y_top + y_flipped, cfg.page_h, places=3)

    def test_gcode_multiline_warning_and_neg_zero(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<line x1="0" y1="0" x2="100" y2="100" stroke="#000"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        cfg = core.Config(size_mm=282, size_mode="height", page_w=300, page_h=282)
        plan = eng.compute(cfg)
        plan.warnings = ["line1\nG0 X999 Y999"]
        plan.paths[0][-1] = (plan.paths[0][-1][0], 282.0 + 4e-7)
        g = plan.gcode(y_flip=True)
        self.assertNotIn("-0.000", g)
        self.assertEqual(core.check_gcode(g, cfg), [])

    def test_centerline_mode(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 120">'
            '<rect width="200" height="120" fill="#fff"/>'
            '<path d="M20 60 C 60 10, 140 110, 180 60" fill="none" stroke="#000" '
            'stroke-width="8" stroke-linecap="round"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        cfg = core.Config(mode="centerline", size_mm=180, size_mode="long",
                          raster_px=1000, page_w=203, page_h=282, eps_mm=0.1)
        plan = eng.compute(cfg)
        self.assertGreater(plan.stats["strokes"], 0)
        self.assertAlmostEqual(plan.stats["width_mm"], 180.0, places=3)
        self.assertEqual(core.check_gcode(plan.gcode(), cfg), [])
        plan_again = eng.compute(cfg)
        self.assertEqual(plan.stats["strokes"], plan_again.stats["strokes"])

    def test_preview_view_zoom_and_pan(self):
        cfg = core.Config(page_w=200.0, page_h=200.0)
        paths = [[(50.0, 50.0), (150.0, 150.0)], [(100.0, 100.0), (100.0, 100.0)]]
        im1 = core.render_preview_view(paths, cfg, 400, 400, zoom=1.0, pan_mm=(0.0, 0.0))
        im2 = core.render_preview_view(paths, cfg, 400, 400, zoom=4.0, pan_mm=(0.0, 0.0))
        im_out = core.render_preview_view(paths, cfg, 400, 400, zoom=4.0, pan_mm=(120.0, 120.0))
        self.assertEqual(im1.size, (400, 400))
        self.assertEqual(im2.size, (400, 400))
        # При зуме 4x линия толще -> тёмных пикселей больше
        dark1 = int((np.asarray(im1) < 100).sum())
        dark2 = int((np.asarray(im2) < 100).sum())
        dark_out = int((np.asarray(im_out) < 100).sum())
        self.assertGreater(dark2, dark1)
        self.assertEqual(dark_out, 0)

    def test_fill_modes_hatch_cross_concentric(self):
        svg = self._svg_file(
            '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">'
            '<circle cx="50" cy="50" r="40" fill="#000000"/>'
            '<circle cx="50" cy="50" r="15" fill="#ffffff"/>'
            '</svg>'
        )
        eng = core.Engine()
        eng.open(svg)
        base_plan = eng.compute(core.Config(size_mm=100, fill_mode="none"))
        for fmode in ("hatch", "cross", "concentric"):
            cfg = core.Config(size_mm=100, fill_mode=fmode, fill_step_mm=1.5,
                              fill_angle=45.0, fill_inset_mm=0.3)
            plan = eng.compute(cfg)
            self.assertGreater(plan.stats["ink_mm"], base_plan.stats["ink_mm"] * 1.5)
            self.assertEqual(core.check_gcode(plan.gcode(), cfg), [])
            self.assertEqual(core.check_gcode(plan.gcode(y_flip=True), cfg), [])
        with self.assertRaises(core.PlotError):
            core.Config(fill_mode="hatch", fill_step_mm=0.01).validate()
        with self.assertRaises(core.PlotError):
            core.Config(fill_mode="bad").validate()


class UpdaterTests(unittest.TestCase):
    def test_version_comparison(self):
        self.assertEqual(updater.parse_version("v1.0.3"), (1, 0, 3))
        self.assertEqual(updater.parse_version("1.2.10-beta"), (1, 2, 10))
        self.assertTrue(updater.is_newer_version("v1.0.4", "1.0.3"))
        self.assertTrue(updater.is_newer_version("1.0.10", "1.0.2"))
        self.assertTrue(updater.is_newer_version("1.1", "1.0.9"))
        self.assertFalse(updater.is_newer_version("1.0.3", "1.0.3"))
        self.assertFalse(updater.is_newer_version("1.0.2", "1.0.3"))

    def test_check_for_update_mocked_and_disabled(self):
        from unittest import mock
        import io
        import json

        old_env = os.environ.get("SVG2GCODE_NO_UPDATE_CHECK")
        try:
            os.environ["SVG2GCODE_NO_UPDATE_CHECK"] = "1"
            res_off = updater.check_for_update("1.0.0")
            self.assertFalse(res_off["update_available"])

            os.environ.pop("SVG2GCODE_NO_UPDATE_CHECK", None)

            fake_payload = json.dumps({
                "tag_name": "v1.0.9",
                "html_url": "https://github.com/Teker325/SVG2GCode/releases/tag/v1.0.9",
            }).encode("utf-8")

            class _Resp(io.BytesIO):
                def __enter__(self):
                    return self
                def __exit__(self, *args):
                    return False

            with mock.patch("urllib.request.urlopen", return_value=_Resp(fake_payload)):
                res = updater.check_for_update("1.0.3")
                self.assertTrue(res["update_available"])
                self.assertEqual(res["latest"], "1.0.9")
                self.assertEqual(res["url"], "https://github.com/Teker325/SVG2GCode/releases/tag/v1.0.9")

            # Небезопасный URL заменяется на официальный GitHub Releases
            bad_url = json.dumps({"tag_name": "v2.0.0", "html_url": "https://evil.example/x"}).encode("utf-8")
            with mock.patch("urllib.request.urlopen", return_value=_Resp(bad_url)):
                res_bad = updater.check_for_update("1.0.3")
                self.assertEqual(res_bad["url"], updater.GITHUB_RELEASES_URL)

            # Ошибка сети молча возвращает update_available=False
            with mock.patch("urllib.request.urlopen", side_effect=OSError("offline")):
                res_err = updater.check_for_update("1.0.3")
                self.assertFalse(res_err["update_available"])
        finally:
            if old_env is not None:
                os.environ["SVG2GCODE_NO_UPDATE_CHECK"] = old_env
            else:
                os.environ.pop("SVG2GCODE_NO_UPDATE_CHECK", None)


class I18nTests(unittest.TestCase):
    def test_ru_en_keys_match(self):
        self.assertEqual(set(i18n.STRINGS["ru"].keys()), set(i18n.STRINGS["en"].keys()))
        self.assertIn("SVG to Pen-Plotter", i18n.tr("en", "win_title", version="1.0.4"))
        self.assertIn("SVG в G-code", i18n.tr("ru", "win_title", version="1.0.4"))


class ReturnHomeTests(unittest.TestCase):
    def test_return_home_on_and_off(self):
        from svg2gcode_app import __main__ as cli_mod

        paths = [[(20.0, 30.0), (50.0, 60.0)]]
        cfg_on = core.Config(return_home=True)
        stats = core.compute_stats(paths, cfg_on)
        for yflip in (False, True):
            gc = core.render_gcode(paths, cfg_on, stats, "test.svg", y_flip=yflip)
            self.assertEqual(core.check_gcode(gc, cfg_on), [])
            self.assertIn("; return_home: yes", gc)
            lines = [ln.strip() for ln in gc.splitlines() if ln.strip()]
            self.assertEqual(lines[-1], "M2")
            self.assertTrue(lines[-2].startswith("G0 X0.000 Y0.000 F5000"))
            self.assertEqual(lines[-3], "G0 Z0.00 F8000")

        cfg_off = core.Config(return_home=False)
        gc_off = core.render_gcode(paths, cfg_off, stats, "test.svg", y_flip=False)
        self.assertEqual(core.check_gcode(gc_off, cfg_off), [])
        self.assertIn("; return_home: no", gc_off)
        self.assertNotIn("G0 X0.000 Y0.000", gc_off)
        lines_off = [ln.strip() for ln in gc_off.splitlines() if ln.strip()]
        self.assertEqual(lines_off[-1], "M2")
        self.assertEqual(lines_off[-2], "G0 Z0.00 F8000")

        ap = cli_mod._build_parser()
        self.assertTrue(cli_mod._args_to_cfg(ap.parse_args([])).return_home)
        self.assertFalse(cli_mod._args_to_cfg(ap.parse_args(["--no-return-home"])).return_home)
        self.assertTrue(cli_mod._args_to_cfg(ap.parse_args(["--return-home"])).return_home)


if __name__ == "__main__":
    unittest.main()
