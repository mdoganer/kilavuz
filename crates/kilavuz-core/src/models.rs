//! Speech model files: where they come from, checking them, downloading them.

use crate::error::CoreError;
use crate::settings::{Settings, WhisperSize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RemoteFile {
    pub name: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModelKind {
    WhisperSmall,
    WhisperBase,
    SileroVad,
    /// A `.tar.bz2` that unpacks to `vits-piper-<voice>/`.
    Voice(&'static str),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Model {
    pub id: &'static str,
    pub kind: ModelKind,
    pub files: &'static [RemoteFile],
}


macro_rules! file {
    ($name:expr, $base:expr, $size:expr, $sha:expr) => {
        RemoteFile { name: $name, url: concat!($base, "/", $name), size: $size, sha256: $sha }
    };
}

pub static MANIFEST: &[Model] = &[
    Model { id: "whisper-small", kind: ModelKind::WhisperSmall, files: &[
        file!("small-encoder.int8.onnx", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main", 112_442_483, "4cbe7b22fa9026b843b60a68640c747de05bafb1a11b57edc0e66c232d9f33a9"),
        file!("small-decoder.int8.onnx", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main", 262_226_114, "acad50b5c782696e91b55914cc5ab4f756f1532f76e22aa6fc615f39fb69a8ee"),
        file!("small-tokens.txt", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-small/resolve/main", 816_730, "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126"),
    ]},
    Model { id: "whisper-base", kind: ModelKind::WhisperBase, files: &[
        file!("base-encoder.int8.onnx", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main", 29_120_534, "0b8fb1304b6109976038efff5ace81720e00386f3ff6b54ee8c75291ca0a1e11"),
        file!("base-decoder.int8.onnx", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main", 130_672_026, "9759d217388a01b3a4c7c15533201067b48ae819c4daafc8624e64b9409dc02d"),
        file!("base-tokens.txt", "https://huggingface.co/csukuangfj/sherpa-onnx-whisper-base/resolve/main", 816_730, "b34b360dbb493e781e479794586d661700670d65564001f23024971d1f2fa126"),
    ]},
    Model { id: "silero-vad", kind: ModelKind::SileroVad, files: &[
        file!("silero_vad.onnx", "https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models", 643_854, "9e2449e1087496d8d4caba907f23e0bd3f78d91fa552479bb9c23ac09cbb1fd6"),
    ]},
    Model { id: "voice-tr_TR-dfki-medium", kind: ModelKind::Voice("tr_TR-dfki-medium"), files: &[
        file!("vits-piper-tr_TR-dfki-medium.tar.bz2", "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models", 67_201_221, "b63babaefcdd63202c7079aba25b72a2013825ad5895e2aeff03d1ae5a5b3bbf"),
    ]},
    Model { id: "voice-en_US-lessac-medium", kind: ModelKind::Voice("en_US-lessac-medium"), files: &[
        file!("vits-piper-en_US-lessac-medium.tar.bz2", "https://github.com/k2-fsa/sherpa-onnx/releases/download/tts-models", 67_230_653, "9e3febfacf0abf4270172d2958bcec246032b7e88efc2720840cc80c93de334e"),
    ]},
];


pub fn find(id: &str) -> Option<&'static Model> {
    MANIFEST.iter().find(|m| m.id == id)
}

/// The models the current settings need.
pub fn required(settings: &Settings) -> Vec<&'static Model> {
    let whisper = match settings.whisper_model {
        WhisperSize::Small => "whisper-small",
        WhisperSize::Base => "whisper-base",
    };
    let ids = [whisper.to_string(), "silero-vad".into(), format!("voice-{}", settings.voice_tr), format!("voice-{}", settings.voice_en)];
    ids.iter().filter_map(|id| find(id)).collect()
}

/// Where a model lives once installed (a folder, or the file itself for the VAD).
pub fn install_path(model: &Model, dir: &Path) -> PathBuf {
    match model.kind {
        ModelKind::WhisperSmall => dir.join("whisper-small"),
        ModelKind::WhisperBase => dir.join("whisper-base"),
        ModelKind::SileroVad => dir.join("silero_vad.onnx"),
        ModelKind::Voice(v) => dir.join(format!("vits-piper-{v}")),
    }
}

fn sha256_file(path: &Path) -> Option<String> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// True when `path` has the expected size and SHA-256.
pub fn verify(file: &RemoteFile, path: &Path) -> bool {
    path.metadata().map(|m| m.len() == file.size).unwrap_or(false) && sha256_file(path).as_deref() == Some(file.sha256)
}

fn marker(path: &Path) -> PathBuf {
    let mut m = path.as_os_str().to_owned();
    m.push(".ok");
    PathBuf::from(m)
}

/// Verified once, remembered with a `.ok` file holding the hash, so later starts skip hashing.
fn already_good(file: &RemoteFile, path: &Path) -> bool {
    if std::fs::read_to_string(marker(path)).map(|s| s.trim() == file.sha256).unwrap_or(false)
        && path.metadata().map(|m| m.len() == file.size).unwrap_or(false)
    {
        return true;
    }
    if verify(file, path) {
        let _ = std::fs::write(marker(path), file.sha256);
        return true;
    }
    false
}

/// Downloads to `<dest>.part` (resuming), checks the hash, then renames into place.
fn download(file: &RemoteFile, dest: &Path, progress: &dyn Fn(u64, u64)) -> Result<(), CoreError> {
    let part = dest.with_file_name(format!("{}.part", file.name));
    let have = part.metadata().map(|m| m.len()).unwrap_or(0);
    let start = if have < file.size { have } else { 0 };
    let ua = concat!("kilavuz/", env!("CARGO_PKG_VERSION"));
    let mut req = ureq::get(file.url).header("User-Agent", ua);
    if start > 0 {
        req = req.header("Range", format!("bytes={start}-"));
    }
    let resp = req.call().map_err(|e| CoreError::Download(format!("{}: {e}", file.name)))?;
    let resumed = resp.status().as_u16() == 206;
    let mut out = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(resumed)
        .truncate(!resumed)
        .open(&part)?;
    let mut done = if resumed { start } else { 0 };
    let mut reader = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = reader.read(&mut buf).map_err(|e| CoreError::Download(format!("{}: {e}", file.name)))?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        done += n as u64;
        progress(done, file.size);
    }
    out.flush()?;
    drop(out);
    if !verify(file, &part) {
        let _ = std::fs::remove_file(&part);
        return Err(CoreError::Download(format!("{} is damaged (checksum mismatch); try again", file.name)));
    }
    std::fs::rename(&part, dest)?;
    let _ = std::fs::write(marker(dest), file.sha256);
    Ok(())
}

/// Makes sure `model` is installed under `dir`, downloading only what is missing or damaged.
/// `progress(done, total)` covers all of the model's files.
pub fn ensure(model: &Model, dir: &Path, progress: &dyn Fn(u64, u64)) -> Result<PathBuf, CoreError> {
    std::fs::create_dir_all(dir)?;
    let target = install_path(model, dir);
    let total: u64 = model.files.iter().map(|f| f.size).sum();
    match model.kind {
        ModelKind::Voice(_) => {
            let archive = &model.files[0];
            let done_marker = target.join(".kilavuz-ok");
            if std::fs::read_to_string(&done_marker).map(|s| s.trim() == archive.sha256).unwrap_or(false) {
                return Ok(target);
            }
            let tarball = dir.join(archive.name);
            if !already_good(archive, &tarball) {
                download(archive, &tarball, progress)?;
            }
            let decoder = bzip2::read::BzDecoder::new(std::fs::File::open(&tarball)?);
            tar::Archive::new(decoder).unpack(dir).map_err(|e| CoreError::Download(format!("unpacking {}: {e}", archive.name)))?;
            std::fs::write(&done_marker, archive.sha256)?;
            let _ = std::fs::remove_file(&tarball);
            let _ = std::fs::remove_file(marker(&tarball));
            Ok(target)
        }
        ModelKind::SileroVad => {
            let f = &model.files[0];
            if !already_good(f, &target) {
                download(f, &target, progress)?;
            }
            Ok(target)
        }
        ModelKind::WhisperSmall | ModelKind::WhisperBase => {
            std::fs::create_dir_all(&target)?;
            let mut before = 0;
            for f in model.files {
                let dest = target.join(f.name);
                if !already_good(f, &dest) {
                    download(f, &dest, &|d, _| progress(before + d, total))?;
                }
                before += f.size;
            }
            Ok(target)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::{Settings, WhisperSize};

    #[test]
    fn required_follows_settings() {
        let mut s = Settings::default();
        let ids: Vec<_> = required(&s).iter().map(|m| m.id).collect();
        assert!(ids.contains(&"whisper-small") && ids.contains(&"silero-vad"));
        assert!(ids.contains(&"voice-tr_TR-dfki-medium") && ids.contains(&"voice-en_US-lessac-medium"));
        s.whisper_model = WhisperSize::Base;
        assert!(required(&s).iter().any(|m| m.id == "whisper-base"));
        assert!(!required(&s).iter().any(|m| m.id == "whisper-small"));
    }

    #[test]
    fn verify_rejects_wrong_hash() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        let f = RemoteFile { name: "f", url: "", size: 3, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" };
        assert!(verify(&f, &p));
        assert!(!verify(&RemoteFile { sha256: "00", ..f }, &p));
        assert!(!verify(&RemoteFile { size: 4, ..f }, &p));
    }

    #[test]
    fn manifest_entries_are_complete() {
        for m in MANIFEST {
            assert!(!m.files.is_empty());
            for f in m.files {
                assert!(f.url.starts_with("https://"), "{}", f.url);
                assert_eq!(f.sha256.len(), 64);
                assert!(f.size > 0);
            }
        }
    }

    #[test]
    fn present_model_needs_no_network() {
        // A file that already matches is accepted without touching its (bogus) URL.
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("silero_vad.onnx"), b"abc").unwrap();
        static FILES: [RemoteFile; 1] = [RemoteFile { name: "silero_vad.onnx", url: "https://invalid.invalid/x", size: 3, sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad" }];
        let m = Model { id: "t", kind: ModelKind::SileroVad, files: &FILES };
        assert_eq!(ensure(&m, d.path(), &|_, _| {}).unwrap(), d.path().join("silero_vad.onnx"));
    }

    #[test]
    fn total_size_of_default_download() {
        let mb: u64 = required(&Settings::default()).iter().flat_map(|m| m.files).map(|f| f.size).sum::<u64>() / 1_000_000;
        assert!((500..560).contains(&mb), "{mb} MB");
    }
}
