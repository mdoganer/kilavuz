"""Game Assistant: ask spoken questions about what is on screen."""

from __future__ import annotations

import argparse
import subprocess
import sys
from pathlib import Path

from .config import CONFIG_PATH, write_sample_config

UNIT = """\
[Unit]
Description=Game Assistant (voice questions about the screen)
After=graphical-session.target
PartOf=graphical-session.target

[Service]
ExecStart={exe} run
Restart=on-failure
RestartSec=3
Environment=PATH={path}

[Install]
WantedBy=graphical-session.target
"""

DESKTOP = """\
[Desktop Entry]
Type=Application
Name=Game Assistant: Talk
Comment=Ask the game assistant a question (press again to send / stop speaking)
Exec={exe} toggle
Icon=audio-input-microphone
NoDisplay=false
Categories=Utility;
X-KDE-Shortcuts=Meta+G
"""

UNIT_PATH = Path.home() / ".config/systemd/user/game-assistant.service"
DESKTOP_PATH = Path.home() / ".local/share/applications/game-assistant-toggle.desktop"


def install() -> None:
    exe = Path(sys.argv[0]).resolve()
    path = f"{Path.home()}/.local/bin:/usr/local/bin:/usr/bin:/bin"
    UNIT_PATH.parent.mkdir(parents=True, exist_ok=True)
    UNIT_PATH.write_text(UNIT.format(exe=exe, path=path))
    DESKTOP_PATH.parent.mkdir(parents=True, exist_ok=True)
    DESKTOP_PATH.write_text(DESKTOP.format(exe=exe))
    cfg = write_sample_config()
    subprocess.run(["systemctl", "--user", "daemon-reload"], check=True)
    subprocess.run(["systemctl", "--user", "enable", "--now", "game-assistant.service"], check=True)
    print(f"Installed and started.\n  service: {UNIT_PATH}\n  config:  {cfg}\n  hotkey:  {DESKTOP_PATH}")
    print("Bind the hotkey: System Settings → Keyboard → Shortcuts → Add New → Application →"
          " 'Game Assistant: Talk', then pick a key (e.g. Meta+G).")


def uninstall() -> None:
    subprocess.run(["systemctl", "--user", "disable", "--now", "game-assistant.service"])
    UNIT_PATH.unlink(missing_ok=True)
    DESKTOP_PATH.unlink(missing_ok=True)
    subprocess.run(["systemctl", "--user", "daemon-reload"])
    print(f"Removed the service and hotkey entry. Your config is kept at {CONFIG_PATH}")


def main() -> None:
    p = argparse.ArgumentParser(prog="game-assistant", description="Voice assistant for what is on your screen.")
    sub = p.add_subparsers(dest="cmd", required=True)
    sub.add_parser("run", help="run the background service in the foreground")
    sub.add_parser("toggle", help="start listening / send question / stop speaking (bind to a hotkey)")
    a = sub.add_parser("ask", help="ask a typed question about the current screen")
    a.add_argument("question", nargs="+")
    sub.add_parser("stop", help="stop listening or speaking")
    g = sub.add_parser("game", help="set the game being played (empty to clear)")
    g.add_argument("name", nargs="*")
    sub.add_parser("reset", help="forget follow-up context")
    sub.add_parser("status", help="show service state")
    sub.add_parser("config", help="create the config file if missing and print its path")
    sub.add_parser("install", help="install and start the background service")
    sub.add_parser("uninstall", help="stop and remove the background service")
    args = p.parse_args()

    if args.cmd == "run":
        from .daemon import serve
        serve()
    elif args.cmd == "install":
        install()
    elif args.cmd == "uninstall":
        uninstall()
    elif args.cmd == "config":
        print(write_sample_config())
    else:
        from .daemon import send
        extra = {"ask": lambda: " ".join(args.question), "game": lambda: " ".join(args.name)}
        arg = extra.get(args.cmd, lambda: "")()
        print(send(f"{args.cmd} {arg}".strip()))
