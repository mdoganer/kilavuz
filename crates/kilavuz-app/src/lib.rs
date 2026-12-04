//! Kılavuz desktop app: everything except `main`.
pub mod commands;
pub mod events;
pub mod hotkey;
pub mod i18n;
pub mod mics;
pub mod popup;
pub mod state;
pub mod tray;
#[cfg(test)]
mod test_fakes;
