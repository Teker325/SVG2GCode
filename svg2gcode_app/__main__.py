"""Точка входа SVG2GCode: GUI без аргументов, CLI с --cli/--out."""

from __future__ import annotations

import argparse
import os
import sys
import traceback

from . import __version__, core

_attached_console = False


def _attach_parent_console():
    """Для windowed-сборки Windows подключает родительскую консоль, если она есть.

    Не создаёт новое консольное окно и не мешает перенаправленным потокам.
    """
    global _attached_console
    if _attached_console or sys.platform != "win32":
        return
    if sys.stdout is not None and sys.stderr is not None:
        return
    try:
        import ctypes
        kernel32 = ctypes.windll.kernel32
        ATTACH_PARENT_PROCESS = 0xFFFFFFFF
        if kernel32.AttachConsole(ATTACH_PARENT_PROCESS):
            _attached_console = True
            if sys.stdout is None:
                try:
                    sys.stdout = open("CONOUT$", "w", encoding="utf-8", errors="replace", buffering=1)
                except Exception:
                    pass
            if sys.stderr is None:
                try:
                    sys.stderr = open("CONOUT$", "w", encoding="utf-8", errors="replace", buffering=1)
                except Exception:
                    pass
    except Exception:
        pass


def _log(msg, log_path):
    if log_path:
        try:
            with open(log_path, "a", encoding="utf-8") as fh:
                fh.write(str(msg) + "\n")
        except Exception:
            pass
    if sys.stdout is not None:
        try:
            print(msg)
        except Exception:
            try:
                enc = getattr(sys.stdout, "encoding", None) or "utf-8"
                sys.stdout.write(str(msg).encode(enc, "replace").decode(enc, "replace") + "\n")
            except Exception:
                pass


def _build_parser():
    ap = argparse.ArgumentParser(
        prog="SVG2GCode",
        description="Преобразование SVG/SVGZ в G-code для плоттера с ручкой (A4/203x282, поворот, масштаб).")
    ap.add_argument("input", nargs="?", help="входной SVG/SVGZ-файл")
    ap.add_argument("--out", help="выходной файл .gcode")
    ap.add_argument("--cli", action="store_true", help="запустить без GUI")
    ap.add_argument("--gui", action="store_true", help="открыть GUI")
    ap.add_argument("--mode", choices=["contour", "centerline"], default="contour",
                    help="contour — линии SVG; centerline — скелет ч/б трассировки")
    ap.add_argument("--fill", choices=["none", "hatch", "cross", "concentric"], default="none",
                    help="заполнение тёмных заливок (для режима contour): none | hatch | cross | concentric")
    ap.add_argument("--fill-step", type=float, default=0.45,
                    help="шаг линий/колец заливки, мм (по умолчанию 0.45)")
    ap.add_argument("--fill-angle", type=float, default=45.0,
                    help="угол штриховки, ° (по умолчанию 45)")
    ap.add_argument("--fill-inset", type=float, default=0.20,
                    help="отступ заливки внутрь от контура, мм (по умолчанию 0.20)")
    ap.add_argument("--size", type=float, default=190.0,
                    help="целевой размер, мм (по умолчанию 190)")
    ap.add_argument("--size-mode", choices=["long", "height", "width"], default="long",
                    help="что задаёт --size: длинная сторона / высота / ширина")
    ap.add_argument("--height", type=float, default=None, help="то же, что --size N --size-mode height")
    ap.add_argument("--width", type=float, default=None, help="то же, что --size N --size-mode width")
    ap.add_argument("--rotation", type=int, default=0, choices=[0, 90, 180, 270],
                    help="поворот по часовой стрелке")
    ap.add_argument("--page-w", type=float, default=203.0, help="ширина поля, мм")
    ap.add_argument("--page-h", type=float, default=282.0, help="высота поля, мм")
    ap.add_argument("--eps", type=float, default=0.10, help="упрощение RDP, мм")
    ap.add_argument("--min-len", type=float, default=0.4, help="минимальная длина штриха, мм")
    ap.add_argument("--raster", type=int, default=2200, help="растр осевых линий, px")
    ap.add_argument("--feed-xy", type=float, default=5000.0)
    ap.add_argument("--feed-z", type=float, default=8000.0)
    ap.add_argument("--pen-down", type=float, default=5.0, help="Z опущенного пера")
    ap.add_argument("--pen-up", type=float, default=0.0, help="Z поднятого пера")
    ap.add_argument("--return-home", action=argparse.BooleanOptionalAction, default=True,
                    help="возврат пера в начало координат X0 Y0 в конце (по умолчанию вкл.)")
    ap.add_argument("--y-flip", action="store_true",
                    help="основной файл с началом координат снизу слева (Y вверх)")
    ap.add_argument("--also-yflip", action="store_true",
                    help="дополнительно сохранить копию с другой осью Y")
    ap.add_argument("--preview", help="сохранить PNG-предпросмотр")
    ap.add_argument("--log", help="писать журнал в файл")
    ap.add_argument("--lang", choices=["ru", "en"], default=None, help="язык интерфейса GUI (ru | en)")
    ap.add_argument("--version", action="version", version="SVG2GCode " + __version__)
    return ap


def _args_to_cfg(args, log=None):
    size_mode = args.size_mode
    size = args.size
    if args.height is not None and args.width is not None:
        msg = "Нельзя одновременно указывать --height и --width."
        if log:
            log(msg)
        raise core.PlotError(msg)
    if args.height is not None:
        size_mode, size = "height", args.height
    elif args.width is not None:
        size_mode, size = "width", args.width
    return core.Config(
        mode=args.mode, size_mm=size, size_mode=size_mode, rotation=args.rotation,
        page_w=args.page_w, page_h=args.page_h, eps_mm=args.eps,
        min_len_mm=args.min_len, raster_px=args.raster,
        feed_xy=args.feed_xy, feed_z=args.feed_z,
        pen_down=args.pen_down, pen_up=args.pen_up,
        return_home=bool(args.return_home),
        fill_mode=args.fill, fill_step_mm=args.fill_step,
        fill_angle=args.fill_angle, fill_inset_mm=args.fill_inset,
    )


def run_cli(args):
    log = (lambda m: _log(m, args.log))
    if not args.input or not args.out:
        log("Для CLI нужны входной SVG и --out файл.gcode.")
        return 2
    try:
        cfg = _args_to_cfg(args)
        cfg.validate()
        engine = core.Engine()
        engine.open(args.input)
        plan = engine.compute(cfg)

        out_path = args.out
        base, ext = os.path.splitext(out_path)
        if ext == "":
            ext = ".gcode"
            out_path = base + ext

        out_dir = os.path.dirname(os.path.abspath(out_path))
        if out_dir:
            os.makedirs(out_dir, exist_ok=True)

        text = plan.gcode(y_flip=args.y_flip)
        probs = core.check_gcode(text, cfg)
        if probs:
            log("Ошибка проверки G-code: " + "; ".join(probs))
            return 1

        alt_path = None
        alt_text = None
        if args.also_yflip:
            alt_flip = not args.y_flip
            suffix = "_yflip" if alt_flip else "_ytop"
            alt_path = base + suffix + ext
            alt_text = plan.gcode(y_flip=alt_flip)
            alt_probs = core.check_gcode(alt_text, cfg)
            if alt_probs:
                log("Ошибка проверки G-code (копия оси Y): " + "; ".join(alt_probs))
                return 1

        with open(out_path, "w", encoding="utf-8", newline="\n") as fh:
            fh.write(text)
        written = [os.path.abspath(out_path)]
        if alt_path is not None and alt_text is not None:
            with open(alt_path, "w", encoding="utf-8", newline="\n") as fh:
                fh.write(alt_text)
            written.append(os.path.abspath(alt_path))
        if args.preview:
            pdir = os.path.dirname(os.path.abspath(args.preview))
            if pdir:
                os.makedirs(pdir, exist_ok=True)
            core.render_preview(plan.paths, plan.cfg, max_w=1200, max_h=1500, pen_mm=0.45).save(args.preview)
            written.append(os.path.abspath(args.preview))
        st = plan.stats
        log("\n".join([
            f"SVG2GCode {__version__}: готово",
            f"режим: {cfg.mode}, поворот: {cfg.rotation}°",
            f"габарит: {st['width_mm']:.3f} × {st['height_mm']:.3f} мм",
            f"поле: {cfg.page_w:g} × {cfg.page_h:g} мм; поля: {plan.fit['x_margin']:.2f} / {plan.fit['y_margin']:.2f} мм",
            f"штрихов: {st['strokes']}, вершин: {st['vertices']}",
            f"линия: {st['ink_mm']:.1f} мм ({st['ink_mm'] / 1000.0:.2f} м)",
            f"оценка времени XY+Z: {st['time_xy_min'] + st['time_z_min']:.2f} мин",
            "файлы:",
            *written,
        ]))
        for w in plan.warnings:
            log("предупреждение: " + w)
        return 0
    except core.PlotError as exc:
        log("Ошибка: " + str(exc))
        return 1
    except Exception as exc:
        log("Ошибка обработки: " + str(exc))
        if args.log:
            _log(traceback.format_exc(), args.log)
        return 1


def main(argv=None):
    if argv is None:
        argv = sys.argv[1:]
    # До создания любых окон Tk: чёткий рендер при масштабе Windows 125/150/200%.
    from .dpi import enable_dpi_awareness
    enable_dpi_awareness()

    has_flags = any(a.startswith("-") for a in argv)
    if has_flags:
        _attach_parent_console()

    for stream in (sys.stdout, sys.stderr):
        if stream is not None and hasattr(stream, "reconfigure"):
            try:
                stream.reconfigure(errors="replace")
            except Exception:
                pass

    # без флагов: запуск GUI (с файлом, если его перетащили на exe)
    if not argv:
        from .gui import run_gui
        return run_gui()
    if not has_flags:
        from .gui import run_gui
        return run_gui(initial_file=argv[0])

    # Если консольные потоки всё ещё None (запуск без родительской консоли), argparse
    # не должен падать с AttributeError на --help/--version/ошибке аргументов.
    if sys.stdout is None:
        sys.stdout = open(os.devnull, "w", encoding="utf-8")
    if sys.stderr is None:
        sys.stderr = open(os.devnull, "w", encoding="utf-8")

    args = _build_parser().parse_args(argv)
    if args.gui or (not args.cli and not args.out):
        from .gui import run_gui
        try:
            init_cfg = _args_to_cfg(args)
        except core.PlotError as exc:
            _log("Ошибка: " + str(exc), args.log)
            return 2
        return run_gui(
            initial_file=args.input,
            initial_cfg=init_cfg,
            initial_y_flip=True if args.y_flip else None,
            initial_also_yflip=True if args.also_yflip else None,
            initial_lang=args.lang,
        )
    return run_cli(args)


if __name__ == "__main__":
    raise SystemExit(main())
