//! Headless Kılavuz: test the whole loop from a terminal.
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use kilavuz_core::audio::{list_input_devices, CpalRecorder, EndpointConfig, Listener, StopFlag};
use kilavuz_core::capture::ScreenCapturer;
use kilavuz_core::harness::claude::ClaudeCode;
use kilavuz_core::harness::command::CommandHarness;
use kilavuz_core::harness::antigravity::AntigravityCli;
use kilavuz_core::harness::opencode::OpenCode;
use kilavuz_core::harness::Harness;
use kilavuz_core::lang::Lang;
use kilavuz_core::models;
use kilavuz_core::orchestrator::{Event, Input, Orchestrator, Parts, TalkMode};
use kilavuz_core::paths;
use kilavuz_core::prompt::PromptContext;
use kilavuz_core::settings::{HarnessKind, Settings};
use kilavuz_core::stt::Transcriber;
use kilavuz_core::tts::{Speaker, Tts};
use std::io::BufRead;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Parser)]
#[command(name = "kilavuz-cli", version, about = "Kılavuz without the window: ask about your screen from a terminal")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Show what Kılavuz can see: system, microphones, models, AI tool
    Doctor,
    /// Download the speech models the current settings need
    Models,
    /// Speak a sentence (Turkish or English voice is picked automatically)
    Say { text: Vec<String> },
    /// Record one question and print the transcript
    Listen,
    /// Ask a typed question about the screen (or about --image)
    Ask {
        question: Vec<String>,
        #[arg(long)]
        image: Option<std::path::PathBuf>,
    },
    /// Full loop: Enter = talk (press Enter again to send), q + Enter = quit
    Run {
        /// Hold-to-talk simulation: first Enter = press, second Enter = release
        #[arg(long)]
        hold: bool,
    },
}

fn settings_path() -> std::path::PathBuf {
    paths::config_dir().join("settings.json")
}

fn ui_lang(s: &Settings) -> Lang {
    s.ui_language.unwrap_or_else(|| {
        let env = std::env::var("LANG").unwrap_or_default();
        if env.starts_with("tr") { Lang::Tr } else { Lang::En }
    })
}

fn prompt_ctx(s: &Settings) -> PromptContext {
    PromptContext {
        game: s.game.clone(),
        notes: s.notes.clone(),
        base_override: s.prompt_base.clone(),
        game_override: s.prompt_per_game.get(&s.game).cloned(),
    }
}

fn harness(s: &Settings) -> Box<dyn Harness> {
    let timeout = Duration::from_secs(90);
    match s.harness {
        HarnessKind::ClaudeCode => Box::new(ClaudeCode::new(None, s.claude_model.clone(), s.history_turns, timeout, prompt_ctx(s))),
        HarnessKind::Antigravity => Box::new(AntigravityCli::new(None, s.antigravity_model.clone(), s.history_turns, timeout, prompt_ctx(s))),
        HarnessKind::OpenCode => Box::new(OpenCode::new(None, s.opencode_model.clone(), s.history_turns, timeout, prompt_ctx(s))),
        HarnessKind::Command => Box::new(CommandHarness::new(s.command_template.clone(), timeout, prompt_ctx(s))),
    }
}

fn speaker(s: &Settings) -> Result<Speaker> {
    let dir = paths::models_dir(s);
    Speaker::new(&dir.join(format!("vits-piper-{}", s.voice_tr)), &dir.join(format!("vits-piper-{}", s.voice_en)))
        .context("voices missing: run `kilavuz-cli models`")
}

fn recorder(s: &Settings) -> Result<CpalRecorder> {
    let vad = paths::models_dir(s).join("silero_vad.onnx");
    Ok(CpalRecorder::new(s.input_device.clone(), EndpointConfig::new(s.silence_seconds, s.max_record_seconds), vad.exists().then_some(vad))?)
}

fn transcriber(s: &Settings) -> Result<Transcriber> {
    Transcriber::new(&paths::models_dir(s), s.whisper_model, s.language).context("speech model missing: run `kilavuz-cli models`")
}

fn print_event(e: &Event) {
    match e {
        Event::Level(_) => {}
        Event::State(s) => println!("[state] {s:?}"),
        Event::Heard(q) => println!("[heard] {q}"),
        Event::Answer { answer, .. } => println!("[answer] {answer}"),
        Event::Error(err) => println!("[error] {err:?}"),
        Event::Usage(u) => {
            let w: Vec<String> = u.windows.iter().map(|w| format!("{} {:.0}%", w.kind, w.used * 100.0)).collect();
            println!("[usage] {}", w.join(", "));
        }
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let s = Settings::load(&settings_path())?;
    match cli.cmd {
        Cmd::Doctor => {
            println!("OS: {} ({})", std::env::consts::OS, std::env::consts::ARCH);
            let session = if cfg!(windows) { "Windows".to_string() } else if std::env::var("WAYLAND_DISPLAY").is_ok() { "Wayland".into() } else { "X11".into() };
            println!("Session: {session}");
            println!("Settings: {}", settings_path().display());
            println!("Microphones: {:?} (using: {})", list_input_devices(), s.input_device.as_deref().unwrap_or("default"));
            let dir = paths::models_dir(&s);
            for m in models::required(&s) {
                let p = models::install_path(m, &dir);
                println!("Model {:<28} {}", m.id, if p.exists() { "present" } else { "MISSING" });
            }
            println!("AI: {:?}", harness(&s).status());
        }
        Cmd::Models => {
            let dir = paths::models_dir(&s);
            for m in models::required(&s) {
                let last = std::cell::Cell::new(Instant::now());
                let p = models::ensure(m, &dir, &|done, total| {
                    if last.get().elapsed() > Duration::from_millis(500) {
                        last.set(Instant::now());
                        println!("  {} {:.0}% ({} / {} MB)", m.id, done as f64 * 100.0 / total as f64, done / 1_000_000, total / 1_000_000);
                    }
                })?;
                println!("ok {} -> {}", m.id, p.display());
            }
        }
        Cmd::Say { text } => speaker(&s)?.speak(&text.join(" "), &StopFlag::new())?,
        Cmd::Listen => {
            let stt = transcriber(&s)?;
            println!("Listening… (speak now)");
            let rec = recorder(&s)?.record(&StopFlag::new(), &|_| {})?;
            println!("spoke={} {:?} {:.1}s", rec.spoke, rec.stats, rec.samples.len() as f32 / 16_000.0);
            if rec.spoke {
                println!("[heard] {}", stt.transcribe(&rec.samples)?);
            } else {
                println!("[error] NoSpeech");
            }
        }
        Cmd::Ask { question, image: Some(path) } => {
            let img = std::fs::read(&path)?;
            let mut h = harness(&s);
            let t = Instant::now();
            let answer = h.ask(&img, &question.join(" ")).map_err(|e| anyhow::anyhow!("{e}"))?;
            println!("[answer {:.1}s] {answer}", t.elapsed().as_secs_f32());
            speaker(&s)?.speak(&answer, &StopFlag::new())?;
        }
        Cmd::Ask { question, image: None } => {
            let (o, rx) = orchestrator(&s, TalkMode::Toggle)?;
            o.handle(Input::AskText(question.join(" ")));
            wait_idle(&rx);
        }
        Cmd::Run { hold } => {
            let (o, rx) = orchestrator(&s, if hold { TalkMode::Hold } else { TalkMode::Toggle })?;
            std::thread::spawn(move || {
                for e in rx {
                    print_event(&e);
                }
            });
            println!("Ready. Enter = talk{}; q + Enter = quit.", if hold { " (Enter again = release)" } else { " / send / stop" });
            let mut holding = false;
            for line in std::io::stdin().lock().lines() {
                let line = line?;
                if line.trim() == "q" {
                    break;
                }
                if hold && holding {
                    o.handle(Input::Release);
                } else {
                    o.handle(Input::Press);
                }
                holding = hold && !holding;
            }
            o.configure_harness(|h| h.shutdown());
        }
    }
    Ok(())
}

fn orchestrator(s: &Settings, mode: TalkMode) -> Result<(Orchestrator, std::sync::mpsc::Receiver<Event>)> {
    let parts = Parts {
        capturer: Box::new(ScreenCapturer::new(s.capture, s.max_image_side)),
        listener: Box::new(recorder(s)?),
        stt: Arc::new(transcriber(s)?),
        harness: harness(s),
        tts: Arc::new(speaker(s)?),
        beeps: true,
    };
    Ok(Orchestrator::new(parts, mode, ui_lang(s)))
}

fn wait_idle(rx: &std::sync::mpsc::Receiver<Event>) {
    let mut started = false;
    for e in rx {
        print_event(&e);
        match e {
            Event::State(kilavuz_core::orchestrator::State::Idle) if started => return,
            Event::State(_) => started = true,
            _ => {}
        }
    }
}
