//! Microphone list for the settings page: real devices only.

/// ALSA exposes plugins and sound servers as "microphones"; none of them is a real device.
const NOT_A_MIC: &[&str] = &[
    "Discard all samples",
    "Rate Converter",
    "Plugin",
    "JACK",
    "Open Sound System",
    "PulseAudio Sound Server",
    "PipeWire Sound Server",
    "Default ALSA",
];

/// Drops pseudo-devices and half-named duplicates (`"card, "`); dedupes, keeps order.
pub fn filter_mic_names(raw: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in raw {
        let junk = NOT_A_MIC.iter().any(|p| name.contains(p)) || name.trim_end().ends_with(',');
        if !junk && !out.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

/// Real input devices on this machine (the UI adds "Default" itself).
pub fn list() -> Vec<String> {
    filter_mic_names(&kilavuz_core::audio::list_input_devices())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn filter_mic_names_drops_alsa_plugins() {
        let raw = [
            "Discard all samples (playback) or generate zero samples (capture)",
            "Rate Converter Plugin Using Libav/FFmpeg Library",
            "PipeWire Sound Server",
            "HD-Audio Generic, ALC287 Analog",
            "HD-Audio Generic, ALC287 Analog",
            "acp-pdm-mach, ",
            "acp-pdm-mach",
            "Default ALSA Output (currently PipeWire Media Server)",
        ]
        .map(String::from);
        assert_eq!(filter_mic_names(&raw), vec!["HD-Audio Generic, ALC287 Analog", "acp-pdm-mach"]);
    }
    #[test]
    fn filter_mic_names_keeps_windows_names() {
        let raw = ["Microphone (Realtek(R) Audio)", "Headset Microphone (HyperX Cloud II)"].map(String::from);
        assert_eq!(filter_mic_names(&raw), raw.to_vec());
    }
}
