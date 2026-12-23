"""Графический интерфейс SVG2GCode (tkinter)."""

from __future__ import annotations

import os
import queue
import sys
import threading
import webbrowser

import tkinter as tk
from tkinter import filedialog, font as tkfont, messagebox, ttk

from PIL import Image, ImageTk

from . import __version__, core, i18n, updater
from .dpi import enable_dpi_awareness


BG = "#eef2f7"
CARD = "#ffffff"
BORDER = "#d7dfeb"
TEXT = "#0f172a"
MUTED = "#64748b"
ACCENT = "#2563eb"
ACCENT_DARK = "#1d4ed8"
ERROR = "#b91c1c"
OK = "#15803d"
WARN = "#b45309"

FONT = ("Segoe UI", 10)
FONT_SMALL = ("Segoe UI", 9)
FONT_BOLD = ("Segoe UI Semibold", 10)

PAGE_PRESET_KEYS = [
    ("preset_plotter", (203.0, 282.0)),
    ("preset_a4p", (210.0, 297.0)),
    ("preset_a4l", (297.0, 210.0)),
    ("preset_custom", None),
]
SIZE_MODE_KEYS = [
    ("size_long", "long"),
    ("size_height", "height"),
    ("size_width", "width"),
]
Y_MODE_KEYS = [
    ("y_svg", False),
    ("y_grbl", True),
]
FILL_MODE_KEYS = [
    ("fill_none", "none"),
    ("fill_hatch", "hatch"),
    ("fill_cross", "cross"),
    ("fill_concentric", "concentric"),
]


def _detect_font_family(root) -> str:
    if sys.platform == "win32":
        return "Segoe UI"
    try:
        avail = {f.lower(): f for f in tkfont.families(root)}
        for cand in ("Noto Sans", "Ubuntu", "Inter", "Cantarell",
                     "DejaVu Sans", "Liberation Sans", "FreeSans"):
            if cand.lower() in avail:
                return avail[cand.lower()]
    except Exception:
        pass
    return "Sans"


class App:
    def __init__(self, root, initial_file=None, initial_cfg=None,
                 initial_y_flip=None, initial_also_yflip=None, initial_lang=None):
        self.root = root
        self.lang = i18n.load_lang(initial_lang)
        self.root.title(self._t("win_title", version=__version__))
        self._font_family = _detect_font_family(root)
        self.font_reg = self._font(10)
        self.font_small = self._font(9)
        self.font_bold = self._font(10, bold=True)

        # Определяем коэффициент масштабирования Windows DPI (1.0 при 96 DPI, 1.25/1.5/2.0 на HiDPI)
        try:
            tk_scaling = float(root.tk.call("tk", "scaling"))
        except Exception:
            tk_scaling = 96.0 / 72.0
        self.ui_scale = max(1.0, min(3.0, tk_scaling / (96.0 / 72.0)))

        sw, sh = root.winfo_screenwidth(), root.winfo_screenheight()
        self._screen_w = sw
        target_w = self._px(1360)
        target_h = self._px(880)
        min_w = min(self._px(1020), max(800, sw - 40))
        min_h = min(self._px(660), max(540, sh - 60))
        w = min(target_w, max(min_w, sw - 80))
        h = min(target_h, max(min_h, sh - 80))
        self.root.geometry(f"{w}x{h}+{max(0, (sw - w) // 2)}+{max(0, (sh - h) // 2)}")
        self.root.minsize(min_w, min_h)
        self.root.configure(bg=BG)

        self.q = queue.Queue()
        self.engine = core.Engine()
        self.worker_running = False
        self.dirty = False
        self.latest_cfg = None
        self.desired_rev = 0
        self._force_reload = False
        self.debounce_id = None
        self.resize_id = None
        self.plan = None
        self.photo = None
        self.svg_path = None
        self.last_error = ""
        self._status_state = ("status_idle", {}, "normal")
        self._suppress = False
        self._wheel_accum = 0.0
        self._preview_wheel_accum = 0.0
        self.preview_zoom = 1.0
        self.preview_pan = [0.0, 0.0]
        self._pan_drag = None
        self._last_base_ds = 1.0
        self._update_check_id = None
        self._update_url = updater.GITHUB_RELEASES_URL
        self._update_latest = ""

        # Логические коды выбранных пунктов выпадающих списков (не зависят от языка)
        self._cur_size_mode = "long"
        self._cur_preset_key = "preset_plotter"
        self._cur_y_flip = False
        self._cur_fill_mode = "none"

        self._make_vars()
        if initial_cfg is not None:
            self._apply_cfg_to_vars(initial_cfg)
        if initial_y_flip is not None:
            self._cur_y_flip = bool(initial_y_flip)
            self.var_y_mode.set(self._t("y_grbl" if self._cur_y_flip else "y_svg"))
        if initial_also_yflip is not None:
            self.var_both.set(bool(initial_also_yflip))

        self._setup_style()
        self._build()
        self._apply_language(save=False)
        self._attach_traces()
        self.root.protocol("WM_DELETE_WINDOW", self._on_close)
        self.root.bind("<Control-o>", lambda e: self.open_dialog())
        self.root.bind("<Control-s>", lambda e: self.save_dialog())
        self.root.bind("<Control-plus>", lambda e: self._zoom_by(1.25))
        self.root.bind("<Control-equal>", lambda e: self._zoom_by(1.25))
        self.root.bind("<Control-KP_Add>", lambda e: self._zoom_by(1.25))
        self.root.bind("<Control-minus>", lambda e: self._zoom_by(1.0 / 1.25))
        self.root.bind("<Control-KP_Subtract>", lambda e: self._zoom_by(1.0 / 1.25))
        self.root.bind("<Control-0>", lambda e: self._reset_zoom())
        self.root.bind_all("<MouseWheel>", self._on_mousewheel)
        if sys.platform != "win32":
            self.root.bind_all("<Button-4>", self._on_mousewheel)
            self.root.bind_all("<Button-5>", self._on_mousewheel)
        self.root.after(50, self._poll)
        self._update_check_id = self.root.after(1200, self._start_update_check)
        self._update_mode_ui()
        self._update_save_hint()
        self._redraw_canvas()

        if initial_file:
            if os.path.isfile(initial_file):
                self.root.after(120, lambda: self.open_file(initial_file))
            else:
                self.root.after(150, lambda p=initial_file: messagebox.showerror(
                    self._t("msg_err_title"), self._t("msg_not_found", path=p)))

    def _t(self, key: str, **kwargs) -> str:
        return i18n.tr(self.lang, key, **kwargs)

    def _px(self, value: float) -> int:
        return int(round(value * self.ui_scale))

    def _font(self, size: int, bold: bool = False):
        if sys.platform == "win32":
            return ("Segoe UI Semibold" if bold else "Segoe UI", size)
        return (self._font_family, size, "bold") if bold else (self._font_family, size)

    # ------------------------------------------------------------------ combo helpers

    def _size_mode_values(self):
        return [self._t(k) for k, _ in SIZE_MODE_KEYS]

    def _size_mode_from_label(self, label: str) -> str:
        for k, code in SIZE_MODE_KEYS:
            if label == self._t(k):
                return code
        return self._cur_size_mode

    def _label_for_size_mode(self, code: str) -> str:
        for k, c in SIZE_MODE_KEYS:
            if c == code:
                return self._t(k)
        return self._t("size_long")

    def _preset_values(self):
        return [self._t(k) for k, _ in PAGE_PRESET_KEYS]

    def _preset_from_label(self, label: str):
        for k, dims in PAGE_PRESET_KEYS:
            if label == self._t(k):
                return k, dims
        return "preset_custom", None

    def _y_mode_values(self):
        return [self._t(k) for k, _ in Y_MODE_KEYS]

    def _y_flip_from_label(self, label: str) -> bool:
        for k, val in Y_MODE_KEYS:
            if label == self._t(k):
                return val
        return self._cur_y_flip

    def _fill_mode_values(self):
        return [self._t(k) for k, _ in FILL_MODE_KEYS]

    def _fill_mode_from_label(self, label: str) -> str:
        for k, code in FILL_MODE_KEYS:
            if label == self._t(k):
                return code
        return self._cur_fill_mode

    def _label_for_fill_mode(self, code: str) -> str:
        for k, c in FILL_MODE_KEYS:
            if c == code:
                return self._t(k)
        return self._t("fill_none")

    # ------------------------------------------------------------------ vars

    def _make_vars(self):
        self.var_file = tk.StringVar(value=self._t("file_none"))
        self.var_mode = tk.StringVar(value="contour")
        self.var_size = tk.StringVar(value="190")
        self.var_size_mode = tk.StringVar(value=self._label_for_size_mode(self._cur_size_mode))
        self.var_rotation = tk.StringVar(value="0°")
        self.var_page_preset = tk.StringVar(value=self._t(self._cur_preset_key))
        self.var_page_w = tk.StringVar(value="203")
        self.var_page_h = tk.StringVar(value="282")
        self.var_feed_xy = tk.StringVar(value="5000")
        self.var_feed_z = tk.StringVar(value="8000")
        self.var_pen_down = tk.StringVar(value="5")
        self.var_pen_up = tk.StringVar(value="0")
        self.var_return_home = tk.BooleanVar(value=True)
        self.var_y_mode = tk.StringVar(value=self._t("y_grbl" if self._cur_y_flip else "y_svg"))
        self.var_both = tk.BooleanVar(value=True)
        self.var_eps = tk.StringVar(value="0.10")
        self.var_min_len = tk.StringVar(value="0.4")
        self.var_raster = tk.StringVar(value="2200")
        self.var_fill_mode = tk.StringVar(value=self._label_for_fill_mode(self._cur_fill_mode))
        self.var_fill_step = tk.StringVar(value="0.45")
        self.var_fill_angle = tk.StringVar(value="45")
        self.var_fill_inset = tk.StringVar(value="0.20")

    def _apply_cfg_to_vars(self, cfg: core.Config):
        self._suppress = True
        try:
            self.var_mode.set(cfg.mode)
            self.var_size.set(f"{cfg.size_mm:g}")
            self._cur_size_mode = cfg.size_mode
            self.var_size_mode.set(self._label_for_size_mode(cfg.size_mode))
            self.var_rotation.set(f"{int(round(cfg.rotation)) % 360}°")
            self.var_page_w.set(f"{cfg.page_w:g}")
            self.var_page_h.set(f"{cfg.page_h:g}")
            matched_key = "preset_custom"
            for key, dims in PAGE_PRESET_KEYS:
                if dims and abs(dims[0] - cfg.page_w) < 1e-6 and abs(dims[1] - cfg.page_h) < 1e-6:
                    matched_key = key
                    break
            self._cur_preset_key = matched_key
            self.var_page_preset.set(self._t(matched_key))
            self.var_feed_xy.set(f"{cfg.feed_xy:g}")
            self.var_feed_z.set(f"{cfg.feed_z:g}")
            self.var_pen_down.set(f"{cfg.pen_down:g}")
            self.var_pen_up.set(f"{cfg.pen_up:g}")
            self.var_return_home.set(bool(cfg.return_home))
            self.var_eps.set(f"{cfg.eps_mm:g}")
            self.var_min_len.set(f"{cfg.min_len_mm:g}")
            self.var_raster.set(str(int(cfg.raster_px)))
            self._cur_fill_mode = cfg.fill_mode
            self.var_fill_mode.set(self._label_for_fill_mode(cfg.fill_mode))
            self.var_fill_step.set(f"{cfg.fill_step_mm:g}")
            self.var_fill_angle.set(f"{cfg.fill_angle:g}")
            self.var_fill_inset.set(f"{cfg.fill_inset_mm:g}")
        finally:
            self._suppress = False

    # ------------------------------------------------------------------ style

    def _setup_style(self):
        st = ttk.Style(self.root)
        try:
            st.theme_use("clam")
        except tk.TclError:
            pass
        st.configure("TFrame", background=BG)
        st.configure("Card.TFrame", background=CARD)
        st.configure("Card.TLabel", background=CARD, foreground=TEXT, font=self.font_reg)
        st.configure("Muted.TLabel", background=CARD, foreground=MUTED, font=self.font_small)
        st.configure("Card.TRadiobutton", background=CARD, foreground=TEXT, font=self.font_reg)
        st.map("Card.TRadiobutton", background=[("active", CARD)])
        st.configure("Card.TCheckbutton", background=CARD, foreground=TEXT, font=self.font_reg)
        st.map("Card.TCheckbutton", background=[("active", CARD)])
        st.configure("Card.TButton", background="#e2e8f0", foreground=TEXT,
                     font=self.font_reg, padding=(self._px(10), self._px(6)), borderwidth=0)
        st.map("Card.TButton", background=[("active", "#cbd5e1")])
        st.configure("Accent.TButton", background=ACCENT, foreground="#ffffff",
                     font=self._font(11, bold=True),
                     padding=(self._px(12), self._px(10)), borderwidth=0)
        st.map("Accent.TButton",
               background=[("active", ACCENT_DARK), ("disabled", "#93c5fd")],
               foreground=[("disabled", "#eaf2ff")])
        st.configure("TEntry", fieldbackground="#ffffff", foreground=TEXT,
                     padding=self._px(4), borderwidth=1)
        st.configure("Card.TCombobox", fieldbackground="#ffffff", foreground=TEXT,
                     padding=self._px(3), arrowsize=self._px(14))
        st.configure("TScrollbar", background="#cbd5e1", troughcolor=BG)

    # ------------------------------------------------------------------ build

    def _build(self):
        # шапка (без pack_propagate(False), чтобы не обрезалась при 125–200 % DPI)
        header = tk.Frame(self.root, bg="#0f172a")
        header.pack(side="top", fill="x")
        tk.Label(header, text="SVG2GCode", bg="#0f172a", fg="#ffffff",
                 font=self._font(19, bold=True)).pack(
            side="left", padx=(self._px(22), self._px(12)), pady=self._px(10))
        self.lbl_hdr_sub = tk.Label(header, text="", bg="#0f172a", fg="#e2e8f0",
                                    font=self._font(11))
        self.lbl_hdr_sub.pack(side="left", pady=self._px(14))

        # Компактный переключатель языка RU | EN справа в шапке
        lang_box = tk.Frame(header, bg="#1e293b", highlightbackground="#334155", highlightthickness=1)
        lang_box.pack(side="right", padx=(self._px(12), self._px(20)), pady=self._px(16))
        self.btn_lang_ru = tk.Label(lang_box, text="RU", font=self.font_small, cursor="hand2",
                                    padx=self._px(7), pady=self._px(2))
        self.btn_lang_ru.pack(side="left")
        self.btn_lang_ru.bind("<Button-1>", lambda e: self.set_language("ru"))
        self.btn_lang_en = tk.Label(lang_box, text="EN", font=self.font_small, cursor="hand2",
                                    padx=self._px(7), pady=self._px(2))
        self.btn_lang_en.pack(side="left")
        self.btn_lang_en.bind("<Button-1>", lambda e: self.set_language("en"))

        self.lbl_hdr_tags = tk.Label(header, text="", bg="#0f172a", fg="#94a3b8",
                                     font=self._font(9))
        self.lbl_hdr_tags.pack(side="right", padx=(self._px(12), 0), pady=self._px(14))

        # строка состояния (пакуем до основной области)
        self._status_bar = tk.Frame(self.root, bg="#ffffff",
                                    highlightbackground=BORDER, highlightthickness=1)
        self._status_bar.pack(side="bottom", fill="x")
        self.lbl_status = tk.Label(self._status_bar, text="",
                                   bg="#ffffff", fg=MUTED, font=self.font_small, anchor="w")
        self.lbl_status.pack(side="left", padx=self._px(16), pady=self._px(7), fill="x", expand=True)
        self.progress = ttk.Progressbar(self._status_bar, mode="indeterminate", length=self._px(150))
        self.progress.pack(side="right", padx=self._px(12), pady=self._px(7))
        self.lbl_version = tk.Label(self._status_bar, text=f"v{__version__}", bg="#ffffff",
                                    fg="#94a3b8", font=self.font_small)
        self.lbl_version.pack(side="right", padx=self._px(8), pady=self._px(7))

        # Незаметная плашка обновления в строке состояния (скрыта, пока не найдена новая версия)
        self.update_badge = tk.Frame(self._status_bar, bg="#f1f5f9",
                                     highlightbackground="#cbd5e1", highlightthickness=1)
        self.lbl_update = tk.Label(self.update_badge, text="", bg="#f1f5f9", fg="#334155",
                                   font=self.font_small, cursor="hand2")
        self.lbl_update.pack(side="left", padx=(self._px(8), self._px(4)), pady=self._px(2))
        self.lbl_update.bind("<Button-1>", lambda e: self._open_update_url())
        self.lbl_update.bind("<Enter>", lambda e: self.lbl_update.configure(fg=ACCENT))
        self.lbl_update.bind("<Leave>", lambda e: self.lbl_update.configure(fg="#334155"))
        self.btn_update_close = tk.Label(self.update_badge, text="×", bg="#f1f5f9", fg="#94a3b8",
                                         font=self.font_small, cursor="hand2")
        self.btn_update_close.pack(side="left", padx=(0, self._px(6)), pady=self._px(2))
        self.btn_update_close.bind("<Button-1>", lambda e: self._hide_update_badge())
        self.btn_update_close.bind("<Enter>", lambda e: self.btn_update_close.configure(fg=TEXT))
        self.btn_update_close.bind("<Leave>", lambda e: self.btn_update_close.configure(fg="#94a3b8"))

        body = tk.Frame(self.root, bg=BG)
        body.pack(fill="both", expand=True)

        # левая прокручиваемая панель (ширина подгоняется под фактический reqwidth после построения)
        self.left_outer = tk.Frame(body, bg=BG, width=self._px(440))
        self.left_outer.pack(side="left", fill="y")
        self.left_outer.pack_propagate(False)

        # кнопка сохранения закреплена внизу и всегда видна
        self.left_bottom = tk.Frame(self.left_outer, bg=BG)
        self.left_bottom.pack(side="bottom", fill="x")
        tk.Frame(self.left_bottom, bg=BORDER, height=1).pack(fill="x", padx=self._px(12))
        self.btn_save = ttk.Button(self.left_bottom, text="",
                                   style="Accent.TButton", command=self.save_dialog)
        self.btn_save.pack(fill="x", padx=self._px(20), pady=(self._px(10), self._px(4)))
        self.btn_save.state(["disabled"])
        self.lbl_save_hint = tk.Label(
            self.left_bottom, text="", bg=BG, fg=MUTED, font=self.font_small,
            justify="left", anchor="w", wraplength=self._px(380))
        self.lbl_save_hint.pack(anchor="w", fill="x", padx=self._px(20), pady=(0, self._px(10)))

        self.left_canvas = tk.Canvas(self.left_outer, bg=BG, highlightthickness=0, width=self._px(420))
        self.left_canvas.pack(side="left", fill="both", expand=True)
        self.left_scroll = ttk.Scrollbar(self.left_outer, orient="vertical",
                                         command=self.left_canvas.yview)
        self.left_scroll.pack(side="right", fill="y")
        self.left_canvas.configure(yscrollcommand=self.left_scroll.set)
        self.left_inner = tk.Frame(self.left_canvas, bg=BG)
        self._left_window = self.left_canvas.create_window((0, 0), window=self.left_inner, anchor="nw")
        self.left_inner.bind("<Configure>", lambda e: self.left_canvas.configure(
            scrollregion=self.left_canvas.bbox("all")))
        self.left_canvas.bind("<Configure>", lambda e: self.left_canvas.itemconfigure(
            self._left_window, width=max(self._px(240), e.width)))

        self._build_cards(self.left_inner)

        # правая область предпросмотра
        right = tk.Frame(body, bg=BG)
        right.pack(side="left", fill="both", expand=True,
                   padx=(0, self._px(14)), pady=self._px(10))
        card = tk.Frame(right, bg=CARD, highlightbackground=BORDER, highlightthickness=1)
        card.pack(fill="both", expand=True)
        top = tk.Frame(card, bg=CARD)
        top.pack(fill="x", padx=self._px(14), pady=(self._px(10), self._px(6)))
        self.lbl_preview_title = tk.Label(top, text="", bg=CARD, fg=TEXT, font=self.font_bold)
        self.lbl_preview_title.pack(side="left")
        zoom_bar = tk.Frame(top, bg=CARD)
        zoom_bar.pack(side="left", padx=(self._px(14), 0))
        ttk.Button(zoom_bar, text="−", width=3, style="Card.TButton",
                   command=lambda: self._zoom_by(1.0 / 1.25)).pack(side="left")
        self.lbl_zoom = tk.Label(zoom_bar, text="100%", bg=CARD, fg=TEXT,
                                 font=self.font_small, width=6, anchor="center")
        self.lbl_zoom.pack(side="left", padx=self._px(2))
        ttk.Button(zoom_bar, text="+", width=3, style="Card.TButton",
                   command=lambda: self._zoom_by(1.25)).pack(side="left")
        self.btn_fit = ttk.Button(zoom_bar, text="", style="Card.TButton",
                                  command=self._reset_zoom)
        self.btn_fit.pack(side="left", padx=(self._px(6), 0))
        self.lbl_page_info = tk.Label(top, text="", bg=CARD, fg=MUTED,
                                      font=self.font_small)
        self.lbl_page_info.pack(side="right")
        wrap = tk.Frame(card, bg="#e2e8f0")
        wrap.pack(fill="both", expand=True, padx=self._px(12), pady=(0, self._px(8)))
        self.preview = tk.Canvas(wrap, bg="#e2e8f0", highlightthickness=0)
        self.preview.pack(fill="both", expand=True)
        self.preview.bind("<Configure>", self._on_canvas_resize)
        self.preview.bind("<ButtonPress-1>", self._on_pan_start)
        self.preview.bind("<B1-Motion>", self._on_pan_move)
        self.preview.bind("<ButtonRelease-1>", self._on_pan_end)
        self.preview.bind("<ButtonPress-2>", self._on_pan_start)
        self.preview.bind("<B2-Motion>", self._on_pan_move)
        self.preview.bind("<ButtonRelease-2>", self._on_pan_end)
        self.preview.bind("<Double-Button-1>", lambda e: self._reset_zoom())

        bottom = tk.Frame(card, bg=CARD)
        bottom.pack(fill="x", padx=self._px(14), pady=(0, self._px(10)))
        self.lbl_stats = tk.Label(bottom, text="", bg=CARD, fg=TEXT,
                                  font=self.font_reg, justify="left", anchor="w")
        self.lbl_stats.pack(fill="x", anchor="w")
        self.lbl_warn = tk.Label(bottom, text="", bg=CARD, fg=WARN, font=self.font_small,
                                 justify="left", anchor="w", wraplength=self._px(760))
        self.lbl_warn.pack(fill="x", anchor="w", pady=(self._px(4), 0))
        bottom.bind("<Configure>", lambda e: self.lbl_warn.configure(
            wraplength=max(self._px(200), e.width - self._px(8))))

    def _fit_left_panel(self, screen_w: int):
        """Подгоняет ширину левой панели под реальный размер карточек при любом DPI."""
        self.root.update_idletasks()
        req = self.left_inner.winfo_reqwidth()
        sb_w = max(self._px(18), self.left_scroll.winfo_reqwidth())
        desired = max(self._px(436), req + sb_w + self._px(6))
        max_allowed = max(self._px(400), int(screen_w * 0.56))
        final_w = min(desired, max_allowed)
        self.left_outer.configure(width=final_w)
        self.left_canvas.configure(width=max(self._px(240), final_w - sb_w))
        self.lbl_save_hint.configure(wraplength=max(self._px(240), final_w - self._px(44)))

    def _card(self, parent, title_key: str, subtitle_key: str | None = None):
        f = tk.Frame(parent, bg=CARD, highlightbackground=BORDER, highlightthickness=1)
        f.pack(fill="x", pady=(self._px(8), 0), padx=(self._px(12), self._px(8)))
        hdr = tk.Frame(f, bg=CARD)
        hdr.pack(fill="x", padx=self._px(12), pady=(self._px(10), self._px(6)))
        lbl_t = tk.Label(hdr, text="", bg=CARD, fg=TEXT, font=self.font_bold)
        lbl_t.pack(side="left", anchor="w")
        self._i18n_labels.append((lbl_t, title_key))
        if subtitle_key:
            lbl_s = tk.Label(hdr, text="", bg=CARD, fg=MUTED, font=self.font_small)
            lbl_s.pack(side="left", padx=(self._px(6), 0), anchor="w")
            self._i18n_labels.append((lbl_s, subtitle_key))
        body = tk.Frame(f, bg=CARD)
        body.pack(fill="x", padx=self._px(12), pady=(0, self._px(10)))
        return body

    def _build_cards(self, left):
        self._i18n_labels: list[tuple[tk.Widget, str]] = []

        # 1. файл
        b = self._card(left, "card_file")
        row = tk.Frame(b, bg=CARD)
        row.pack(fill="x")
        self.btn_open = ttk.Button(row, text="", style="Card.TButton", command=self.open_dialog)
        self.btn_open.pack(side="left")
        self.lbl_file = tk.Label(row, text="", bg=CARD, fg=MUTED,
                                 font=self.font_small, anchor="w")
        self.lbl_file.pack(side="left", padx=(self._px(10), 0), fill="x", expand=True)

        # 2. режим
        b = self._card(left, "card_mode")
        self.rb_contour = ttk.Radiobutton(b, text="", value="contour",
                                          variable=self.var_mode, style="Card.TRadiobutton")
        self.rb_contour.pack(anchor="w")
        self.rb_centerline = ttk.Radiobutton(b, text="", value="centerline",
                                             variable=self.var_mode, style="Card.TRadiobutton")
        self.rb_centerline.pack(anchor="w", pady=(self._px(3), 0))
        self.lbl_mode_hint = tk.Label(
            b, text="", bg=CARD, fg=MUTED,
            font=self.font_small, justify="left", anchor="w", wraplength=self._px(350))
        self.lbl_mode_hint.pack(anchor="w", fill="x", pady=(self._px(6), 0))

        # Заливка тёмных областей (активна в режиме «Контур»)
        tk.Frame(b, bg=BORDER, height=1).pack(fill="x", pady=(self._px(8), self._px(6)))
        r_fill = tk.Frame(b, bg=CARD)
        r_fill.pack(fill="x", pady=(0, self._px(5)))
        self.lbl_fill = tk.Label(r_fill, text="", bg=CARD, fg=TEXT,
                                 font=self.font_reg, width=10, anchor="w")
        self.lbl_fill.pack(side="left")
        self._i18n_labels.append((self.lbl_fill, "lbl_fill"))
        self.cmb_fill = ttk.Combobox(r_fill, textvariable=self.var_fill_mode,
                                     values=self._fill_mode_values(), state="readonly",
                                     width=26, style="Card.TCombobox")
        self.cmb_fill.pack(side="left")

        r_fp = tk.Frame(b, bg=CARD)
        r_fp.pack(fill="x")
        self.lbl_fill_step = tk.Label(r_fp, text="", bg=CARD, fg=TEXT, font=self.font_small)
        self.lbl_fill_step.pack(side="left")
        self._i18n_labels.append((self.lbl_fill_step, "lbl_fill_step"))
        self.ent_fill_step = ttk.Entry(r_fp, textvariable=self.var_fill_step, width=5)
        self.ent_fill_step.pack(side="left", padx=(self._px(4), self._px(8)))
        self.lbl_fill_angle = tk.Label(r_fp, text="", bg=CARD, fg=TEXT, font=self.font_small)
        self.lbl_fill_angle.pack(side="left")
        self._i18n_labels.append((self.lbl_fill_angle, "lbl_fill_angle"))
        self.ent_fill_angle = ttk.Entry(r_fp, textvariable=self.var_fill_angle, width=4)
        self.ent_fill_angle.pack(side="left", padx=(self._px(4), self._px(8)))
        self.lbl_fill_inset = tk.Label(r_fp, text="", bg=CARD, fg=TEXT, font=self.font_small)
        self.lbl_fill_inset.pack(side="left")
        self._i18n_labels.append((self.lbl_fill_inset, "lbl_fill_inset"))
        self.ent_fill_inset = ttk.Entry(r_fp, textvariable=self.var_fill_inset, width=5)
        self.ent_fill_inset.pack(side="left", padx=(self._px(4), 0))

        # 3. размер и поворот
        b = self._card(left, "card_size")
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x", pady=(0, self._px(5)))
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=13, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_size"))
        ttk.Entry(r, textvariable=self.var_size, width=8).pack(side="left")
        self.cmb_size_mode = ttk.Combobox(r, textvariable=self.var_size_mode,
                                          values=self._size_mode_values(),
                                          state="readonly", width=16, style="Card.TCombobox")
        self.cmb_size_mode.pack(side="left", padx=(self._px(6), 0))
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x")
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=13, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_rotation"))
        ttk.Combobox(r, textvariable=self.var_rotation, values=["0°", "90°", "180°", "270°"],
                     state="readonly", width=10, style="Card.TCombobox").pack(side="left")
        lbl = tk.Label(r, text="", bg=CARD, fg=MUTED, font=self.font_small)
        lbl.pack(side="left", padx=(self._px(8), 0))
        self._i18n_labels.append((lbl, "lbl_clockwise"))

        # 4. лист
        b = self._card(left, "card_page")
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x", pady=(0, self._px(5)))
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=13, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_preset"))
        self.cmb_preset = ttk.Combobox(r, textvariable=self.var_page_preset,
                                       values=self._preset_values(), state="readonly",
                                       width=23, style="Card.TCombobox")
        self.cmb_preset.pack(side="left")
        self.cmb_preset.bind("<<ComboboxSelected>>", self._on_preset_selected)
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x")
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=13, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_width"))
        self.ent_page_w = ttk.Entry(r, textvariable=self.var_page_w, width=8)
        self.ent_page_w.pack(side="left")
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=11, anchor="w")
        lbl.pack(side="left", padx=(self._px(6), 0))
        self._i18n_labels.append((lbl, "lbl_height"))
        self.ent_page_h = ttk.Entry(r, textvariable=self.var_page_h, width=8)
        self.ent_page_h.pack(side="left")
        lbl = tk.Label(b, text="", bg=CARD, fg=MUTED, font=self.font_small,
                       justify="left", anchor="w", wraplength=self._px(370))
        lbl.pack(fill="x", pady=(self._px(5), 0))
        self._i18n_labels.append((lbl, "hint_center"))
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x", pady=(self._px(4), 0))
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=13, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_y_axis"))
        self.cmb_y_mode = ttk.Combobox(r, textvariable=self.var_y_mode,
                                       values=self._y_mode_values(),
                                       state="readonly", width=25, style="Card.TCombobox")
        self.cmb_y_mode.pack(side="left")
        self.chk_both_y = ttk.Checkbutton(b, text="", variable=self.var_both,
                                          style="Card.TCheckbutton")
        self.chk_both_y.pack(anchor="w", pady=(self._px(6), 0))

        # 5. станок (подпись -> rr*2, поле -> rr*2+1)
        b = self._card(left, "card_machine", subtitle_key="card_machine_sub")
        grid = tk.Frame(b, bg=CARD)
        grid.pack(fill="x")
        specs = [
            ("lbl_feed_xy", self.var_feed_xy, 0, 0),
            ("lbl_feed_z", self.var_feed_z, 0, 1),
            ("lbl_pen_down", self.var_pen_down, 1, 0),
            ("lbl_pen_up", self.var_pen_up, 1, 1),
        ]
        for lkey, var, rr, cc in specs:
            pad_x = (0 if cc == 0 else self._px(16), 0)
            lbl = tk.Label(grid, text="", bg=CARD, fg=TEXT, font=self.font_small)
            lbl.grid(row=rr * 2, column=cc, sticky="w", padx=pad_x, pady=(0, self._px(2)))
            self._i18n_labels.append((lbl, lkey))
            ttk.Entry(grid, textvariable=var, width=12).grid(
                row=rr * 2 + 1, column=cc, sticky="w", padx=pad_x, pady=(0, self._px(6)))
        self.chk_return_home = ttk.Checkbutton(b, text="", variable=self.var_return_home,
                                               style="Card.TCheckbutton")
        self.chk_return_home.pack(anchor="w", pady=(self._px(2), 0))

        # 6. качество
        b = self._card(left, "card_quality")
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x")
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=12, anchor="w")
        lbl.pack(side="left")
        self._i18n_labels.append((lbl, "lbl_eps"))
        ttk.Entry(r, textvariable=self.var_eps, width=8).pack(side="left")
        lbl = tk.Label(r, text="", bg=CARD, fg=TEXT, font=self.font_reg, width=12, anchor="w")
        lbl.pack(side="left", padx=(self._px(6), 0))
        self._i18n_labels.append((lbl, "lbl_min_len"))
        ttk.Entry(r, textvariable=self.var_min_len, width=7).pack(side="left")
        r = tk.Frame(b, bg=CARD)
        r.pack(fill="x", pady=(self._px(5), 0))
        self.lbl_raster = tk.Label(r, text="", bg=CARD, fg=TEXT,
                                   font=self.font_reg, width=13, anchor="w")
        self.lbl_raster.pack(side="left")
        self._i18n_labels.append((self.lbl_raster, "lbl_raster"))
        self.ent_raster = ttk.Entry(r, textvariable=self.var_raster, width=8)
        self.ent_raster.pack(side="left")
        lbl = tk.Label(r, text="", bg=CARD, fg=MUTED, font=self.font_small)
        lbl.pack(side="left", padx=(self._px(8), 0))
        self._i18n_labels.append((lbl, "lbl_long_side"))

        # небольшой нижний отступ под прокруткой
        tk.Frame(left, bg=BG, height=self._px(8)).pack(fill="x")

    # ------------------------------------------------------------------ language

    def set_language(self, lang: str):
        if lang not in i18n.SUPPORTED_LANGS or lang == self.lang:
            return
        self.lang = lang
        self._apply_language(save=True)

    def _apply_language(self, save: bool = False):
        if save:
            i18n.save_lang(self.lang)
        self._suppress = True
        try:
            self.root.title(self._t("win_title", version=__version__))
            self.lbl_hdr_sub.configure(text=self._t("hdr_sub"))
            self.lbl_hdr_tags.configure(text=self._t("hdr_tags"))
            self.btn_open.configure(text=self._t("btn_open"))
            self.btn_save.configure(text=self._t("btn_save"))
            self.btn_fit.configure(text=self._t("btn_fit"))
            self.lbl_preview_title.configure(text=self._t("preview_title"))
            self.rb_contour.configure(text=self._t("mode_contour"))
            self.rb_centerline.configure(text=self._t("mode_centerline"))
            self.chk_both_y.configure(text=self._t("chk_both_y"))
            self.chk_return_home.configure(text=self._t("chk_return_home"))

            for w, key in self._i18n_labels:
                w.configure(text=self._t(key))

            # Обновляем списки комбобоксов, сохраняя текущий логический выбор
            self.cmb_size_mode.configure(values=self._size_mode_values())
            self.var_size_mode.set(self._label_for_size_mode(self._cur_size_mode))

            self.cmb_preset.configure(values=self._preset_values())
            self.var_page_preset.set(self._t(self._cur_preset_key))

            self.cmb_y_mode.configure(values=self._y_mode_values())
            self.var_y_mode.set(self._t("y_grbl" if self._cur_y_flip else "y_svg"))

            self.cmb_fill.configure(values=self._fill_mode_values())
            self.var_fill_mode.set(self._label_for_fill_mode(self._cur_fill_mode))

            if not self.svg_path:
                self.lbl_file.configure(text=self._t("file_none"))
                self.var_file.set(self._t("file_none"))

            # Подсветка активного переключателя RU / EN
            if self.lang == "ru":
                self.btn_lang_ru.configure(bg=ACCENT, fg="#ffffff")
                self.btn_lang_en.configure(bg="#1e293b", fg="#94a3b8")
            else:
                self.btn_lang_ru.configure(bg="#1e293b", fg="#94a3b8")
                self.btn_lang_en.configure(bg=ACCENT, fg="#ffffff")

            pw_s = self.var_page_w.get().replace(",", ".").strip()
            ph_s = self.var_page_h.get().replace(",", ".").strip()
            try:
                self.lbl_page_info.configure(text=self._t("page_info", w=float(pw_s), h=float(ph_s)))
            except Exception:
                self.lbl_page_info.configure(text=self._t("page_info", w=203.0, h=282.0))

            if self._update_latest:
                self.lbl_update.configure(text=self._t("update_badge", latest=self._update_latest))
        finally:
            self._suppress = False

        # Обновляем динамические тексты
        self._update_mode_ui()
        self._update_save_hint()
        st_key, st_kw, st_kind = self._status_state
        if st_key:
            self._set_status(self._t(st_key, **st_kw), st_kind)
        if self.plan is not None:
            self._show_plan(self.plan)
        else:
            self._redraw_canvas()
        self._fit_left_panel(self._screen_w)

    def _attach_traces(self):
        for v in (self.var_size, self.var_rotation,
                  self.var_feed_xy, self.var_feed_z, self.var_pen_down, self.var_pen_up,
                  self.var_eps, self.var_min_len, self.var_raster,
                  self.var_fill_step, self.var_fill_angle, self.var_fill_inset):
            v.trace_add("write", self._on_any_var)
        self.var_size_mode.trace_add("write", self._on_size_mode_var)
        self.var_fill_mode.trace_add("write", self._on_fill_mode_var)
        self.var_y_mode.trace_add("write", self._on_y_mode_var)
        self.var_both.trace_add("write", lambda *a: self._update_save_hint())
        self.var_return_home.trace_add("write", self._on_return_home_var)
        for v in (self.var_feed_xy, self.var_feed_z, self.var_pen_down, self.var_pen_up):
            v.trace_add("write", lambda *a: self._update_save_hint())
        self.var_page_w.trace_add("write", self._on_page_dim_changed)
        self.var_page_h.trace_add("write", self._on_page_dim_changed)
        self.var_mode.trace_add("write", self._on_mode_var)

    # ------------------------------------------------------------------ events

    def _on_mousewheel(self, event):
        delta = getattr(event, "delta", 0) or 0
        if not delta:
            num = getattr(event, "num", 0)
            if num == 4:
                delta = 120
            elif num == 5:
                delta = -120
        if not delta:
            return
        w = event.widget
        if w is not None:
            cls = str(w.winfo_class())
            name = str(w).lower()
            if cls == "Listbox" or "popdown" in name:
                return
        # Проверяем, находится ли курсор над предпросмотром — тогда приближаем/отдаляем
        try:
            px = self.preview.winfo_rootx()
            py = self.preview.winfo_rooty()
            pw = self.preview.winfo_width()
            ph = self.preview.winfo_height()
            if px <= event.x_root <= px + pw and py <= event.y_root <= py + ph:
                if self.plan is None:
                    return
                self._preview_wheel_accum += delta
                steps = int(self._preview_wheel_accum / 120.0)
                if steps != 0:
                    self._preview_wheel_accum -= steps * 120.0
                    factor = 1.2 ** steps
                    self._zoom_by(factor, anchor_xy=(event.x_root - px, event.y_root - py))
                return
        except Exception:
            pass
        # Прокручиваем левую панель, только если курсор действительно над ней
        try:
            lx = self.left_canvas.winfo_rootx()
            ly = self.left_canvas.winfo_rooty()
            lw = self.left_canvas.winfo_width()
            lh = self.left_canvas.winfo_height()
            if not (lx <= event.x_root <= lx + lw and ly <= event.y_root <= ly + lh):
                return
        except Exception:
            return
        if self.left_canvas.yview() == (0.0, 1.0):
            self._wheel_accum = 0.0
            return
        self._wheel_accum += delta
        steps = int(self._wheel_accum / 120.0)
        if steps != 0:
            self._wheel_accum -= steps * 120.0
            self.left_canvas.yview_scroll(-steps, "units")

    def _update_zoom_label(self):
        if hasattr(self, "lbl_zoom"):
            self.lbl_zoom.configure(text=f"{int(round(self.preview_zoom * 100))}%")
        if hasattr(self, "preview"):
            if self._pan_drag is not None:
                cursor = "fleur"
            elif self.plan is not None and self.preview_zoom > 1.001:
                cursor = "hand2"
            else:
                cursor = ""
            try:
                self.preview.configure(cursor=cursor)
            except Exception:
                pass

    def _clamp_pan(self):
        if self.plan is None:
            self.preview_pan = [0.0, 0.0]
            return
        half_w = self.plan.cfg.page_w / 2.0 + 20.0
        half_h = self.plan.cfg.page_h / 2.0 + 20.0
        self.preview_pan[0] = max(-half_w, min(half_w, self.preview_pan[0]))
        self.preview_pan[1] = max(-half_h, min(half_h, self.preview_pan[1]))

    def _zoom_by(self, factor, anchor_xy=None):
        if self.plan is None:
            return
        old_zoom = self.preview_zoom
        new_zoom = max(0.5, min(20.0, old_zoom * float(factor)))
        if abs(new_zoom - old_zoom) < 1e-6:
            return
        if anchor_xy is not None and self._last_base_ds > 0:
            w = max(self.preview.winfo_width(), 50)
            h = max(self.preview.winfo_height(), 50)
            ax, ay = anchor_xy
            dx_px = ax - w / 2.0
            dy_px = ay - h / 2.0
            old_ds = self._last_base_ds * old_zoom
            new_ds = self._last_base_ds * new_zoom
            self.preview_pan[0] += dx_px * (1.0 / old_ds - 1.0 / new_ds)
            self.preview_pan[1] += dy_px * (1.0 / old_ds - 1.0 / new_ds)
        self.preview_zoom = new_zoom
        self._clamp_pan()
        self._update_zoom_label()
        self._redraw_canvas()

    def _reset_zoom(self):
        self.preview_zoom = 1.0
        self.preview_pan = [0.0, 0.0]
        self._preview_wheel_accum = 0.0
        self._update_zoom_label()
        self._redraw_canvas()

    def _on_pan_start(self, event):
        if self.plan is None:
            return
        self._pan_drag = (event.x, event.y, self.preview_pan[0], self.preview_pan[1])
        self._update_zoom_label()

    def _on_pan_move(self, event):
        if self._pan_drag is None or self.plan is None or self._last_base_ds <= 0:
            return
        sx, sy, pan0_x, pan0_y = self._pan_drag
        ds = self._last_base_ds * self.preview_zoom
        self.preview_pan[0] = pan0_x - (event.x - sx) / ds
        self.preview_pan[1] = pan0_y - (event.y - sy) / ds
        self._clamp_pan()
        self._redraw_canvas()

    def _on_pan_end(self, event):
        if self._pan_drag is not None:
            self._pan_drag = None
            self._update_zoom_label()

    def _update_save_hint(self):
        if not hasattr(self, "lbl_save_hint"):
            return
        z_up = self.var_pen_up.get().strip() or "?"
        z_dn = self.var_pen_down.get().strip() or "?"
        fxy = self.var_feed_xy.get().strip() or "?"
        fz = self.var_feed_z.get().strip() or "?"
        axis = self._t("axis_up" if self._cur_y_flip else "axis_down")
        if self.var_both.get():
            axis += self._t("axis_copy")
        home = self._t("home_tag") if self.var_return_home.get() else ""
        self.lbl_save_hint.configure(
            text=self._t("save_hint", z_up=z_up, z_dn=z_dn, fxy=fxy, fz=fz, axis=axis, home=home))

    def _on_return_home_var(self, *args):
        if self._suppress:
            return
        if self.plan is not None:
            self.plan.cfg.return_home = bool(self.var_return_home.get())
        self._update_save_hint()

    def _on_any_var(self, *args):
        if self._suppress:
            return
        self._on_change()

    def _on_size_mode_var(self, *args):
        if self._suppress:
            return
        self._cur_size_mode = self._size_mode_from_label(self.var_size_mode.get())
        self._on_change()

    def _on_fill_mode_var(self, *args):
        if self._suppress:
            return
        self._cur_fill_mode = self._fill_mode_from_label(self.var_fill_mode.get())
        self._update_mode_ui()
        self._on_change()

    def _on_y_mode_var(self, *args):
        if self._suppress:
            return
        self._cur_y_flip = self._y_flip_from_label(self.var_y_mode.get())
        self._update_save_hint()

    def _on_page_dim_changed(self, *args):
        if self._suppress:
            return
        if self._cur_preset_key != "preset_custom":
            self._suppress = True
            self._cur_preset_key = "preset_custom"
            self.var_page_preset.set(self._t("preset_custom"))
            self._suppress = False
        self._on_change()

    def _on_mode_var(self, *args):
        if self._suppress:
            return
        self._update_mode_ui()
        self._on_change()

    def _on_preset_selected(self, event=None):
        key, dims = self._preset_from_label(self.var_page_preset.get())
        self._cur_preset_key = key
        if dims:
            self._suppress = True
            self.var_page_w.set(f"{dims[0]:g}")
            self.var_page_h.set(f"{dims[1]:g}")
            self._suppress = False
            self._on_change()

    def _update_mode_ui(self):
        mode = self.var_mode.get()
        self.lbl_mode_hint.configure(text=self._t("hint_centerline" if mode == "centerline" else "hint_contour"))
        state = "normal" if mode == "centerline" else "disabled"
        if hasattr(self, "ent_raster"):
            self.ent_raster.configure(state=state)
            self.lbl_raster.configure(fg=TEXT if state == "normal" else MUTED)
        if hasattr(self, "cmb_fill"):
            is_contour = (mode == "contour")
            fmode = self._cur_fill_mode
            has_fill = is_contour and (fmode != "none")
            has_angle = has_fill and fmode in ("hatch", "cross")
            self.cmb_fill.configure(state="readonly" if is_contour else "disabled")
            self.lbl_fill.configure(fg=TEXT if is_contour else MUTED)
            self.ent_fill_step.configure(state="normal" if has_fill else "disabled")
            self.lbl_fill_step.configure(fg=TEXT if has_fill else MUTED)
            self.ent_fill_inset.configure(state="normal" if has_fill else "disabled")
            self.lbl_fill_inset.configure(fg=TEXT if has_fill else MUTED)
            self.ent_fill_angle.configure(state="normal" if has_angle else "disabled")
            self.lbl_fill_angle.configure(fg=TEXT if has_angle else MUTED)

    def _on_canvas_resize(self, event=None):
        if self.resize_id:
            self.root.after_cancel(self.resize_id)
        self.resize_id = self.root.after(120, self._redraw_canvas)

    def _on_change(self):
        if self.debounce_id:
            self.root.after_cancel(self.debounce_id)
            self.debounce_id = None
        self._schedule_recompute(delay=350)

    # ------------------------------------------------------------------ работы

    def _collect_cfg(self) -> core.Config:
        def f(var, name_key):
            try:
                return float(var.get().replace(",", ".").strip())
            except Exception:
                raise core.PlotError(self._t("err_field_num", name=self._t(name_key)))

        try:
            rotation = int(self.var_rotation.get().replace("°", "").strip())
        except Exception:
            raise core.PlotError(self._t("err_rotation"))
        try:
            raster = int(float(self.var_raster.get().replace(",", ".").strip()))
        except Exception:
            raise core.PlotError(self._t("err_raster"))
        cfg = core.Config(
            mode=self.var_mode.get(),
            size_mm=f(self.var_size, "field_size"),
            size_mode=self._cur_size_mode,
            rotation=rotation,
            page_w=f(self.var_page_w, "field_page_w"),
            page_h=f(self.var_page_h, "field_page_h"),
            eps_mm=f(self.var_eps, "field_eps"),
            min_len_mm=f(self.var_min_len, "field_min_len"),
            raster_px=raster,
            feed_xy=f(self.var_feed_xy, "field_feed_xy"),
            feed_z=f(self.var_feed_z, "field_feed_z"),
            pen_down=f(self.var_pen_down, "field_pen_down"),
            pen_up=f(self.var_pen_up, "field_pen_up"),
            return_home=bool(self.var_return_home.get()),
            fill_mode=self._cur_fill_mode,
            fill_step_mm=f(self.var_fill_step, "field_fill_step"),
            fill_angle=f(self.var_fill_angle, "field_fill_angle"),
            fill_inset_mm=f(self.var_fill_inset, "field_fill_inset"),
        )
        cfg.validate()
        return cfg

    def _schedule_recompute(self, delay=350, immediate=False):
        self.desired_rev += 1
        if not self.svg_path:
            self.latest_cfg = None
            self.dirty = False
            return
        try:
            cfg = self._collect_cfg()
        except core.PlotError as exc:
            self.latest_cfg = None
            self.dirty = False
            self.last_error = str(exc)
            self.plan = None
            self._status_state = ("", {}, "error")
            self._set_status(str(exc), "error")
            self._set_save_enabled(False)
            self._redraw_canvas()
            return
        self.latest_cfg = cfg
        self.dirty = True
        self.last_error = ""
        self._set_status_key("status_busy", "busy")
        self._set_save_enabled(False)
        self.lbl_page_info.configure(text=self._t("page_info", w=cfg.page_w, h=cfg.page_h))
        if self.debounce_id:
            self.root.after_cancel(self.debounce_id)
        self.debounce_id = self.root.after(0 if immediate else delay, self._start_if_possible)

    def _start_if_possible(self):
        self.debounce_id = None
        if self.worker_running or not self.dirty or self.latest_cfg is None or not self.svg_path:
            return
        cfg = self.latest_cfg
        path = self.svg_path
        rev = self.desired_rev
        force = self._force_reload
        self._force_reload = False
        self.dirty = False
        self.worker_running = True
        self._set_status_key("status_busy", "busy")
        threading.Thread(target=self._worker, args=(rev, path, cfg, force), daemon=True).start()

    def _worker(self, rev, path, cfg, force=False):
        try:
            self.engine.open(path, force=force)
            plan = self.engine.compute(cfg)
            self.q.put(("ok", rev, plan, None))
        except Exception as exc:
            self.q.put(("err", rev, None, exc))

    def _start_update_check(self):
        self._update_check_id = None

        def _check():
            info = updater.check_for_update(__version__)
            if info.get("update_available"):
                self.q.put(("update", 0, info, None))

        threading.Thread(target=_check, daemon=True).start()

    def _show_update_badge(self, info: dict):
        latest = str(info.get("latest") or "").strip()
        if not latest:
            return
        self._update_latest = latest
        self._update_url = str(info.get("url") or updater.GITHUB_RELEASES_URL)
        self.lbl_update.configure(text=self._t("update_badge", latest=latest))
        if not self.update_badge.winfo_manager():
            self.update_badge.pack(side="right", padx=(0, self._px(6)), pady=self._px(4))

    def _hide_update_badge(self):
        try:
            self.update_badge.pack_forget()
        except Exception:
            pass

    def _open_update_url(self):
        try:
            webbrowser.open(self._update_url)
        except Exception:
            pass

    def _poll(self):
        try:
            while True:
                try:
                    kind, rev, plan, err = self.q.get_nowait()
                except queue.Empty:
                    break
                if kind == "update":
                    self._show_update_badge(plan)
                    continue
                self.worker_running = False
                if rev == self.desired_rev and self.latest_cfg is not None:
                    if kind == "ok":
                        self.plan = plan
                        self.last_error = ""
                        self._show_plan(plan)
                        self._set_status_key("status_ready", "ok")
                        self._set_save_enabled(True)
                    else:
                        self.plan = None
                        self.last_error = str(err) if isinstance(err, core.PlotError) else (
                            self._t("err_svg_proc", err=str(err)))
                        self._status_state = ("", {}, "error")
                        self._set_status(self.last_error, "error")
                        self._set_save_enabled(False)
                        self._redraw_canvas()
                if self.dirty and not self.worker_running:
                    self._start_if_possible()
                elif not self.worker_running and self.latest_cfg is None and self.last_error:
                    self._set_status(self.last_error, "error")
        finally:
            self.root.after(60, self._poll)

    def _show_plan(self, plan):
        st = plan.stats
        self.lbl_stats.configure(
            text=self._t(
                "stats_fmt",
                w=st["width_mm"], h=st["height_mm"],
                strokes=st["strokes"], vertices=st["vertices"],
                ink=st["ink_mm"] / 1000.0, travel=st["travel_mm"] / 1000.0,
                mins=st["time_xy_min"] + st["time_z_min"],
            ))
        if plan.warnings:
            self.lbl_warn.configure(text="⚠ " + " ".join(plan.warnings))
        else:
            self.lbl_warn.configure(text="")
        self._redraw_canvas()

    def _set_status_key(self, key: str, kind: str = "normal", **kwargs):
        self._status_state = (key, kwargs, kind)
        self._set_status(self._t(key, **kwargs), kind)

    def _set_status(self, text, kind="normal"):
        colors = {"normal": MUTED, "busy": ACCENT, "error": ERROR, "ok": OK}
        self.lbl_status.configure(text=text, fg=colors.get(kind, MUTED))
        if kind == "busy":
            try:
                self.progress.stop()
                self.progress.start(12)
            except Exception:
                pass
        else:
            try:
                self.progress.stop()
            except Exception:
                pass

    def _set_save_enabled(self, enabled):
        try:
            if enabled:
                self.btn_save.state(["!disabled"])
            else:
                self.btn_save.state(["disabled"])
        except Exception:
            pass

    # ------------------------------------------------------------------ canvas

    def _redraw_canvas(self):
        self.resize_id = None
        w = max(self.preview.winfo_width(), 50) if hasattr(self, "preview") else 50
        h = max(self.preview.winfo_height(), 50) if hasattr(self, "preview") else 50
        if w < 20:
            w, h = self._px(700), self._px(700)
        self.preview.delete("all")
        if self.plan is None:
            if self.last_error:
                self.preview.create_text(
                    w / 2, h / 2, text="⚠  " + self.last_error,
                    fill=ERROR, font=self._font(11),
                    width=max(self._px(200), min(self._px(560), w - self._px(60))),
                    justify="center")
            else:
                self.preview.create_text(w / 2, h / 2 - self._px(14),
                                         text=self._t("canvas_empty_title"),
                                         fill=MUTED, font=self._font(16, bold=True))
                self.preview.create_text(w / 2, h / 2 + self._px(20),
                                         text=self._t("canvas_empty_hint"),
                                         fill="#94a3b8", font=self._font(10))
                self.lbl_stats.configure(text=self._t("file_none_cap"))
            return
        pad_px = self._px(28)
        fit_w = max(40.0, w - 2.0 * pad_px)
        fit_h = max(40.0, h - 2.0 * pad_px)
        self._last_base_ds = min(fit_w / self.plan.cfg.page_w, fit_h / self.plan.cfg.page_h)
        try:
            im = core.render_preview_view(
                self.plan.paths, self.plan.cfg, w, h,
                zoom=self.preview_zoom, pan_mm=self.preview_pan,
                pad_px=pad_px, pen_mm=0.45)
            self.photo = ImageTk.PhotoImage(im)
            self.preview.create_image(0, 0, anchor="nw", image=self.photo)
        except Exception as exc:
            self.preview.create_text(w / 2, h / 2, text=self._t("preview_err", err=exc),
                                     fill=ERROR, width=min(self._px(500), w - self._px(40)))
        self._update_zoom_label()

    # ------------------------------------------------------------------ файлы

    def open_dialog(self):
        all_pat = "*.*" if sys.platform == "win32" else "*"
        path = filedialog.askopenfilename(
            title=self._t("dlg_open_title"),
            filetypes=[(self._t("dlg_svg_files"), "*.svg *.svgz *.SVG *.SVGZ"),
                       (self._t("dlg_all_files"), all_pat)])
        if path:
            self.open_file(path)

    def open_file(self, path):
        path = os.path.abspath(path)
        if not os.path.isfile(path):
            messagebox.showerror(self._t("msg_err_title"), self._t("msg_not_found", path=path))
            return
        self.svg_path = path
        self._force_reload = True
        self.var_file.set(path)
        self.lbl_file.configure(text=os.path.basename(path))
        self.plan = None
        self.last_error = ""
        self.preview_zoom = 1.0
        self.preview_pan = [0.0, 0.0]
        self._update_zoom_label()
        self.lbl_stats.configure(text="")
        self.lbl_warn.configure(text="")
        self._set_save_enabled(False)
        self._redraw_canvas()
        self._schedule_recompute(immediate=True)

    def save_dialog(self):
        if self.plan is None:
            return
        flip = self._cur_y_flip
        both = bool(self.var_both.get())
        src_dir = os.path.dirname(self.svg_path) if self.svg_path else os.getcwd()
        stem = os.path.splitext(os.path.basename(self.svg_path or "image.svg"))[0]
        all_pat = "*.*" if sys.platform == "win32" else "*"
        path = filedialog.asksaveasfilename(
            title=self._t("dlg_save_title"), defaultextension=".gcode",
            initialdir=src_dir, initialfile=f"{stem}_gcode.gcode",
            filetypes=[(self._t("dlg_gcode_files"), "*.gcode"),
                       (self._t("dlg_all_files"), all_pat)])
        if not path:
            return
        base, ext = os.path.splitext(path)
        if not ext:
            path += ".gcode"
            base, ext = os.path.splitext(path)
        try:
            plan = self.plan
            plan.cfg.return_home = bool(self.var_return_home.get())

            def write_file(target, yflip):
                text = plan.gcode(y_flip=yflip)
                probs = core.check_gcode(text, plan.cfg)
                if probs:
                    raise core.PlotError(self._t("err_gcode_check", probs="; ".join(probs)))
                with open(target, "w", encoding="utf-8", newline="\n") as fh:
                    fh.write(text)
                return target

            written = [write_file(path, flip)]
            if both:
                alt_flip = not flip
                suffix = "_yflip" if alt_flip else "_ytop"
                written.append(write_file(base + suffix + ext, alt_flip))
        except Exception as exc:
            messagebox.showerror(self._t("msg_save_err_title"), str(exc))
            return
        st = self.plan.stats
        self._set_status_key("status_saved", "ok",
                             files=", ".join(os.path.basename(p) for p in written))
        messagebox.showinfo(
            self._t("msg_saved_title"),
            self._t(
                "msg_saved_body",
                files="\n".join(written),
                w=st["width_mm"], h=st["height_mm"],
                strokes=st["strokes"], ink=st["ink_mm"] / 1000.0,
                fxy=self.plan.cfg.feed_xy, fz=self.plan.cfg.feed_z,
                z_dn=self.plan.cfg.pen_down, z_up=self.plan.cfg.pen_up,
            ))

    def _on_close(self):
        try:
            for aid in (self.debounce_id, self.resize_id, self._update_check_id):
                if aid:
                    self.root.after_cancel(aid)
            self.root.unbind_all("<MouseWheel>")
            if sys.platform != "win32":
                self.root.unbind_all("<Button-4>")
                self.root.unbind_all("<Button-5>")
        except Exception:
            pass
        self.root.destroy()


def run_gui(initial_file=None, initial_cfg=None, initial_y_flip=None,
            initial_also_yflip=None, initial_lang=None):
    # обязательно до tk.Tk(): чёткий рендер шрифтов и контролов при 125/150/200%
    enable_dpi_awareness()
    root = tk.Tk() if sys.platform == "win32" else tk.Tk(className="SVG2GCode")
    try:
        base = getattr(sys, "_MEIPASS", os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        ico = os.path.join(base, "assets", "app.ico")
        png = os.path.join(base, "assets", "app.png")
        if sys.platform == "win32" and os.path.isfile(ico):
            root.iconbitmap(default=ico)
        elif os.path.isfile(png):
            icon_img = ImageTk.PhotoImage(Image.open(png))
            root._app_icon = icon_img
            root.iconphoto(True, icon_img)
        elif os.path.isfile(ico):
            icon_img = ImageTk.PhotoImage(Image.open(ico))
            root._app_icon = icon_img
            root.iconphoto(True, icon_img)
    except Exception:
        pass
    app = App(root, initial_file=initial_file, initial_cfg=initial_cfg,
              initial_y_flip=initial_y_flip, initial_also_yflip=initial_also_yflip,
              initial_lang=initial_lang)
    root.mainloop()
    return 0
