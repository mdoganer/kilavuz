"""Background service: waits on a Unix socket for commands from the hotkey / CLI."""

from __future__ import annotations

import os
import socket
import subprocess
import threading
import time
from concurrent.futures import ThreadPoolExecutor

from . import audio
from .brain import make_brain
from .capture import take_screenshot
from .config import CACHE_DIR, SOCKET_PATH, Config, load_config

GAME_FILE = CACHE_DIR / "game.txt"


def log(msg: str) -> None:
    print(time.strftime("%H:%M:%S"), msg, flush=True)


def mic_muted() -> bool:
    try:
        out = subprocess.run(["pactl", "get-source-mute", "@DEFAULT_SOURCE@"],
                             capture_output=True, text=True, timeout=2).stdout
        return "yes" in out
    except (OSError, subprocess.TimeoutExpired):
        return False


class Assistant:
    def __init__(self, cfg: Config):
        self.cfg = cfg
        self.game = GAME_FILE.read_text().strip() if GAME_FILE.exists() else cfg.game
        log("loading speech models…")
        self.stt = audio.Transcriber(cfg.whisper_model, cfg.language)
        self.tts = audio.Speaker(cfg.voice_path)
        self.recorder = audio.Recorder(cfg.silence_seconds, cfg.max_record_seconds)
        self.brain = make_brain(cfg, self.game)
        threading.Thread(target=self.brain.warm_up, daemon=True).start()
        self.state = "idle"  # idle | listening | thinking | speaking
        self.lock = threading.Lock()
        self.pool = ThreadPoolExecutor(max_workers=2)
        log(f"ready (backend={cfg.backend}, game={self.game or 'not set'})")

    # ---- commands -------------------------------------------------------
    def toggle(self) -> str:
        with self.lock:
            state = self.state
            if state == "idle":
                self.state = "listening"
                threading.Thread(target=self._voice_turn, daemon=True).start()
                return "listening"
        if state == "listening":
            self.recorder.stop()
            return "sending"
        if state == "speaking":
            self.tts.stop()
            return "stopped"
        return "busy"

    def ask_text(self, question: str) -> str:
        with self.lock:
            if self.state != "idle":
                return "busy"
            self.state = "thinking"
        threading.Thread(target=self._text_turn, args=(question,), daemon=True).start()
        return "asking"

    def stop(self) -> str:
        self.recorder.stop()
        self.tts.stop()
        return "stopped"

    def set_game(self, game: str) -> str:
        self.game = game
        CACHE_DIR.mkdir(parents=True, exist_ok=True)
        GAME_FILE.write_text(game)
        self.brain.set_game(game)
        return f"game set to {game or 'none'}"

    def reset(self) -> str:
        self.brain.reset()
        return "conversation reset"

    def status(self) -> str:
        return f"{self.state}; backend={self.cfg.backend}; game={self.game or 'not set'}"

    # ---- pipeline -------------------------------------------------------
    def _voice_turn(self) -> None:
        try:
            if mic_muted():
                self._notify("Your microphone is muted. Unmute it (mic key or sound settings) and try again.")
                audio.beep(330, 250)
                return
            shot =self.pool.submit(take_screenshot, self.cfg.capture, self.cfg.max_image_side)
            audio.beep(880)
            t0 = time.time()
            recording = self.recorder.record()
            audio.beep(660)
            self.state = "thinking"
            # Only transcribe if the recorder actually heard someone speak
            # (stops Whisper inventing a question out of silence).
            question = self.stt(recording) if self.recorder.spoke else ""
            log(f"heard ({time.time() - t0:.1f}s): {question!r}")
            if not question:
                peak = float(abs(recording).max()) if recording.size else 0.0
                st = self.recorder.stats
                log(f"no speech; peak {peak:.4f}, noise {st['noise']:.4f}, "
                    f"threshold {st['threshold']:.4f}, loudest {st['loudest']:.4f}")
                if peak < 0.002:
                    self._notify("The microphone is silent. Check which mic is the default input in sound settings.")
                else:
                    self._notify("Didn't catch that.")
                return
            self._answer(shot.result(), question)
        except Exception as e:  # keep the service alive whatever happens
            log(f"error: {e!r}")
            self._notify(f"Error: {e}")
        finally:
            self.state = "idle"

    def _text_turn(self, question: str) -> None:
        try:
            self._answer(take_screenshot(self.cfg.capture, self.cfg.max_image_side), question)
        except Exception as e:
            log(f"error: {e!r}")
            self._notify(f"Error: {e}")
        finally:
            self.state = "idle"

    def _answer(self, image, question: str) -> None:
        t0 = time.time()
        answer = self.brain.ask(image, question)
        log(f"answer ({time.time() - t0:.1f}s): {answer}")
        self._notify(answer, title=question)
        self.state = "speaking"
        self.tts.say(answer)

    def _notify(self, text: str, title: str = "Game Assistant") -> None:
        if self.cfg.notify:
            subprocess.Popen(["notify-send", "-a", "Game Assistant", "-t", "10000", title[:80], text],
                             stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def serve() -> None:
    assistant = Assistant(load_config())
    if SOCKET_PATH.exists():
        SOCKET_PATH.unlink()
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(str(SOCKET_PATH))
    os.chmod(SOCKET_PATH, 0o600)
    server.listen(4)
    handlers = {
        "toggle": lambda arg: assistant.toggle(),
        "ask": assistant.ask_text,
        "stop": lambda arg: assistant.stop(),
        "game": assistant.set_game,
        "reset": lambda arg: assistant.reset(),
        "status": lambda arg: assistant.status(),
    }
    try:
        while True:
            conn, _ = server.accept()
            with conn:
                line = conn.makefile().readline().strip()
                cmd, _, arg = line.partition(" ")
                handler = handlers.get(cmd)
                try:
                    reply = handler(arg) if handler else f"unknown command: {cmd}"
                except Exception as e:
                    reply = f"error: {e}"
                conn.sendall((reply + "\n").encode())
    finally:
        assistant.brain.close()
        SOCKET_PATH.unlink(missing_ok=True)


def send(command: str) -> str:
    client = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        client.connect(str(SOCKET_PATH))
    except (FileNotFoundError, ConnectionRefusedError):
        return "Game Assistant is not running (start it: systemctl --user start game-assistant)"
    with client:
        client.sendall((command + "\n").encode())
        return client.makefile().readline().strip()
