//! Developer mode: any CLI as a harness, one process per question.

use super::process::{command, default_extra_dirs, resolve_program};
use super::{Harness, HarnessError, HarnessStatus, ModelChoice};
use crate::prompt::{system_prompt, PromptContext};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static SHOT_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Replaces {image} and {prompt} in every argument.
pub fn expand(template: &[String], image: &Path, prompt: &str) -> Vec<String> {
    let img = image.to_string_lossy();
    template.iter().map(|a| a.replace("{image}", &img).replace("{prompt}", prompt)).collect()
}

/// The whole prompt for one question.
pub fn full_prompt(ctx: &PromptContext, question: &str) -> String {
    crate::prompt::one_line(&format!("{} Question: {question}", system_prompt(ctx)))
}

pub struct CommandHarness {
    template: Vec<String>,
    timeout: Duration,
    ctx: PromptContext,
}

impl CommandHarness {
    pub fn new(template: Vec<String>, timeout: Duration, ctx: PromptContext) -> CommandHarness {
        CommandHarness { template, timeout, ctx }
    }

    fn program(&self) -> Option<PathBuf> {
        let first = self.template.first()?;
        let p = PathBuf::from(first);
        if p.components().count() > 1 {
            p.exists().then_some(p)
        } else {
            resolve_program(first, &default_extra_dirs())
        }
    }

    fn run(&self, image: &Path, question: &str) -> Result<String, HarnessError> {
        let program = self.program().ok_or(HarnessError::NotInstalled)?;
        let prompt = full_prompt(&self.ctx, question);
        let args = expand(&self.template, image, &prompt);
        let mut child = command(&program)
            .args(&args[1..])
            .current_dir(image.parent().unwrap_or(Path::new(".")))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| HarnessError::Failed(e.to_string()))?;
        let read = |mut r: Box<dyn Read + Send>| {
            std::thread::spawn(move || {
                let mut s = String::new();
                let _ = r.read_to_string(&mut s);
                s
            })
        };
        let out = read(Box::new(child.stdout.take().expect("piped")));
        let err = read(Box::new(child.stderr.take().expect("piped")));
        let start = Instant::now();
        let status = loop {
            match child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) if start.elapsed() < self.timeout => std::thread::sleep(Duration::from_millis(20)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(HarnessError::Timeout);
                }
            }
        };
        let stdout = out.join().unwrap_or_default();
        let stderr = err.join().unwrap_or_default();
        if status.success() {
            Ok(stdout.trim().to_string())
        } else {
            let tail: String = stderr.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
            Err(HarnessError::Failed(if tail.is_empty() { format!("{} failed", self.template[0]) } else { tail }))
        }
    }
}

impl Harness for CommandHarness {
    fn status(&self) -> HarnessStatus {
        let program = self.program();
        HarnessStatus { installed: program.is_some(), program, version: None, signed_in: None }
    }

    fn models(&self) -> Vec<ModelChoice> {
        Vec::new() // the model is part of the command template
    }

    fn set_context(&mut self, ctx: PromptContext) {
        self.ctx = ctx;
    }

    fn set_model(&mut self, _model: &str) {}

    fn ask(&mut self, image_jpeg: &[u8], question: &str) -> Result<String, HarnessError> {
        if self.template.is_empty() {
            return Err(HarnessError::NotInstalled);
        }
        // The CLI needs a file; it exists only while the command runs.
        let dir = crate::paths::cache_dir();
        std::fs::create_dir_all(&dir).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let n = SHOT_COUNTER.fetch_add(1, Ordering::SeqCst);
        let image = dir.join(format!("cmd-shot-{}-{n}.jpg", std::process::id()));
        std::fs::write(&image, image_jpeg).map_err(|e| HarnessError::Failed(e.to_string()))?;
        let result = self.run(&image, question);
        let _ = std::fs::remove_file(&image);
        result
    }

    fn reset(&mut self) {}

    fn shutdown(&mut self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use crate::prompt::PromptContext;
    use std::time::Duration;

    #[test]
    fn expand_placeholders() {
        let t = vec!["gemini".to_string(), "-p".into(), "@{image} {prompt}".into()];
        assert_eq!(expand(&t, Path::new("/tmp/a.jpg"), "Soru?"), vec!["gemini", "-p", "@/tmp/a.jpg Soru?"]);
    }

    #[test]
    fn command_prompt_has_no_newlines() {
        let ctx = PromptContext { notes: "a\nb".into(), ..Default::default() };
        let p = full_prompt(&ctx, "Soru?\nİkinci satır");
        assert!(!p.contains('\n') && !p.contains('\r'), "{p:?}");
        assert!(p.ends_with("Question: Soru? İkinci satır"));
    }

    #[test]
    fn empty_template_is_not_installed() {
        let mut h = CommandHarness::new(vec![], Duration::from_secs(5), Default::default());
        assert!(matches!(h.ask(b"x", "q"), Err(HarnessError::NotInstalled)));
    }

    #[test]
    #[cfg(unix)]
    fn runs_command_and_returns_stdout() {
        let mut h = CommandHarness::new(vec!["sh".into(), "-c".into(), "echo answer-{image}".into()], Duration::from_secs(5), Default::default());
        assert!(h.ask(b"jpeg", "q").unwrap().starts_with("answer-"));
    }

    #[test]
    #[cfg(unix)]
    fn screenshot_file_is_removed_after_question() {
        let mut h = CommandHarness::new(vec!["sh".into(), "-c".into(), "echo {image}".into()], Duration::from_secs(5), Default::default());
        let path = h.ask(b"jpeg", "q").unwrap();
        assert!(!Path::new(path.trim()).exists());
    }

    #[test]
    #[cfg(unix)]
    fn failing_command_reports_stderr() {
        let mut h = CommandHarness::new(vec!["sh".into(), "-c".into(), "echo boom >&2; exit 3".into()], Duration::from_secs(5), Default::default());
        assert_eq!(h.ask(b"jpeg", "q"), Err(HarnessError::Failed("boom".into())));
    }

    #[test]
    #[cfg(unix)]
    fn slow_command_times_out() {
        let mut h = CommandHarness::new(vec!["sh".into(), "-c".into(), "sleep 5".into()], Duration::from_millis(500), Default::default());
        assert_eq!(h.ask(b"jpeg", "q"), Err(HarnessError::Timeout));
    }
}
