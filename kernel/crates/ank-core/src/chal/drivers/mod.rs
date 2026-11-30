pub mod cloud;
pub mod cloud_voice;
pub mod embeddings;
#[cfg(feature = "local_llm")]
pub mod native;
pub mod siren;

pub use cloud::CloudProxyDriver;
pub use embeddings::{CloudEmbeddingDriver, LocalEmbeddingDriver};
#[cfg(feature = "local_llm")]
pub use native::LlamaNativeDriver;
pub use siren::{
    EdgeTtsClient, ElevenLabsDriver, EspeakEngine, GroqSttEngine, VoxtralDriver,
    WhisperLocalEngine,
};
