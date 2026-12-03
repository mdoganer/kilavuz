"""Settings, loaded from ~/.config/game-assistant/config.toml over built-in defaults."""

from __future__ import annotations

import os
import tomllib
from dataclasses import dataclass, field, fields
from pathlib import Path

PROJECT_DIR = Path(__file__).resolve().parents[2]
CONFIG_PATH = Path(os.environ.get("XDG_CONFIG_HOME", Path.home() / ".config")) / "game-assistant" / "config.toml"
RUNTIME_DIR = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp"))
SOCKET_PATH = RUNTIME_DIR / "game-assistant.sock"
CACHE_DIR = Path(os.environ.get("XDG_CACHE_HOME", Path.home() / ".cache")) / "game-assistant"

SAMPLE_CONFIG = """\
# Game Assistant settings. Restart the service after editing:
#   systemctl --user restart game-assistant

# Game you are playing; tells the model what it is looking at.
# Change it at runtime with:  game-assistant game "Elden Ring"
game = ""
# Extra context for the model (your build, goals, house rules...).
notes = ""

# Which harness answers the questions.
#   "claude"  - Claude Code (`claude -p`), uses your Claude subscription login.
#   "command" - any other CLI; see command_template below.
backend = "claude"
# Claude Code model alias: "haiku" (fastest), "sonnet", "opus".
claude_model = "haiku"
# Questions kept as follow-up context before the session is reset.
# Each kept turn re-sends its screenshot, so keep this small.
history_turns = 4

# For backend = "command". {image} is the screenshot path, {prompt} the full prompt.
# Example for Gemini CLI:  ["gemini", "-p", "@{image} {prompt}"]
command_template = []

# Screenshot: "monitor" = screen under the mouse, "fullscreen" = all screens.
capture = "monitor"
# Longest side of the image sent to the model, in pixels.
max_image_side = 1280

# Speech recognition (faster-whisper): tiny.en, base.en, small.en, small (multilingual)...
whisper_model = "base.en"
# Language code, or "" to auto-detect.
language = "en"

# Piper voice file (.onnx). Relative paths are relative to the project folder.
voice = "models/en_US-lessac-medium.onnx"
# Show the answer as a desktop notification too.
notify = true

# Recording: stop after this much silence once you have spoken (seconds).
silence_seconds = 1.2
max_record_seconds = 15
"""


@dataclass
class Config:
    game: str = ""
    notes: str = ""
    backend: str = "claude"
    claude_model: str = "haiku"
    history_turns: int = 4
    command_template: list[str] = field(default_factory=list)
    capture: str = "monitor"
    max_image_side: int = 1280
    whisper_model: str = "base.en"
    language: str = "en"
    voice: str = "models/en_US-lessac-medium.onnx"
    notify: bool = True
    silence_seconds: float = 1.2
    max_record_seconds: float = 15

    @property
    def voice_path(self) -> Path:
        p = Path(self.voice).expanduser()
        return p if p.is_absolute() else PROJECT_DIR / p


def load_config() -> Config:
    cfg = Config()
    if CONFIG_PATH.exists():
        data = tomllib.loads(CONFIG_PATH.read_text())
        known = {f.name for f in fields(Config)}
        for key, value in data.items():
            if key in known:
                setattr(cfg, key, value)
            else:
                print(f"[config] unknown setting ignored: {key}")
    return cfg


def write_sample_config() -> Path:
    CONFIG_PATH.parent.mkdir(parents=True, exist_ok=True)
    if not CONFIG_PATH.exists():
        CONFIG_PATH.write_text(SAMPLE_CONFIG)
    return CONFIG_PATH
