"""Screenshots through the KDE compositor (Spectacle). Never touches the game process."""

from __future__ import annotations

import subprocess
import time
from pathlib import Path

from PIL import Image

from .config import CACHE_DIR


def take_screenshot(mode: str = "monitor", max_side: int = 1280) -> Path:
    """Capture the screen, shrink it, and save it as a JPEG. Returns the JPEG path."""
    CACHE_DIR.mkdir(parents=True, exist_ok=True)
    raw = CACHE_DIR / "shot.png"
    out = CACHE_DIR / f"shot-{int(time.time() * 1000)}.jpg"
    flag = "-f" if mode == "fullscreen" else "-m"
    raw.unlink(missing_ok=True)
    subprocess.run(["spectacle", "-b", "-n", flag, "-o", str(raw)], check=True, timeout=10,
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    img = Image.open(raw)
    img.thumbnail((max_side, max_side))
    img.convert("RGB").save(out, "JPEG", quality=80)
    raw.unlink(missing_ok=True)
    # Keep only the latest few screenshots on disk.
    for old in sorted(CACHE_DIR.glob("shot-*.jpg"))[:-8]:
        old.unlink(missing_ok=True)
    return out
