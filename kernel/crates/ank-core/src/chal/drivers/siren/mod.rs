pub mod edge_tts;
pub mod elevenlabs;
pub mod espeak;
pub mod groq_stt;
pub mod voxtral;
pub mod whisper_local;

pub use edge_tts::{EdgeTtsClient, NeuralVoiceInfo, NEURAL_VOICES};
pub use elevenlabs::ElevenLabsDriver;
pub use espeak::EspeakEngine;
pub use groq_stt::GroqSttEngine;
pub use voxtral::VoxtralDriver;
pub use whisper_local::WhisperLocalEngine;
