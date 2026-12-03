"""The model side: a coding-agent harness CLI, driven headlessly. No API key needed."""

from __future__ import annotations

import base64
import json
import queue
import shutil
import subprocess
import threading
from pathlib import Path

from .config import CACHE_DIR, Config

BASE_PROMPT = (
    "You are a voice assistant for a video game player. Each message has a screenshot of "
    "their screen taken at the moment they asked, plus their spoken question (transcribed, "
    "so it may contain small errors). Answer in one to three short sentences that sound "
    "natural when read aloud: no markdown, no lists, no emoji. Say what you can actually see "
    "on screen; if the screenshot does not show what is needed, say so briefly and answer from "
    "general game knowledge."
)


def system_prompt(cfg: Config, game: str) -> str:
    parts = [BASE_PROMPT]
    if game:
        parts.append(f"The game is {game}.")
    if cfg.notes:
        parts.append(f"Player notes: {cfg.notes}")
    return " ".join(parts)


class ClaudeCodeBrain:
    """Keeps one `claude -p` process open in stream-json mode, so there is no startup
    delay per question and follow-up questions keep their context."""

    def __init__(self, cfg: Config, game: str):
        if not shutil.which("claude"):
            raise RuntimeError("Claude Code (`claude`) is not on PATH")
        self.cfg = cfg
        self.game = game
        self.proc: subprocess.Popen | None = None
        self.lines: queue.Queue[str | None] = queue.Queue()
        self.turns = 0
        self.lock = threading.Lock()

    def _start(self) -> None:
        self.close()
        workdir = CACHE_DIR / "session"  # empty folder: no CLAUDE.md or project files get loaded
        workdir.mkdir(parents=True, exist_ok=True)
        cmd = [
            "claude", "-p",
            "--input-format", "stream-json",
            "--output-format", "stream-json",
            "--verbose",
            "--model", self.cfg.claude_model,
            "--tools", "",                # no file, shell or web access: it only looks and talks
            "--strict-mcp-config",        # no MCP servers
            "--setting-sources", "",      # ignore user/project settings and hooks
            "--no-session-persistence",   # do not save game chats to session history
            "--system-prompt", system_prompt(self.cfg, self.game),
        ]
        self.proc = subprocess.Popen(cmd, cwd=workdir, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                     stderr=subprocess.DEVNULL, text=True, bufsize=1)
        self.lines = queue.Queue()
        proc, lines = self.proc, self.lines

        def pump() -> None:
            for line in proc.stdout:
                lines.put(line)
            lines.put(None)

        threading.Thread(target=pump, daemon=True).start()
        self.turns = 0

    def warm_up(self) -> None:
        with self.lock:
            if self.proc is None or self.proc.poll() is not None:
                self._start()

    def set_game(self, game: str) -> None:
        with self.lock:
            self.game = game
            self._start()

    def reset(self) -> None:
        with self.lock:
            self._start()

    def ask(self, image: Path, question: str, timeout: float = 90) -> str:
        with self.lock:
            if self.proc is None or self.proc.poll() is not None or self.turns >= self.cfg.history_turns:
                self._start()
            try:
                return self._ask(image, question, timeout)
            except (BrokenPipeError, RuntimeError):
                self._start()  # the process died: one retry in a fresh session
                return self._ask(image, question, timeout)

    def _ask(self, image: Path, question: str, timeout: float) -> str:
        data = base64.b64encode(image.read_bytes()).decode()
        msg = {"type": "user", "message": {"role": "user", "content": [
            {"type": "image", "source": {"type": "base64", "media_type": "image/jpeg", "data": data}},
            {"type": "text", "text": question},
        ]}}
        self.proc.stdin.write(json.dumps(msg) + "\n")
        self.proc.stdin.flush()
        while True:
            try:
                line = self.lines.get(timeout=timeout)
            except queue.Empty:
                self.close()
                raise TimeoutError("Claude Code did not answer in time")
            if line is None:
                raise RuntimeError("Claude Code exited")
            try:
                event = json.loads(line)
            except json.JSONDecodeError:
                continue
            if event.get("type") == "result":
                self.turns += 1
                if event.get("is_error"):
                    raise RuntimeError(event.get("result") or "Claude Code returned an error")
                return (event.get("result") or "").strip()

    def close(self) -> None:
        if self.proc and self.proc.poll() is None:
            self.proc.stdin.close()
            try:
                self.proc.wait(timeout=3)
            except subprocess.TimeoutExpired:
                self.proc.kill()
        self.proc = None


class CommandBrain:
    """Runs any harness CLI once per question, e.g. ["gemini", "-p", "@{image} {prompt}"].
    No follow-up context between questions."""

    def __init__(self, cfg: Config, game: str):
        if not cfg.command_template:
            raise RuntimeError("backend = 'command' needs command_template in the config")
        self.cfg = cfg
        self.game = game

    def warm_up(self) -> None:
        pass

    def set_game(self, game: str) -> None:
        self.game = game

    def reset(self) -> None:
        pass

    def ask(self, image: Path, question: str, timeout: float = 90) -> str:
        prompt = f"{system_prompt(self.cfg, self.game)}\n\nQuestion: {question}"
        cmd = [part.replace("{image}", str(image)).replace("{prompt}", prompt) for part in self.cfg.command_template]
        out = subprocess.run(cmd, capture_output=True, text=True, timeout=timeout, cwd=image.parent)
        if out.returncode != 0:
            raise RuntimeError(out.stderr.strip()[-300:] or f"{cmd[0]} failed")
        return out.stdout.strip()

    def close(self) -> None:
        pass


def make_brain(cfg: Config, game: str):
    if cfg.backend == "claude":
        return ClaudeCodeBrain(cfg, game)
    if cfg.backend == "command":
        return CommandBrain(cfg, game)
    raise RuntimeError(f"unknown backend: {cfg.backend}")
