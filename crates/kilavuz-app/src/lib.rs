//! Kılavuz desktop app: everything except `main`.
pub mod commands;
pub mod events;
pub mod history;
pub mod hotkey;
pub mod i18n;
pub mod mics;
pub mod popup;
pub mod providers;
pub mod scope;
pub mod state;
pub mod tray;
#[cfg(test)]
mod test_fakes;

/// The autostart entry launches with `--hidden`: tray only, no window.
pub const HIDDEN_FLAG: &str = "--hidden";

pub fn start_hidden(args: &[String]) -> bool {
    args.iter().skip(1).any(|a| a == HIDDEN_FLAG)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hidden_flag_parsing() {
        assert!(start_hidden(&["kilavuz".into(), "--hidden".into()]));
        assert!(!start_hidden(&["kilavuz".into()]));
        assert!(!start_hidden(&["kilavuz".into(), "--hiddenx".into()]));
    }
}
