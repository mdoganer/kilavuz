# Spike results (2026-12-03, CachyOS, KDE Plasma Wayland, Ryzen laptop, 16 threads)

## sherpa-onnx
- **Use `sherpa-onnx = "=1.13.8"`** (static, default features). 2.x (2.0.3) removed the built-in
  espeak-ng phonemizer: Piper/VITS voices fail with "phoneme_codepoints is empty, no lexicon,
  and no frontend available". 1.13.8 has the same Rust API for everything we use and still bundles it.
- Build: ~35 s first time, prebuilt static libs, no system deps beyond a C toolchain.
- Whisper small int8 (multilingual), 4 threads: load 0.7 s; "Kalan canım ne kadar?" →
  "kalan canım ne kadar." in 0.48 s; "How much health do I have left?" → exact in 0.54 s.
  Config: whisper.encoder/decoder = int8 onnx, task "transcribe", tail_paddings -1, tokens file,
  language None (auto) worked for both.
- Piper via `OfflineTtsConfig.model.vits{model, tokens, data_dir=espeak-ng-data,
  noise_scale 0.667, noise_scale_w 0.8, length_scale 1.0}`, `generate_with_config(text,
  GenerationConfig{speed 1.0, sid 0}, None)`: 22050 Hz output, ~0.4–0.6 s per sentence (incl. load).
- Silero VAD (`VadModelConfig.silero_vad{threshold .5, min_silence .25, min_speech .25,
  window_size 512, max_speech 20}`, sample_rate 16000): exactly one segment per clip, starting
  right after 3 s of zeros. `vad.detected()` per 512-sample window works for live endpointing.
- `LinearResampler::create(from, to).resample(x, flush)` is available; we still use our own
  `downmix_and_resample` (pure, testable).

## Model files (manifest sources)
| id | url | bytes |
|---|---|---|
| whisper-small encoder | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-encoder.int8.onnx | 112442483 |
| whisper-small decoder | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-decoder.int8.onnx | 262226114 |
| whisper-small tokens | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main/small-tokens.txt | 816730 |
| whisper-base encoder | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-encoder.int8.onnx | 29120534 |
| whisper-base decoder | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-decoder.int8.onnx | 130672026 |
| whisper-base tokens | https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main/base-tokens.txt | 816730 |
| silero vad | https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/silero_vad.onnx | 643854 |
| voice tr | https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-tr_TR-dfki-medium.tar.bz2 | 67201221 |
| voice en | https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models/vits-piper-en_US-lessac-medium.tar.bz2 | 67230653 |
Voice archives extract to `vits-piper-<voice>/{<voice>.onnx, tokens.txt, espeak-ng-data/}`.
Individual HF files instead of the 640 MB whisper-small tarball (which also carries fp32 copies).

## xcap 0.9.11 on KDE Wayland
- Works. First capture ever: 13.9 s (KDE one-time screen-capture permission); every later run,
  including new processes: ~0.2 s for 1920x1200. No portal fallback needed on KDE.
- `Monitor::from_point` works, but Wayland does not expose the cursor position to apps, so
  CursorMonitor falls back to the primary monitor there.
- GNOME Wayland and Windows untested here (CI builds Windows; manual check in Plan 5).
