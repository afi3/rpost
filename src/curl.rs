use crate::http::RequestSpec;
use crate::model::{BodyMode, Method, Row};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedRequest {
    pub method: Method,
    pub url: String,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: String,
    pub body_mode: BodyMode,
}

pub fn parse(input: &str) -> Result<ImportedRequest, String> {
    let tokens = tokenize(input)?;
    if tokens.is_empty() {
        return Err("Perintah curl kosong".to_string());
    }

    let mut index = usize::from(tokens[0].eq_ignore_ascii_case("curl"));
    let mut method = None;
    let mut url = None;
    let mut headers: Vec<Row> = Vec::new();
    let mut data: Vec<String> = Vec::new();
    let mut form_parts: Vec<String> = Vec::new();
    let mut upload_file = None;
    let mut json_body = None;
    let mut get_mode = false;
    let mut head_mode = false;
    let mut user = None;
    let mut user_agent = None;
    let mut referer = None;
    let mut cookie = None;

    while index < tokens.len() {
        let token = tokens[index].clone();

        if token == "--" {
            index += 1;
            while index < tokens.len() {
                url = Some(tokens[index].clone());
                index += 1;
            }
            break;
        }

        if let Some(long) = token.strip_prefix("--") {
            let (name, inline) = match long.split_once('=') {
                Some((name, value)) => (name, Some(value)),
                None => (long, None),
            };
            match name {
                "request" => {
                    method = Some(parse_method(&take_value(
                        &tokens,
                        &mut index,
                        inline,
                        "--request",
                    )?)?)
                }
                "url" => url = Some(take_value(&tokens, &mut index, inline, "--url")?),
                "header" => headers.push(parse_header(&take_value(
                    &tokens, &mut index, inline, "--header",
                )?)?),
                "data" | "data-raw" | "data-ascii" | "data-binary" | "data-urlencode" => {
                    let value = take_value(&tokens, &mut index, inline, "--data")?;
                    reject_file_reference(&value)?;
                    data.push(value);
                }
                "json" => {
                    let value = take_value(&tokens, &mut index, inline, "--json")?;
                    reject_file_reference(&value)?;
                    json_body = Some(value);
                }
                "get" => get_mode = true,
                "user" => user = Some(take_value(&tokens, &mut index, inline, "--user")?),
                "user-agent" => {
                    user_agent = Some(take_value(&tokens, &mut index, inline, "--user-agent")?)
                }
                "referer" => referer = Some(take_value(&tokens, &mut index, inline, "--referer")?),
                "cookie" => cookie = Some(take_value(&tokens, &mut index, inline, "--cookie")?),
                "form" | "form-string" => {
                    let value = take_value(&tokens, &mut index, inline, "--form")?;
                    form_parts.push(parse_form_part(&value)?);
                }
                "head" => head_mode = true,
                "upload-file" => {
                    upload_file = Some(take_value(&tokens, &mut index, inline, "--upload-file")?)
                }
                "config" => return Err("File konfigurasi curl (-K) belum didukung".to_string()),
                "output" | "write-out" | "max-time" | "connect-timeout" | "retry" | "proxy"
                | "cacert" | "cert" | "key" | "resolve" | "interface" | "limit-rate"
                | "max-redirs" | "request-target" => {
                    let _ = take_value(&tokens, &mut index, inline, name)?;
                }
                "compressed" | "location" | "insecure" | "silent" | "verbose" | "include"
                | "no-buffer" | "http1.1" | "http2" | "progress-bar" | "fail" | "show-error"
                | "globoff" | "tlsv1.2" | "tlsv1.3" => {}
                _ => {}
            }
            index += 1;
            continue;
        }

        if token.starts_with('-') && token.len() > 1 {
            let chars: Vec<char> = token.chars().skip(1).collect();
            let mut position = 0;
            while position < chars.len() {
                let flag = chars[position];
                match flag {
                    'X' => {
                        let value = short_value(&chars, position, &tokens, &mut index)?;
                        method = Some(parse_method(&value)?);
                        break;
                    }
                    'H' => {
                        let value = short_value(&chars, position, &tokens, &mut index)?;
                        headers.push(parse_header(&value)?);
                        break;
                    }
                    'd' => {
                        let value = short_value(&chars, position, &tokens, &mut index)?;
                        reject_file_reference(&value)?;
                        data.push(value);
                        break;
                    }
                    'u' => {
                        user = Some(short_value(&chars, position, &tokens, &mut index)?);
                        break;
                    }
                    'A' => {
                        user_agent = Some(short_value(&chars, position, &tokens, &mut index)?);
                        break;
                    }
                    'e' => {
                        referer = Some(short_value(&chars, position, &tokens, &mut index)?);
                        break;
                    }
                    'b' => {
                        cookie = Some(short_value(&chars, position, &tokens, &mut index)?);
                        break;
                    }
                    'o' | 'w' => {
                        let _ = short_value(&chars, position, &tokens, &mut index)?;
                        break;
                    }
                    'G' => get_mode = true,
                    'F' => {
                        let value = short_value(&chars, position, &tokens, &mut index)?;
                        form_parts.push(parse_form_part(&value)?);
                        break;
                    }
                    'I' => head_mode = true,
                    'T' => {
                        upload_file = Some(short_value(&chars, position, &tokens, &mut index)?);
                        break;
                    }
                    'K' => return Err("File konfigurasi curl (-K) belum didukung".to_string()),
                    _ => {}
                }
                position += 1;
            }
            index += 1;
            continue;
        }

        url = Some(token);
        index += 1;
    }

    if head_mode {
        if let Some(existing) = method
            && existing != Method::Head
        {
            return Err("-I/--head tidak bisa digabung dengan -X selain HEAD".to_string());
        }
        method = Some(Method::Head);
    }

    if get_mode && json_body.is_some() {
        return Err("--json tidak bisa digabung dengan -G".to_string());
    }

    if let Some(value) = user {
        let credentials = if value.contains(':') {
            value
        } else {
            format!("{value}:")
        };
        ensure_header(
            &mut headers,
            "Authorization",
            &format!("Basic {}", base64(credentials.as_bytes())),
        );
    }
    if let Some(value) = user_agent {
        ensure_header(&mut headers, "User-Agent", &value);
    }
    if let Some(value) = referer {
        ensure_header(&mut headers, "Referer", &value);
    }
    if let Some(value) = cookie {
        if !value.contains('=') {
            return Err("Cookie dari file (-b) belum didukung".to_string());
        }
        ensure_header(&mut headers, "Cookie", &value);
    }

    let mut params = Vec::new();
    let mut body = String::new();
    let body_mode;
    let is_upload = upload_file.is_some();
    if !form_parts.is_empty() || upload_file.is_some() {
        if json_body.is_some() || !data.is_empty() || get_mode {
            return Err("-F/-T tidak bisa digabung dengan -d, --json, atau -G".to_string());
        }
        if let Some(path) = upload_file {
            if !form_parts.is_empty() {
                return Err("-F dan -T tidak bisa digabung".to_string());
            }
            if path.trim().is_empty() {
                return Err("Path -T kosong".to_string());
            }
            form_parts.push(format!("file=@{}", path.trim()));
        }
        body = form_parts.join("\n");
        body_mode = BodyMode::Multipart;
    } else {
        body_mode = BodyMode::Raw;
        if let Some(json) = json_body {
            body = json;
            ensure_header(&mut headers, "Content-Type", "application/json");
        } else if !data.is_empty() {
            let joined = data.join("&");
            if get_mode {
                params = parse_query(&joined);
            } else {
                body = joined;
                ensure_header(
                    &mut headers,
                    "Content-Type",
                    "application/x-www-form-urlencoded",
                );
            }
        }
    }

    let method = match method {
        Some(method) => method,
        None if is_upload => Method::Put,
        None if body_mode == BodyMode::Multipart => Method::Post,
        None if !body.is_empty() => Method::Post,
        None => Method::Get,
    };

    if !body.is_empty() && !method.has_body() {
        return Err(format!(
            "Method {} dengan body belum didukung",
            method.as_str()
        ));
    }

    let mut url = url.ok_or_else(|| "URL tidak ditemukan pada perintah curl".to_string())?;
    if !url.contains("://") {
        url = format!("http://{url}");
    }

    Ok(ImportedRequest {
        method,
        url,
        params,
        headers,
        body,
        body_mode,
    })
}

fn parse_form_part(value: &str) -> Result<String, String> {
    let Some((name, raw_value)) = value.split_once('=') else {
        return Err(format!(
            "-F tidak valid: {value} (gunakan name=value atau name=@path)"
        ));
    };
    let name = name.trim();
    if name.is_empty() {
        return Err("-F membutuhkan nama field".to_string());
    }
    let raw_value = raw_value.trim();
    if let Some(path) = raw_value.strip_prefix('@') {
        let path = path.split(';').next().unwrap_or("").trim();
        if path.is_empty() {
            return Err(format!("-F {name}=@ membutuhkan path file"));
        }
        Ok(format!("{name}=@{path}"))
    } else if raw_value.starts_with('<') {
        Err("-F dengan '<' belum didukung; gunakan '@path'".to_string())
    } else {
        Ok(format!("{name}={raw_value}"))
    }
}

pub fn export(request: &RequestSpec) -> Result<String, String> {
    if request.url.trim().is_empty() {
        return Err("URL kosong".to_string());
    }

    let mut url =
        reqwest::Url::parse(&request.url).map_err(|error| format!("URL tidak valid: {error}"))?;
    let has_params = request
        .params
        .iter()
        .any(|row| row.enabled && !row.key.trim().is_empty());
    if has_params {
        let mut pairs = url.query_pairs_mut();
        for row in &request.params {
            if row.enabled && !row.key.trim().is_empty() {
                pairs.append_pair(&row.key, &row.value);
            }
        }
    }
    let url_text = if has_params {
        url.as_str()
    } else {
        request.url.as_str()
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    for row in &request.headers {
        if !row.enabled || row.key.trim().is_empty() {
            continue;
        }
        let name = row.key.trim().to_string();
        if let Some(existing) = headers
            .iter_mut()
            .find(|(key, _)| key.eq_ignore_ascii_case(&name))
        {
            *existing = (name, row.value.clone());
        } else {
            headers.push((name, row.value.clone()));
        }
    }

    let multipart = request.body_mode == BodyMode::Multipart
        && request.method.has_body()
        && !request.body.trim().is_empty();
    let body = if !multipart && request.method.has_body() && !request.body.trim().is_empty() {
        let has_content_type = headers
            .iter()
            .any(|(key, _)| key.eq_ignore_ascii_case("Content-Type"));
        if !has_content_type {
            headers.push(("Content-Type".to_string(), "application/json".to_string()));
        }
        Some(request.body.as_str())
    } else {
        None
    };
    if multipart {
        headers.retain(|(key, _)| !key.eq_ignore_ascii_case("Content-Type"));
    }

    let mut parts = vec![
        format!("curl -X {}", request.method.as_str()),
        shell_quote(url_text),
    ];
    for (name, value) in &headers {
        parts.push(format!("-H {}", shell_quote(&format!("{name}: {value}"))));
    }
    if multipart {
        for line in request.body.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            parts.push(format!("-F {}", shell_quote(line)));
        }
    } else if let Some(body) = body {
        parts.push(format!("--data-raw {}", shell_quote(body)));
    }

    let mut output = String::new();
    output.push_str(&parts[0]);
    output.push(' ');
    output.push_str(&parts[1]);
    for part in &parts[2..] {
        output.push_str(" \\\n  ");
        output.push_str(part);
    }
    output.push('\n');
    Ok(output)
}

fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

fn take_value(
    tokens: &[String],
    index: &mut usize,
    inline: Option<&str>,
    flag: &str,
) -> Result<String, String> {
    if let Some(value) = inline {
        return Ok(value.to_string());
    }
    *index += 1;
    tokens
        .get(*index)
        .cloned()
        .ok_or_else(|| format!("{flag} membutuhkan nilai"))
}

fn short_value(
    chars: &[char],
    position: usize,
    tokens: &[String],
    index: &mut usize,
) -> Result<String, String> {
    let rest: String = chars[position + 1..].iter().collect();
    if !rest.is_empty() {
        return Ok(rest);
    }
    *index += 1;
    tokens
        .get(*index)
        .cloned()
        .ok_or_else(|| format!("-{} membutuhkan nilai", chars[position]))
}

fn parse_method(value: &str) -> Result<Method, String> {
    match value.to_ascii_uppercase().as_str() {
        "GET" => Ok(Method::Get),
        "POST" => Ok(Method::Post),
        "PUT" => Ok(Method::Put),
        "PATCH" => Ok(Method::Patch),
        "DELETE" => Ok(Method::Delete),
        "HEAD" => Ok(Method::Head),
        "OPTIONS" => Ok(Method::Options),
        other => Err(format!("Method {other} belum didukung")),
    }
}

fn parse_header(raw: &str) -> Result<Row, String> {
    let Some((key, value)) = raw.split_once(':') else {
        return Err(format!("Header tidak valid: {raw}"));
    };
    let key = key.trim();
    if key.is_empty() {
        return Err("Nama header kosong".to_string());
    }
    Ok(Row {
        key: key.to_string(),
        value: value.trim().to_string(),
        enabled: true,
    })
}

fn reject_file_reference(value: &str) -> Result<(), String> {
    if value.starts_with('@') {
        Err("Data dari file (@...) belum didukung".to_string())
    } else {
        Ok(())
    }
}

fn ensure_header(headers: &mut Vec<Row>, key: &str, value: &str) {
    let exists = headers
        .iter()
        .any(|row| row.enabled && row.key.eq_ignore_ascii_case(key));
    if !exists {
        headers.push(Row {
            key: key.to_string(),
            value: value.to_string(),
            enabled: true,
        });
    }
}

fn parse_query(raw: &str) -> Vec<Row> {
    raw.split('&')
        .filter(|part| !part.is_empty())
        .filter_map(|part| {
            let (key, value) = part.split_once('=').unwrap_or((part, ""));
            if key.is_empty() {
                return None;
            }
            Some(Row {
                key: key.to_string(),
                value: value.to_string(),
                enabled: true,
            })
        })
        .collect()
}

pub(crate) fn base64(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = chunk.get(1).copied().unwrap_or(0) as u32;
        let b2 = chunk.get(2).copied().unwrap_or(0) as u32;
        let value = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((value >> 18) & 63) as usize] as char);
        out.push(TABLE[((value >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            TABLE[((value >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            TABLE[(value & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

pub(crate) fn base64_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u32;
    for byte in input.bytes() {
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return None,
        } as u32;
        buffer = (buffer << 6) | value;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
            buffer &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn tokenize(input: &str) -> Result<Vec<String>, String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_token = false;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '\\' => match chars.peek() {
                Some('\n') => {
                    chars.next();
                }
                Some('\r') => {
                    chars.next();
                    if chars.peek() == Some(&'\n') {
                        chars.next();
                    }
                }
                Some(_) => {
                    if let Some(next) = chars.next() {
                        current.push(next);
                        in_token = true;
                    }
                }
                None => current.push('\\'),
            },
            '\'' => {
                in_token = true;
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '\'' {
                        closed = true;
                        break;
                    }
                    current.push(next);
                }
                if !closed {
                    return Err("Kutip tunggal tidak ditutup".to_string());
                }
            }
            '"' => {
                in_token = true;
                let mut closed = false;
                while let Some(next) = chars.next() {
                    match next {
                        '"' => {
                            closed = true;
                            break;
                        }
                        '\\' => {
                            if let Some(escaped) = chars.next() {
                                current.push(escaped);
                            }
                        }
                        _ => current.push(next),
                    }
                }
                if !closed {
                    return Err("Kutip ganda tidak ditutup".to_string());
                }
            }
            value if value.is_whitespace() => {
                if in_token {
                    tokens.push(std::mem::take(&mut current));
                    in_token = false;
                }
            }
            value => {
                current.push(value);
                in_token = true;
            }
        }
    }

    if in_token {
        tokens.push(current);
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn header<'a>(request: &'a ImportedRequest, name: &str) -> Option<&'a str> {
        request
            .headers
            .iter()
            .find(|row| row.key.eq_ignore_ascii_case(name))
            .map(|row| row.value.as_str())
    }

    fn export_row(key: &str, value: &str) -> Row {
        Row {
            key: key.to_string(),
            value: value.to_string(),
            enabled: true,
        }
    }

    #[test]
    fn exports_get_with_params() {
        let request = RequestSpec {
            method: Method::Get,
            url: "https://example.com/a?x=1".to_string(),
            params: vec![export_row("q", "a b")],
            headers: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::Raw,
            timeout_secs: 30,
        };
        assert_eq!(
            export(&request).unwrap(),
            "curl -X GET 'https://example.com/a?x=1&q=a+b'\n"
        );
    }

    #[test]
    fn exports_post_with_headers_and_multiline_body() {
        let body = "{\n  \"a\": 1\n}";
        let request = RequestSpec {
            method: Method::Post,
            url: "https://example.com".to_string(),
            params: Vec::new(),
            headers: vec![export_row("Accept", "application/json")],
            body: body.to_string(),
            body_mode: BodyMode::Raw,
            timeout_secs: 30,
        };
        let output = export(&request).unwrap();
        assert!(output.starts_with("curl -X POST 'https://example.com'"));
        assert!(output.contains("-H 'Accept: application/json'"));
        assert!(output.contains("-H 'Content-Type: application/json'"));
        assert!(output.contains(&format!("--data-raw '{body}'")));
    }

    #[test]
    fn exports_escape_single_quotes() {
        let request = RequestSpec {
            method: Method::Post,
            url: "https://example.com".to_string(),
            params: Vec::new(),
            headers: vec![export_row("X-Test", "it's")],
            body: "it's".to_string(),
            body_mode: BodyMode::Raw,
            timeout_secs: 30,
        };
        let output = export(&request).unwrap();
        assert!(output.contains("-H 'X-Test: it'\\''s'"));
        assert!(output.contains("--data-raw 'it'\\''s'"));
    }

    #[test]
    fn export_rejects_empty_url() {
        let request = RequestSpec {
            method: Method::Get,
            url: "  ".to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::Raw,
            timeout_secs: 30,
        };
        assert!(export(&request).unwrap_err().contains("URL kosong"));
    }

    #[test]
    fn imports_simple_get() {
        let request = parse("curl https://api.example.com/users").unwrap();
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.url, "https://api.example.com/users");
        assert!(request.body.is_empty());
        assert!(request.params.is_empty());
    }

    #[test]
    fn imports_head_with_short_flag() {
        let request = parse("curl -I https://api.example.com/status").unwrap();
        assert_eq!(request.method, Method::Head);
        assert_eq!(request.url, "https://api.example.com/status");
        assert!(request.body.is_empty());
    }

    #[test]
    fn imports_options_and_exports_head() {
        let request = parse("curl -X OPTIONS https://api.example.com/items").unwrap();
        assert_eq!(request.method, Method::Options);

        let spec = RequestSpec {
            method: Method::Head,
            url: "https://api.example.com/status".to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: "ignored".to_string(),
            body_mode: BodyMode::Raw,
            timeout_secs: 30,
        };
        assert_eq!(
            export(&spec).unwrap(),
            "curl -X HEAD 'https://api.example.com/status'\n"
        );
    }

    #[test]
    fn rejects_head_flag_with_conflicting_method() {
        let error = parse("curl -I -X POST https://api.example.com").unwrap_err();
        assert!(error.contains("tidak bisa digabung"));
    }

    #[test]
    fn imports_post_with_headers_and_json_data() {
        let request = parse(
            r#"curl -X POST https://api.example.com/users -H 'Content-Type: application/json' -d '{"name":"Ada"}'"#,
        )
        .unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(header(&request, "content-type"), Some("application/json"));
        assert_eq!(request.body, r#"{"name":"Ada"}"#);
    }

    #[test]
    fn json_flag_sets_body_and_content_type() {
        let request = parse(r#"curl --json '{"a":1}' https://api.example.com"#).unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(header(&request, "content-type"), Some("application/json"));
        assert_eq!(request.body, r#"{"a":1}"#);
    }

    #[test]
    fn multiple_data_parts_join_with_ampersand() {
        let request = parse("curl https://api.example.com -d a=1 -d b=2").unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.body, "a=1&b=2");
        assert_eq!(
            header(&request, "content-type"),
            Some("application/x-www-form-urlencoded")
        );
    }

    #[test]
    fn get_mode_moves_data_into_params() {
        let request =
            parse("curl -G https://api.example.com/search -d 'q=hello world' -d page=2").unwrap();
        assert_eq!(request.method, Method::Get);
        assert!(request.body.is_empty());
        assert_eq!(request.params.len(), 2);
        assert_eq!(request.params[0].key, "q");
        assert_eq!(request.params[0].value, "hello world");
        assert_eq!(request.params[1].key, "page");
    }

    #[test]
    fn supports_quotes_escapes_and_combined_flags() {
        let request = parse(
            r#"curl -sS -XPOST "https://api.example.com" -H "X-Test: a \"b\"" -d '{"name":"Ada Lovelace"}'"#,
        )
        .unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(header(&request, "x-test"), Some("a \"b\""));
        assert_eq!(request.body, r#"{"name":"Ada Lovelace"}"#);
    }

    #[test]
    fn basic_auth_is_encoded() {
        let request = parse("curl -u user:pass https://api.example.com").unwrap();
        assert_eq!(
            header(&request, "authorization"),
            Some("Basic dXNlcjpwYXNz")
        );
    }

    #[test]
    fn missing_scheme_gets_http_prefix() {
        let request = parse("curl localhost:3000/health").unwrap();
        assert_eq!(request.url, "http://localhost:3000/health");
    }

    #[test]
    fn imports_multipart_text_and_file_parts() {
        let request =
            parse("curl -F name=Ada -F 'avatar=@/tmp/avatar.png;type=image/png' https://x.test")
                .unwrap();
        assert_eq!(request.method, Method::Post);
        assert_eq!(request.body_mode, BodyMode::Multipart);
        assert_eq!(request.body, "name=Ada\navatar=@/tmp/avatar.png");
        assert!(
            !request
                .headers
                .iter()
                .any(|row| row.key.eq_ignore_ascii_case("Content-Type"))
        );
    }

    #[test]
    fn imports_upload_file_as_multipart_put() {
        let request = parse("curl -T /tmp/report.pdf https://x.test/upload").unwrap();
        assert_eq!(request.method, Method::Put);
        assert_eq!(request.body_mode, BodyMode::Multipart);
        assert_eq!(request.body, "file=@/tmp/report.pdf");
    }

    #[test]
    fn rejects_file_data_reference() {
        assert!(
            parse("curl -d @body.json https://x.test")
                .unwrap_err()
                .contains("file")
        );
    }

    #[test]
    fn exports_multipart_with_form_flags() {
        let spec = RequestSpec {
            method: Method::Post,
            url: "https://x.test/upload".to_string(),
            params: Vec::new(),
            headers: vec![export_row("Content-Type", "multipart/form-data")],
            body: "name=Ada\nfile=@/tmp/a.txt".to_string(),
            body_mode: BodyMode::Multipart,
            timeout_secs: 30,
        };
        let output = export(&spec).unwrap();
        assert!(output.contains("-F 'name=Ada'"));
        assert!(output.contains("-F 'file=@/tmp/a.txt'"));
        assert!(!output.contains("--data-raw"));
        assert!(!output.contains("Content-Type"));
    }

    #[test]
    fn rejects_unsupported_method() {
        assert!(
            parse("curl -X TRACE https://x.test")
                .unwrap_err()
                .contains("TRACE")
        );
    }

    #[test]
    fn rejects_get_with_body() {
        let error = parse("curl -X GET -d a=1 https://x.test").unwrap_err();
        assert!(error.contains("GET dengan body"));
    }

    #[test]
    fn imports_httpbin_multiline_json_body() {
        let command = "curl -X POST \"https://httpbin.org\" \\\n  -H \"Content-Type: application/json\" \\\n  -H \"Accept: application/json\" \\\n  -H \"Authorization: Bearer my-test-token-123\" \\\n  -H \"X-Custom-Header: custom-value\" \\\n  -d '{\n    \"userId\": 42,\n    \"title\": \"Sample Request\",\n    \"active\": true\n  }'";
        let request = parse(command).unwrap();

        assert_eq!(request.method, Method::Post);
        assert_eq!(request.url, "https://httpbin.org");
        assert_eq!(request.headers.len(), 4);
        assert_eq!(header(&request, "content-type"), Some("application/json"));
        assert_eq!(header(&request, "accept"), Some("application/json"));
        assert_eq!(
            header(&request, "authorization"),
            Some("Bearer my-test-token-123")
        );
        assert_eq!(header(&request, "x-custom-header"), Some("custom-value"));
        assert_eq!(
            request.body,
            "{\n    \"userId\": 42,\n    \"title\": \"Sample Request\",\n    \"active\": true\n  }"
        );
    }

    #[test]
    fn imports_multiline_put_command_with_continuations() {
        let command = "curl -X PUT https://typicode.com \\\n  -H \"Content-Type: application/json\" \\\n  -d '{\"id\": 1, \"title\": \"Updated Title\", \"body\": \"New body\", \"userId\": 1}'";
        let request = parse(command).unwrap();
        assert_eq!(request.method, Method::Put);
        assert_eq!(request.url, "https://typicode.com");
        assert_eq!(header(&request, "content-type"), Some("application/json"));
        assert_eq!(
            request.body,
            r#"{"id": 1, "title": "Updated Title", "body": "New body", "userId": 1}"#
        );
    }

    #[test]
    fn tokenizer_handles_line_continuations() {
        let request = parse("curl \\\n  -H 'X-Test: one' \\\n  https://x.test").unwrap();
        assert_eq!(header(&request, "x-test"), Some("one"));
        assert_eq!(request.url, "https://x.test");
    }
}
