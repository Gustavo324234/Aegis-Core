use super::*;
use axum::http::HeaderValue;

#[test]
fn test_infer_redirect_uri_precedence() {
    let mut headers = HeaderMap::new();
    headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
    headers.insert(
        "x-forwarded-host",
        HeaderValue::from_static("aegistest.orioncrea.com"),
    );

    assert_eq!(
        infer_redirect_uri(
            &headers,
            Some("https://saved.example.com/cb".into()),
            Some("https://body.example.com/cb".into()),
        ),
        "https://saved.example.com/cb"
    );

    assert_eq!(
        infer_redirect_uri(
            &headers,
            Some("   ".into()),
            Some("https://aegistest.orioncrea.com/u/alice/api/oauth/google/callback".into()),
        ),
        "https://aegistest.orioncrea.com/u/alice/api/oauth/google/callback"
    );

    assert_eq!(
        infer_redirect_uri(&headers, None, Some("ftp://invalid".into())),
        "https://aegistest.orioncrea.com/api/oauth/google/callback"
    );

    let empty = HeaderMap::new();
    assert_eq!(
        infer_redirect_uri(&empty, None, None),
        "http://localhost:8090/api/oauth/google/callback"
    );
}

#[test]
fn test_render_callback_html_escapes_and_emits_postmessage() {
    let ok_html = render_callback_html(
        true,
        "<script>x</script>",
        "Conectado",
        Some("user@example.com"),
    )
    .0;
    assert!(ok_html.contains("&lt;script&gt;x&lt;/script&gt;"));
    assert!(ok_html.contains("\"type\":\"aegis-oauth-complete\""));
    assert!(ok_html.contains("\"success\":true"));
    assert!(ok_html.contains("\"email\":\"user@example.com\""));
    assert!(ok_html.contains("if (true)"));

    let sp_html = render_callback_html_for(
        "spotify",
        true,
        "Spotify conectado",
        "Conectado",
        Some("listener@example.com"),
    )
    .0;
    assert!(sp_html.contains("Aegis OS — Spotify OAuth"));
    assert!(sp_html.contains("\"provider\":\"spotify\""));
    assert!(sp_html.contains("\"email\":\"listener@example.com\""));

    let xss_html =
        render_callback_html(false, "Error", "</script><script>alert(1)</script>", None).0;
    assert!(!xss_html.contains("</script><script>alert(1)</script>"));
    assert!(
        xss_html.contains("\\u003c/script\\u003e\\u003cscript\\u003ealert(1)\\u003c/script\\u003e")
    );

    let err_html = render_callback_html(false, "Error", "access_denied", None).0;
    assert!(err_html.contains("\"success\":false"));
    assert!(err_html.contains("if (false)"));
}

#[test]
fn test_oauth_request_body_deserialization() {
    let tok: OAuthTokensBody =
        serde_json::from_str(r#"{"provider":"google","access_token":"abc"}"#).unwrap();
    assert_eq!(tok.expires_in, 3600);
    assert!(tok.email.is_none());
    assert!(tok.client_id.is_none());

    let start: GoogleStartBody = serde_json::from_str("{}").unwrap();
    assert!(!start.include_extra_scopes);
    assert!(start.redirect_uri.is_none());

    let cfg: GoogleClientConfigBody = serde_json::from_str(r#"{"clear":true}"#).unwrap();
    assert!(cfg.clear);
    assert_eq!(cfg.client_id, "");
}

#[test]
fn test_resolve_oauth_redirect_and_mobile_done_html() {
    let headers = HeaderMap::new();
    let (uri, state) = resolve_oauth_redirect_and_state(
        Some("https://connect.orioncrea.com/u/Tavo_Dev"),
        &headers,
        None,
        None,
        "google",
        "Tavo_Dev",
        "nonce12345678",
    );
    assert_eq!(uri, "https://connect.orioncrea.com/oauth/callback/google");
    assert_eq!(state, "tavo_dev.nonce12345678");

    // Loopback tunnel falls back to local redirect without tenant prefix
    let (local_uri, local_state) = resolve_oauth_redirect_and_state(
        Some("http://127.0.0.1:8083/u/tavo"),
        &headers,
        None,
        None,
        "spotify",
        "tavo",
        "nonce12345678",
    );
    assert_eq!(
        local_uri,
        "http://127.0.0.1:8090/api/oauth/spotify/callback"
    );
    assert_eq!(local_state, "nonce12345678");

    let mobile_html =
        render_callback_for_flow("mobile", "spotify", true, "Spotify conectado", "OK", None).0;
    assert!(mobile_html.contains("aegis://oauth-done?provider=spotify&status=ok"));
    assert!(!mobile_html.contains("access_token"));

    // Auto-generated per-tenant body_uri does not bypass the active relay bounce
    let (relay_uri, relay_state) = resolve_oauth_redirect_and_state(
        Some("https://connect.orioncrea.com/u/Tavo_Dev"),
        &headers,
        None,
        Some("https://connect.orioncrea.com/u/tavo-dev/api/oauth/spotify/callback".into()),
        "spotify",
        "Tavo_Dev",
        "nonce12345678",
    );
    assert_eq!(
        relay_uri,
        "https://connect.orioncrea.com/oauth/callback/spotify"
    );
    assert_eq!(relay_state, "tavo_dev.nonce12345678");

    // CORE-467: public URL /u/<node_id> binds OAuth state to node_id (no tenant collision)
    let (node_uri, node_state) = resolve_oauth_redirect_and_state(
        Some("https://connect.orioncrea.com/u/nd_aaa"),
        &headers,
        None,
        None,
        "google",
        "tavo",
        "nonce12345678",
    );
    assert_eq!(
        node_uri,
        "https://connect.orioncrea.com/oauth/callback/google"
    );
    assert_eq!(node_state, "nd_aaa.nonce12345678");
}
