"""Фоновая проверка новых версий SVG2GCode на GitHub Releases."""

from __future__ import annotations

import json
import os
import re
import urllib.request

from . import __version__

GITHUB_REPO = "Teker325/SVG2GCode"
GITHUB_RELEASE_API = f"https://api.github.com/repos/{GITHUB_REPO}/releases/latest"
GITHUB_RELEASES_URL = f"https://github.com/{GITHUB_REPO}/releases/latest"


def parse_version(text: str) -> tuple[int, ...]:
    """Извлечь числовые компоненты версии ('v1.0.3' -> (1, 0, 3))."""
    if not text:
        return (0,)
    cleaned = str(text).strip().lstrip("vV")
    nums = [int(m) for m in re.findall(r"\d+", cleaned.split("-", 1)[0])]
    return tuple(nums) if nums else (0,)


def is_newer_version(latest: str, current: str) -> bool:
    """Вернуть True, если latest строго новее current."""
    a = parse_version(latest)
    b = parse_version(current)
    n = max(len(a), len(b))
    a = a + (0,) * (n - len(a))
    b = b + (0,) * (n - len(b))
    return a > b


def check_for_update(current_version: str = __version__, timeout: float = 4.0) -> dict:
    """Проверить последний релиз на GitHub. Никогда не бросает исключений."""
    result = {
        "current": current_version,
        "latest": current_version,
        "update_available": False,
        "url": GITHUB_RELEASES_URL,
    }
    if os.environ.get("SVG2GCODE_NO_UPDATE_CHECK", "").strip().lower() in ("1", "true", "yes"):
        return result
    try:
        req = urllib.request.Request(
            GITHUB_RELEASE_API,
            headers={
                "Accept": "application/vnd.github+json",
                "User-Agent": f"SVG2GCode/{current_version}",
            },
        )
        with urllib.request.urlopen(req, timeout=timeout) as resp:
            payload = json.loads(resp.read().decode("utf-8", errors="replace"))
        tag = str(payload.get("tag_name") or "").strip()
        if not tag:
            return result
        latest = tag.lstrip("vV")
        url = str(payload.get("html_url") or GITHUB_RELEASES_URL).strip()
        if not url.startswith("https://github.com/"):
            url = GITHUB_RELEASES_URL
        result.update({
            "latest": latest,
            "update_available": is_newer_version(latest, current_version),
            "url": url,
        })
    except Exception:
        pass
    return result
