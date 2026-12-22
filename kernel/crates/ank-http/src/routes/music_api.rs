use crate::citadel::CitadelAuthenticated;
use crate::error::AegisHttpError;
use crate::AppState;
use axum::{
    routing::{get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::json;
use std::collections::HashSet;

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/config", get(get_music_config))
        .route("/related", post(get_related_tracks))
}

/// CORE-140: Music is always configured now.
/// With OAuth (Spotify/Google), a static YOUTUBE_API_KEY is no longer required.
/// The syscall executor checks per-tenant OAuth tokens at runtime.
async fn get_music_config() -> Json<serde_json::Value> {
    Json(json!({
        "configured": true,
        "provider": "auto"
    }))
}

#[derive(Deserialize)]
struct RelatedTracksRequest {
    provider: String,
    query: String,
    #[serde(default)]
    exclude_ids: Vec<String>,
}

/// Fetches related tracks for continuous/shuffled playback without consuming LLM tokens.
async fn get_related_tracks(
    auth: CitadelAuthenticated,
    Json(req): Json<RelatedTracksRequest>,
) -> Result<Json<serde_json::Value>, AegisHttpError> {
    let query = req.query.trim();
    if query.is_empty() {
        return Ok(Json(json!({ "tracks": [] })));
    }

    let excluded: HashSet<String> = req
        .exclude_ids
        .into_iter()
        .map(|s| s.replace("spotify:track:", ""))
        .collect();
    let provider = req.provider.trim().to_lowercase();
    let http = std::sync::Arc::new(reqwest::Client::new());

    if provider == "spotify" {
        let token = ank_core::oauth::get_or_refresh_token_for_tenant(
            &http,
            &auth.tenant_id,
            &auth.session_key_hash,
            "spotify",
            false,
        )
        .await
        .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;

        let resp = http
            .get("https://api.spotify.com/v1/search")
            .query(&[("q", query), ("type", "track"), ("limit", "10")])
            .bearer_auth(&token)
            .timeout(std::time::Duration::from_secs(6))
            .send()
            .await
            .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

        if !resp.status().is_success() {
            tracing::warn!(
                status = %resp.status(),
                provider = %provider,
                "music_api: upstream search failed"
            );
            return Ok(Json(json!({ "tracks": [] })));
        }

        let data: serde_json::Value = resp
            .json()
            .await
            .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

        let tracks: Vec<serde_json::Value> = data["tracks"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| {
                let id = t["id"].as_str()?.trim().to_string();
                if id.is_empty() || excluded.contains(&id) {
                    return None;
                }
                let name = t["name"].as_str().unwrap_or("Unknown");
                let artist = t["artists"][0]["name"].as_str().unwrap_or("Spotify");
                let thumb = t["album"]["images"][0]["url"].as_str().unwrap_or("");
                Some(json!({
                    "videoId": id,
                    "title": if artist.is_empty() { name.to_string() } else { format!("{artist} — {name}") },
                    "channel": artist,
                    "thumbnail": thumb,
                    "provider": "spotify",
                }))
            })
            .take(10)
            .collect();

        return Ok(Json(json!({ "tracks": tracks })));
    }

    let token = ank_core::oauth::get_or_refresh_token_for_tenant(
        &http,
        &auth.tenant_id,
        &auth.session_key_hash,
        "google",
        false,
    )
    .await
    .map_err(|e| AegisHttpError::BadRequest(e.to_string()))?;

    let resp = http
        .get("https://www.googleapis.com/youtube/v3/search")
        .query(&[
            ("part", "snippet"),
            ("type", "video"),
            ("videoCategoryId", "10"),
            ("q", query),
            ("maxResults", "15"),
        ])
        .bearer_auth(&token)
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    if !resp.status().is_success() {
        tracing::warn!(
            status = %resp.status(),
            provider = %provider,
            "music_api: upstream search failed"
        );
        return Ok(Json(json!({ "tracks": [] })));
    }

    let data: serde_json::Value = resp
        .json()
        .await
        .map_err(|e| AegisHttpError::Internal(anyhow::anyhow!(e)))?;

    let tracks: Vec<serde_json::Value> = data["items"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|item| {
            let id = item["id"]["videoId"].as_str()?.trim().to_string();
            if id.is_empty() || excluded.contains(&id) {
                return None;
            }
            let title = item["snippet"]["title"].as_str().unwrap_or("YouTube");
            let channel = item["snippet"]["channelTitle"]
                .as_str()
                .unwrap_or("YouTube");
            let thumb = item["snippet"]["thumbnails"]["medium"]["url"]
                .as_str()
                .or_else(|| item["snippet"]["thumbnails"]["default"]["url"].as_str())
                .unwrap_or("");
            Some(json!({
                "videoId": id,
                "title": title,
                "channel": channel,
                "thumbnail": thumb,
                "provider": "youtube",
            }))
        })
        .take(10)
        .collect();

    Ok(Json(json!({ "tracks": tracks })))
}
