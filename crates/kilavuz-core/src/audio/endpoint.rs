//! Decides when a recording is finished, from a stream of speech/no-speech blocks.

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EndpointConfig {
    pub block_ms: u32,
    pub silence_s: f32,
    pub max_s: f32,
    pub give_up_s: f32,
    pub min_speech_blocks: u32,
}

impl EndpointConfig {
    pub fn new(silence_s: f32, max_s: f32) -> EndpointConfig {
        EndpointConfig { block_ms: 50, silence_s, max_s, give_up_s: 6.0, min_speech_blocks: 4 }
    }

    fn blocks(&self, seconds: f32) -> u32 {
        (seconds * 1000.0 / self.block_ms as f32).round() as u32
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Endpoint {
    Continue,
    Done { spoke: bool },
}

pub struct Endpointer {
    cfg: EndpointConfig,
    n: u32,
    loud: u32,
    quiet: u32,
    spoke: bool,
}

impl Endpointer {
    pub fn new(cfg: EndpointConfig) -> Endpointer {
        Endpointer { cfg, n: 0, loud: 0, quiet: 0, spoke: false }
    }

    pub fn spoke(&self) -> bool {
        self.spoke
    }

    pub fn push(&mut self, is_speech: bool) -> Endpoint {
        self.n += 1;
        if is_speech {
            self.loud += 1;
            self.quiet = 0;
            if self.loud >= self.cfg.min_speech_blocks {
                self.spoke = true;
            }
        } else if self.spoke {
            self.quiet += 1;
            if self.quiet >= self.cfg.blocks(self.cfg.silence_s) {
                return Endpoint::Done { spoke: true };
            }
        } else if self.n >= self.cfg.blocks(self.cfg.give_up_s) {
            return Endpoint::Done { spoke: false };
        }
        if self.n >= self.cfg.blocks(self.cfg.max_s) {
            return Endpoint::Done { spoke: self.spoke };
        }
        Endpoint::Continue
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg(silence_s: f32, max_s: f32) -> EndpointConfig {
        EndpointConfig { block_ms: 50, silence_s, max_s, give_up_s: 6.0, min_speech_blocks: 4 }
    }

    #[test]
    fn endpoint_silence_gives_up_after_6s_without_speech() {
        let mut e = Endpointer::new(cfg(1.2, 15.0));
        let n = (0..1000).position(|_| e.push(false) != Endpoint::Continue).unwrap() + 1;
        assert_eq!(n, 120);
    }

    #[test]
    fn endpoint_short_click_is_not_speech() {
        let mut e = Endpointer::new(cfg(1.2, 15.0));
        for _ in 0..3 { e.push(true); }
        let mut r = Endpoint::Continue;
        while r == Endpoint::Continue { r = e.push(false); }
        assert_eq!(r, Endpoint::Done { spoke: false });
    }

    #[test]
    fn endpoint_stops_after_silence_following_speech() {
        let mut e = Endpointer::new(cfg(1.2, 15.0));
        for _ in 0..10 { assert_eq!(e.push(true), Endpoint::Continue); }
        for _ in 0..23 { assert_eq!(e.push(false), Endpoint::Continue); }
        assert_eq!(e.push(false), Endpoint::Done { spoke: true });
    }

    #[test]
    fn endpoint_caps_at_max_seconds() {
        let mut e = Endpointer::new(cfg(1.2, 15.0));
        let n = (0..1000).position(|_| e.push(true) != Endpoint::Continue).unwrap() + 1;
        assert_eq!(n, 300);
    }
}
