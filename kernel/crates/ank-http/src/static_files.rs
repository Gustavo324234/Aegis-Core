use crate::state::AppState;
use axum::{
    body::Body,
    extract::State,
    http::{Request, StatusCode, Uri},
    response::{IntoResponse, Response},
};
use std::path::PathBuf;
use tower::ServiceExt;
use tower_http::services::ServeDir;

#[cfg(feature = "embed-ui")]
use include_dir::{include_dir, Dir};

#[cfg(feature = "embed-ui")]
static UI_DIR: Dir = include_dir!("$CARGO_MANIFEST_DIR/../../../shell/ui/dist");

/// CORE-473: cabeceras de seguridad para la UI servida. HSTS solo cuando la
/// petición es HTTPS (TLS directo o `x-forwarded-proto: https`).
fn is_https_request(req: &Request<Body>) -> bool {
    if std::env::var("AEGIS_TLS_CERT").is_ok() {
        return true;
    }
    if req.uri().scheme_str() == Some("https") {
        return true;
    }
    req.headers()
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.eq_ignore_ascii_case("https"))
        .unwrap_or(false)
}

fn apply_security_headers<B>(res: &mut Response<B>, https: bool) {
    let headers = res.headers_mut();
    headers.insert(
        "x-frame-options",
        axum::http::HeaderValue::from_static("DENY"),
    );
    headers.insert(
        "x-content-type-options",
        axum::http::HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "content-security-policy",
        axum::http::HeaderValue::from_static(
            "default-src 'self'; base-uri 'self'; object-src 'none'; frame-ancestors 'none'; img-src 'self' data:; style-src 'self' 'unsafe-inline'; script-src 'self'; connect-src 'self' ws: wss:",
        ),
    );
    if https {
        headers.insert(
            "strict-transport-security",
            axum::http::HeaderValue::from_static("max-age=31536000; includeSubDomains"),
        );
    }
}

pub async fn spa_handler(State(state): State<AppState>, uri: Uri, req: Request<Body>) -> Response {
    let https = is_https_request(&req);
    if state.config.dev_mode {
        let mut res = StatusCode::NOT_FOUND.into_response();
        apply_security_headers(&mut res, https);
        return res;
    }

    #[cfg(feature = "embed-ui")]
    {
        let path = uri.path().trim_start_matches('/');
        let path = if path.is_empty() { "index.html" } else { path };

        if let Some(file) = UI_DIR.get_file(path) {
            let mime_type = mime_guess::from_path(path).first_or_octet_stream();
            let mut res = Response::builder()
                .header("Content-Type", mime_type.as_ref())
                .body(Body::from(file.contents()))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            apply_security_headers(&mut res, https);
            return res;
        }

        // SPA Fallback for embedded
        if let Some(index) = UI_DIR.get_file("index.html") {
            let mut res = Response::builder()
                .header("Content-Type", "text/html")
                .body(Body::from(index.contents()))
                .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response());
            apply_security_headers(&mut res, https);
            return res;
        }
    }

    // Fallback to disk if not embedded or file not found in embed
    let dist_path = state
        .config
        .ui_dist_path
        .clone()
        .unwrap_or_else(|| PathBuf::from("./shell/ui/dist"));

    // Check if the file exists
    let path = uri.path().trim_start_matches('/');
    let target_file = dist_path.join(path);

    if target_file.is_file() {
        let service = ServeDir::new(&dist_path);
        match service.oneshot(req).await {
            Ok(mut res) => {
                apply_security_headers(&mut res, https);
                return res.into_response();
            }
            Err(infallible) => match infallible {},
        }
    }

    // SPA Fallback: serve index.html for any non-file request (client-side routing)
    let index_path = dist_path.join("index.html");
    if index_path.exists() {
        let index_req = match Request::builder().uri("/index.html").body(Body::empty()) {
            Ok(r) => r,
            Err(e) => {
                return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response()
            }
        };
        match ServeDir::new(&dist_path).oneshot(index_req).await {
            Ok(mut res) => {
                apply_security_headers(&mut res, https);
                return res.into_response();
            }
            Err(infallible) => match infallible {},
        }
    }

    let mut res = StatusCode::NOT_FOUND.into_response();
    apply_security_headers(&mut res, https);
    res
}

#[cfg(test)]
mod tests {
        use super::*;
        use axum::{body::Body, http::Request};

        #[test]
        fn security_headers_present_on_http() {
            let mut res = StatusCode::OK.into_response();
            apply_security_headers(&mut res, false);
            assert_eq!(
                res.headers()
                    .get("x-frame-options")
                    .and_then(|v| v.to_str().ok()),
                Some("DENY")
            );
            assert_eq!(
                res.headers()
                    .get("x-content-type-options")
                    .and_then(|v| v.to_str().ok()),
                Some("nosniff")
            );
            let csp = res
                .headers()
                .get("content-security-policy")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            assert!(csp.contains("default-src 'self'"));
            assert!(res.headers().get("strict-transport-security").is_none());
        }

        #[test]
        fn hsts_only_on_https() {
            let mut res = StatusCode::OK.into_response();
            apply_security_headers(&mut res, true);
            let hsts = res
                .headers()
                .get("strict-transport-security")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default();
            assert!(hsts.contains("max-age=31536000"));
        }

        #[test]
        fn https_detection_uses_forwarded_proto_and_scheme() {
            let req = Request::builder()
                .uri("http://example.com/")
                .header("x-forwarded-proto", "https")
                .body(Body::empty())
                .unwrap();
            assert!(is_https_request(&req));

            let req = Request::builder()
                .uri("https://example.com/")
                .body(Body::empty())
                .unwrap();
            assert!(is_https_request(&req));

            let req = Request::builder()
                .uri("http://example.com/")
                .body(Body::empty())
                .unwrap();
            assert!(!is_https_request(&req));
        }
    }
