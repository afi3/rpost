use std::path::Path;

use anyhow::{Context, Result, anyhow};
use serde_json::Value;

use crate::curl::base64;
use crate::model::{BodyMode, Collection, DEFAULT_GROUP, Method, Row, now_ms};

#[derive(Debug)]
pub struct ImportedPostman {
    pub collections: Vec<Collection>,
    pub groups: Vec<String>,
    pub skipped: usize,
}

pub fn import_file(path: &Path) -> Result<ImportedPostman> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("gagal membaca {}", path.display()))?;
    parse(&text)
}

pub fn parse(input: &str) -> Result<ImportedPostman> {
    let root: Value = serde_json::from_str(input).context("JSON Postman tidak valid")?;
    let items = root
        .get("item")
        .and_then(Value::as_array)
        .ok_or_else(|| anyhow!("bukan Postman Collection (field 'item' tidak ditemukan)"))?;

    let mut output = ImportedPostman {
        collections: Vec::new(),
        groups: Vec::new(),
        skipped: 0,
    };
    walk_items(items, "", &mut output);
    Ok(output)
}

fn walk_items(items: &[Value], prefix: &str, output: &mut ImportedPostman) {
    for item in items {
        let name = item
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Untitled")
            .trim();
        if let Some(children) = item.get("item").and_then(Value::as_array) {
            let group = if prefix.is_empty() {
                name.to_string()
            } else {
                format!("{prefix} / {name}")
            };
            if !group.is_empty() {
                output.groups.push(group.clone());
                walk_items(children, &group, output);
            }
            continue;
        }
        let Some(request) = item.get("request") else {
            output.skipped += 1;
            continue;
        };
        match convert_request(name, request, prefix) {
            Some(collection) => {
                if !output.groups.contains(&collection.group) {
                    output.groups.push(collection.group.clone());
                }
                output.collections.push(collection);
            }
            None => output.skipped += 1,
        }
    }
}

fn convert_request(name: &str, request: &Value, prefix: &str) -> Option<Collection> {
    let method = request
        .get("method")
        .and_then(Value::as_str)
        .and_then(parse_method)
        .unwrap_or(Method::Get);
    let (url, mut params) = request
        .get("url")
        .map(parse_url)
        .unwrap_or_else(|| (String::new(), Vec::new()));
    if url.trim().is_empty() {
        return None;
    }

    let mut headers = request
        .get("header")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter(|row| {
                    !row.get("disabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
                .filter_map(|row| {
                    let key = row.get("key").and_then(Value::as_str)?.trim();
                    if key.is_empty() {
                        return None;
                    }
                    Some(Row {
                        key: key.to_string(),
                        value: row
                            .get("value")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        enabled: true,
                    })
                })
                .collect()
        })
        .unwrap_or_default();

    let (body_mode, body) = parse_body(request.get("body"));
    apply_auth(request.get("auth"), &mut headers, &mut params);

    let group = if prefix.is_empty() {
        DEFAULT_GROUP.to_string()
    } else {
        prefix.to_string()
    };
    Some(Collection {
        name: if name.trim().is_empty() {
            "Imported request".to_string()
        } else {
            name.trim().to_string()
        },
        group,
        method,
        url,
        params,
        headers,
        body,
        body_mode,
        updated_at: now_ms(),
    })
}

fn parse_method(value: &str) -> Option<Method> {
    match value.to_ascii_uppercase().as_str() {
        "GET" => Some(Method::Get),
        "POST" => Some(Method::Post),
        "PUT" => Some(Method::Put),
        "PATCH" => Some(Method::Patch),
        "DELETE" => Some(Method::Delete),
        "HEAD" => Some(Method::Head),
        "OPTIONS" => Some(Method::Options),
        _ => None,
    }
}

fn parse_url(value: &Value) -> (String, Vec<Row>) {
    let raw = value
        .as_str()
        .or_else(|| value.get("raw").and_then(Value::as_str))
        .unwrap_or_default()
        .trim()
        .to_string();
    let mut params = Vec::new();

    if let Some(query) = value.get("query").and_then(Value::as_array) {
        for row in query {
            if row
                .get("disabled")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                continue;
            }
            let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
            if key.is_empty() {
                continue;
            }
            params.push(Row {
                key: key.to_string(),
                value: row
                    .get("value")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                enabled: true,
            });
        }
    }

    let mut base = raw.split('?').next().unwrap_or_default().to_string();
    if base.is_empty() {
        let protocol = value
            .get("protocol")
            .and_then(Value::as_str)
            .unwrap_or("https");
        let host = value
            .get("host")
            .map(|host| {
                host.as_array()
                    .map(|parts| {
                        parts
                            .iter()
                            .filter_map(Value::as_str)
                            .collect::<Vec<_>>()
                            .join(".")
                    })
                    .unwrap_or_else(|| host.as_str().unwrap_or_default().to_string())
            })
            .unwrap_or_default();
        let path = value
            .get("path")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<_>>()
                    .join("/")
            })
            .unwrap_or_default();
        if !host.is_empty() {
            base = if path.is_empty() {
                format!("{protocol}://{host}")
            } else {
                format!("{protocol}://{host}/{path}")
            };
        }
    }

    if params.is_empty()
        && let Some(query) = raw.split_once('?').map(|(_, query)| query)
    {
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if !key.is_empty() {
                params.push(Row {
                    key: decode_component(key),
                    value: decode_component(value),
                    enabled: true,
                });
            }
        }
    }

    (base, params)
}

fn decode_component(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut bytes = Vec::new();
    let mut chars = value.as_bytes().iter().copied();
    while let Some(byte) = chars.next() {
        if byte == b'%' {
            let high = chars.next().and_then(hex);
            let low = chars.next().and_then(hex);
            if let (Some(high), Some(low)) = (high, low) {
                bytes.push(high * 16 + low);
            } else {
                bytes.extend_from_slice(b"%");
            }
        } else if byte == b'+' {
            bytes.push(b' ');
        } else {
            bytes.push(byte);
        }
    }
    output.push_str(&String::from_utf8_lossy(&bytes));
    output
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

fn parse_body(body: Option<&Value>) -> (BodyMode, String) {
    let Some(body) = body else {
        return (BodyMode::Raw, String::new());
    };
    match body.get("mode").and_then(Value::as_str) {
        Some("raw") => (
            BodyMode::Raw,
            body.get("raw")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        ),
        Some("formdata") => {
            let mut lines = Vec::new();
            if let Some(rows) = body.get("formdata").and_then(Value::as_array) {
                for row in rows {
                    if row
                        .get("disabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
                    if key.is_empty() {
                        continue;
                    }
                    let is_file = row.get("type").and_then(Value::as_str) == Some("file");
                    let source = row
                        .get("src")
                        .and_then(Value::as_str)
                        .or_else(|| row.get("value").and_then(Value::as_str))
                        .unwrap_or_default();
                    if is_file {
                        lines.push(format!("{key}=@{source}"));
                    } else {
                        lines.push(format!("{key}={source}"));
                    }
                }
            }
            (BodyMode::Multipart, lines.join("\n"))
        }
        Some("urlencoded") => {
            let mut pairs = Vec::new();
            if let Some(rows) = body.get("urlencoded").and_then(Value::as_array) {
                for row in rows {
                    if row
                        .get("disabled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                    {
                        continue;
                    }
                    let key = row.get("key").and_then(Value::as_str).unwrap_or_default();
                    if key.is_empty() {
                        continue;
                    }
                    pairs.push(format!(
                        "{}={}",
                        key,
                        row.get("value").and_then(Value::as_str).unwrap_or_default()
                    ));
                }
            }
            (BodyMode::Raw, pairs.join("&"))
        }
        _ => (BodyMode::Raw, String::new()),
    }
}

fn apply_auth(auth: Option<&Value>, headers: &mut Vec<Row>, params: &mut Vec<Row>) {
    let Some(auth) = auth else {
        return;
    };
    let Some(kind) = auth.get("type").and_then(Value::as_str) else {
        return;
    };
    match kind {
        "basic" => {
            let username = auth_value(auth, "basic", "username").unwrap_or_default();
            let password = auth_value(auth, "basic", "password").unwrap_or_default();
            headers.retain(|row| !row.key.eq_ignore_ascii_case("Authorization"));
            headers.push(Row {
                key: "Authorization".to_string(),
                value: format!(
                    "Basic {}",
                    base64(format!("{username}:{password}").as_bytes())
                ),
                enabled: true,
            });
        }
        "bearer" => {
            let token = auth_value(auth, "bearer", "token").unwrap_or_default();
            if token.is_empty() {
                return;
            }
            headers.retain(|row| !row.key.eq_ignore_ascii_case("Authorization"));
            headers.push(Row {
                key: "Authorization".to_string(),
                value: format!("Bearer {token}"),
                enabled: true,
            });
        }
        "apikey" => {
            let key = auth_value(auth, "apikey", "key").unwrap_or_default();
            let value = auth_value(auth, "apikey", "value").unwrap_or_default();
            let location = auth_value(auth, "apikey", "in").unwrap_or_default();
            if key.is_empty() {
                return;
            }
            if location.eq_ignore_ascii_case("query") {
                params.push(Row {
                    key,
                    value,
                    enabled: true,
                });
            } else {
                headers.push(Row {
                    key,
                    value,
                    enabled: true,
                });
            }
        }
        _ => {}
    }
}

fn auth_value(auth: &Value, kind: &str, key: &str) -> Option<String> {
    auth.get(kind)?
        .as_array()?
        .iter()
        .find(|entry| entry.get("key").and_then(Value::as_str) == Some(key))?
        .get("value")?
        .as_str()
        .map(str::to_string)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
      "info": {"name": "Demo", "schema": "https://schema.getpostman.com/json/collection/v2.1.0/collection.json"},
      "item": [
        {
          "name": "Users",
          "item": [
            {
              "name": "Get users",
              "request": {
                "method": "GET",
                "url": {
                  "raw": "https://api.example.com/users?page=2",
                  "query": [{"key": "limit", "value": "10"}]
                },
                "header": [{"key": "Accept", "value": "application/json"}]
              }
            },
            {
              "name": "Create user",
              "request": {
                "method": "POST",
                "url": "https://api.example.com/users",
                "body": {"mode": "raw", "raw": "{\"name\":\"Ada\"}"},
                "auth": {"type": "bearer", "bearer": [{"key": "token", "value": "abc"}]}
              }
            }
          ]
        },
        {
          "name": "Upload",
          "request": {
            "method": "POST",
            "url": "https://api.example.com/upload",
            "body": {
              "mode": "formdata",
              "formdata": [
                {"key": "name", "value": "Ada"},
                {"key": "file", "type": "file", "src": "/tmp/a.txt"}
              ]
            }
          }
        }
      ]
    }"#;

    #[test]
    fn parses_folders_requests_auth_and_multipart() {
        let imported = parse(SAMPLE).unwrap();
        assert_eq!(
            imported.groups,
            vec!["Users".to_string(), "General".to_string()]
        );
        assert_eq!(imported.collections.len(), 3);
        assert_eq!(imported.skipped, 0);

        let get = &imported.collections[0];
        assert_eq!(get.name, "Get users");
        assert_eq!(get.group, "Users");
        assert_eq!(get.method, Method::Get);
        assert_eq!(get.url, "https://api.example.com/users");
        assert_eq!(get.params.len(), 1);
        assert_eq!(get.params[0].key, "limit");
        assert_eq!(get.headers[0].key, "Accept");

        let create = &imported.collections[1];
        assert_eq!(create.body, r#"{"name":"Ada"}"#);
        assert!(
            create
                .headers
                .iter()
                .any(|row| row.key == "Authorization" && row.value == "Bearer abc")
        );

        let upload = &imported.collections[2];
        assert_eq!(upload.body_mode, BodyMode::Multipart);
        assert_eq!(upload.body, "name=Ada\nfile=@/tmp/a.txt");
        assert_eq!(upload.group, DEFAULT_GROUP);
    }

    #[test]
    fn rejects_non_postman_documents() {
        assert!(parse("{}").unwrap_err().to_string().contains("Postman"));
        assert!(parse("not json").is_err());
    }
}
