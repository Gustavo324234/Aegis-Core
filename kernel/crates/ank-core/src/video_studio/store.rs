mod project;
mod scene_text;
mod scenes;
mod scripts;
mod state;
#[cfg(test)]
mod tests;

pub use project::build_new_project;
pub use scene_text::strip_video_command_boilerplate;
#[allow(unused_imports)]
pub(crate) use scene_text::{estimate_speech_secs, extract_stock_keywords, shorten_overlay};
pub use scenes::{parse_flexible_scenes, split_text_to_scenes};
pub use scripts::{find_creator_script, list_creator_scripts};
pub use state::{
    load_config, load_state, new_id, now_iso, project_media_dir, save_config, save_state,
    tenant_video_root, validate_safe_segment, VideoModuleState,
};
