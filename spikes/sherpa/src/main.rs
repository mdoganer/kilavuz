// Throwaway spike: TTS (tr + en) -> resample -> Whisper small int8, plus Silero VAD.
use sherpa_onnx::*;
use std::time::Instant;

fn main() {
    let m = format!("{}/.local/share/kilavuz/models", std::env::var("HOME").unwrap());
    let s = |p: &str| Some(format!("{m}/{p}"));

    let mut asr_cfg = OfflineRecognizerConfig::default();
    asr_cfg.model_config.whisper.encoder = s("whisper-small/small-encoder.int8.onnx");
    asr_cfg.model_config.whisper.decoder = s("whisper-small/small-decoder.int8.onnx");
    asr_cfg.model_config.whisper.task = Some("transcribe".into());
    asr_cfg.model_config.whisper.tail_paddings = -1;
    asr_cfg.model_config.tokens = s("whisper-small/small-tokens.txt");
    asr_cfg.model_config.num_threads = 4;
    let t = Instant::now();
    let asr = OfflineRecognizer::create(&asr_cfg).expect("asr");
    println!("asr load {:?}", t.elapsed());

    for (voice, text) in [("tr_TR-dfki-medium", "Kalan canım ne kadar?"), ("en_US-lessac-medium", "How much health do I have left?")] {
        let mut tc = OfflineTtsConfig::default();
        tc.model.vits.model = s(&format!("vits-piper-{voice}/{voice}.onnx"));
        tc.model.vits.tokens = s(&format!("vits-piper-{voice}/tokens.txt"));
        tc.model.vits.data_dir = s(&format!("vits-piper-{voice}/espeak-ng-data"));
        tc.model.vits.noise_scale = 0.667;
        tc.model.vits.noise_scale_w = 0.8;
        tc.model.vits.length_scale = 1.0;
        tc.model.num_threads = 2;
        let t = Instant::now();
        let tts = OfflineTts::create(&tc).expect("tts");
        let gc = GenerationConfig { speed: 1.0, sid: 0, ..Default::default() };
        let audio = tts.generate_with_config(text, &gc, None::<fn(&[f32], f32) -> bool>).expect("gen");
        println!("tts {voice}: {} samples @ {} in {:?}", audio.samples().len(), audio.sample_rate(), t.elapsed());
        audio.save(&format!("/tmp/claude-1000/spike-{voice}.wav"));

        let rs = LinearResampler::create(audio.sample_rate(), 16000).expect("rs");
        let x = rs.resample(audio.samples(), true);
        let t = Instant::now();
        let st = asr.create_stream();
        st.accept_waveform(16000, &x);
        asr.decode(&st);
        println!("  stt: {:?} in {:?}", st.get_result().unwrap().text, t.elapsed());

        // VAD over 3 s zeros + clip
        let mut vc = VadModelConfig::default();
        vc.silero_vad.model = s("silero_vad.onnx");
        vc.silero_vad.threshold = 0.5;
        vc.silero_vad.min_silence_duration = 0.25;
        vc.silero_vad.min_speech_duration = 0.25;
        vc.silero_vad.window_size = 512;
        vc.silero_vad.max_speech_duration = 20.0;
        vc.sample_rate = 16000;
        vc.num_threads = 1;
        let vad = VoiceActivityDetector::create(&vc, 30.0).expect("vad");
        let mut all = vec![0.0f32; 48000];
        all.extend_from_slice(&x);
        all.extend(vec![0.0f32; 16000]);
        let mut speech_windows = 0;
        for w in all.chunks(512) {
            if w.len() < 512 { break; }
            vad.accept_waveform(w);
            if vad.detected() { speech_windows += 1; }
        }
        vad.flush();
        let mut segs = vec![];
        while let Some(seg) = vad.front() { segs.push((seg.start(), seg.n())); vad.pop(); }
        println!("  vad segments {:?}, windows flagged speech {}", segs, speech_windows);
    }
}
