use crate::model::{Method, Row};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportedRequest {
    pub method: Method,
    pub url: String,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: String,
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
    let mut json_body = None;
    let mut get_mode = false;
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
                "form" => return Err("Import multipart (-F) belum didukung".to_string()),
                "head" => return Err("Method HEAD belum didukung".to_string()),
                "upload-file" => return Err("Upload file (-T) belum didukung".to_string()),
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
                    'F' => return Err("Import multipart (-F) belum didukung".to_string()),
                    'I' => return Err("Method HEAD belum didukung".to_string()),
                    'T' => return Err("Upload file (-T) belum didukung".to_string()),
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

    let method = match method {
        Some(method) => method,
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
    })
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

fn base64(input: &[u8]) -> String {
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

    #[test]
    fn imports_simple_get() {
        let request = parse("curl https://api.example.com/users").unwrap();
        assert_eq!(request.method, Method::Get);
        assert_eq!(request.url, "https://api.example.com/users");
        assert!(request.body.is_empty());
        assert!(request.params.is_empty());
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
    fn rejects_multipart_and_file_data() {
        assert!(
            parse("curl -F a=b https://x.test")
                .unwrap_err()
                .contains("multipart")
        );
        assert!(
            parse("curl -d @body.json https://x.test")
                .unwrap_err()
                .contains("file")
        );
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
