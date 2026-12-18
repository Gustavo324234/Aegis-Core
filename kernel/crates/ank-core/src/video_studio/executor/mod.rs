use crate::router::{CognitiveRouter, KeyPool};
use std::path::PathBuf;
use std::sync::Arc;
use tokio::sync::RwLock;

use super::types::ProgressCallback;

pub struct VideoExecContext {
    pub data_dir: PathBuf,
    pub key_pool: Option<Arc<KeyPool>>,
    pub router: Option<Arc<RwLock<CognitiveRouter>>>,
    pub progress_cb: Option<ProgressCallback>,
}

impl Default for VideoExecContext {
    fn default() -> Self {
        let data_dir = std::env::var("AEGIS_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("."));
        Self {
            data_dir,
            key_pool: None,
            router: None,
            progress_cb: None,
        }
    }
}

mod assets;
mod config;
mod preset;
mod project;
mod render;
mod status;
mod tools;

pub use assets::generate_assets_for_project;
pub use config::update_module_config;
pub use preset::resolve_auto_preset_and_voice;
pub use render::render_project_by_id;
pub use status::build_status_response;
pub use tools::execute_video_tool;
