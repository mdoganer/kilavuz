//! Where Kılavuz keeps its files, per OS.

use crate::settings::Settings;
use std::path::PathBuf;

fn dirs() -> directories::ProjectDirs {
    directories::ProjectDirs::from("app", "kilavuz", "kilavuz")
        .expect("no home directory for this user")
}

pub fn config_dir() -> PathBuf {
    dirs().config_dir().to_path_buf()
}

pub fn data_dir() -> PathBuf {
    dirs().data_dir().to_path_buf()
}

pub fn cache_dir() -> PathBuf {
    dirs().cache_dir().to_path_buf()
}

pub fn models_dir(settings: &Settings) -> PathBuf {
    settings.models_dir.clone().unwrap_or_else(|| data_dir().join("models"))
}
