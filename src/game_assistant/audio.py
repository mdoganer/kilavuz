"""Microphone recording, speech-to-text and text-to-speech. All local."""

from __future__ import annotations

import threading

import numpy as np
import sounddevice as sd

SAMPLE_RATE = 16000


def beep(freq: float = 880, ms: int = 90, volume: float = 0.25) -> None:
    t = np.linspace(0, ms / 1000, int(22050 * ms / 1000), endpoint=False)
    tone = (np.sin(2 * np.pi * freq * t) * volume).astype(np.float32)
    fade = min(len(tone) // 4, 200)
    tone[:fade] *= np.linspace(0, 1, fade)
    tone[-fade:] *= np.linspace(1, 0, fade)
    sd.play(tone, 22050)
    sd.wait()


class HighPass:
    """Two-pole high-pass at ~100 Hz. Removes DC offset and rumble, which some laptop
    digital mics have a lot of, and which would otherwise drown out speech detection."""

    def __init__(self, cutoff: float = 100, rate: int = SAMPLE_RATE):
        self.r = float(np.exp(-2 * np.pi * cutoff / rate))
        self.state = [(0.0, 0.0), (0.0, 0.0)]  # (prev x, prev y) per stage

    def __call__(self, x: np.ndarray) -> np.ndarray:
        r = self.r
        for stage in range(2):
            px, py = self.state[stage]
            y = np.empty_like(x)
            for i, v in enumerate(x):
                py = v - px + r * py
                px = v
                y[i] = py
            self.state[stage] = (px, py)
            x = y
        return x


class Recorder:
    """Records until stop() is called, or until the speaker goes quiet."""

    def __init__(self, silence_seconds: float, max_seconds: float):
        self.silence_seconds = silence_seconds
        self.max_seconds = max_seconds
        self._stop = threading.Event()
        self.spoke = False
        self.stats = {"noise": 0.0, "threshold": 0.0, "loudest": 0.0}

    def stop(self) -> None:
        self._stop.set()

    def record(self) -> np.ndarray:
        self._stop.clear()
        audio = self._record()
        if audio.size and not audio.any() and not self._stop.is_set():
            # Exact zeros = a dead audio connection (e.g. the mic was muted when it opened).
            # Reconnect to the sound server and try once more.
            sd._terminate()
            sd._initialize()
            audio = self._record()
        return audio

    def _record(self) -> np.ndarray:
        block = int(SAMPLE_RATE * 0.05)  # 50 ms
        chunks: list[np.ndarray] = []
        noise_levels: list[float] = []
        spoke = False
        loud_blocks = 0
        quiet_blocks = 0
        quiet_needed = int(self.silence_seconds / 0.05)
        max_blocks = int(self.max_seconds / 0.05)
        give_up_blocks = int(6 / 0.05)  # nothing said in 6 s: give up
        self.stats = {"noise": 0.0, "threshold": 0.0, "loudest": 0.0}
        hp = HighPass()

        with sd.InputStream(samplerate=SAMPLE_RATE, channels=1, dtype="float32", blocksize=block) as stream:
            for i in range(max_blocks):
                if self._stop.is_set():
                    break
                data, _ = stream.read(block)
                data = hp(data[:, 0].astype(np.float32))
                chunks.append(data)
                level = float(np.sqrt(np.mean(data**2)))
                if i < 2:  # filter settling time
                    continue
                if i < 8:  # next 300 ms: learn the background noise
                    noise_levels.append(level)
                    continue
                threshold = max(np.median(noise_levels) * 3, 0.01)
                self.stats = {"noise": float(np.median(noise_levels)), "threshold": threshold,
                              "loudest": max(self.stats["loudest"], level)}
                if level > threshold:
                    loud_blocks += 1
                    spoke = spoke or loud_blocks >= 4  # 200 ms of sound, not a click or bump
                    quiet_blocks = 0
                elif spoke:
                    quiet_blocks += 1
                    if quiet_blocks >= quiet_needed:
                        break
                elif i >= give_up_blocks:
                    break
        self.spoke = spoke
        return np.concatenate(chunks) if chunks else np.zeros(0, dtype=np.float32)


# Phrases Whisper tends to invent on silence or noise.
HALLUCINATIONS = ("thank you", "thanks for watching", "please leave a comment", "subscribe",
                  "if you have any other questions", "see you next time", "bye")


class Transcriber:
    def __init__(self, model: str, language: str):
        from faster_whisper import WhisperModel

        self.model = WhisperModel(model, device="cpu", compute_type="int8")
        self.language = language or None

    def __call__(self, audio: np.ndarray) -> str:
        if audio.size < SAMPLE_RATE * 0.3:
            return ""
        segments, _ = self.model.transcribe(audio, language=self.language, beam_size=1, vad_filter=True,
                                            condition_on_previous_text=False)
        kept = [s.text.strip() for s in segments if not (s.no_speech_prob > 0.6 and s.avg_logprob < -0.8)]
        text = " ".join(kept).strip()
        low = text.lower().strip(" .!?")
        if any(low.startswith(h) for h in HALLUCINATIONS) and len(low.split()) <= 10:
            return ""
        return text


class Speaker:
    def __init__(self, voice_path):
        from piper import PiperVoice

        self.voice = PiperVoice.load(str(voice_path))
        self._stop = threading.Event()

    def stop(self) -> None:
        self._stop.set()
        sd.stop()

    def say(self, text: str) -> None:
        self._stop.clear()
        for chunk in self.voice.synthesize(text):  # one chunk per sentence
            if self._stop.is_set():
                return
            sd.play(chunk.audio_int16_array, chunk.sample_rate)
            sd.wait()
