//! Native Microsoft Edge Neural TTS WebSocket client (Read Aloud protocol v2).
//!
//! Synthesizes studio-grade neural speech (`audio-24khz-48kbitrate-mono-mp3`) directly
//! from `speech.platform.bing.com` with zero external runtime dependencies or API keys.

use anyhow::{anyhow, Result};
use chrono::{DateTime, Utc};
use futures_util::{SinkExt, StreamExt};
use serde::Serialize;
use std::sync::atomic::{AtomicI64, Ordering};
use std::time::Duration;
use tokio_tungstenite::{
    connect_async,
    tungstenite::{
        client::IntoClientRequest,
        http::header::{HeaderName, HeaderValue},
        Message,
    },
};
use tracing::{debug, warn};
use uuid::Uuid;

const BASE_WSS_URL: &str =
    "wss://speech.platform.bing.com/consumer/speech/synthesize/readaloud/edge/v1";
const TRUSTED_CLIENT_TOKEN: &str = "6A5AA1D4EAFF4E9FB37E23D68491D6F4";
const CHROMIUM_MAJOR_VERSION: &str = "143";
const SEC_MS_GEC_VERSION: &str = "2-143.0.3650.75";
const WIN_EPOCH: i128 = 11_644_473_600;
const EDGE_ORIGIN: &str = "chrome-extension://jdiccldimpdaibmpdkjnbmckianbfold";

static CLOCK_SKEW_SECS: AtomicI64 = AtomicI64::new(0);

/// Curated catalog of Edge Neural voices exposed to the Aegis Shell UI.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct NeuralVoiceInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub lang: &'static str,
    pub gender: &'static str,
    pub region: &'static str,
}

pub const NEURAL_VOICES: &[NeuralVoiceInfo] = &[
    NeuralVoiceInfo {
        id: "es-AR-ElenaNeural",
        name: "Elena",
        lang: "es-AR",
        gender: "female",
        region: "Argentina",
    },
    NeuralVoiceInfo {
        id: "es-AR-TomasNeural",
        name: "Tomás",
        lang: "es-AR",
        gender: "male",
        region: "Argentina",
    },
    NeuralVoiceInfo {
        id: "es-MX-DaliaNeural",
        name: "Dalia",
        lang: "es-MX",
        gender: "female",
        region: "México",
    },
    NeuralVoiceInfo {
        id: "es-MX-JorgeNeural",
        name: "Jorge",
        lang: "es-MX",
        gender: "male",
        region: "México",
    },
    NeuralVoiceInfo {
        id: "es-ES-ElviraNeural",
        name: "Elvira",
        lang: "es-ES",
        gender: "female",
        region: "España",
    },
    NeuralVoiceInfo {
        id: "es-ES-AlvaroNeural",
        name: "Álvaro",
        lang: "es-ES",
        gender: "male",
        region: "España",
    },
    NeuralVoiceInfo {
        id: "es-CO-SalomeNeural",
        name: "Salomé",
        lang: "es-CO",
        gender: "female",
        region: "Colombia",
    },
    NeuralVoiceInfo {
        id: "es-US-PalomaNeural",
        name: "Paloma",
        lang: "es-US",
        gender: "female",
        region: "Latam",
    },
    NeuralVoiceInfo {
        id: "es-US-AlonsoNeural",
        name: "Alonso",
        lang: "es-US",
        gender: "male",
        region: "Latam",
    },
    NeuralVoiceInfo {
        id: "en-US-AvaMultilingualNeural",
        name: "Ava",
        lang: "en-US",
        gender: "female",
        region: "Multilingual",
    },
    NeuralVoiceInfo {
        id: "en-US-AndrewMultilingualNeural",
        name: "Andrew",
        lang: "en-US",
        gender: "male",
        region: "Multilingual",
    },
    NeuralVoiceInfo {
        id: "en-US-EmmaMultilingualNeural",
        name: "Emma",
        lang: "en-US",
        gender: "female",
        region: "Multilingual",
    },
    NeuralVoiceInfo {
        id: "en-GB-SoniaNeural",
        name: "Sonia",
        lang: "en-GB",
        gender: "female",
        region: "UK",
    },
    NeuralVoiceInfo {
        id: "en-GB-RyanNeural",
        name: "Ryan",
        lang: "en-GB",
        gender: "male",
        region: "UK",
    },
];

/// Validates a short voice identifier (`ll-RR-NameNeural`) to prevent SSML injection.
pub fn is_valid_edge_voice_id(voice: &str) -> bool {
    let v = voice.trim();
    if v.is_empty() || v.len() > 64 || !v.ends_with("Neural") {
        return false;
    }
    let mut parts = v.split('-');
    let Some(lang) = parts.next() else {
        return false;
    };
    let Some(region) = parts.next() else {
        return false;
    };
    let Some(name) = parts.next() else {
        return false;
    };
    if parts.next().is_some() {
        return false;
    }
    (2..=3).contains(&lang.len())
        && lang.bytes().all(|b| b.is_ascii_lowercase())
        && (2..=4).contains(&region.len())
        && region.bytes().all(|b| b.is_ascii_alphanumeric())
        && !name.is_empty()
        && name.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// Resolves the default neural voice matching language prefix and preferred gender.
pub fn resolve_default_edge_voice(lang: &str, gender: &str) -> &'static str {
    let is_english = lang.trim().to_ascii_lowercase().starts_with("en");
    let is_male = gender.trim().eq_ignore_ascii_case("male");
    match (is_english, is_male) {
        (true, true) => "en-US-AndrewMultilingualNeural",
        (true, false) => "en-US-AvaMultilingualNeural",
        (false, true) => "es-AR-TomasNeural",
        (false, false) => "es-AR-ElenaNeural",
    }
}

// ── Edge Read Aloud V2 DRM (Sec-MS-GEC) ──────────────────────────────────────

const SHA256_INITIAL: [u32; 8] = [
    0x6A09E667, 0xBB67AE85, 0x3C6EF372, 0xA54FF53A, 0x510E527F, 0x9B05688C, 0x1F83D9AB, 0x5BE0CD19,
];

const SHA256_STATE: [u32; 8] = [
    0xFD9FBEA2, 0x91243CE7, 0xBE499094, 0xCD2E1E0A, 0x6C006F49, 0x04BD35AB, 0xFEB0A7E4, 0x03EFFBD2,
];

const SHA256_SCHEDULE: [u32; 14] = [
    0xEB24BF9E, 0x1558691F, 0xA0C09EE2, 0x0CFA32BA, 0xA622EE8C, 0xD1DD9491, 0xC0DD25A0, 0xF9E70AB6,
    0xF0C31573, 0x7058CE4E, 0x7188E606, 0x00E5AB33, 0xD258B060, 0x72766564,
];

const SHA256_ROUND_CONSTANTS: [u32; 64] = [
    0x428A2F98, 0x71374491, 0xB5C0FBCF, 0xE9B5DBA5, 0x3956C25B, 0x59F111F1, 0x923F82A4, 0xAB1C5ED5,
    0xD807AA98, 0x12835B01, 0x243185BE, 0x550C7DC3, 0x72BE5D74, 0x80DEB1FE, 0x9BDC06A7, 0xC19BF174,
    0xE49B69C1, 0xEFBE4786, 0x0FC19DC6, 0x240CA1CC, 0x2DE92C6F, 0x4A7484AA, 0x5CB0A9DC, 0x76F988DA,
    0x983E5152, 0xA831C66D, 0xB00327C8, 0xBF597FC7, 0xC6E00BF3, 0xD5A79147, 0x06CA6351, 0x14292967,
    0x27B70A85, 0x2E1B2138, 0x4D2C6DFC, 0x53380D13, 0x650A7354, 0x766A0ABB, 0x81C2C92E, 0x92722C85,
    0xA2BFE8A1, 0xA81A664B, 0xC24B8B70, 0xC76C51A3, 0xD192E819, 0xD6990624, 0xF40E3585, 0x106AA070,
    0x19A4C116, 0x1E376C08, 0x2748774C, 0x34B0BCB5, 0x391C0CB3, 0x4ED8AA4A, 0x5B9CCA4F, 0x682E6FF3,
    0x748F82EE, 0x78A5636F, 0x84C87814, 0x8CC70208, 0x90BEFFFA, 0xA4506CEB, 0xBEF9A3F7, 0xC67178F2,
];

const SHA256_ADJUSTMENT: u32 = 0xC9DC06A7;
const SHA256_SIGMA0_ADJUSTMENT: u32 = 0x059C0B80;
const SHA256_SIGMA1_ADJUSTMENT: u32 = 0x000B92C0;

const CS64_COEFFICIENTS: [(u32, u32); 14] = [
    (0xE82E91B1, 0xB32700D0),
    (0x44DE24C6, 0x88DFF51D),
    (0x3BEB65BC, 0x29514038),
    (0xC89C5933, 0xB328CBDF),
    (0x8D1EC211, 0xD405B4D5),
    (0x314EF5D5, 0x26E55F3C),
    (0xE92491B1, 0x607801C6),
    (0xF0A5B9D5, 0x82B2C1FB),
    (0x06064CF3, 0xFA51A3DA),
    (0xDA79FA60, 0x207CC464),
    (0xBED20560, 0x3C3C74F3),
    (0x89F9C9F8, 0xD2D14B61),
    (0x35FA38C6, 0xBB04A2C1),
    (0xCB49E3C6, 0xC5626167),
];
const CS64_FACTOR: u32 = 0x82893933;
const CS64_ADJUSTMENT0: u32 = 0xF2F90B1A;
const CS64_ADJUSTMENT1: u32 = 0x0B1A0000;

#[inline]
fn rol16(value: u32) -> u32 {
    value.rotate_left(16)
}

#[inline]
fn sigma0(value: u32) -> u32 {
    value.rotate_right(7) ^ value.rotate_right(18) ^ (value >> 3)
}

#[inline]
fn sigma1(value: u32) -> u32 {
    value.rotate_right(17) ^ value.rotate_right(19) ^ (value >> 10)
}

fn expand_sha256_schedule(words: &mut Vec<u32>, first_word: usize) {
    for index in first_word..64 {
        let x = words[index - 2];
        let y = words[index - 15];
        let w = sigma1(x)
            .wrapping_add(words[index - 7])
            .wrapping_add(sigma0(y))
            .wrapping_add(words[index - 16]);
        words.push(w);
    }
}

fn sha256_rounds(mut state: [u32; 8], words: &[u32; 64], first_round: usize) -> [u32; 8] {
    for (index, &word) in words.iter().enumerate().skip(first_round) {
        let k = if first_round == 14 && index == 14 {
            SHA256_ADJUSTMENT
        } else {
            SHA256_ROUND_CONSTANTS[index]
        };
        let s1 = state[4].rotate_right(6) ^ state[4].rotate_right(11) ^ state[4].rotate_right(25);
        let ch = state[6] ^ (state[4] & (state[5] ^ state[6]));
        let t1 = state[7]
            .wrapping_add(s1)
            .wrapping_add(ch)
            .wrapping_add(k)
            .wrapping_add(word);
        let s0 = state[0].rotate_right(2) ^ state[0].rotate_right(13) ^ state[0].rotate_right(22);
        let maj = (state[0] & state[1]) | (state[2] & (state[0] | state[1]));
        let t2 = s0.wrapping_add(maj);

        state = [
            t1.wrapping_add(t2),
            state[0],
            state[1],
            state[2],
            state[3].wrapping_add(t1),
            state[4],
            state[5],
            state[6],
        ];
    }
    state
}

fn sha256_init(prefix7: &[u8]) -> [u32; 8] {
    let mut words = Vec::with_capacity(64);
    words.resize(14, 0u32);
    words.push(u32::from_be_bytes([0, prefix7[0], prefix7[1], prefix7[2]]));
    words.push(u32::from_be_bytes([
        prefix7[3], prefix7[4], prefix7[5], prefix7[6],
    ]));

    for index in 16..30 {
        let mut value = SHA256_SCHEDULE[index - 16];
        value = value.wrapping_add(if index == 16 {
            sigma1(words[index - 2]) ^ SHA256_SIGMA1_ADJUSTMENT
        } else {
            sigma1(words[index - 2])
        });
        value = value.wrapping_add(words[index - 7]);
        value = value.wrapping_add(if index == 29 {
            sigma0(words[index - 15]) ^ SHA256_SIGMA0_ADJUSTMENT
        } else {
            sigma0(words[index - 15])
        });
        words.push(value);
    }

    words.push(
        sigma1(words[28])
            .wrapping_add(words[23])
            .wrapping_add(sigma0(words[15]))
            .wrapping_add(words[14])
            .wrapping_add(SHA256_ADJUSTMENT)
            .wrapping_sub(SHA256_ROUND_CONSTANTS[14]),
    );

    expand_sha256_schedule(&mut words, 31);
    let words_arr: [u32; 64] = words.try_into().expect("sha256 init schedule is 64 words");
    let working = sha256_rounds(SHA256_STATE, &words_arr, 14);
    let mut out = [0u32; 8];
    for i in 0..8 {
        out[i] = SHA256_INITIAL[i].wrapping_add(working[i]);
    }
    out
}

fn sha256_digest(data: &[u8]) -> [u8; 32] {
    let length = 57 + data.len();
    let pad_zeros = ((55isize - length as isize).rem_euclid(64)) as usize;

    let mut padded = Vec::with_capacity((data.len() - 7) + 1 + pad_zeros + 8);
    padded.extend_from_slice(&data[7..]);
    padded.push(0x80);
    padded.resize(padded.len() + pad_zeros, 0);
    padded.extend_from_slice(&((length as u64) * 8).to_be_bytes());

    let mut state = sha256_init(&data[..7]);
    for block in padded.chunks_exact(64) {
        let mut words = Vec::with_capacity(64);
        for chunk in block.chunks_exact(4) {
            words.push(u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
        }
        expand_sha256_schedule(&mut words, 16);
        let words_arr: [u32; 64] = words.try_into().expect("sha256 block schedule is 64 words");
        let working = sha256_rounds(state, &words_arr, 0);
        for i in 0..8 {
            state[i] = state[i].wrapping_add(working[i]);
        }
    }

    let mut digest = [0u8; 32];
    for (i, word) in state.iter().enumerate() {
        digest[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn words_le4_even(data: &[u8]) -> Vec<u32> {
    let pad = (4 - (data.len() % 4)) % 4;
    let mut padded = Vec::with_capacity(data.len() + pad);
    padded.extend_from_slice(data);
    padded.resize(padded.len() + pad, 0);
    let mut words: Vec<u32> = padded
        .chunks_exact(4)
        .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
        .collect();
    if words.len() % 2 == 1 {
        words.push(0);
    }
    words
}

fn cs64_digest(data: &[u8], digest: &[u8; 32]) -> (u32, u32) {
    let key_a = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 1;
    let key_b = u32::from_le_bytes([digest[4], digest[5], digest[6], digest[7]]) | 1;
    let factors = [
        key_a.wrapping_mul(CS64_FACTOR),
        key_b.wrapping_mul(CS64_FACTOR),
    ];

    let mut with_prefix = Vec::with_capacity(1 + data.len());
    with_prefix.push(0);
    with_prefix.extend_from_slice(data);
    let data_words = words_le4_even(&with_prefix);

    let mut terms = Vec::with_capacity(14 + data_words.len());
    let mut offsets = Vec::with_capacity(14 + data_words.len());

    for (index, &(coeff, off)) in CS64_COEFFICIENTS.iter().enumerate() {
        terms.push(coeff.wrapping_mul(factors[index % 2]));
        offsets.push(off);
    }

    for (index, &word) in data_words.iter().enumerate() {
        let mut term = word.wrapping_mul(if index % 2 == 0 { key_a } else { key_b });
        let mut offset = rol16(word).wrapping_mul(if index % 2 == 0 {
            0xEF0569FB
        } else {
            0xC31713DB
        });
        if index == 0 {
            term = term.wrapping_add(CS64_ADJUSTMENT0.wrapping_mul(factors[0]));
            offset = offset.wrapping_add(CS64_ADJUSTMENT1);
        }
        terms.push(term);
        offsets.push(offset);
    }

    let mut swap_acc: u32 = 0;
    let mut swap_last: u32 = 0;
    let mut state: u32 = 0;
    let mut acc: u32 = 0;

    for index in (0..terms.len()).step_by(2) {
        let x = terms[index];
        let y = terms[index + 1];

        let t1 = rol16(offsets[index].wrapping_add(x));
        let q1 = t1.wrapping_mul(0x76F50F34);
        swap_acc = swap_acc.wrapping_add(rol16(q1).wrapping_mul(0xC3EFEA97).wrapping_add(q1));

        let t2 = rol16(offsets[index + 1].wrapping_add(y));
        let q2 = t2.wrapping_mul(0x1881CE3C);
        swap_last = rol16(q2).wrapping_mul(0x35BD1EC9).wrapping_add(q2);
        swap_acc = swap_acc.wrapping_add(swap_last);

        state = state.wrapping_mul(key_a).wrapping_add(x);
        state = rol16(state).wrapping_mul(0xCF98B111);
        state = rol16(state).wrapping_mul(0x87085B9F);
        state = rol16(state).wrapping_mul(0x12CEB96D);
        state = rol16(state).wrapping_mul(0x257E1D83);
        acc = acc.wrapping_add(state);

        let tb = state.wrapping_mul(key_b).wrapping_add(y);
        let tb = rol16(tb).wrapping_mul(0xA27416F5);
        let tb = rol16(tb).wrapping_mul(0xD38396FF);
        state = rol16(rol16(tb).wrapping_mul(0x7C932B89)).wrapping_mul(0xBFA49F69);
        acc = acc.wrapping_add(state);
    }

    (swap_last ^ state, swap_acc ^ acc)
}

pub fn generate_sec_ms_gec_v2_at(unix_timestamp_secs: i64) -> String {
    let mut ticks = unix_timestamp_secs as i128 + WIN_EPOCH;
    ticks -= ticks.rem_euclid(300);
    ticks *= 10_000_000;
    let payload = format!("{}{}", ticks, TRUSTED_CLIENT_TOKEN);
    let digest = sha256_digest(payload.as_bytes());
    let (c0, c1) = cs64_digest(payload.as_bytes(), &digest);

    let mut cs_bytes = [0u8; 8];
    cs_bytes[0..4].copy_from_slice(&c0.to_le_bytes());
    cs_bytes[4..8].copy_from_slice(&c1.to_le_bytes());

    let mut cs_hex = String::with_capacity(16);
    for b in cs_bytes {
        cs_hex.push_str(&format!("{:02X}", b));
    }
    let mut sha_hex = String::with_capacity(64);
    for b in digest {
        sha_hex.push_str(&format!("{:02X}", b));
    }
    format!("{}-{}", cs_hex, sha_hex)
}

fn generate_sec_ms_gec() -> String {
    let now = Utc::now().timestamp() + CLOCK_SKEW_SECS.load(Ordering::Relaxed);
    generate_sec_ms_gec_v2_at(now)
}

// ── SSML / Framing helpers ───────────────────────────────────────────────────

fn js_utc_timestamp_string() -> String {
    Utc::now()
        .format("%a %b %d %Y %H:%M:%S GMT+0000 (Coordinated Universal Time)")
        .to_string()
}

pub(crate) fn escape_xml_text(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 16);
    for ch in raw.chars() {
        let code = ch as u32;
        if code < 0x20 && ch != '\t' && ch != '\n' && ch != '\r' {
            continue;
        }
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

pub(crate) fn format_rate(rate: f32) -> String {
    let clamped = if rate.is_finite() {
        rate.clamp(0.5, 2.0)
    } else {
        1.0
    };
    let pct = ((clamped - 1.0) * 100.0).round() as i32;
    format!("{:+}%", pct.clamp(-50, 100))
}

pub(crate) fn format_pitch(pitch: f32) -> String {
    let clamped = if pitch.is_finite() {
        pitch.clamp(0.5, 1.5)
    } else {
        1.0
    };
    let hz = ((clamped - 1.0) * 50.0).round() as i32;
    format!("{:+}Hz", hz.clamp(-50, 50))
}

fn build_ssml(voice: &str, rate: f32, pitch: f32, text: &str) -> String {
    let escaped = escape_xml_text(text);
    let rate_str = format_rate(rate);
    let pitch_str = format_pitch(pitch);
    format!(
        "<speak version='1.0' xmlns='http://www.w3.org/2001/10/synthesis' xml:lang='en-US'>\
         <voice name='{}'>\
         <prosody pitch='{}' rate='{}' volume='+0%'>\
         {}\
         </prosody>\
         </voice>\
         </speak>",
        voice, pitch_str, rate_str, escaped
    )
}

fn build_ws_request() -> Result<tokio_tungstenite::tungstenite::handshake::client::Request> {
    let conn_id = Uuid::new_v4().simple().to_string();
    let gec = generate_sec_ms_gec();
    let url = format!(
        "{}?TrustedClientToken={}&ConnectionId={}&Sec-MS-GEC={}&Sec-MS-GEC-Version={}",
        BASE_WSS_URL, TRUSTED_CLIENT_TOKEN, conn_id, gec, SEC_MS_GEC_VERSION
    );

    let mut request = url.into_client_request()?;
    let muid = Uuid::new_v4().simple().to_string().to_uppercase();
    let ua = format!(
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/{}.0.0.0 Safari/537.36 Edg/{}.0.0.0",
        CHROMIUM_MAJOR_VERSION, CHROMIUM_MAJOR_VERSION
    );

    let headers = request.headers_mut();
    headers.insert("Pragma", HeaderValue::from_static("no-cache"));
    headers.insert("Cache-Control", HeaderValue::from_static("no-cache"));
    headers.insert("Origin", HeaderValue::from_static(EDGE_ORIGIN));
    headers.insert(
        "User-Agent",
        HeaderValue::from_str(&ua).map_err(|e| anyhow!("Invalid User-Agent header: {}", e))?,
    );
    headers.insert(
        "Accept-Encoding",
        HeaderValue::from_static("gzip, deflate, br, zstd"),
    );
    headers.insert(
        "Accept-Language",
        HeaderValue::from_static("en-US,en;q=0.9"),
    );
    headers.insert(
        HeaderName::from_static("cookie"),
        HeaderValue::from_str(&format!("muid={};", muid))
            .map_err(|e| anyhow!("Invalid Cookie header: {}", e))?,
    );

    Ok(request)
}

/// Stateless async Edge Neural TTS synthesizer returning `audio/mpeg` (MP3 24kHz 48kbps).
pub struct EdgeTtsClient;

impl EdgeTtsClient {
    pub async fn synthesize_mp3(text: &str, voice: &str, rate: f32, pitch: f32) -> Result<Vec<u8>> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Empty text for Edge Neural TTS synthesis"));
        }
        if !is_valid_edge_voice_id(voice) {
            return Err(anyhow!("Invalid Edge Neural voice identifier: '{}'", voice));
        }

        let mut retried_skew = false;
        let ws_stream = loop {
            let req = build_ws_request()?;
            match tokio::time::timeout(Duration::from_secs(10), connect_async(req)).await {
                Ok(Ok((stream, _))) => break stream,
                Ok(Err(tokio_tungstenite::tungstenite::Error::Http(resp)))
                    if resp.status().as_u16() == 403 && !retried_skew =>
                {
                    retried_skew = true;
                    if let Some(date_hdr) = resp.headers().get("Date").and_then(|v| v.to_str().ok())
                    {
                        if let Ok(parsed) = DateTime::parse_from_rfc2822(date_hdr) {
                            let server_ts = parsed.timestamp();
                            let local_ts = Utc::now().timestamp();
                            let skew = server_ts - local_ts;
                            CLOCK_SKEW_SECS.store(skew, Ordering::Relaxed);
                            debug!(
                                server_ts,
                                local_ts,
                                skew,
                                "EdgeTtsClient: Adjusted clock skew after HTTP 403 Date header"
                            );
                            continue;
                        }
                    }
                    return Err(anyhow!("Edge Neural TTS HTTP 403 Forbidden"));
                }
                Ok(Err(e)) => {
                    return Err(anyhow!("Edge Neural TTS WebSocket connect failed: {}", e))
                }
                Err(_) => return Err(anyhow!("Edge Neural TTS WebSocket connect timed out")),
            }
        };

        let (mut ws_tx, mut ws_rx) = ws_stream.split();

        let ts = js_utc_timestamp_string();
        let speech_config = format!(
            "X-Timestamp:{}\r\n\
             Content-Type:application/json; charset=utf-8\r\n\
             Path:speech.config\r\n\r\n\
             {{\"context\":{{\"synthesis\":{{\"audio\":{{\"metadataoptions\":{{\"sentenceBoundaryEnabled\":\"false\",\"wordBoundaryEnabled\":\"false\"}},\"outputFormat\":\"audio-24khz-48kbitrate-mono-mp3\"}}}}}}}}\r\n",
            ts
        );
        ws_tx.send(Message::Text(speech_config)).await?;

        let req_id = Uuid::new_v4().simple().to_string();
        let ssml = build_ssml(voice, rate, pitch, trimmed);
        let ssml_frame = format!(
            "X-RequestId:{}\r\n\
             Content-Type:application/ssml+xml\r\n\
             X-Timestamp:{}Z\r\n\
             Path:ssml\r\n\r\n\
             {}",
            req_id,
            js_utc_timestamp_string(),
            ssml
        );
        ws_tx.send(Message::Text(ssml_frame)).await?;

        let mut mp3_buf = Vec::with_capacity(16 * 1024);
        let read_res = tokio::time::timeout(Duration::from_secs(15), async {
            while let Some(frame_res) = ws_rx.next().await {
                match frame_res {
                    Ok(Message::Binary(bin)) => {
                        if bin.len() < 2 {
                            continue;
                        }
                        let header_len = u16::from_be_bytes([bin[0], bin[1]]) as usize;
                        let payload_start = 2 + header_len;
                        if payload_start > bin.len() {
                            continue;
                        }
                        let header_slice = &bin[2..payload_start];
                        let header_str = String::from_utf8_lossy(header_slice);
                        if header_str
                            .lines()
                            .any(|line| line.trim().eq_ignore_ascii_case("Path:audio"))
                        {
                            mp3_buf.extend_from_slice(&bin[payload_start..]);
                        }
                    }
                    Ok(Message::Text(txt)) => {
                        if txt.contains("Path:turn.end") {
                            break;
                        }
                    }
                    Ok(Message::Close(_)) => break,
                    Ok(_) => {}
                    Err(e) => {
                        warn!("EdgeTtsClient stream read error: {}", e);
                        break;
                    }
                }
            }
        })
        .await;

        let _ = ws_tx.close().await;

        if read_res.is_err() && mp3_buf.is_empty() {
            return Err(anyhow!("Edge Neural TTS stream timed out"));
        }
        if mp3_buf.is_empty() {
            return Err(anyhow!(
                "Edge Neural TTS returned empty audio stream for voice '{}'",
                voice
            ));
        }

        Ok(mp3_buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sec_ms_gec_v2_matches_python_reference() {
        // Cross-checked against upstream rany2/edge-tts drm.py generate_sec_ms_gec_v2(1700000000)
        assert_eq!(
            generate_sec_ms_gec_v2_at(1_700_000_000),
            "2CD23A2CA0B2595A-F3C846C370E05F9CC83ACC5F995C5F5D87A4D0F14CE8936A0F902E64099E38A2"
        );
    }

    #[test]
    fn test_voice_id_allowlist_and_resolution() {
        assert!(is_valid_edge_voice_id("es-AR-ElenaNeural"));
        assert!(is_valid_edge_voice_id("en-US-AndrewMultilingualNeural"));
        assert!(!is_valid_edge_voice_id(""));
        assert!(!is_valid_edge_voice_id("es-AR-ElenaNeural'><break/>"));
        assert!(!is_valid_edge_voice_id("Sabina Desktop"));

        assert_eq!(
            resolve_default_edge_voice("es-AR", "female"),
            "es-AR-ElenaNeural"
        );
        assert_eq!(
            resolve_default_edge_voice("es-ES", "male"),
            "es-AR-TomasNeural"
        );
        assert_eq!(
            resolve_default_edge_voice("en-US", "female"),
            "en-US-AvaMultilingualNeural"
        );
        assert_eq!(
            resolve_default_edge_voice("en", "male"),
            "en-US-AndrewMultilingualNeural"
        );
    }

    #[test]
    fn test_xml_escape_and_prosody_formatting() {
        assert_eq!(
            escape_xml_text("Hola & <chau> \"1\" '2'\x00\n"),
            "Hola &amp; &lt;chau&gt; &quot;1&quot; &apos;2&apos;\n"
        );
        assert_eq!(format_rate(1.0), "+0%");
        assert_eq!(format_rate(1.12), "+12%");
        assert_eq!(format_rate(0.85), "-15%");
        assert_eq!(format_pitch(1.0), "+0Hz");
        assert_eq!(format_pitch(0.85), "-7Hz");
        assert_eq!(format_pitch(1.10), "+5Hz");
    }
}
