use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use reqwest::Client;
use reqwest::header::{CONTENT_TYPE, HeaderMap, HeaderName, HeaderValue};
use serde_json::Value;

use crate::model::{Method, ResponseData, Row};

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TIMEOUT_SECS: u64 = 3600;
static REQUEST_TIMEOUT: OnceLock<Duration> = OnceLock::new();
const MAX_RESPONSE_BYTES: usize = 10 * 1024 * 1024;
const MAX_PRETTY_BYTES: usize = 1024 * 1024;
const MAX_BINARY_PREVIEW: usize = 4 * 1024;
const REDIRECT_LIMIT: usize = 10;

#[derive(Debug, Clone)]
pub struct RequestSpec {
    pub method: Method,
    pub url: String,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: String,
}

#[derive(Debug)]
struct PreparedRequest {
    method: reqwest::Method,
    url: reqwest::Url,
    headers: HeaderMap,
    body: Option<String>,
}

#[derive(Debug, Default)]
struct BodyView {
    rendered: String,
    is_json: bool,
    is_binary: bool,
}

pub fn request_timeout() -> Duration {
    REQUEST_TIMEOUT.get().copied().unwrap_or(DEFAULT_TIMEOUT)
}

fn parse_timeout(value: Option<&str>) -> Result<Duration> {
    let Some(value) = value else {
        return Ok(DEFAULT_TIMEOUT);
    };
    let value = value.trim();
    if value.is_empty() {
        return Ok(DEFAULT_TIMEOUT);
    }
    let seconds = value.parse::<u64>().map_err(|_| {
        anyhow!("RP_TIMEOUT_SECS harus berupa angka antara 1 dan {MAX_TIMEOUT_SECS}")
    })?;
    if !(1..=MAX_TIMEOUT_SECS).contains(&seconds) {
        return Err(anyhow!(
            "RP_TIMEOUT_SECS harus antara 1 dan {MAX_TIMEOUT_SECS}"
        ));
    }
    Ok(Duration::from_secs(seconds))
}

pub fn build_client() -> Result<Client> {
    let timeout = parse_timeout(std::env::var("RP_TIMEOUT_SECS").ok().as_deref())?;
    let _ = REQUEST_TIMEOUT.set(timeout);
    Client::builder()
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::limited(REDIRECT_LIMIT))
        .user_agent(concat!("rpost/", env!("CARGO_PKG_VERSION")))
        .build()
        .context("gagal membuat HTTP client")
}

pub async fn execute(client: &Client, spec: RequestSpec) -> ResponseData {
    let start = Instant::now();
    let prepared = match prepare(&spec) {
        Ok(prepared) => prepared,
        Err(message) => {
            return ResponseData {
                error: Some(message),
                duration_ms: start.elapsed().as_millis(),
                ..ResponseData::default()
            };
        }
    };

    let mut request = client
        .request(prepared.method, prepared.url)
        .headers(prepared.headers);
    if let Some(body) = prepared.body {
        request = request.body(body);
    }

    let mut response = match request.send().await {
        Ok(response) => response,
        Err(err) => {
            return ResponseData {
                error: Some(describe_error(&err)),
                duration_ms: start.elapsed().as_millis(),
                ..ResponseData::default()
            };
        }
    };

    let status = response.status().as_u16();
    let headers: Vec<(String, String)> = response
        .headers()
        .iter()
        .map(|(name, value)| {
            (
                name.as_str().to_string(),
                String::from_utf8_lossy(value.as_bytes()).into_owned(),
            )
        })
        .collect();
    let content_type = response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_string();

    let mut bytes = Vec::new();
    let mut truncated = false;
    let mut read_error = None;

    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                let remaining = MAX_RESPONSE_BYTES.saturating_sub(bytes.len());
                if chunk.len() > remaining {
                    bytes.extend_from_slice(&chunk[..remaining]);
                    truncated = true;
                    break;
                }
                bytes.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(err) => {
                read_error = Some(format!("Gagal membaca response: {err}"));
                break;
            }
        }
    }

    let duration_ms = start.elapsed().as_millis();
    if let Some(error) = read_error {
        return ResponseData {
            status: None,
            duration_ms,
            size_bytes: bytes.len(),
            truncated,
            headers,
            error: Some(error),
            ..ResponseData::default()
        };
    }

    let view = format_body(&bytes, &content_type, truncated);
    ResponseData {
        status: Some(status),
        duration_ms,
        size_bytes: bytes.len(),
        truncated,
        rendered: view.rendered,
        is_json: view.is_json,
        is_binary: view.is_binary,
        headers,
        error: None,
    }
}

fn prepare(spec: &RequestSpec) -> Result<PreparedRequest, String> {
    if spec.url.trim().is_empty() {
        return Err("URL kosong".to_string());
    }

    let mut url =
        reqwest::Url::parse(&spec.url).map_err(|err| format!("URL tidak valid: {err}"))?;

    if spec
        .params
        .iter()
        .any(|row| row.enabled && !row.key.trim().is_empty())
    {
        let mut pairs = url.query_pairs_mut();
        for row in &spec.params {
            if row.enabled && !row.key.trim().is_empty() {
                pairs.append_pair(&row.key, &row.value);
            }
        }
    }

    let mut headers = HeaderMap::new();
    for row in &spec.headers {
        if !row.enabled || row.key.trim().is_empty() {
            continue;
        }
        let name = HeaderName::from_bytes(row.key.trim().as_bytes())
            .map_err(|err| format!("Header tidak valid '{}': {err}", row.key))?;
        let value = HeaderValue::from_str(&row.value)
            .map_err(|err| format!("Nilai header tidak valid '{}': {err}", row.value))?;
        headers.insert(name, value);
    }

    let mut body = None;
    if spec.method.has_body() && !spec.body.trim().is_empty() {
        let content_type = headers
            .get(CONTENT_TYPE)
            .and_then(|value| value.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();

        let is_json = content_type.is_empty() || content_type.contains("json");
        if is_json {
            serde_json::from_str::<Value>(&spec.body)
                .map_err(|err| format!("JSON body tidak valid: {err}"))?;
        }
        if content_type.is_empty() {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        }
        body = Some(spec.body.clone());
    }

    let method = match spec.method {
        Method::Get => reqwest::Method::GET,
        Method::Post => reqwest::Method::POST,
        Method::Put => reqwest::Method::PUT,
        Method::Patch => reqwest::Method::PATCH,
        Method::Delete => reqwest::Method::DELETE,
        Method::Head => reqwest::Method::HEAD,
        Method::Options => reqwest::Method::OPTIONS,
    };

    Ok(PreparedRequest {
        method,
        url,
        headers,
        body,
    })
}

fn describe_error(err: &reqwest::Error) -> String {
    if err.is_timeout() {
        format!("Timeout {} detik", request_timeout().as_secs())
    } else if err.is_connect() {
        format!("Gagal terhubung: {err}")
    } else {
        err.to_string()
    }
}

fn format_body(bytes: &[u8], content_type: &str, truncated: bool) -> BodyView {
    if bytes.is_empty() {
        return BodyView::default();
    }

    let text = match std::str::from_utf8(bytes) {
        Ok(text) => text,
        Err(_) => {
            let preview = &bytes[..bytes.len().min(MAX_BINARY_PREVIEW)];
            return BodyView {
                rendered: hex_dump(preview),
                is_binary: true,
                ..BodyView::default()
            };
        }
    };

    let content_type = content_type.to_ascii_lowercase();
    let parsed = serde_json::from_str::<Value>(text);
    let is_json = content_type.contains("json") || parsed.is_ok();

    let pretty = if is_json && bytes.len() <= MAX_PRETTY_BYTES && !truncated {
        parsed.ok()
    } else {
        None
    };
    if let Some(value) = pretty {
        let rendered = serde_json::to_string_pretty(&value).unwrap_or_else(|_| text.to_string());
        return BodyView {
            rendered,
            is_json: true,
            is_binary: false,
        };
    }

    BodyView {
        rendered: text.to_string(),
        is_json,
        is_binary: false,
    }
}

fn hex_dump(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().saturating_mul(4));
    for (index, chunk) in bytes.chunks(16).enumerate() {
        let offset = index * 16;
        out.push_str(&format!("{offset:08x}  "));
        for byte in chunk {
            out.push_str(&format!("{byte:02x} "));
        }
        for _ in chunk.len()..16 {
            out.push_str("   ");
        }
        out.push_str(" |");
        for byte in chunk {
            let ch = if byte.is_ascii_graphic() || *byte == b' ' {
                *byte as char
            } else {
                '.'
            };
            out.push(ch);
        }
        out.push_str("|\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_timeout_environment_value() {
        assert_eq!(parse_timeout(None).unwrap(), DEFAULT_TIMEOUT);
        assert_eq!(parse_timeout(Some("")).unwrap(), DEFAULT_TIMEOUT);
        assert_eq!(parse_timeout(Some("5")).unwrap(), Duration::from_secs(5));
        assert_eq!(
            parse_timeout(Some(" 3600 ")).unwrap(),
            Duration::from_secs(3600)
        );
        assert!(parse_timeout(Some("0")).is_err());
        assert!(parse_timeout(Some("3601")).is_err());
        assert!(parse_timeout(Some("abc")).is_err());
    }

    fn spec(url: &str) -> RequestSpec {
        RequestSpec {
            method: Method::Get,
            url: url.to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: String::new(),
        }
    }

    fn row(key: &str, value: &str) -> Row {
        Row {
            key: key.to_string(),
            value: value.to_string(),
            enabled: true,
        }
    }

    #[test]
    fn params_are_appended_in_order_and_encoded() {
        let mut request = spec("https://example.com/a?x=1");
        request.params = vec![
            row("q", "a b&c"),
            row("q", "second"),
            Row {
                key: "off".to_string(),
                value: "1".to_string(),
                enabled: false,
            },
            Row {
                key: "  ".to_string(),
                value: "empty".to_string(),
                enabled: true,
            },
        ];

        let prepared = prepare(&request).unwrap();
        assert_eq!(prepared.url.query(), Some("x=1&q=a+b%26c&q=second"));
    }

    #[test]
    fn empty_params_do_not_add_a_question_mark() {
        let prepared = prepare(&spec("https://example.com/a")).unwrap();
        assert_eq!(prepared.url.as_str(), "https://example.com/a");
    }

    #[test]
    fn body_gets_default_json_content_type() {
        let mut request = spec("https://example.com");
        request.method = Method::Post;
        request.body = r#"{"a":1}"#.to_string();

        let prepared = prepare(&request).unwrap();
        assert_eq!(
            prepared.headers.get(CONTENT_TYPE).unwrap(),
            "application/json"
        );
        assert_eq!(prepared.body.as_deref(), Some("{\"a\":1}"));
    }

    #[test]
    fn user_content_type_wins_and_skips_json_validation() {
        let mut request = spec("https://example.com");
        request.method = Method::Post;
        request.body = "not json".to_string();
        request.headers = vec![row("Content-Type", "text/plain")];

        let prepared = prepare(&request).unwrap();
        assert_eq!(prepared.headers.get(CONTENT_TYPE).unwrap(), "text/plain");
        assert_eq!(prepared.body.as_deref(), Some("not json"));
    }

    #[test]
    fn invalid_json_is_rejected() {
        let mut request = spec("https://example.com");
        request.method = Method::Post;
        request.body = "{bad".to_string();
        let error = prepare(&request).unwrap_err();
        assert!(error.contains("JSON body tidak valid"));
    }

    #[test]
    fn get_ignores_body() {
        let mut request = spec("https://example.com");
        request.body = r#"{"a":1}"#.to_string();
        let prepared = prepare(&request).unwrap();
        assert!(prepared.body.is_none());
        assert!(prepared.headers.get(CONTENT_TYPE).is_none());
    }

    #[test]
    fn duplicate_headers_last_value_wins() {
        let mut request = spec("https://example.com");
        request.headers = vec![row("X-Test", "one"), row("x-test", "two")];
        let prepared = prepare(&request).unwrap();
        assert_eq!(prepared.headers.get("x-test").unwrap(), "two");
    }

    #[test]
    fn empty_url_is_rejected_without_network() {
        let error = prepare(&spec("   ")).unwrap_err();
        assert_eq!(error, "URL kosong");
    }

    #[test]
    fn format_pretty_prints_small_json() {
        let view = format_body(br#"{"b":2,"a":[1,true]}"#, "application/json", false);
        assert!(view.is_json);
        assert!(!view.is_binary);
        assert!(view.rendered.contains("\"a\": ["));
        assert!(view.rendered.contains("\n"));
    }

    #[test]
    fn format_keeps_non_json_as_text() {
        let view = format_body(b"hello world", "text/plain", false);
        assert!(!view.is_json);
        assert_eq!(view.rendered, "hello world");
    }

    #[test]
    fn format_detects_json_without_content_type() {
        let view = format_body(br#"{"a":1}"#, "", false);
        assert!(view.is_json);
        assert!(view.rendered.contains("\"a\": 1"));
    }

    #[test]
    fn format_binary_as_hex_preview() {
        let view = format_body(&[0xff, 0x00, b'A'], "", false);
        assert!(view.is_binary);
        assert!(view.rendered.contains("ff 00 41"));
        assert!(view.rendered.contains("|..A|"));
    }

    #[test]
    fn format_large_json_is_not_pretty_printed() {
        let body = format!("{{\"a\":\"{}\"}}", "x".repeat(MAX_PRETTY_BYTES));
        let view = format_body(body.as_bytes(), "application/json", false);
        assert!(view.is_json);
        assert!(!view.rendered.contains("\n  \"a\""));
    }

    #[test]
    fn hex_dump_respects_preview_limit() {
        let bytes = vec![0xff_u8; MAX_BINARY_PREVIEW + 100];
        let view = format_body(&bytes, "", false);
        assert!(view.is_binary);
        assert!(view.rendered.lines().count() <= MAX_BINARY_PREVIEW / 16);
    }

    fn serve(response: &'static [u8]) -> (String, std::thread::JoinHandle<()>) {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let handle = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buffer = [0_u8; 4096];
            let _ = stream.read(&mut buffer);
            stream.write_all(response).unwrap();
            stream.flush().unwrap();
        });
        (format!("http://{address}/"), handle)
    }

    #[tokio::test]
    async fn execute_reads_status_and_formats_json() {
        let (url, handle) = serve(
            b"HTTP/1.1 201 Created\r\nContent-Type: application/json\r\nContent-Length: 7\r\nConnection: close\r\n\r\n{\"a\":1}",
        );
        let client = build_client().unwrap();
        let data = execute(&client, spec(&url)).await;

        assert_eq!(data.status, Some(201));
        assert!(data.error.is_none());
        assert!(data.is_json);
        assert!(data.rendered.contains("\"a\": 1"));
        assert!(data.headers.iter().any(|(name, value)| {
            name.eq_ignore_ascii_case("content-type") && value == "application/json"
        }));
        assert_eq!(data.size_bytes, 7);
        handle.join().unwrap();
    }

    #[tokio::test]
    async fn execute_reports_invalid_url_without_request() {
        let client = build_client().unwrap();
        let data = execute(&client, spec("not a url")).await;
        assert_eq!(data.status, None);
        assert!(data.error.unwrap().contains("URL tidak valid"));
    }
}
