use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HardGateDecision {
    Allow,
    RequireConfirmation { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChallengeDetection {
    None,
    Captcha { provider: String },
    TwoFactorAuth,
    LoginRequired,
}

fn is_forbidden_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_forbidden_ipv4(v4),
        IpAddr::V6(v6) => is_forbidden_ipv6(v6),
    }
}

fn is_forbidden_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_loopback() // 127.0.0.0/8
        || ip.is_private() // 10/8, 172.16/12, 192.168/16
        || ip.is_link_local() // 169.254.0.0/16 (includes AWS/GCP metadata 169.254.169.254)
        || ip.is_unspecified() // 0.0.0.0
        || ip.is_multicast()
        || (o[0] == 100 && (o[1] & 0b1100_0000) == 64) // 100.64.0.0/10 CGNAT
}

fn is_forbidden_ipv6(ip: Ipv6Addr) -> bool {
    ip.is_loopback() // ::1
        || ip.is_unspecified() // ::
        || ip.is_unique_local() // fc00::/7
        || ip.is_unicast_link_local() // fe80::/10
        || ip.is_multicast()
}

/// Extracts `(scheme, host, port)` from an HTTP(S) URL without adding external `url` crate.
pub fn parse_http_url(raw_url: &str) -> Result<(String, String, u16), String> {
    let trimmed = raw_url.trim();
    let lower = trimmed.to_lowercase();
    let (scheme, rest) = if let Some(r) = lower.strip_prefix("https://") {
        let orig_rest = &trimmed["https://".len()..];
        let _ = r;
        ("https".to_string(), orig_rest)
    } else if let Some(r) = lower.strip_prefix("http://") {
        let orig_rest = &trimmed["http://".len()..];
        let _ = r;
        ("http".to_string(), orig_rest)
    } else {
        return Err(format!(
            "Esquema de URL bloqueado (solo http:// o https://): {}",
            trimmed
        ));
    };

    let authority = rest.split(['/', '?', '#']).next().unwrap_or("").trim();
    if authority.is_empty() {
        return Err("La URL no contiene un host válido".to_string());
    }
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let (host, port) = if host_port.starts_with('[') {
        if let Some(end) = host_port.find(']') {
            let h = &host_port[1..end];
            let p = host_port[end + 1..]
                .strip_prefix(':')
                .and_then(|s| s.parse::<u16>().ok())
                .unwrap_or(if scheme == "https" { 443 } else { 80 });
            (h.to_lowercase(), p)
        } else {
            return Err("Host IPv6 inválido en la URL".to_string());
        }
    } else if let Some((h, p_str)) = host_port.rsplit_once(':') {
        let p = p_str
            .parse::<u16>()
            .unwrap_or(if scheme == "https" { 443 } else { 80 });
        (h.to_lowercase(), p)
    } else {
        (
            host_port.to_lowercase(),
            if scheme == "https" { 443 } else { 80 },
        )
    };

    if host.is_empty() {
        return Err("Host vacío en la URL".to_string());
    }
    Ok((scheme, host, port))
}

/// Validates a URL against SSRF rules in `ControlMode::Agent` (blocks non-HTTP(S),
/// loopback, RFC1918 private ranges, link-local / cloud metadata, and local hostnames).
pub fn validate_agent_navigation_url(
    raw_url: &str,
    explicitly_allowed_hosts: &[String],
) -> Result<String, String> {
    let (scheme, host, port) = parse_http_url(raw_url)?;
    if explicitly_allowed_hosts
        .iter()
        .any(|h| h.eq_ignore_ascii_case(&host))
    {
        return Ok(raw_url.trim().to_string());
    }

    if host == "localhost"
        || host.ends_with(".local")
        || host.ends_with(".internal")
        || host == "metadata.google.internal"
    {
        return Err(format!(
            "Destino local/interno bloqueado por SSRF: {}",
            host
        ));
    }

    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_forbidden_ip(ip) {
            return Err(format!("IP privada/loopback bloqueada por SSRF: {}", ip));
        }
        return Ok(raw_url.trim().to_string());
    }

    // Best-effort DNS resolution check when network is present.
    if let Ok(addrs) = format!("{}:{}", host, port).to_socket_addrs() {
        for addr in addrs {
            if is_forbidden_ip(addr.ip()) {
                return Err(format!(
                    "El host '{}' resuelve a una IP privada/loopback bloqueada ({})",
                    host,
                    addr.ip()
                ));
            }
        }
    }

    let _ = scheme;
    Ok(raw_url.trim().to_string())
}

/// Kernel-level Hard Gate before executing `click` or `press("Enter")` in `Agent` mode.
pub fn check_hard_gate(
    target_descriptor: &str,
    domain_trust_level: Option<&str>,
    is_submit: bool,
) -> HardGateDecision {
    let lower = target_descriptor.to_lowercase();
    let sensitive_verbs = [
        "pagar",
        "comprar",
        "transferir",
        "confirmar pago",
        "finalizar compra",
        "checkout",
        "place order",
        "pay now",
        "buy now",
        "submit order",
        "eliminar cuenta",
        "borrar definitivamente",
        "delete account",
        "confirm transfer",
    ];
    for verb in sensitive_verbs {
        if lower.contains(verb) {
            return HardGateDecision::RequireConfirmation {
                reason: format!(
                    "Acción financiera o irreversible detectada ('{}') — requiere aprobación en 1 clic.",
                    verb
                ),
            };
        }
    }

    if is_submit && matches!(domain_trust_level, Some("ask_always") | Some("restricted")) {
        return HardGateDecision::RequireConfirmation {
            reason: "El dominio tiene política 'ask_always' para envíos de formularios."
                .to_string(),
        };
    }

    HardGateDecision::Allow
}

/// Detects CAPTCHA challenges, 2FA/OTP prompts, or login screens so the engine stops
/// immediately and transitions to `WaitingUserTakeover` (never attempts to solve/bypass).
pub fn detect_user_challenge(page_url: &str, visible_text: &str) -> ChallengeDetection {
    let url_l = page_url.to_lowercase();
    let text_l = visible_text.to_lowercase();

    let captcha_markers = [
        ("cf-turnstile", "Cloudflare Turnstile"),
        ("challenges.cloudflare.com", "Cloudflare Turnstile"),
        ("g-recaptcha", "reCAPTCHA"),
        ("recaptcha", "reCAPTCHA"),
        ("h-captcha", "hCaptcha"),
        ("hcaptcha", "hCaptcha"),
        ("verify you are human", "Anti-bot CAPTCHA"),
        ("no soy un robot", "CAPTCHA"),
    ];
    for (marker, provider) in captcha_markers {
        if url_l.contains(marker) || text_l.contains(marker) {
            return ChallengeDetection::Captcha {
                provider: provider.to_string(),
            };
        }
    }

    let tfa_markers = [
        "two-factor",
        "2fa",
        "verification code",
        "código de verificación",
        "codigo de verificacion",
        "authenticator",
        "one-time password",
        "enter the code",
        "ingresá el código",
        "ingresa el codigo",
    ];
    if tfa_markers.iter().any(|m| text_l.contains(m)) {
        return ChallengeDetection::TwoFactorAuth;
    }

    if (url_l.contains("/login") || url_l.contains("/signin"))
        && (text_l.contains("password") || text_l.contains("contraseña"))
    {
        return ChallengeDetection::LoginRequired;
    }

    ChallengeDetection::None
}

/// Validates strict HTTPS origin matching before blind credential injection.
pub fn verify_credential_origin(
    current_tab_url: &str,
    credential_domain: &str,
) -> Result<(), String> {
    let (scheme, host, _) = parse_http_url(current_tab_url)?;
    if scheme != "https" {
        return Err("La inyección de credenciales requiere una pestaña HTTPS.".to_string());
    }
    let expected = credential_domain.trim().to_lowercase();
    if expected.is_empty() {
        return Err("Dominio de credencial vacío.".to_string());
    }
    if host == expected || host.ends_with(&format!(".{}", expected)) {
        Ok(())
    } else {
        Err(format!(
            "El origen actual ({}) no coincide con el dominio de la credencial ({}).",
            host, expected
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_blocks_non_http_and_private_targets() {
        assert!(validate_agent_navigation_url("file:///etc/passwd", &[]).is_err());
        assert!(validate_agent_navigation_url("javascript:alert(1)", &[]).is_err());
        assert!(validate_agent_navigation_url("http://127.0.0.1:3000", &[]).is_err());
        assert!(
            validate_agent_navigation_url("http://169.254.169.254/latest/meta-data", &[]).is_err()
        );
        assert!(validate_agent_navigation_url("http://192.168.1.10/admin", &[]).is_err());
        assert!(validate_agent_navigation_url("https://example.com/pricing", &[]).is_ok());
    }

    #[test]
    fn hard_gate_catches_payment_and_ask_always_submits() {
        assert!(matches!(
            check_hard_gate("button Pagar ahora", None, true),
            HardGateDecision::RequireConfirmation { .. }
        ));
        assert!(matches!(
            check_hard_gate("button Place Order", None, true),
            HardGateDecision::RequireConfirmation { .. }
        ));
        assert!(matches!(
            check_hard_gate("button Enviar", Some("ask_always"), true),
            HardGateDecision::RequireConfirmation { .. }
        ));
        assert_eq!(
            check_hard_gate("button Buscar vuelos", Some("standard"), true),
            HardGateDecision::Allow
        );
    }

    #[test]
    fn detects_captcha_and_2fa_challenges() {
        assert!(matches!(
            detect_user_challenge(
                "https://site.com",
                "Please verify you are human via cf-turnstile"
            ),
            ChallengeDetection::Captcha { .. }
        ));
        assert_eq!(
            detect_user_challenge(
                "https://bank.com/auth",
                "Ingresá el código de verificación 2FA"
            ),
            ChallengeDetection::TwoFactorAuth
        );
        assert_eq!(
            detect_user_challenge("https://example.com", "Bienvenido al catálogo"),
            ChallengeDetection::None
        );
    }

    #[test]
    fn credential_origin_requires_matching_https_domain() {
        assert!(verify_credential_origin("http://example.com/login", "example.com").is_err());
        assert!(verify_credential_origin("https://evil.com/login", "example.com").is_err());
        assert!(verify_credential_origin("https://app.example.com/login", "example.com").is_ok());
    }
}
