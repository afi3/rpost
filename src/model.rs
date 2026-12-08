use std::fmt;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

pub const DEFAULT_GROUP: &str = "General";
pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const DEFAULT_HISTORY_LIMIT: usize = 100;
pub const MAX_HISTORY_LIMIT: usize = 1000;
pub const MAX_TIMEOUT_SECS: u64 = 3600;

fn default_timeout_secs() -> u64 {
    DEFAULT_TIMEOUT_SECS
}

fn default_history_limit() -> usize {
    DEFAULT_HISTORY_LIMIT
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
    #[serde(default = "default_history_limit")]
    pub history_limit: usize,
    #[serde(default = "default_true")]
    pub highlight_json: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            timeout_secs: DEFAULT_TIMEOUT_SECS,
            history_limit: DEFAULT_HISTORY_LIMIT,
            highlight_json: true,
        }
    }
}

impl Settings {
    pub fn sanitized(mut self) -> Self {
        self.timeout_secs = self.timeout_secs.clamp(1, MAX_TIMEOUT_SECS);
        self.history_limit = self.history_limit.clamp(1, MAX_HISTORY_LIMIT);
        self
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "UPPERCASE")]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
    Patch,
    Delete,
    Head,
    Options,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
            Self::Head => "HEAD",
            Self::Options => "OPTIONS",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Get => Self::Post,
            Self::Post => Self::Put,
            Self::Put => Self::Patch,
            Self::Patch => Self::Delete,
            Self::Delete => Self::Head,
            Self::Head => Self::Options,
            Self::Options => Self::Get,
        }
    }

    pub fn has_body(self) -> bool {
        matches!(self, Self::Post | Self::Put | Self::Patch)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum BodyMode {
    #[default]
    Raw,
    Multipart,
}

impl BodyMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Raw => "Raw",
            Self::Multipart => "Multipart",
        }
    }
}

impl fmt::Display for Method {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Row {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub value: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl Default for Row {
    fn default() -> Self {
        Self {
            key: String::new(),
            value: String::new(),
            enabled: true,
        }
    }
}

fn default_true() -> bool {
    true
}

pub fn default_group() -> String {
    DEFAULT_GROUP.to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    #[serde(default = "default_group")]
    pub group: String,
    pub method: Method,
    pub url: String,
    #[serde(default)]
    pub params: Vec<Row>,
    #[serde(default)]
    pub headers: Vec<Row>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub body_mode: BodyMode,
    #[serde(default)]
    pub updated_at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Sidebar,
    Method,
    Url,
    Sections,
    RequestContent,
    Response,
}

impl Focus {
    pub fn next(self) -> Self {
        match self {
            Self::Sidebar => Self::Method,
            Self::Method => Self::Url,
            Self::Url => Self::Sections,
            Self::Sections => Self::RequestContent,
            Self::RequestContent => Self::Response,
            Self::Response => Self::Sidebar,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Sidebar => Self::Response,
            Self::Method => Self::Sidebar,
            Self::Url => Self::Method,
            Self::Sections => Self::Url,
            Self::RequestContent => Self::Sections,
            Self::Response => Self::RequestContent,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RequestSection {
    #[default]
    Params,
    Headers,
    Body,
}

impl RequestSection {
    pub fn index(self) -> usize {
        match self {
            Self::Params => 0,
            Self::Headers => 1,
            Self::Body => 2,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Params => Self::Headers,
            Self::Headers => Self::Body,
            Self::Body => Self::Params,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Params => Self::Body,
            Self::Headers => Self::Params,
            Self::Body => Self::Headers,
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Self::Params => "Params",
            Self::Headers => "Headers",
            Self::Body => "Body",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Key,
    Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditTarget {
    Url,
    ParamCell { row: usize, col: Col },
    HeaderCell { row: usize, col: Col },
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneMode {
    Normal,
    Editing(EditTarget),
    Loading,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfirmKind {
    DeleteCollection(usize),
    OverwriteCollection(String),
    DeleteGroup(String),
    ClearHistory,
    ClosePane(u64),
    CloseOtherTabs,
    Quit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveField {
    Name,
    Group,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusLevel {
    Info,
    Success,
    Error,
}

#[derive(Debug, Clone)]
pub struct StatusMessage {
    pub text: String,
    pub level: StatusLevel,
    pub expires_at: Option<Instant>,
}

impl StatusMessage {
    const TTL: Duration = Duration::from_secs(3);

    pub fn info(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Info,
            expires_at: Some(Instant::now() + Self::TTL),
        }
    }

    pub fn success(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Success,
            expires_at: Some(Instant::now() + Self::TTL),
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            level: StatusLevel::Error,
            expires_at: None,
        }
    }

    pub fn is_expired(&self) -> bool {
        self.expires_at.is_some_and(|at| Instant::now() >= at)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResponseView {
    #[default]
    Body,
    Headers,
}

impl ResponseView {
    pub fn index(self) -> usize {
        match self {
            Self::Body => 0,
            Self::Headers => 1,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct ResponseData {
    pub status: Option<u16>,
    pub duration_ms: u128,
    pub size_bytes: usize,
    pub truncated: bool,
    pub rendered: String,
    pub raw_body: Vec<u8>,
    pub is_json: bool,
    pub is_binary: bool,
    pub headers: Vec<(String, String)>,
    pub error: Option<String>,
}

impl ResponseData {
    pub fn headers_text(&self) -> String {
        self.headers
            .iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: u64,
    pub timestamp: u64,
    pub method: Method,
    pub url: String,
    #[serde(default)]
    pub params: Vec<Row>,
    #[serde(default)]
    pub headers: Vec<Row>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub body_mode: BodyMode,
    #[serde(default)]
    pub status: Option<u16>,
    #[serde(default)]
    pub duration_ms: Option<u128>,
    #[serde(default)]
    pub error: Option<String>,
}

pub fn format_age(timestamp: u64, now: u64) -> String {
    let seconds = now.saturating_sub(timestamp) / 1000;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m", seconds / 60)
    } else if seconds < 86_400 {
        format!("{}h", seconds / 3600)
    } else {
        format!("{}d", seconds / 86_400)
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn method_cycles_through_all_variants() {
        let expected = [
            Method::Get,
            Method::Post,
            Method::Put,
            Method::Patch,
            Method::Delete,
            Method::Head,
            Method::Options,
        ];
        let mut method = Method::Get;
        let mut seen = Vec::new();
        for _ in 0..expected.len() {
            seen.push(method);
            method = method.next();
        }
        assert_eq!(seen, expected);
        assert_eq!(method, Method::Get);
    }

    #[test]
    fn format_age_uses_compact_units() {
        let now = 1_000_000_000;
        assert_eq!(format_age(now, now), "0s");
        assert_eq!(format_age(now - 12_000, now), "12s");
        assert_eq!(format_age(now - 180_000, now), "3m");
        assert_eq!(format_age(now - 7_200_000, now), "2h");
        assert_eq!(format_age(now - 172_800_000, now), "2d");
        assert_eq!(format_age(now + 1_000, now), "0s");
    }

    #[test]
    fn focus_cycles_forward_and_back() {
        let mut focus = Focus::Sidebar;
        for _ in 0..6 {
            focus = focus.next();
        }
        assert_eq!(focus, Focus::Sidebar);
        for _ in 0..6 {
            focus = focus.prev();
        }
        assert_eq!(focus, Focus::Sidebar);
    }

    #[test]
    fn sections_cycle_both_directions() {
        assert_eq!(RequestSection::Params.next(), RequestSection::Headers);
        assert_eq!(RequestSection::Params.prev(), RequestSection::Body);
        assert_eq!(RequestSection::Body.next(), RequestSection::Params);
    }

    #[test]
    fn status_ttl_expires() {
        let message = StatusMessage::info("ok");
        assert!(!message.is_expired());
        let error = StatusMessage::error("bad");
        assert!(!error.is_expired());
        let expired = StatusMessage {
            text: "old".to_string(),
            level: StatusLevel::Info,
            expires_at: Some(Instant::now() - Duration::from_secs(1)),
        };
        assert!(expired.is_expired());
    }
}
