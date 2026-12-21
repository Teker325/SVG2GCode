"""Настройка DPI-осознанности Windows до создания окна Tk.

Без этого Windows при масштабе 125/150% растягивает готовую картинку окна
как битмап — интерфейс становится «мыльным». Включаем per-monitor v2
(с откатами на shcore и SetProcessDPIAware) до первого tk.Tk().
"""

from __future__ import annotations

import sys

_enabled = False


def enable_dpi_awareness() -> bool:
    """Включить DPI-осознанность процесса. Идемпотентно, безопасно вызывать в CLI."""
    global _enabled
    if _enabled:
        return True
    _enabled = True
    if sys.platform != "win32":
        return False
    try:
        import ctypes
    except Exception:
        return False

    # Windows 10 1703+: PROCESS_PER_MONITOR_DPI_AWARE_V2
    try:
        user32 = ctypes.windll.user32
        fn = user32.SetProcessDpiAwarenessContext
        fn.argtypes = [ctypes.c_void_p]
        fn.restype = ctypes.c_int
        if fn(ctypes.c_void_p(-4)):
            return True
    except Exception:
        pass

    # Windows 8.1+: PROCESS_PER_MONITOR_DPI_AWARE = 2
    try:
        if ctypes.windll.shcore.SetProcessDpiAwareness(2) == 0:
            return True
    except Exception:
        pass

    # Vista/7: системная DPI-осознанность
    try:
        if ctypes.windll.user32.SetProcessDPIAware():
            return True
    except Exception:
        pass
    return False
