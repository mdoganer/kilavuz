# Kılavuz Plan 1: Rust core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Port the Python prototype to a cross-platform Rust library, `kilavuz-core`, with a headless CLI that does the whole loop on Linux and Windows: screenshot → record → transcribe → Claude Code → speak.

**Architecture:** A Cargo workspace with one library crate. Each concern (audio, stt, tts, capture, harness, orchestrator, settings, models) is a module behind a small trait, so the orchestrator is tested with fakes and the Tauri app (Plan 2) only wires it to a hotkey and UI. Pure logic (filters, endpointing, protocol parsing, text cleanup) is separated from I/O and unit-tested; I/O is covered by a fake Claude binary and manual smoke steps.

**Tech Stack:** Rust stable (edition 2021), `sherpa-onnx` 2.x (Whisper STT, Piper/VITS TTS, Silero VAD), `cpal` (audio I/O), `xcap` (screenshots), `image` (JPEG), `serde`/`serde_json`, `base64`, `directories`, `ureq` + `sha2` (model download), `thiserror`, `anyhow` (CLI only), `which`, `clap` (CLI).

**Spec:** `docs/superpowers/specs/2026-12-03-desktop-app-design.md`

**Not in this plan:** the Tauri shell, tray, hotkeys, Wayland GlobalShortcuts portal spike (Plan 2); the wizard, harness install and sign-in (Plan 3); Developer-mode UI (Plan 4); installers and release CI (Plan 5). The Python prototype in `src/` stays untouched as the behavioural reference.

## Global Constraints

- Names: display `Kılavuz`; crate, binary and folder names `kilavuz`; app identifier `app.kilavuz.desktop` → `directories::ProjectDirs::from("app", "kilavuz", "kilavuz")`.
- Platforms: Windows 10/11, Linux X11, Linux Wayland. No platform-specific code outside `#[cfg]` blocks in `capture.rs`, `harness/process.rs` and `paths.rs`.
- Claude Code is driven exactly as `claude -p --input-format stream-json --output-format stream-json --verbose --model <alias> --tools "" --strict-mcp-config --setting-sources "" --no-session-persistence --system-prompt <text>`, run in an empty app-owned working directory.
- Model aliases offered: `haiku` (default), `sonnet`, `opus`.
- Defaults: history_turns 4; harness timeout 90 s; max_image_side 1280; JPEG quality 80; audio block 50 ms at 16 kHz mono; high-pass 100 Hz, 2 poles; silence 1.2 s; max record 15 s; give up after 6 s with no speech; speech needs 4 loud blocks in total (200 ms, not necessarily consecutive) before it counts.
- Whisper: multilingual `small` int8 by default, `base` as the light option. Language setting: Auto / Türkçe / English.
- Voices: one Turkish (`tr_TR-dfki-medium`) and one English (`en_US-lessac-medium`) Piper voice. The answer's language picks the voice.
- Screenshots live only in memory; never written to disk or logged.
- No question is sent unless the recorder detected speech **and** the transcript is non-empty after the hallucination filter.
- Every user-facing message in the core exists in Turkish and English.
- On Windows, every child process is spawned with `CREATE_NO_WINDOW` (`0x08000000`).

## Review Focus

1. **Mic formats differ per machine** (48 kHz stereo i16 on one, 44.1 kHz f32 mono on another). Expect: always 16 kHz mono f32 into VAD/STT. Test → Task 3 `downmix_and_resample_*`.
2. **GUI apps don't see the shell PATH:** `claude` lives in `~/.local/bin` (Linux) or `%USERPROFILE%\.local\bin\claude.exe` / npm's `claude.cmd` (Windows). Expect: found anyway. Test → Task 6 `resolve_program_*`.
3. **Hotkey mashed while thinking**, or a double press. Expect: one request only, the rest answered with a "busy" cue. Test → Task 9 `press_while_thinking_is_busy`.
4. **The model answers with markdown or a long reply.** Expect: symbols are not read aloud; speech is capped at a sane length. Test → Task 5 `clean_for_speech_*`.
5. **Turkish text end to end:** `İ`/`ı` case folding in the hallucination filter, and UTF-8 in the JSON protocol. Expect: "ALTYAZI M.K." is filtered; "Işık nerede?" round-trips. Tests → Task 4 `hallucination_turkish_case`, Task 6 `user_message_roundtrips_turkish`.

---

## File Structure

```
Cargo.toml                         workspace (members: crates/*)
rust-toolchain.toml                channel = "stable"
.github/workflows/core-ci.yml      cargo test on ubuntu-22.04 + windows-latest
crates/kilavuz-core/
  Cargo.toml
  src/lib.rs                       module declarations, re-exports
  src/error.rs                     CoreError, UserError + tr/en messages
  src/paths.rs                     config/data/cache dirs
  src/settings.rs                  Settings (serde, versioned), load/save/migrate
  src/lang.rs                      Lang, detect()
  src/audio/mod.rs                 StopFlag, Recording, LevelStats, re-exports
  src/audio/filter.rs              HighPass, downmix_and_resample
  src/audio/endpoint.rs            EndpointConfig, Endpointer (pure)
  src/audio/vad.rs                 SpeechDetector trait, EnergyDetector, SileroDetector
  src/audio/recorder.rs            CpalRecorder (cpal → filter → VAD → Endpointer)
  src/audio/player.rs              play(), beep()
  src/stt.rs                       Transcriber, is_hallucination()
  src/tts.rs                       Speaker, split_sentences(), clean_for_speech()
  src/capture.rs                   screenshot(), encode_jpeg()
  src/prompt.rs                    PromptContext, system_prompt()
  src/harness/mod.rs               Harness trait, HarnessStatus, ModelChoice
  src/harness/protocol.rs          user_message(), parse_line(), Event
  src/harness/process.rs           resolve_program(), spawn helpers (CREATE_NO_WINDOW)
  src/harness/claude.rs            ClaudeCode (persistent stream-json session)
  src/harness/command.rs           CommandHarness, expand()
  src/models.rs                    ModelFile manifest, ensure()
  src/orchestrator.rs              State, Input, Event, Parts, Orchestrator
  src/bin/kilavuz-cli.rs           headless CLI (doctor, say, listen, ask, run)
  src/bin/fake-claude.rs           stream-json test double
  tests/claude_harness.rs          integration tests against fake-claude
  tests/fixtures/                  wav fixtures (Task 3)
spikes/                            throwaway spike code (Task 1), deleted in Task 10
```

---

### Task 1: Toolchain, workspace, and the two spikes

Proves the two risky dependencies before anything is built on them. Spike code is throwaway.

**Files:**
- Create: `Cargo.toml`, `rust-toolchain.toml`, `crates/kilavuz-core/Cargo.toml`, `crates/kilavuz-core/src/lib.rs`, `spikes/sherpa/` (bin crate), `spikes/capture/` (bin crate), `spikes/RESULTS.md`
- Modify: `.gitignore` (add `target/`)

**Interfaces:**
- Produces: a building workspace; `spikes/RESULTS.md` recording, for each spike, works / doesn't, plus the exact crate versions and any build flags needed (e.g. sherpa-onnx static vs shared libs). Later tasks use those versions.

- [ ] **Step 1: Install Rust and Linux build deps**

Run: `curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y` then `sudo pacman -S --needed base-devel alsa-lib pipewire-alsa webkit2gtk-4.1 libappindicator-gtk3 librsvg` (CachyOS/Arch; webkit and appindicator are for Plan 2, installed once now).
Expected: `cargo --version` prints 1.8x or newer.

- [ ] **Step 2: Workspace skeleton**

Root `Cargo.toml` with `[workspace] members = ["crates/*"]`, `resolver = "2"`; `kilavuz-core` as a lib with an empty `lib.rs`. `spikes/*` are **not** workspace members (own `Cargo.toml` each, `[workspace]` table empty) so they never enter CI.
Run: `cargo build` → succeeds.

- [ ] **Step 3: sherpa-onnx spike** (`spikes/sherpa`)

A binary that: downloads (by hand, documented in RESULTS.md) `sherpa-onnx-whisper-small` int8, `silero_vad.onnx`, `vits-piper-tr_TR-dfki-medium`, `vits-piper-en_US-lessac-medium` from the k2-fsa/sherpa-onnx GitHub releases; synthesizes "Kalan canım ne kadar?" with the Turkish voice and "How much health do I have left?" with the English one; feeds each, resampled to 16 kHz, back into Whisper; prints transcripts and timings; runs Silero VAD over 3 s of zeros plus the synthesized clip and prints the speech segments.
Run: `cargo run --release` in `spikes/sherpa`.
Expected: both transcripts match their sentences (minor punctuation aside); VAD reports one segment; Whisper small takes under 2 s per clip on this CPU. Record the versions, model URLs, archive layouts and timings in RESULTS.md.

- [ ] **Step 4: xcap spike** (`spikes/capture`)

A binary that lists monitors, captures the one containing the cursor (fallback: primary), and prints its size and capture time. Run it on KDE Wayland.
Expected: a correctly sized image in under 1 s. If xcap fails or shows a permission prompt every time, also try `ashpd::desktop::screenshot` and record which works; Task 8 implements whichever passed.

- [ ] **Step 5: Commit**

```bash
git add Cargo.toml rust-toolchain.toml crates spikes .gitignore
git commit -m "chore: Rust workspace and sherpa-onnx/xcap spikes"
```

---

### Task 2: Paths, settings, errors, language detection

**Files:**
- Create: `src/paths.rs`, `src/settings.rs`, `src/error.rs`, `src/lang.rs` (all under `crates/kilavuz-core/`)
- Test: inline `#[cfg(test)] mod tests` in each file

**Interfaces:**
- Produces:
  - `paths::{config_dir() -> PathBuf, data_dir() -> PathBuf, cache_dir() -> PathBuf, models_dir(&Settings) -> PathBuf}` (models_dir = `settings.models_dir` or `data_dir()/models`)
  - `settings::Settings` with `pub` fields: `version: u32` (=1), `language: LanguagePref` (`Auto | Tr | En`, default Auto), `ui_language: Option<Lang>`, `game: String`, `notes: String`, `harness: HarnessKind` (`ClaudeCode | Command`), `claude_model: String` ("haiku"), `history_turns: u32` (4), `command_template: Vec<String>`, `capture: CaptureMode` (`CursorMonitor | Primary`), `max_image_side: u32` (1280), `whisper_model: WhisperSize` (`Small | Base`, Small), `voice_tr: String` ("tr_TR-dfki-medium"), `voice_en: String` ("en_US-lessac-medium"), `silence_seconds: f32` (1.2), `max_record_seconds: f32` (15.0), `input_device: Option<String>`, `developer_mode: bool`, `models_dir: Option<PathBuf>`, `prompt_base: Option<String>`, `prompt_per_game: BTreeMap<String, String>`
  - `Settings::load(path: &Path) -> Result<Settings, CoreError>` (missing file → defaults; unknown keys ignored; missing keys → defaults), `Settings::save(&self, path: &Path) -> Result<(), CoreError>` (write to temp + rename)
  - `lang::Lang { Tr, En }`, `lang::detect(text: &str) -> Lang`
  - `error::CoreError` (thiserror: Io, Json, Audio(String), Stt(String), Tts(String), Capture(String), Harness(String), Download(String))
  - `error::UserError { NoSpeech, MicSilent, NotSignedIn, HarnessMissing, Timeout, Busy, Other(String) }` and `UserError::message(&self, lang: Lang) -> String`

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn settings_defaults_when_file_missing() {
    let s = Settings::load(Path::new("/nonexistent/x.json")).unwrap();
    assert_eq!(s.claude_model, "haiku"); assert_eq!(s.history_turns, 4);
    assert_eq!(s.max_image_side, 1280); assert_eq!(s.whisper_model, WhisperSize::Small);
}
#[test] fn settings_roundtrip_and_partial_file() {
    let dir = tempfile::tempdir().unwrap(); let p = dir.path().join("s.json");
    std::fs::write(&p, r#"{"version":1,"game":"Elden Ring","unknown_key":5}"#).unwrap();
    let mut s = Settings::load(&p).unwrap();
    assert_eq!(s.game, "Elden Ring"); assert_eq!(s.history_turns, 4);
    s.claude_model = "sonnet".into(); s.save(&p).unwrap();
    assert_eq!(Settings::load(&p).unwrap().claude_model, "sonnet");
}
#[test] fn detect_turkish_and_english() {
    assert_eq!(detect("Kalan canım ne kadar?"), Lang::Tr);
    assert_eq!(detect("Bu eşyayı nereden bulurum"), Lang::Tr);
    assert_eq!(detect("bu ne"), Lang::Tr);                 // stop words, no special letters
    assert_eq!(detect("How much gold do I have?"), Lang::En);
    assert_eq!(detect(""), Lang::En);
}
#[test] fn user_errors_have_both_languages() {
    for e in [UserError::NoSpeech, UserError::MicSilent, UserError::NotSignedIn,
              UserError::HarnessMissing, UserError::Timeout, UserError::Busy] {
        assert!(!e.message(Lang::Tr).is_empty()); assert!(!e.message(Lang::En).is_empty());
        assert_ne!(e.message(Lang::Tr), e.message(Lang::En));
    }
}
```

- [ ] **Step 2: Run, verify they fail** — `cargo test -p kilavuz-core` → compile errors for the missing items.

- [ ] **Step 3: Implement.** `detect`: Turkish if the text contains any of `çğıöşüÇĞİÖŞÜ`, or ≥1 word from a short stop-word list (`bu, ne, nasıl, nerede, neden, kaç, mı, mi, mu, mü, ve, için, var, yok, şu, hangi`); else English. Messages: copy the meaning of the prototype's notifications ("Didn't catch that.", "The microphone is silent…") into both languages.

- [ ] **Step 4: Run, verify they pass** — `cargo test -p kilavuz-core` → all pass.

- [ ] **Step 5: Commit** — `git commit -m "feat(core): settings, paths, errors, language detection"`

---

### Task 3: Audio pipeline: filter, resampling, endpointing, recorder, player

**Files:**
- Create: `src/audio/{mod,filter,endpoint,vad,recorder,player}.rs`, `tests/fixtures/README.md`
- Test: inline unit tests in `filter.rs`, `endpoint.rs`, `vad.rs`

**Interfaces:**
- Consumes: `Settings` (Task 2).
- Produces:
  - `audio::StopFlag` (`Arc<AtomicBool>` newtype: `new()`, `stop()`, `is_stopped()`, `reset()`)
  - `audio::Recording { samples: Vec<f32> /*16 kHz mono*/, spoke: bool, stats: LevelStats }`, `LevelStats { noise: f32, threshold: f32, loudest: f32, peak_raw: f32 }`
  - `filter::HighPass::new(cutoff_hz: f32, rate: u32) -> HighPass`, `HighPass::process(&mut self, block: &mut [f32])`
  - `filter::downmix_and_resample(interleaved: &[f32], channels: u16, rate: u32) -> Vec<f32>` (to 16 kHz mono, linear interpolation)
  - `endpoint::EndpointConfig { block_ms: u32 /*50*/, silence_s: f32, max_s: f32, give_up_s: f32 /*6*/, min_speech_blocks: u32 /*4*/ }`, `Endpointer::new(cfg) `, `Endpointer::push(&mut self, is_speech: bool) -> Endpoint` where `enum Endpoint { Continue, Done { spoke: bool } }`
  - `vad::SpeechDetector` trait: `fn is_speech(&mut self, block_16k: &[f32]) -> bool`; `EnergyDetector::new()` (prototype logic: skip 2 blocks, learn noise from the next 6, threshold = max(median×3, 0.01)); `SileroDetector::new(model: &Path) -> Result<Self, CoreError>`
  - `recorder::Listener` trait: `fn record(&self, stop: &StopFlag, on_level: &dyn Fn(f32)) -> Result<Recording, CoreError>`; `CpalRecorder::new(device: Option<String>, cfg: EndpointConfig, vad_model: Option<PathBuf>) -> Result<Self, CoreError>`; `pub fn list_input_devices() -> Vec<String>`
  - `player::play(samples: &[f32], rate: u32, stop: &StopFlag) -> Result<(), CoreError>`, `player::beep(kind: Beep)` with `enum Beep { Start, End, Busy, Error }` (880 / 660 / 440 / 330 Hz)

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn highpass_removes_dc_offset() {           // the author's AMD mic: -0.25 DC
    let mut hp = HighPass::new(100.0, 16_000);
    let mut x = vec![-0.25f32; 16_000]; hp.process(&mut x);
    let tail = &x[8_000..]; let mean = tail.iter().sum::<f32>() / tail.len() as f32;
    assert!(mean.abs() < 0.001);
}
#[test] fn highpass_keeps_speech_band() {            // 1 kHz sine keeps >90% amplitude
    let mut hp = HighPass::new(100.0, 16_000);
    let mut x: Vec<f32> = (0..16_000).map(|i| (i as f32 * 2.0 * PI * 1000.0 / 16_000.0).sin()).collect();
    hp.process(&mut x);
    assert!(x[8_000..].iter().cloned().fold(0.0, f32::max) > 0.9);
}
#[test] fn downmix_and_resample_stereo_48k() {
    let input = vec![0.5f32; 48_000 * 2];             // 1 s stereo
    let out = downmix_and_resample(&input, 2, 48_000);
    assert_eq!(out.len(), 16_000); assert!((out[100] - 0.5).abs() < 1e-4);
}
#[test] fn downmix_and_resample_mono_44k1() {
    assert_eq!(downmix_and_resample(&vec![0.0; 44_100], 1, 44_100).len(), 16_000);
}
#[test] fn endpoint_silence_gives_up_after_6s_without_speech() {
    let mut e = Endpointer::new(cfg(1.2, 15.0));
    let n = (0..1000).position(|_| e.push(false) != Endpoint::Continue).unwrap() + 1;
    assert_eq!(n, 120); // 6 s / 50 ms
}
#[test] fn endpoint_short_click_is_not_speech() {    // 3 loud blocks < min 4
    let mut e = Endpointer::new(cfg(1.2, 15.0));
    for _ in 0..3 { e.push(true); }
    let mut r = Endpoint::Continue; while r == Endpoint::Continue { r = e.push(false); }
    assert_eq!(r, Endpoint::Done { spoke: false });
}
#[test] fn endpoint_stops_after_silence_following_speech() {
    let mut e = Endpointer::new(cfg(1.2, 15.0));
    for _ in 0..10 { assert_eq!(e.push(true), Endpoint::Continue); }
    for _ in 0..23 { assert_eq!(e.push(false), Endpoint::Continue); }
    assert_eq!(e.push(false), Endpoint::Done { spoke: true });   // 24 × 50 ms = 1.2 s
}
#[test] fn endpoint_caps_at_max_seconds() {
    let mut e = Endpointer::new(cfg(1.2, 15.0));
    let n = (0..1000).position(|_| e.push(true) != Endpoint::Continue).unwrap() + 1;
    assert_eq!(n, 300);
}
#[test] fn energy_detector_ignores_steady_noise() {
    let mut d = EnergyDetector::new();
    let noise: Vec<f32> = (0..800).map(|i| 0.01 * ((i * 7919 % 100) as f32 / 50.0 - 1.0)).collect();
    let speech: Vec<f32> = noise.iter().enumerate().map(|(i, n)| n + 0.3 * (i as f32 * 0.4).sin()).collect();
    for _ in 0..8 { d.is_speech(&noise); }
    assert!(!d.is_speech(&noise)); assert!(d.is_speech(&speech));
}
```
`cfg(s, m)` is a test helper building `EndpointConfig { block_ms: 50, silence_s: s, max_s: m, give_up_s: 6.0, min_speech_blocks: 4 }`.

- [ ] **Step 2: Run, verify they fail** — `cargo test -p kilavuz-core audio` → compile errors.

- [ ] **Step 3: Implement** filter, endpoint and vad to the signatures above. `HighPass` = two cascaded one-pole DC blockers, `r = exp(-2π·cutoff/rate)`, state kept across blocks (port of `audio.py::HighPass`). `SileroDetector` wraps sherpa-onnx's VAD with a 512-sample window; it buffers partial windows internally.

- [ ] **Step 4: Implement `CpalRecorder`.** Open the named or default input in its native format, convert to f32, `downmix_and_resample`, chunk into 800-sample blocks, high-pass, VAD (Silero if a model path was given, else Energy), feed `Endpointer`, call `on_level(rms)` per block, stop on `Done` or `stop.is_stopped()`. If every raw sample of a finished recording is exactly 0.0, reopen the stream once and record again (prototype's dead-connection retry). Fill `LevelStats`.

- [ ] **Step 5: Implement `player`.** `play` opens the default output via cpal and resamples to its rate; returns early when `stop` is set. `beep` generates a 90 ms sine with 5 ms fades (Error: 250 ms).

- [ ] **Step 6: Run tests** — `cargo test -p kilavuz-core audio` → all pass.

- [ ] **Step 7: Manual check** (temporary `examples/rec.rs`, deleted before commit): record once with the default mic, print `LevelStats`, `spoke`, and duration. Silent room → `spoke=false`, ~6 s; speaking a sentence → `spoke=true`, stops ~1.2 s after you stop.

- [ ] **Step 8: Commit** — `git commit -m "feat(core): audio capture, high-pass filter, endpointing, playback"`

---

### Task 4: Speech-to-text and hallucination filter

**Files:**
- Create: `src/stt.rs`
- Test: inline unit tests; one `#[ignore]` test that needs downloaded models

**Interfaces:**
- Consumes: `LanguagePref`, `WhisperSize` (Task 2); `Recording` (Task 3).
- Produces: `stt::Transcriber::new(model_dir: &Path, language: LanguagePref) -> Result<Transcriber, CoreError>`, `Transcriber::transcribe(&self, samples_16k: &[f32]) -> Result<String, CoreError>` (returns `""` for < 0.3 s of audio or a filtered hallucination), `stt::is_hallucination(text: &str) -> bool`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn hallucination_english() {
    assert!(is_hallucination("Thank you."));
    assert!(is_hallucination("If you have any other questions, please leave a comment."));
    assert!(is_hallucination("Thanks for watching!"));
    assert!(!is_hallucination("Thank you, where is the next boss?"));   // a real question: ends with "?"
    assert!(!is_hallucination("How much gold do I have?"));
}
#[test] fn hallucination_turkish_case() {
    assert!(is_hallucination("Altyazı M.K."));
    assert!(is_hallucination("ALTYAZI M.K."));            // dotted/dotless I folding
    assert!(is_hallucination("İzlediğiniz için teşekkürler."));
    assert!(is_hallucination("izlediğiniz için teşekkürler"));
    assert!(!is_hallucination("Işık nerede?"));
}
#[test] #[ignore] fn transcribes_fixture_turkish() {   // needs models; run with --ignored
    let t = Transcriber::new(&models(), LanguagePref::Auto).unwrap();
    let text = t.transcribe(&load_wav("tests/fixtures/tr_kalan_can.wav")).unwrap();
    assert!(text.to_lowercase().contains("can"));
}
```

- [ ] **Step 2: Run, verify they fail.**

- [ ] **Step 3: Implement.** Case folding: map `İ→i`, `I→ı` before `to_lowercase` for comparison **only when matching Turkish phrases**; compare English phrases with plain lowercase, and match both lists against both foldings. A transcript is a hallucination when its folded, punctuation-stripped text **starts with** a listed phrase, it is ≤ 10 words (prototype rule), **and** it does not end with `?` (so "Teşekkürler, boss nerede?" is kept). Phrase lists: the prototype's English list plus `altyazı m.k.`, `izlediğiniz için teşekkürler`, `abone olmayı unutmayın`, `teşekkürler`. Transcriber: sherpa-onnx offline Whisper with `language` = `""` (Auto) / `"tr"` / `"en"`, task `transcribe`, tail padding as the spike found necessary.

- [ ] **Step 4: Record fixtures.** Save `tests/fixtures/tr_kalan_can.wav` and `en_health.wav` (16 kHz mono, made with the Task 1 spike's TTS) and `silence_dc_offset.wav` (3 s of -0.25 DC + low noise). Document their origin in `tests/fixtures/README.md`.

- [ ] **Step 5: Run** — `cargo test -p kilavuz-core stt` → pass; `cargo test -p kilavuz-core stt -- --ignored` with models present → pass.

- [ ] **Step 6: Commit** — `git commit -m "feat(core): Whisper transcription and hallucination filter"`

---

### Task 5: Text-to-speech

**Files:**
- Create: `src/tts.rs`
- Test: inline unit tests

**Interfaces:**
- Consumes: `Lang`, `detect` (Task 2); `player::play`, `StopFlag` (Task 3).
- Produces: `tts::Speaker::new(voice_tr: &Path, voice_en: &Path) -> Result<Speaker, CoreError>`; `tts::Tts` trait `fn speak(&self, text: &str, stop: &StopFlag) -> Result<(), CoreError>` (picks the voice with `detect(text)`, speaks sentence by sentence, checks `stop` between and during sentences); `tts::split_sentences(text: &str) -> Vec<String>`; `tts::clean_for_speech(text: &str) -> String`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn split_sentences_basic() {
    assert_eq!(split_sentences("Go left. Then jump! Ready?"), vec!["Go left.", "Then jump!", "Ready?"]);
    assert_eq!(split_sentences("HP 37/120, yani %31."), vec!["HP 37/120, yani %31."]);
    assert_eq!(split_sentences("Lv. 5 boss"), vec!["Lv. 5 boss"]);       // abbreviation + number isn't a break
}
#[test] fn clean_for_speech_strips_markdown() {
    assert_eq!(clean_for_speech("**Go** to the `lift` #now"), "Go to the lift now");
    assert_eq!(clean_for_speech("- first\n- second"), "first. second");
    assert_eq!(clean_for_speech("See [map](http://x.y)"), "See map");
}
#[test] fn clean_for_speech_caps_length() {
    let long = "Word. ".repeat(400);
    assert!(clean_for_speech(&long).chars().count() <= 600);
    assert!(clean_for_speech(&long).ends_with('.'));     // cut at a sentence boundary
}
```

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.** Sentence split on `.!?` followed by whitespace + uppercase/digit-free start, except after a token of ≤ 3 letters ending in `.` followed by a digit. Speech cap: 600 chars, cut at the last sentence end before the cap. Speaker: sherpa-onnx offline TTS (VITS) per voice, sid 0, speed 1.0.
- [ ] **Step 4: Run** — `cargo test -p kilavuz-core tts` → pass.
- [ ] **Step 5: Commit** — `git commit -m "feat(core): Piper speech output with Turkish/English voices"`

---

### Task 6: Harness protocol, program resolution, Claude Code session

**Files:**
- Create: `src/prompt.rs`, `src/harness/{mod,protocol,process,claude}.rs`, `src/bin/fake-claude.rs`, `tests/claude_harness.rs`

**Interfaces:**
- Consumes: `Settings`, `UserError`, `CoreError`, `Lang` (Task 2); `paths::cache_dir` (Task 2).
- Produces:
  - `prompt::PromptContext { game: String, notes: String, base_override: Option<String>, game_override: Option<String> }`, `prompt::system_prompt(ctx: &PromptContext) -> String`
  - `harness::Harness` trait (Send):
    `fn status(&self) -> HarnessStatus;`
    `fn models(&self) -> Vec<ModelChoice>;`
    `fn set_context(&mut self, ctx: PromptContext);`
    `fn set_model(&mut self, model: &str);`
    `fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError>;`
    `fn reset(&mut self);`
    `fn shutdown(&mut self);`
  - `HarnessStatus { installed: bool, program: Option<PathBuf>, version: Option<String>, signed_in: Option<bool> }`, `ModelChoice { id: String, label: String }`
  - `HarnessError { NotInstalled, NotSignedIn, Timeout, Failed(String) }` with `impl From<HarnessError> for UserError`
  - `protocol::user_message(image_jpeg: &[u8], question: &str) -> String` (one JSON line, no trailing newline), `protocol::parse_line(line: &str) -> Option<Event>`, `enum Event { Result { text: String, is_error: bool }, Other }`
  - `process::resolve_program(name: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf>`, `process::default_extra_dirs() -> Vec<PathBuf>`, `process::command(program: &Path) -> std::process::Command` (sets `CREATE_NO_WINDOW` on Windows)
  - `claude::ClaudeCode::new(program: Option<PathBuf>, model: String, history_turns: u32, timeout: Duration, ctx: PromptContext) -> ClaudeCode` (program `None` = resolve `claude`), `ClaudeCode::args(&self) -> Vec<String>`

- [ ] **Step 1: Write failing unit tests** (in `protocol.rs`, `process.rs`, `prompt.rs`, `claude.rs`)

```rust
#[test] fn user_message_roundtrips_turkish() {
    let line = user_message(b"\xff\xd8jpeg", "Işık nerede?");
    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
    assert_eq!(v["type"], "user");
    assert_eq!(v["message"]["content"][0]["source"]["media_type"], "image/jpeg");
    assert_eq!(v["message"]["content"][1]["text"], "Işık nerede?");
    assert!(!line.contains('\n'));
}
#[test] fn parse_result_and_error() {
    assert_eq!(parse_line(r#"{"type":"result","result":"452 gold","is_error":false}"#),
               Some(Event::Result { text: "452 gold".into(), is_error: false }));
    assert_eq!(parse_line(r#"{"type":"system","subtype":"init"}"#), Some(Event::Other));
    assert_eq!(parse_line("not json"), None);
}
#[test] fn auth_error_maps_to_not_signed_in() {
    assert!(matches!(classify_error("Invalid API key · Please run /login"), HarnessError::NotSignedIn));
    assert!(matches!(classify_error("OAuth token has expired"), HarnessError::NotSignedIn));
    assert!(matches!(classify_error("Usage limit reached"), HarnessError::Failed(_)));
}
#[test] fn resolve_program_finds_extra_dir() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join(if cfg!(windows) { "claude.exe" } else { "claude" });
    make_executable(&exe);
    assert_eq!(resolve_program("claude", &[d.path().to_path_buf()]), Some(exe));
}
#[test] fn resolve_program_missing() { assert_eq!(resolve_program("definitely-not-here-xyz", &[]), None); }
#[test] fn default_extra_dirs_include_user_bins() {
    let dirs = default_extra_dirs();
    assert!(dirs.iter().any(|d| d.ends_with(".local/bin") || d.ends_with(r".local\bin")));
}
#[test] fn system_prompt_contents() {
    let p = system_prompt(&PromptContext { game: "Elden Ring".into(), ..Default::default() });
    assert!(p.contains("Elden Ring")); assert!(p.contains("same language"));
    assert!(p.contains("no markdown"));
}
#[test] fn claude_args_are_locked_down() {
    let c = ClaudeCode::new(Some("claude".into()), "haiku".into(), 4, Duration::from_secs(90), Default::default());
    let a = c.args();
    for flag in ["-p", "--strict-mcp-config", "--no-session-persistence", "--verbose"] { assert!(a.contains(&flag.to_string())); }
    let i = a.iter().position(|x| x == "--tools").unwrap(); assert_eq!(a[i + 1], "");
    let i = a.iter().position(|x| x == "--model").unwrap(); assert_eq!(a[i + 1], "haiku");
}
```
`classify_error(text: &str) -> HarnessError` lives in `claude.rs` (matches `login`, `api key`, `oauth`, `unauthorized`, `401`, case-insensitive → NotSignedIn).
`default_extra_dirs()`: `~/.local/bin`, `~/.claude/local`, `~/.npm-global/bin`, `/usr/local/bin`, `/opt/homebrew/bin`; on Windows also `%USERPROFILE%\.local\bin`, `%APPDATA%\npm`. `resolve_program` tries `which::which` first, then these dirs with platform extensions (`.exe`, `.cmd` on Windows).

System prompt text, base (copy exactly; the game and notes lines are appended as in the prototype):
> You are a voice assistant for a video game player. Each message has a screenshot of their screen taken at the moment they asked, plus their spoken question (transcribed, so it may contain small errors). Answer in one to three short sentences, in the same language as the question, that sound natural when read aloud: no markdown, no lists, no emoji. Say what you can actually see on screen; if the screenshot does not show what is needed, say so briefly and answer from general game knowledge.

- [ ] **Step 2: Run, verify they fail.**

- [ ] **Step 3: Implement protocol, process, prompt, and `ClaudeCode`.** Port `brain.py::ClaudeCodeBrain`: lazily start the child (`process::command`, cwd `cache_dir()/session`, stdin/stdout piped, stderr captured into a 4 KB ring for error messages); a reader thread sends stdout lines over an `mpsc` channel; `ask` writes `user_message` + `\n`, waits up to `timeout` for a `Result` event, restarts the child when `turns >= history_turns`, after `set_context`/`set_model`, or when it has exited, and retries once on a dead pipe. Timeout kills the child and returns `HarnessError::Timeout`. `is_error` results and child exit go through `classify_error`. `status()` runs `<program> --version` and `<program> auth status --json` (`loggedIn` field), each with a 10 s timeout.

- [ ] **Step 4: Write `fake-claude`** (`src/bin/fake-claude.rs`): reads stdin lines; for each `type:"user"` message prints a `system` line, then `{"type":"result","result":"echo: <question> #<n>","is_error":false}` where n counts turns in this process. `FAKE_CLAUDE_MODE` env: `die_after=1` exits after the first answer; `hang` never answers; `auth_error` answers `{"type":"result","is_error":true,"result":"OAuth token has expired"}`. Answers `--version` with `9.9.9 (fake)` and `auth status --json` with `{"loggedIn":true}`.

- [ ] **Step 5: Write failing integration tests** (`tests/claude_harness.rs`, using `env!("CARGO_BIN_EXE_fake-claude")`)

```rust
#[test] fn answers_and_counts_turns()          // "echo: hi #1", then "echo: again #2"
#[test] fn resets_after_history_turns()        // history_turns=2: third answer ends with "#1"
#[test] fn recovers_when_child_dies()          // die_after=1: second ask still answers ("#1")
#[test] fn times_out_on_hang()                 // hang, timeout 1 s → Err(HarnessError::Timeout) within 3 s
#[test] fn maps_auth_error()                   // auth_error → Err(HarnessError::NotSignedIn)
#[test] fn status_reports_signed_in()          // installed=true, version contains "fake", signed_in=Some(true)
#[test] fn missing_program_is_not_installed()  // program path that doesn't exist → ask Err(NotInstalled), status.installed=false
```
Mode is passed by an `env` field on `ClaudeCode` (test-only `with_env(key, val)` builder), not the process environment, so tests can run in parallel.

- [ ] **Step 6: Run** — `cargo test -p kilavuz-core harness` and `cargo test -p kilavuz-core --test claude_harness` → all pass.

- [ ] **Step 7: Real smoke test** — temporary `examples/ask.rs` sends `tests/fixtures/test_screen.jpg` (synthetic "HP 37/120 GOLD 452" image, generated with ffmpeg as in the prototype session) with "Altınım ne kadar?" to real Claude Code. Expected: a one- or two-sentence **Turkish** answer mentioning 452, in under 5 s. Delete the example before committing; keep the jpg fixture.

- [ ] **Step 8: Commit** — `git commit -m "feat(core): Claude Code harness over persistent stream-json session"`

---

### Task 7: Command harness (Developer mode backend)

**Files:**
- Create: `src/harness/command.rs`
- Test: inline unit tests

**Interfaces:**
- Consumes: `Harness`, `HarnessError`, `PromptContext`, `system_prompt`, `process::command` (Task 6).
- Produces: `command::CommandHarness::new(template: Vec<String>, timeout: Duration, ctx: PromptContext) -> CommandHarness`, `command::expand(template: &[String], image: &Path, prompt: &str) -> Vec<String>`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn expand_placeholders() {
    let t = vec!["gemini".into(), "-p".into(), "@{image} {prompt}".into()];
    assert_eq!(expand(&t, Path::new("/tmp/a.jpg"), "Soru?"), vec!["gemini", "-p", "@/tmp/a.jpg Soru?"]);
}
#[test] fn empty_template_is_not_installed() {
    let mut h = CommandHarness::new(vec![], Duration::from_secs(5), Default::default());
    assert!(matches!(h.ask(b"x", "q"), Err(HarnessError::NotInstalled)));
}
#[test] #[cfg(unix)] fn runs_command_and_returns_stdout() {
    let mut h = CommandHarness::new(vec!["sh".into(), "-c".into(), "echo answer-{image}".into()], Duration::from_secs(5), Default::default());
    assert!(h.ask(b"jpeg", "q").unwrap().starts_with("answer-"));
}
```

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.** The image is written to `cache_dir()/cmd-shot.jpg` only for this backend (the CLI needs a file), and deleted right after the command finishes. The prompt is `system_prompt(ctx) + "\n\nQuestion: " + question`. Non-zero exit → `Failed(last 300 chars of stderr)`.
- [ ] **Step 4: Run** — pass.
- [ ] **Step 5: Commit** — `git commit -m "feat(core): custom command harness"`

---

### Task 8: Screen capture

**Files:**
- Create: `src/capture.rs`
- Test: inline unit tests

**Interfaces:**
- Consumes: `CaptureMode` (Task 2), the Task 1 spike result.
- Produces: `capture::Capturer` trait `fn screenshot(&self) -> Result<Vec<u8>, CoreError>`; `capture::ScreenCapturer::new(mode: CaptureMode, max_side: u32) -> ScreenCapturer`; `capture::encode_jpeg(img: &image::RgbaImage, max_side: u32) -> Vec<u8>`.

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn encode_jpeg_downscales_longest_side() {
    let img = RgbaImage::from_pixel(2560, 1440, Rgba([10, 20, 30, 255]));
    let jpg = encode_jpeg(&img, 1280);
    let back = image::load_from_memory(&jpg).unwrap();
    assert_eq!((back.width(), back.height()), (1280, 720));
    assert_eq!(&jpg[..2], &[0xFF, 0xD8]);
}
#[test] fn encode_jpeg_never_upscales() {
    let jpg = encode_jpeg(&RgbaImage::new(800, 600), 1280);
    assert_eq!(image::load_from_memory(&jpg).unwrap().width(), 800);
}
```

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.** Monitor choice: `CursorMonitor` = monitor whose bounds contain the cursor position (xcap's monitor-from-point; fallback primary, then first). JPEG quality 80, `FilterType::Triangle` resize. If the spike showed xcap fails on Wayland, add the `ashpd` Screenshot-portal path under `#[cfg(target_os = "linux")]`, used when `WAYLAND_DISPLAY` is set and xcap errors.
- [ ] **Step 4: Run** — pass. Manual: temporary example captures and prints size on KDE Wayland; deleted before commit.
- [ ] **Step 5: Commit** — `git commit -m "feat(core): cross-platform screen capture"`

---

### Task 9: Orchestrator

**Files:**
- Create: `src/orchestrator.rs`
- Test: inline unit tests with fakes

**Interfaces:**
- Consumes: `Capturer` (Task 8), `Listener`, `Recording`, `StopFlag`, `beep` (Task 3), `Transcriber` via an `Stt` trait defined here, `Tts` (Task 5), `Harness` (Task 6), `UserError`, `Lang`, `detect` (Task 2).
- Produces:
  - `trait Stt: Send + Sync { fn transcribe(&self, samples: &[f32]) -> Result<String, CoreError>; }` (implemented for `stt::Transcriber`)
  - `enum State { Idle, Listening, Thinking, Speaking }`
  - `enum Input { Press, Release, Stop, AskText(String) }`
  - `enum TalkMode { Hold, Toggle }`
  - `enum Event { State(State), Level(f32), Heard(String), Answer { question: String, answer: String }, Error(UserError) }`
  - `struct Parts { capturer: Box<dyn Capturer + Send>, listener: Box<dyn Listener + Send>, stt: Arc<dyn Stt>, harness: Box<dyn Harness>, tts: Arc<dyn Tts + Send + Sync>, beeps: bool }`
  - `Orchestrator::new(parts: Parts, mode: TalkMode, ui_lang: Lang) -> (Orchestrator, std::sync::mpsc::Receiver<Event>)`
  - `Orchestrator::handle(&self, input: Input)` (non-blocking; work runs on a worker thread)
  - `Orchestrator::state(&self) -> State`
  - `Orchestrator::with_harness(&self, f: impl FnOnce(&mut dyn Harness))` (for settings changes)
  - `Orchestrator::set_mode(&self, mode: TalkMode)`

Transitions (from the spec):

| State | Press | Release | Stop |
|---|---|---|---|
| Idle | → Listening (start screenshot in parallel, beep Start, record) | — | — |
| Listening | Toggle: stop recording → Thinking. Hold: ignored | Hold: stop recording → Thinking. Toggle: ignored | cancel → Idle |
| Thinking | beep Busy, emit `Error(Busy)`, stay | — | — |
| Speaking | stop speech → Idle | — | stop speech → Idle |

After recording: if `!recording.spoke` → `Error(NoSpeech)` or `Error(MicSilent)` (when `stats.peak_raw < 0.002`), back to Idle, **harness not called**. If the transcript is empty → `Error(NoSpeech)`, harness not called. Otherwise `Heard`, ask, `Answer`, Speaking, `tts.speak`, Idle. Harness errors → `Error(UserError::from(e))`, spoken in `ui_lang`, Idle. `AskText` skips recording.

- [ ] **Step 1: Write failing tests** with fakes (`FakeCapturer` counting calls, `FakeListener` returning a scripted `Recording` after an optional delay or when stopped, `FakeStt` returning a fixed string, `FakeHarness` recording questions with an optional delay, `FakeTts` recording spoken text and honouring `stop`), and a helper `wait_for(&rx, pred, timeout)`.

```rust
#[test] fn happy_path_toggle()               // Press, Press → events: Listening, Thinking, Heard("q"), Answer, Speaking, Idle; harness got "q"; tts spoke the answer
#[test] fn happy_path_hold()                 // Hold mode: Press, Release → same sequence
#[test] fn silence_never_reaches_harness()   // Recording{spoke:false} → Error(NoSpeech); harness.calls == 0
#[test] fn mic_silent_detected()             // spoke:false, peak_raw 0.0 → Error(MicSilent)
#[test] fn empty_transcript_never_reaches_harness() // FakeStt returns "" → Error(NoSpeech); harness.calls == 0
#[test] fn press_while_thinking_is_busy()    // harness delay 300 ms; Press×2 then Press, Press, Press during Thinking → exactly one harness call, ≥1 Error(Busy)
#[test] fn press_while_speaking_stops_speech() // tts long; Press during Speaking → tts stopped, state Idle, no new recording started
#[test] fn harness_error_is_reported_and_recovers() // NotSignedIn → Error(NotSignedIn), state Idle, next question works
#[test] fn ask_text_skips_recording()        // AskText("q") → listener.calls == 0, harness got "q"
#[test] fn screenshot_taken_at_press_time()  // capturer called once per question, before listener finishes
```

- [ ] **Step 2: Run, verify they fail.**
- [ ] **Step 3: Implement.** State lives in a `Mutex<State>`; transitions happen in `handle` under the lock, and the worker thread does the slow work and emits events. The harness is behind a `Mutex` used only by the worker and `with_harness`. One `StopFlag` for recording and one for speech, reset per turn. Error messages are spoken with `tts.speak(err.message(ui_lang))`, preceded by `beep(Error)`.
- [ ] **Step 4: Run** — `cargo test -p kilavuz-core orchestrator` → pass, repeated 20× with `-- --test-threads=8` to flush out races (`for i in $(seq 20); do cargo test -q -p kilavuz-core orchestrator || break; done`).
- [ ] **Step 5: Commit** — `git commit -m "feat(core): orchestrator state machine"`

---

### Task 10: Model manifest and downloader, headless CLI, CI

**Files:**
- Create: `src/models.rs`, `src/bin/kilavuz-cli.rs`, `.github/workflows/core-ci.yml`
- Delete: `spikes/`
- Modify: `README.md` (add a "Rust core (in progress)" section with CLI usage)

**Interfaces:**
- Consumes: everything above.
- Produces:
  - `models::ModelFile { id: &'static str, url: &'static str, sha256: &'static str, size: u64, kind: ModelKind }`, `ModelKind { WhisperSmall, WhisperBase, SileroVad, Voice(&'static str) }`
  - `models::MANIFEST: &[ModelFile]`
  - `models::required(settings: &Settings) -> Vec<&'static ModelFile>`
  - `models::ensure(file: &ModelFile, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<PathBuf, CoreError>` (downloads to `<id>.part` with HTTP Range resume, verifies sha256, extracts `.tar.bz2` archives, returns the model's folder; already present + valid → no network)
  - `models::verify(file: &ModelFile, path: &Path) -> bool`
  - CLI subcommands: `doctor`, `models` (download required), `say <text>`, `listen`, `ask <question> [--image path]`, `run` (Enter = Press; in hold mode, Enter twice = Press/Release; `q` quits)

- [ ] **Step 1: Fill the manifest.** Take the URLs from `spikes/RESULTS.md` (Task 1), download each once, compute `sha256sum` and size, and write them in. Entries: whisper small (multilingual, int8), whisper base (multilingual, int8), silero_vad.onnx, `vits-piper-tr_TR-dfki-medium`, `vits-piper-en_US-lessac-medium`.

- [ ] **Step 2: Write failing tests**

```rust
#[test] fn required_follows_settings() {
    let mut s = Settings::default();
    let ids: Vec<_> = required(&s).iter().map(|m| m.id).collect();
    assert!(ids.contains(&"whisper-small") && ids.contains(&"silero-vad"));
    assert!(ids.contains(&"voice-tr_TR-dfki-medium") && ids.contains(&"voice-en_US-lessac-medium"));
    s.whisper_model = WhisperSize::Base;
    assert!(required(&s).iter().any(|m| m.id == "whisper-base"));
    assert!(!required(&s).iter().any(|m| m.id == "whisper-small"));
}
#[test] fn verify_rejects_wrong_hash() {
    let d = tempfile::tempdir().unwrap(); let p = d.path().join("f"); std::fs::write(&p, b"abc").unwrap();
    let f = ModelFile { id: "t", url: "", size: 3, kind: ModelKind::SileroVad,
        sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" };
    assert!(verify(&f, &p));
    assert!(!verify(&ModelFile { sha256: "00", ..f }, &p));
}
#[test] fn manifest_entries_are_complete() {
    for m in MANIFEST { assert!(m.url.starts_with("https://")); assert_eq!(m.sha256.len(), 64); assert!(m.size > 0); }
}
```

- [ ] **Step 3: Run, verify they fail. Implement `models.rs`** (`ureq` with a `User-Agent: kilavuz/<version>`; `bzip2` + `tar` crates for extraction). **Run tests → pass.**

- [ ] **Step 4: Implement `kilavuz-cli`** with `clap`: loads `Settings` from `config_dir()/settings.json`, builds `Parts` from the real implementations, and prints `Event`s as one line each (`[state] Listening`, `[heard] …`, `[answer] …`, `[error] …`). `doctor` prints: OS, session type (Wayland/X11/Windows), input devices, the models present/missing, and `HarnessStatus`.

- [ ] **Step 5: End-to-end manual check on Linux** (the acceptance test for this plan)
  - `cargo run --release --bin kilavuz-cli -- doctor` → lists the mic; Claude Code installed, signed_in=true.
  - `cargo run --release --bin kilavuz-cli -- models` → downloads with progress; a second run downloads nothing.
  - `… -- say "Merhaba, ben Kılavuz."` → Turkish voice. `… -- say "Hello, I am Kilavuz."` → English voice.
  - `… -- listen` → speak Turkish, then English; both transcribed correctly. Stay silent → `[error] NoSpeech`, ~6 s.
  - `… -- run` → Enter, ask "Ekranda ne var?" (with a game or any window open), Enter → spoken Turkish answer about the screen; total time from the second Enter to the start of speech < 5 s with `haiku`.

- [ ] **Step 6: CI.** `core-ci.yml`: on push/PR, matrix `ubuntu-22.04` (apt: `libasound2-dev libxcb1-dev libxrandr-dev libdbus-1-dev libpipewire-0.3-dev libgbm-dev`; adjust to what the xcap/cpal build needs) and `windows-latest`; steps: checkout, `dtolnay/rust-toolchain@stable`, `Swatinem/rust-cache@v2`, `cargo test --workspace` (ignored tests stay ignored). The Windows job is how this plan proves the core builds and its unit + fake-harness tests pass on Windows; a real Windows run-through of the CLI is in Plan 5.

- [ ] **Step 7: Remove spikes, update README, commit**

```bash
git rm -r spikes
git add -A
git commit -m "feat(core): model downloads, headless CLI, CI on Linux and Windows"
```

---

## Plans that follow (to be written after this one ships)

- **Plan 2: Tauri shell.** Spike the Wayland GlobalShortcuts portal (press/release); tray with state colours; hotkey (plugin on Windows/X11, portal on Wayland); Simple main window; answer popup; settings window (Simple fields); i18n with `locales/tr.json` / `en.json`; single instance; autostart.
- **Plan 3: First-run wizard.** Mic step with live meter; language, voice and model-size step with downloads; Claude Code card with install (`claude install` / official installer) and sign-in (`claude auth login`, polling `auth status --json`); hotkey step; try-it step.
- **Plan 4: Developer mode.** All settings, per-game prompts, command harness editor, live log panel, test buttons.
- **Plan 5: Packaging and release.** NSIS `.exe`, AppImage, `.deb`; GitHub Releases + updater; a real Windows run-through; friend-facing README.
