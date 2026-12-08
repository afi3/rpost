use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::model::{
    Collection, HistoryEntry, Method, RequestSection, Row, Settings, default_group, now_ms,
};

const FILE_NAME: &str = "collections.json";
const SESSION_FILE: &str = "session.json";
const HISTORY_FILE: &str = "history.json";
const SETTINGS_FILE: &str = "settings.json";
const VERSION: u32 = 1;
const SESSION_VERSION: u32 = 1;
const HISTORY_VERSION: u32 = 1;
const SETTINGS_VERSION: u32 = 1;

#[derive(Serialize)]
struct StoreRef<'a> {
    version: u32,
    groups: &'a [String],
    collections: &'a [Collection],
}

#[derive(Deserialize)]
struct RawStore {
    version: u32,
    #[serde(default)]
    groups: Vec<String>,
    #[serde(default)]
    collections: Vec<serde_json::Value>,
}

pub struct LoadedStore {
    pub groups: Vec<String>,
    pub collections: Vec<Collection>,
    pub warning: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionPane {
    #[serde(default)]
    pub method: Method,
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub params: Vec<Row>,
    #[serde(default)]
    pub headers: Vec<Row>,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub body_mode: crate::model::BodyMode,
    #[serde(default)]
    pub group: String,
    #[serde(default)]
    pub current_name: Option<String>,
    #[serde(default)]
    pub draft_title: Option<String>,
    #[serde(default)]
    pub section: RequestSection,
    #[serde(default)]
    pub dirty: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub version: u32,
    #[serde(default)]
    pub active_tab: usize,
    #[serde(default)]
    pub tabs: Vec<SessionPane>,
    #[serde(default)]
    pub expanded_groups: Option<Vec<String>>,
    #[serde(default)]
    pub group_filter: Option<String>,
    #[serde(default)]
    pub sidebar_query: String,
}

pub struct LoadedSession {
    pub session: Option<Session>,
    pub warning: Option<String>,
}

pub struct LoadedHistory {
    pub entries: Vec<HistoryEntry>,
    pub warning: Option<String>,
}

pub struct LoadedSettings {
    pub settings: Settings,
    pub warning: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct SettingsFile {
    version: u32,
    #[serde(flatten)]
    settings: Settings,
}

#[derive(Serialize, Deserialize)]
struct HistoryFile {
    version: u32,
    entries: Vec<HistoryEntry>,
}

pub fn session_path(store_path: &Path) -> PathBuf {
    store_path.with_file_name(SESSION_FILE)
}

pub fn history_path(store_path: &Path) -> PathBuf {
    store_path.with_file_name(HISTORY_FILE)
}

pub fn settings_path(store_path: &Path) -> PathBuf {
    store_path.with_file_name(SETTINGS_FILE)
}

pub fn load_settings(path: &Path) -> LoadedSettings {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return LoadedSettings {
                settings: Settings::default(),
                warning: None,
            };
        }
        Err(err) => {
            return LoadedSettings {
                settings: Settings::default(),
                warning: Some(format!("Gagal membaca {}: {err}", path.display())),
            };
        }
    };

    match serde_json::from_str::<SettingsFile>(&text) {
        Ok(file) if file.version == SETTINGS_VERSION => LoadedSettings {
            settings: file.settings,
            warning: None,
        },
        Ok(file) => {
            let warning = corrupt_settings(
                path,
                format!("Versi settings {} tidak didukung", file.version),
            );
            LoadedSettings {
                settings: Settings::default(),
                warning: Some(warning),
            }
        }
        Err(err) => {
            let warning = corrupt_settings(path, format!("File settings tidak valid: {err}"));
            LoadedSettings {
                settings: Settings::default(),
                warning: Some(warning),
            }
        }
    }
}

pub fn save_settings(path: &Path, settings: &Settings) -> Result<()> {
    let data = serde_json::to_vec_pretty(&SettingsFile {
        version: SETTINGS_VERSION,
        settings: settings.clone(),
    })
    .context("gagal serialisasi settings")?;
    write_atomic(path, &data)
}

pub fn load_history(path: &Path) -> LoadedHistory {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return LoadedHistory {
                entries: Vec::new(),
                warning: None,
            };
        }
        Err(err) => {
            return LoadedHistory {
                entries: Vec::new(),
                warning: Some(format!("Gagal membaca {}: {err}", path.display())),
            };
        }
    };

    match serde_json::from_str::<HistoryFile>(&text) {
        Ok(history) if history.version == HISTORY_VERSION => LoadedHistory {
            entries: history.entries,
            warning: None,
        },
        Ok(history) => {
            let warning = corrupt_history(
                path,
                format!("Versi history {} tidak didukung", history.version),
            );
            LoadedHistory {
                entries: Vec::new(),
                warning: Some(warning),
            }
        }
        Err(err) => {
            let warning = corrupt_history(path, format!("File history tidak valid: {err}"));
            LoadedHistory {
                entries: Vec::new(),
                warning: Some(warning),
            }
        }
    }
}

pub fn save_history(path: &Path, entries: &[HistoryEntry]) -> Result<()> {
    let data = serde_json::to_vec_pretty(&HistoryFile {
        version: HISTORY_VERSION,
        entries: entries.to_vec(),
    })
    .context("gagal serialisasi history")?;
    write_atomic(path, &data)
}

pub fn default_path() -> PathBuf {
    let rp_config = std::env::var("RP_CONFIG").ok();
    let xdg = std::env::var("XDG_CONFIG_HOME").ok();
    let home = std::env::var("HOME").ok();
    resolve_path(rp_config.as_deref(), xdg.as_deref(), home.as_deref())
}

pub fn resolve_path(rp_config: Option<&str>, xdg: Option<&str>, home: Option<&str>) -> PathBuf {
    if let Some(value) = rp_config.filter(|value| !value.is_empty()) {
        return PathBuf::from(value);
    }
    if let Some(value) = xdg.filter(|value| !value.is_empty()) {
        return PathBuf::from(value).join("rpost").join(FILE_NAME);
    }
    if let Some(value) = home.filter(|value| !value.is_empty()) {
        return PathBuf::from(value)
            .join(".config")
            .join("rpost")
            .join(FILE_NAME);
    }
    PathBuf::from(FILE_NAME)
}

pub fn load(path: &Path) -> LoadedStore {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return LoadedStore {
                groups: Vec::new(),
                collections: Vec::new(),
                warning: None,
            };
        }
        Err(err) => {
            return LoadedStore {
                groups: Vec::new(),
                collections: Vec::new(),
                warning: Some(format!("Gagal membaca {}: {err}", path.display())),
            };
        }
    };

    let raw = match serde_json::from_str::<RawStore>(&text) {
        Ok(raw) if raw.version == VERSION => raw,
        Ok(raw) => {
            return corrupt(
                path,
                format!("Versi koleksi {} tidak didukung", raw.version),
            );
        }
        Err(err) => return corrupt(path, format!("File koleksi tidak valid: {err}")),
    };

    let (collections, skipped) = decode(raw.collections);
    let groups = normalize_groups(raw.groups, &collections);
    let warning = (skipped > 0).then(|| format!("{skipped} koleksi dilewati karena tidak valid"));
    LoadedStore {
        groups,
        collections,
        warning,
    }
}

pub fn save(path: &Path, collections: &[Collection], groups: &[String]) -> Result<()> {
    let cleaned: Vec<Collection> = collections.iter().map(clean_collection).collect();
    let groups = normalize_groups(groups.to_vec(), &cleaned);
    let data = serde_json::to_vec_pretty(&StoreRef {
        version: VERSION,
        groups: &groups,
        collections: &cleaned,
    })
    .context("gagal serialisasi koleksi")?;
    write_atomic(path, &data)
}

pub fn save_session(path: &Path, session: &Session) -> Result<()> {
    let data = serde_json::to_vec_pretty(session).context("gagal serialisasi session")?;
    write_atomic(path, &data)
}

pub fn load_session(path: &Path) -> LoadedSession {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            return LoadedSession {
                session: None,
                warning: None,
            };
        }
        Err(err) => {
            return LoadedSession {
                session: None,
                warning: Some(format!("Gagal membaca {}: {err}", path.display())),
            };
        }
    };

    match serde_json::from_str::<Session>(&text) {
        Ok(session) if session.version == SESSION_VERSION => LoadedSession {
            session: Some(session),
            warning: None,
        },
        Ok(session) => {
            let warning = corrupt_session(
                path,
                format!("Versi session {} tidak didukung", session.version),
            );
            LoadedSession {
                session: None,
                warning: Some(warning),
            }
        }
        Err(err) => {
            let warning = corrupt_session(path, format!("File session tidak valid: {err}"));
            LoadedSession {
                session: None,
                warning: Some(warning),
            }
        }
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> Result<()> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .with_context(|| format!("gagal membuat direktori {}", parent.display()))?;
    }

    let tmp = tmp_path(path);
    let result = (|| -> Result<()> {
        let mut file =
            fs::File::create(&tmp).with_context(|| format!("gagal membuat {}", tmp.display()))?;
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path).with_context(|| {
            format!("gagal memindahkan {} ke {}", tmp.display(), path.display())
        })?;
        Ok(())
    })();

    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

fn corrupt_settings(path: &Path, reason: String) -> String {
    let backup = backup_path(path);
    match fs::rename(path, &backup) {
        Ok(()) => format!("{reason}; dibackup ke {}", backup.display()),
        Err(err) => format!("{reason}; gagal membuat backup: {err}"),
    }
}

fn corrupt_history(path: &Path, reason: String) -> String {
    let backup = backup_path(path);
    match fs::rename(path, &backup) {
        Ok(()) => format!("{reason}; dibackup ke {}", backup.display()),
        Err(err) => format!("{reason}; gagal membuat backup: {err}"),
    }
}

fn corrupt_session(path: &Path, reason: String) -> String {
    let backup = backup_path(path);
    match fs::rename(path, &backup) {
        Ok(()) => format!("{reason}; dibackup ke {}", backup.display()),
        Err(err) => format!("{reason}; gagal membuat backup: {err}"),
    }
}

fn corrupt(path: &Path, reason: String) -> LoadedStore {
    let backup = backup_path(path);
    let warning = match fs::rename(path, &backup) {
        Ok(()) => format!("{reason}; dibackup ke {}", backup.display()),
        Err(err) => format!("{reason}; gagal membuat backup: {err}"),
    };
    LoadedStore {
        groups: Vec::new(),
        collections: Vec::new(),
        warning: Some(warning),
    }
}

fn normalize_groups(mut groups: Vec<String>, collections: &[Collection]) -> Vec<String> {
    groups.extend(
        collections
            .iter()
            .map(|collection| collection.group.clone()),
    );
    groups.retain(|group| !group.trim().is_empty());
    for group in &mut groups {
        *group = group.trim().to_string();
    }
    let mut unique = Vec::new();
    for group in groups {
        if !unique.contains(&group) {
            unique.push(group);
        }
    }
    unique
}

fn decode(values: Vec<serde_json::Value>) -> (Vec<Collection>, usize) {
    let mut collections: Vec<Collection> = Vec::new();
    let mut skipped = 0;

    for value in values {
        match serde_json::from_value::<Collection>(value) {
            Ok(mut collection) => {
                collection.name = collection.name.trim().to_string();
                collection.group = collection.group.trim().to_string();
                if collection.group.is_empty() {
                    collection.group = default_group();
                }
                if collection.name.is_empty() {
                    skipped += 1;
                    continue;
                }
                if let Some(existing) = collections
                    .iter_mut()
                    .find(|item| item.name == collection.name)
                {
                    *existing = collection;
                } else {
                    collections.push(collection);
                }
            }
            Err(_) => skipped += 1,
        }
    }

    (collections, skipped)
}

fn clean_collection(collection: &Collection) -> Collection {
    let mut cleaned = collection.clone();
    cleaned.group = cleaned.group.trim().to_string();
    if cleaned.group.is_empty() {
        cleaned.group = default_group();
    }
    cleaned.params.retain(|row| !row.key.trim().is_empty());
    cleaned.headers.retain(|row| !row.key.trim().is_empty());
    cleaned
}

fn base_name(path: &Path) -> &str {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(FILE_NAME)
}

fn tmp_path(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.tmp", base_name(path)))
}

fn backup_path(path: &Path) -> PathBuf {
    path.with_file_name(format!("{}.corrupt-{}", base_name(path), now_ms()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BodyMode, Method, Row};

    fn temp_dir(tag: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "rpost-storage-{}-{}-{tag}",
            std::process::id(),
            now_ms()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn sample(name: &str) -> Collection {
        Collection {
            name: name.to_string(),
            group: "General".to_string(),
            method: Method::Post,
            url: "https://example.com/api".to_string(),
            params: vec![Row {
                key: "page".to_string(),
                value: "1".to_string(),
                enabled: true,
            }],
            headers: vec![Row {
                key: "Accept".to_string(),
                value: "application/json".to_string(),
                enabled: true,
            }],
            body: "{\"a\":1}".to_string(),
            body_mode: BodyMode::Raw,
            updated_at: 1,
        }
    }

    #[test]
    fn resolves_paths_in_precedence_order() {
        assert_eq!(
            resolve_path(Some("/tmp/rp.json"), Some("/xdg"), Some("/home")),
            PathBuf::from("/tmp/rp.json")
        );
        assert_eq!(
            resolve_path(Some(""), Some("/xdg"), Some("/home")),
            PathBuf::from("/xdg").join("rpost").join(FILE_NAME)
        );
        assert_eq!(
            resolve_path(None, None, Some("/home")),
            PathBuf::from("/home")
                .join(".config")
                .join("rpost")
                .join(FILE_NAME)
        );
        assert_eq!(resolve_path(None, None, None), PathBuf::from(FILE_NAME));
    }

    #[test]
    fn missing_file_loads_empty_without_warning() {
        let dir = temp_dir("missing");
        let loaded = load(&dir.join("nope.json"));
        assert!(loaded.collections.is_empty());
        assert!(loaded.warning.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn roundtrip_drops_empty_key_rows_and_leaves_no_tmp() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("collections.json");
        let mut collection = sample("one");
        collection.params.push(Row {
            key: "  ".to_string(),
            value: "ignored".to_string(),
            enabled: true,
        });
        collection.headers.push(Row {
            key: String::new(),
            value: "ignored".to_string(),
            enabled: true,
        });

        save(&path, &[collection], &[]).unwrap();
        assert!(!dir.join("collections.json.tmp").exists());

        let loaded = load(&path);
        assert!(loaded.warning.is_none());
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].name, "one");
        assert_eq!(loaded.collections[0].group, "General");
        assert!(loaded.groups.contains(&"General".to_string()));
        assert_eq!(loaded.collections[0].method, Method::Post);
        assert_eq!(loaded.collections[0].params.len(), 1);
        assert_eq!(loaded.collections[0].headers.len(), 1);
        assert_eq!(loaded.collections[0].body, "{\"a\":1}");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn corrupt_file_is_backed_up_and_replaced_with_empty_list() {
        let dir = temp_dir("corrupt");
        let path = dir.join("collections.json");
        fs::write(&path, "{not json").unwrap();

        let loaded = load(&path);
        assert!(loaded.collections.is_empty());
        let warning = loaded.warning.unwrap();
        assert!(warning.contains("dibackup"));

        let names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names
                .iter()
                .any(|name| name.starts_with("collections.json.corrupt-"))
        );
        assert!(!path.exists());

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn unsupported_version_is_treated_as_corrupt() {
        let dir = temp_dir("version");
        let path = dir.join("collections.json");
        fs::write(&path, r#"{"version":2,"collections":[]}"#).unwrap();

        let loaded = load(&path);
        assert!(loaded.collections.is_empty());
        assert!(loaded.warning.unwrap().contains("Versi koleksi 2"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn duplicate_names_last_wins_and_invalid_entries_are_skipped() {
        let dir = temp_dir("decode");
        let path = dir.join("collections.json");
        let data = serde_json::json!({
            "version": 1,
            "collections": [
                {"name": "same", "method": "GET", "url": "https://one.example"},
                {"name": "same", "method": "GET", "url": "https://two.example"},
                {"name": "bad", "method": "TRACE", "url": "https://three.example"},
                {"name": "  ", "method": "GET", "url": "https://four.example"}
            ]
        });
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();

        let loaded = load(&path);
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].url, "https://two.example");
        assert!(loaded.warning.unwrap().contains("2 koleksi dilewati"));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_collection_without_group_defaults_to_general() {
        let dir = temp_dir("legacy-group");
        let path = dir.join("collections.json");
        let data = serde_json::json!({
            "version": 1,
            "collections": [
                {"name": "legacy", "method": "GET", "url": "https://legacy.example"}
            ]
        });
        fs::write(&path, serde_json::to_vec(&data).unwrap()).unwrap();

        let loaded = load(&path);
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].group, "General");
        assert!(loaded.groups.contains(&"General".to_string()));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn empty_explicit_group_survives_roundtrip() {
        let dir = temp_dir("empty-group");
        let path = dir.join("collections.json");
        save(
            &path,
            &[sample("one")],
            &["General".to_string(), "Empty".to_string()],
        )
        .unwrap();

        let loaded = load(&path);
        assert!(loaded.groups.contains(&"Empty".to_string()));
        assert!(loaded.groups.contains(&"General".to_string()));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn save_creates_parent_directories() {
        let dir = temp_dir("nested");
        let path = dir.join("a").join("b").join("collections.json");
        save(&path, &[sample("nested")], &["General".to_string()]).unwrap();
        assert!(path.exists());
        let _ = fs::remove_dir_all(dir);
    }
    fn sample_session() -> Session {
        Session {
            version: 1,
            active_tab: 1,
            tabs: vec![
                SessionPane {
                    method: Method::Get,
                    url: "https://one.example".to_string(),
                    params: vec![Row {
                        key: "q".to_string(),
                        value: "rust".to_string(),
                        enabled: true,
                    }],
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    group: "Demo".to_string(),
                    current_name: Some("One".to_string()),
                    draft_title: None,
                    section: RequestSection::Params,
                    dirty: false,
                },
                SessionPane {
                    method: Method::Post,
                    url: "https://two.example".to_string(),
                    params: Vec::new(),
                    headers: vec![Row {
                        key: "Accept".to_string(),
                        value: "application/json".to_string(),
                        enabled: true,
                    }],
                    body: "{\"draft\":true}".to_string(),
                    body_mode: BodyMode::Raw,
                    group: "General".to_string(),
                    current_name: None,
                    draft_title: Some("Draft".to_string()),
                    section: RequestSection::Body,
                    dirty: true,
                },
            ],
            expanded_groups: Some(vec!["Demo".to_string()]),
            group_filter: Some("Demo".to_string()),
            sidebar_query: "one".to_string(),
        }
    }

    fn sample_history() -> HistoryEntry {
        HistoryEntry {
            id: 7,
            timestamp: 1_765_000_000_000,
            method: Method::Post,
            url: "https://example.com/items".to_string(),
            params: vec![Row {
                key: "page".to_string(),
                value: "1".to_string(),
                enabled: true,
            }],
            headers: vec![Row {
                key: "Accept".to_string(),
                value: "application/json".to_string(),
                enabled: true,
            }],
            body: "{\"a\":1}".to_string(),
            body_mode: BodyMode::Raw,
            status: Some(201),
            duration_ms: Some(42),
            error: None,
        }
    }

    #[test]
    fn settings_roundtrip_and_defaults() {
        let dir = temp_dir("settings-roundtrip");
        let store = dir.join("collections.json");
        let path = settings_path(&store);
        assert_eq!(path, dir.join("settings.json"));

        let missing = load_settings(&path);
        assert_eq!(missing.settings.timeout_secs, 30);
        assert_eq!(missing.settings.history_limit, 100);
        assert!(missing.settings.highlight_json);
        assert!(missing.warning.is_none());

        let settings = Settings {
            timeout_secs: 90,
            history_limit: 25,
            highlight_json: false,
        };
        save_settings(&path, &settings).unwrap();
        let loaded = load_settings(&path);
        assert!(loaded.warning.is_none());
        assert_eq!(loaded.settings.timeout_secs, 90);
        assert_eq!(loaded.settings.history_limit, 25);
        assert!(!loaded.settings.highlight_json);

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_settings_is_backed_up_and_defaults_are_used() {
        let dir = temp_dir("settings-corrupt");
        let path = dir.join("settings.json");
        fs::write(&path, b"not json").unwrap();

        let loaded = load_settings(&path);
        assert_eq!(loaded.settings.timeout_secs, 30);
        assert!(loaded.warning.unwrap().contains("tidak valid"));
        assert!(!path.exists());
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("settings.json.corrupt-")
        }));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn history_roundtrip_preserves_entries() {
        let dir = temp_dir("history-roundtrip");
        let store = dir.join("collections.json");
        let path = history_path(&store);
        assert_eq!(path, dir.join("history.json"));

        save_history(&path, &[sample_history()]).unwrap();
        assert!(!dir.join("history.json.tmp").exists());
        let loaded = load_history(&path);

        assert!(loaded.warning.is_none());
        assert_eq!(loaded.entries.len(), 1);
        let entry = &loaded.entries[0];
        assert_eq!(entry.id, 7);
        assert_eq!(entry.method, Method::Post);
        assert_eq!(entry.url, "https://example.com/items");
        assert_eq!(entry.status, Some(201));
        assert_eq!(entry.duration_ms, Some(42));
        assert_eq!(entry.body, "{\"a\":1}");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_history_loads_without_warning() {
        let dir = temp_dir("history-missing");
        let loaded = load_history(&dir.join("history.json"));
        assert!(loaded.entries.is_empty());
        assert!(loaded.warning.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_history_is_backed_up_and_ignored() {
        let dir = temp_dir("history-corrupt");
        let path = dir.join("history.json");
        fs::write(&path, b"not json").unwrap();

        let loaded = load_history(&path);
        assert!(loaded.entries.is_empty());
        let warning = loaded.warning.unwrap();
        assert!(warning.contains("tidak valid"));
        assert!(!path.exists());
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("history.json.corrupt-")
        }));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn session_roundtrip_preserves_tabs_and_state() {
        let dir = temp_dir("session-roundtrip");
        let store = dir.join("collections.json");
        let path = session_path(&store);
        assert_eq!(path, dir.join("session.json"));

        save_session(&path, &sample_session()).unwrap();
        assert!(!dir.join("session.json.tmp").exists());
        let loaded = load_session(&path);

        assert!(loaded.warning.is_none());
        let session = loaded.session.unwrap();
        assert_eq!(session.version, 1);
        assert_eq!(session.active_tab, 1);
        assert_eq!(session.tabs.len(), 2);
        assert_eq!(session.tabs[1].method, Method::Post);
        assert_eq!(session.tabs[1].body, "{\"draft\":true}");
        assert_eq!(session.tabs[1].draft_title.as_deref(), Some("Draft"));
        assert!(session.tabs[1].dirty);
        assert_eq!(session.tabs[0].params.len(), 1);
        assert_eq!(session.expanded_groups, Some(vec!["Demo".to_string()]));
        assert_eq!(session.group_filter.as_deref(), Some("Demo"));
        assert_eq!(session.sidebar_query, "one");

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_session_loads_without_warning() {
        let dir = temp_dir("session-missing");
        let loaded = load_session(&dir.join("session.json"));
        assert!(loaded.session.is_none());
        assert!(loaded.warning.is_none());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn invalid_session_is_backed_up_and_ignored() {
        let dir = temp_dir("session-corrupt");
        let path = dir.join("session.json");
        fs::write(&path, b"not json").unwrap();

        let loaded = load_session(&path);
        assert!(loaded.session.is_none());
        let warning = loaded.warning.unwrap();
        assert!(warning.contains("tidak valid"));
        assert!(!path.exists());
        assert!(fs::read_dir(&dir).unwrap().flatten().any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with("session.json.corrupt-")
        }));

        let _ = fs::remove_dir_all(dir);
    }
}
