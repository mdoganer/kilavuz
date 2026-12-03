# Test fixtures (16 kHz mono 16-bit WAV)
- `tr_kalan_can.wav`: "Kalan canım ne kadar?" synthesized with Piper `tr_TR-dfki-medium` (sherpa-onnx 1.13.8), resampled with ffmpeg.
- `en_health.wav`: "How much health do I have left?" with Piper `en_US-lessac-medium`, same pipeline.
- `silence_dc_offset.wav`: 3 s of -0.25 DC plus faint noise, like the author's AMD laptop digital mic (ffmpeg `aevalsrc`).
- `test_screen.jpg` (Task 6): synthetic game HUD "HP 37/120  GOLD 452" (ffmpeg drawtext).
