use std::collections::BTreeSet;
use std::io::stdout;
use std::path::PathBuf;

use crossterm::clipboard::CopyToClipboard;
use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use crossterm::execute;
use ratatui::layout::{Position, Rect};
use ratatui::widgets::{ListState, TableState};
use ratatui_textarea::{Input as TextInput, TextArea};
use reqwest::Client;
use tokio::sync::mpsc::Sender;
use tokio::task::AbortHandle;
use tui_input::Input;
use tui_input::InputRequest;
use tui_input::backend::crossterm::EventHandler;

use crate::curl::{self, ImportedRequest};
use crate::http::{self, RequestSpec};
use crate::model::{
    BodyMode, Col, Collection, ConfirmKind, DEFAULT_GROUP, EditTarget, Focus, HistoryEntry, Method,
    PaneMode, RequestSection, ResponseData, ResponseView, Row, SaveField, Settings, StatusMessage,
    now_ms,
};
use crate::storage::{self, Session, SessionPane};

const MAX_SAVE_NAME: usize = 80;
const SIDEBAR_PAGE: isize = 10;

pub struct SaveDialog {
    pub name: Input,
    pub group: Input,
    pub field: SaveField,
}

pub struct ImportDialog {
    pub input: TextArea<'static>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SidebarRow {
    Group(String),
    Collection(usize),
}

#[derive(Debug, Clone)]
enum SidebarDrag {
    Group(String),
    Collection(usize),
}

#[derive(Debug, Clone)]
pub struct TableHit {
    pub area: Rect,
    pub section: RequestSection,
    pub rows: usize,
    pub offset: usize,
    pub col_x: [u16; 3],
    pub header_height: u16,
}

#[derive(Debug, Clone, Default)]
pub struct HitAreas {
    pub sidebar_rows: Vec<(Rect, usize)>,
    pub pane_tabs: Vec<(Rect, usize)>,
    pub method: Rect,
    pub url: Rect,
    pub section_tabs: Vec<(Rect, RequestSection)>,
    pub table: Option<TableHit>,
    pub body: Rect,
    pub response: Rect,
    pub response_tabs: Vec<(Rect, ResponseView)>,
}

#[derive(Debug, Clone)]
pub struct ResponseSearch {
    pub query: String,
    pub matches: Vec<usize>,
    pub current: usize,
}

pub struct RenameGroupDialog {
    pub old: String,
    pub input: Input,
}

pub struct RenameCollectionDialog {
    pub index: usize,
    pub old: String,
    pub input: Input,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthKind {
    None,
    Basic,
    Bearer,
    ApiKey,
}

impl AuthKind {
    fn next(self) -> Self {
        match self {
            Self::None => Self::Basic,
            Self::Basic => Self::Bearer,
            Self::Bearer => Self::ApiKey,
            Self::ApiKey => Self::None,
        }
    }

    fn prev(self) -> Self {
        match self {
            Self::None => Self::ApiKey,
            Self::Basic => Self::None,
            Self::Bearer => Self::Basic,
            Self::ApiKey => Self::Bearer,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::Basic => "Basic",
            Self::Bearer => "Bearer",
            Self::ApiKey => "API key",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApiKeyLocation {
    Header,
    Query,
}

impl ApiKeyLocation {
    fn toggle(self) -> Self {
        match self {
            Self::Header => Self::Query,
            Self::Query => Self::Header,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Header => "Header",
            Self::Query => "Query",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthField {
    Kind,
    Username,
    Password,
    Token,
    Key,
    Value,
    Location,
}

pub struct AuthDialog {
    pub kind: AuthKind,
    pub username: Input,
    pub password: Input,
    pub token: Input,
    pub key: Input,
    pub value: Input,
    pub location: ApiKeyLocation,
    pub field: AuthField,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingsField {
    Timeout,
    HistoryLimit,
    Highlight,
}

pub struct SettingsDialog {
    pub timeout: Input,
    pub history_limit: Input,
    pub highlight_json: bool,
    pub field: SettingsField,
}

pub struct SaveResponseDialog {
    pub path: Input,
}

pub struct PostmanDialog {
    pub path: Input,
}

pub struct ExportDialog {
    pub command: String,
    pub scroll: u16,
}

pub struct MoveDialog {
    pub collection: usize,
    pub options: Vec<String>,
    pub selected: usize,
    pub input: Input,
    pub creating: bool,
}

pub struct RequestPane {
    pub id: u64,
    pub method: Method,
    pub url: Input,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: TextArea<'static>,
    pub body_mode: BodyMode,
    pub section: RequestSection,
    pub mode: PaneMode,
    pub response: Option<ResponseData>,
    pub response_view: ResponseView,
    pub search: Option<ResponseSearch>,
    pub search_input: Option<Input>,
    pub current_name: Option<String>,
    pub draft_title: Option<String>,
    pub group: String,
    pub dirty: bool,
    pub param_state: TableState,
    pub header_state: TableState,
    pub param_col: Col,
    pub header_col: Col,
    pub cell_editor: Input,
    pub response_scroll: u16,
    pub response_hscroll: u16,
    pub response_wrap: bool,
    pub response_view_height: u16,
    pub body_scroll: u16,
    pub body_view_height: u16,
    pending_history: Option<u64>,
    abort_handle: Option<AbortHandle>,
}

impl RequestPane {
    fn blank(id: u64) -> Self {
        Self {
            id,
            method: Method::Get,
            url: Input::default(),
            params: Vec::new(),
            headers: Vec::new(),
            body: textarea_from_text(""),
            body_mode: BodyMode::Raw,
            section: RequestSection::Params,
            mode: PaneMode::Normal,
            response: None,
            response_view: ResponseView::Body,
            search: None,
            search_input: None,
            current_name: None,
            draft_title: None,
            group: DEFAULT_GROUP.to_string(),
            dirty: false,
            param_state: TableState::default(),
            header_state: TableState::default(),
            param_col: Col::Key,
            header_col: Col::Key,
            cell_editor: Input::default(),
            response_scroll: 0,
            response_hscroll: 0,
            response_wrap: false,
            response_view_height: 1,
            body_scroll: 0,
            body_view_height: 1,
            pending_history: None,
            abort_handle: None,
        }
    }

    fn from_collection(id: u64, collection: Collection) -> Self {
        let mut pane = Self::blank(id);
        pane.apply_collection(collection);
        pane
    }

    fn from_session(id: u64, saved: SessionPane) -> Self {
        let mut pane = Self::blank(id);
        pane.method = saved.method;
        pane.url = Input::new(saved.url);
        pane.params = saved.params;
        pane.headers = saved.headers;
        pane.body = textarea_from_text(&saved.body);
        pane.body_mode = saved.body_mode;
        pane.group = if saved.group.trim().is_empty() {
            DEFAULT_GROUP.to_string()
        } else {
            saved.group
        };
        pane.current_name = saved.current_name.filter(|name| !name.trim().is_empty());
        pane.draft_title = saved.draft_title.filter(|title| !title.trim().is_empty());
        pane.section = saved.section;
        pane.dirty = saved.dirty;
        *pane.param_state.selected_mut() = (!pane.params.is_empty()).then_some(0);
        *pane.header_state.selected_mut() = (!pane.headers.is_empty()).then_some(0);
        pane
    }

    fn to_session_pane(&self) -> SessionPane {
        SessionPane {
            method: self.method,
            url: self.url.value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: self.body_text(),
            body_mode: self.body_mode,
            group: self.group.clone(),
            current_name: self.current_name.clone(),
            draft_title: self.draft_title.clone(),
            section: self.section,
            dirty: self.dirty,
        }
    }

    fn apply_collection(&mut self, collection: Collection) {
        let Collection {
            name,
            group,
            method,
            url,
            params,
            headers,
            body,
            body_mode,
            ..
        } = collection;

        self.method = method;
        self.url = Input::new(url);
        self.params = params;
        self.headers = headers;
        self.body = textarea_from_text(&body);
        self.body_mode = body_mode;
        self.section = RequestSection::Params;
        self.mode = PaneMode::Normal;
        self.response = None;
        self.current_name = Some(name);
        self.group = group;
        *self.param_state.selected_mut() = (!self.params.is_empty()).then_some(0);
        *self.header_state.selected_mut() = (!self.headers.is_empty()).then_some(0);
        self.param_col = Col::Key;
        self.header_col = Col::Key;
        self.response_scroll = 0;
        self.response_hscroll = 0;
        self.body_scroll = 0;
        self.dirty = false;
    }

    pub fn title(&self) -> &str {
        self.current_name
            .as_deref()
            .or(self.draft_title.as_deref())
            .unwrap_or("New request")
    }

    pub fn body_text(&self) -> String {
        self.body.lines().join("\n")
    }

    fn duplicate(&self, id: u64) -> Self {
        let mut pane = Self::blank(id);
        pane.method = self.method;
        pane.url = Input::new(self.url.value().to_string());
        pane.params = self.params.clone();
        pane.headers = self.headers.clone();
        pane.body = textarea_from_text(&self.body_text());
        pane.body_mode = self.body_mode;
        pane.section = self.section;
        pane.group = self.group.clone();
        pane.draft_title = Some(format!("{} (copy)", self.title()));
        pane.dirty = true;
        *pane.param_state.selected_mut() = (!pane.params.is_empty()).then_some(0);
        *pane.header_state.selected_mut() = (!pane.headers.is_empty()).then_some(0);
        pane
    }

    fn to_collection(&self, name: String, group: String) -> Collection {
        Collection {
            name,
            group,
            method: self.method,
            url: self.url.value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: self.body_text(),
            body_mode: self.body_mode,
            updated_at: now_ms(),
        }
    }

    fn rows(&self, section: RequestSection) -> &[Row] {
        match section {
            RequestSection::Params => &self.params,
            RequestSection::Headers => &self.headers,
            RequestSection::Body => &[],
        }
    }

    fn rows_mut(&mut self, section: RequestSection) -> Option<&mut Vec<Row>> {
        match section {
            RequestSection::Params => Some(&mut self.params),
            RequestSection::Headers => Some(&mut self.headers),
            RequestSection::Body => None,
        }
    }

    fn table_state(&self, section: RequestSection) -> Option<&TableState> {
        match section {
            RequestSection::Params => Some(&self.param_state),
            RequestSection::Headers => Some(&self.header_state),
            RequestSection::Body => None,
        }
    }

    fn table_state_mut(&mut self, section: RequestSection) -> Option<&mut TableState> {
        match section {
            RequestSection::Params => Some(&mut self.param_state),
            RequestSection::Headers => Some(&mut self.header_state),
            RequestSection::Body => None,
        }
    }

    fn col(&self, section: RequestSection) -> Col {
        match section {
            RequestSection::Params => self.param_col,
            RequestSection::Headers => self.header_col,
            RequestSection::Body => Col::Key,
        }
    }

    fn set_col(&mut self, section: RequestSection, col: Col) {
        match section {
            RequestSection::Params => self.param_col = col,
            RequestSection::Headers => self.header_col = col,
            RequestSection::Body => {}
        }
    }

    fn move_row_order(&mut self, section: RequestSection, delta: isize) {
        let Some(index) = self.table_state(section).and_then(TableState::selected) else {
            return;
        };
        let len = self.rows(section).len();
        if len == 0 {
            return;
        }
        let target = (index as isize + delta).clamp(0, len as isize - 1) as usize;
        if target == index {
            return;
        }
        if let Some(rows) = self.rows_mut(section) {
            rows.swap(index, target);
        }
        if let Some(state) = self.table_state_mut(section) {
            *state.selected_mut() = Some(target);
        }
        self.dirty = true;
    }

    fn move_table_row(&mut self, section: RequestSection, delta: isize) {
        let len = self.rows(section).len();
        if len == 0 {
            return;
        }
        let Some(state) = self.table_state_mut(section) else {
            return;
        };
        let current = state.selected().unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, len as isize - 1) as usize;
        *state.selected_mut() = Some(next);
    }

    fn add_row(&mut self, section: RequestSection) {
        let len = self.rows(section).len();
        let index = self
            .table_state(section)
            .and_then(TableState::selected)
            .map_or(0, |current| current + 1)
            .min(len);

        let Some(rows) = self.rows_mut(section) else {
            return;
        };
        rows.insert(index, Row::default());

        if let Some(state) = self.table_state_mut(section) {
            *state.selected_mut() = Some(index);
        }
        self.set_col(section, Col::Key);
        self.dirty = true;
    }

    fn delete_row(&mut self, section: RequestSection) {
        let len = self.rows(section).len();
        if len == 0 {
            return;
        }
        let index = self
            .table_state(section)
            .and_then(TableState::selected)
            .unwrap_or(0)
            .min(len - 1);

        let Some(rows) = self.rows_mut(section) else {
            return;
        };
        rows.remove(index);
        let new_len = rows.len();

        if let Some(state) = self.table_state_mut(section) {
            *state.selected_mut() = if new_len == 0 {
                None
            } else {
                Some(index.min(new_len - 1))
            };
        }
        self.dirty = true;
    }

    fn toggle_row(&mut self, section: RequestSection) {
        let len = self.rows(section).len();
        if len == 0 {
            return;
        }
        let index = self
            .table_state(section)
            .and_then(TableState::selected)
            .unwrap_or(0)
            .min(len - 1);

        if let Some(row) = self.rows_mut(section).and_then(|rows| rows.get_mut(index)) {
            row.enabled = !row.enabled;
        }
    }

    fn begin_cell_edit(&mut self, section: RequestSection) {
        let Some(row) = self.table_state(section).and_then(TableState::selected) else {
            return;
        };
        let col = self.col(section);
        self.begin_cell_edit_at(section, row, col);
    }

    fn begin_cell_edit_at(&mut self, section: RequestSection, row: usize, col: Col) {
        let value = {
            let Some(item) = self.rows(section).get(row) else {
                return;
            };
            match col {
                Col::Key => item.key.clone(),
                Col::Value => item.value.clone(),
            }
        };

        self.cell_editor = Input::new(value);
        self.mode = PaneMode::Editing(match section {
            RequestSection::Params => EditTarget::ParamCell { row, col },
            RequestSection::Headers => EditTarget::HeaderCell { row, col },
            RequestSection::Body => return,
        });
    }

    fn advance_cell(&mut self, section: RequestSection, row: usize, col: Col, forward: bool) {
        let len = self.rows(section).len();
        let next = if forward {
            match col {
                Col::Key => Some((row, Col::Value)),
                Col::Value => (row + 1 < len).then_some((row + 1, Col::Key)),
            }
        } else {
            match col {
                Col::Value => Some((row, Col::Key)),
                Col::Key => row.checked_sub(1).map(|previous| (previous, Col::Value)),
            }
        };

        match next {
            Some((row, col)) => self.begin_cell_edit_at(section, row, col),
            None => self.mode = PaneMode::Normal,
        }
    }

    fn commit_edit(&mut self, target: EditTarget) {
        let value = self.cell_editor.value().to_string();
        if matches!(
            target,
            EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. }
        ) {
            self.dirty = true;
        }
        match target {
            EditTarget::ParamCell { row, col } => {
                if let Some(item) = self.params.get_mut(row) {
                    match col {
                        Col::Key => item.key = value,
                        Col::Value => item.value = value,
                    }
                }
            }
            EditTarget::HeaderCell { row, col } => {
                if let Some(item) = self.headers.get_mut(row) {
                    match col {
                        Col::Key => item.key = value,
                        Col::Value => item.value = value,
                    }
                }
            }
            _ => {}
        }
    }

    fn apply_text_input(&mut self, event: &Event, target: EditTarget, key: &KeyEvent) {
        if matches!(
            key.code,
            KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Delete
        ) {
            self.dirty = true;
        }
        match target {
            EditTarget::Url => {
                self.url.handle_event(event);
            }
            EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. } => {
                self.cell_editor.handle_event(event);
            }
            EditTarget::Body => {
                self.body.input(TextInput::from(*key));
            }
        }
    }

    fn scroll_response(&mut self, delta: isize) {
        let max = self.response_max_scroll() as isize;
        self.response_scroll = (self.response_scroll as isize + delta).clamp(0, max) as u16;
    }

    fn response_max_scroll(&self) -> u16 {
        let lines = match self.response.as_ref() {
            Some(response) if self.response_view == ResponseView::Headers => response.headers.len(),
            Some(response) => response.rendered.lines().count(),
            None => 0,
        };
        lines.saturating_sub(1).min(u16::MAX as usize) as u16
    }

    fn response_max_hscroll(&self) -> u16 {
        let max_chars = match self.response.as_ref() {
            Some(response) if self.response_view == ResponseView::Headers => response
                .headers_text()
                .lines()
                .map(|line| line.chars().count())
                .max()
                .unwrap_or(0),
            Some(response) => response
                .rendered
                .lines()
                .map(|line| line.chars().count())
                .max()
                .unwrap_or(0),
            None => 0,
        };
        max_chars.saturating_sub(1).min(u16::MAX as usize) as u16
    }

    fn scroll_body(&mut self, delta: isize) {
        let max = self.body_max_scroll() as isize;
        self.body_scroll = (self.body_scroll as isize + delta).clamp(0, max) as u16;
    }

    fn body_max_scroll(&self) -> u16 {
        self.body
            .lines()
            .len()
            .saturating_sub(1)
            .min(u16::MAX as usize) as u16
    }
}

pub struct App {
    pub focus: Focus,
    pub tabs: Vec<RequestPane>,
    pub active_tab: usize,
    pub collections: Vec<Collection>,
    pub groups: Vec<String>,
    pub expanded_groups: BTreeSet<String>,
    pub group_filter: Option<String>,
    pub sidebar_query: String,
    pub sidebar_input: Option<Input>,
    pub sidebar_state: ListState,
    pub status: Option<StatusMessage>,
    pub spinner_tick: usize,
    pub quit: bool,
    pub save_dialog: Option<SaveDialog>,
    pub confirm: Option<ConfirmKind>,
    pub import_dialog: Option<ImportDialog>,
    pub move_dialog: Option<MoveDialog>,
    pub export_dialog: Option<ExportDialog>,
    pub export_view_height: u16,
    pub help_open: bool,
    pub help_scroll: u16,
    pub help_view_height: u16,
    pub history: Vec<HistoryEntry>,
    pub settings: Settings,
    pub history_open: bool,
    pub history_state: ListState,
    pub history_view_height: u16,
    pub history_filter: String,
    pub history_input: Option<Input>,
    pub rename_group: Option<RenameGroupDialog>,
    pub rename_collection: Option<RenameCollectionDialog>,
    pub auth_dialog: Option<AuthDialog>,
    pub settings_dialog: Option<SettingsDialog>,
    pub save_response_dialog: Option<SaveResponseDialog>,
    pub postman_dialog: Option<PostmanDialog>,
    store_path: PathBuf,
    pending_save: Option<Collection>,
    next_tab_id: u64,
    next_history_id: u64,
    drag_tab: Option<usize>,
    drag_sidebar: Option<SidebarDrag>,
    pub hit: HitAreas,
}

impl App {
    pub fn new(
        store_path: PathBuf,
        collections: Vec<Collection>,
        groups: Vec<String>,
        warning: Option<String>,
    ) -> Self {
        let groups = normalize_groups(groups, &collections);
        let expanded_groups = groups.iter().cloned().collect();
        let mut app = Self {
            focus: Focus::Sidebar,
            tabs: vec![RequestPane::blank(0)],
            active_tab: 0,
            collections,
            groups,
            expanded_groups,
            group_filter: None,
            sidebar_query: String::new(),
            sidebar_input: None,
            sidebar_state: ListState::default(),
            status: warning.map(StatusMessage::error),
            spinner_tick: 0,
            quit: false,
            save_dialog: None,
            confirm: None,
            import_dialog: None,
            move_dialog: None,
            export_dialog: None,
            export_view_height: 1,
            help_open: false,
            help_scroll: 0,
            help_view_height: 1,
            history: Vec::new(),
            settings: Settings::default(),
            history_open: false,
            history_state: ListState::default(),
            history_view_height: 1,
            history_filter: String::new(),
            history_input: None,
            rename_group: None,
            rename_collection: None,
            auth_dialog: None,
            settings_dialog: None,
            save_response_dialog: None,
            postman_dialog: None,
            store_path,
            pending_save: None,
            next_tab_id: 1,
            next_history_id: 1,
            drag_tab: None,
            drag_sidebar: None,
            hit: HitAreas::default(),
        };
        app.select_first_sidebar_row();
        app
    }

    pub fn restore(
        store_path: PathBuf,
        collections: Vec<Collection>,
        groups: Vec<String>,
        warning: Option<String>,
        session: Option<Session>,
        history: Vec<HistoryEntry>,
    ) -> Self {
        let mut app = Self::new(store_path, collections, groups, warning);
        app.history = history;
        app.next_history_id = app.history.iter().map(|entry| entry.id).max().unwrap_or(0) + 1;
        if !app.history.is_empty() {
            app.history_state
                .select(Some(app.history.len().saturating_sub(1)));
        }
        let Some(session) = session else {
            return app;
        };

        let Session {
            active_tab,
            tabs,
            expanded_groups,
            group_filter,
            sidebar_query,
            ..
        } = session;
        if !tabs.is_empty() {
            app.tabs = tabs
                .into_iter()
                .enumerate()
                .map(|(index, pane)| RequestPane::from_session(index as u64, pane))
                .collect();
            app.next_tab_id = app.tabs.len() as u64;
            app.active_tab = active_tab.min(app.tabs.len() - 1);
        }
        let names: BTreeSet<String> = app
            .collections
            .iter()
            .map(|collection| collection.name.clone())
            .collect();
        for pane in &mut app.tabs {
            if let Some(name) = pane.current_name.as_deref()
                && !names.contains(name)
            {
                pane.current_name = None;
                pane.dirty = true;
            }
        }
        let groups: BTreeSet<String> = app.all_groups().into_iter().collect();
        if let Some(expanded) = expanded_groups {
            app.expanded_groups = expanded
                .into_iter()
                .filter(|group| groups.contains(group))
                .collect();
        }
        app.group_filter = group_filter.filter(|group| groups.contains(group));
        app.sidebar_query = sidebar_query;
        app.sidebar_input = None;
        app.sidebar_state = ListState::default();
        app.select_first_sidebar_row();
        app
    }

    pub fn set_settings(&mut self, settings: Settings) {
        self.settings = settings.sanitized();
        if self.history.len() > self.settings.history_limit {
            let excess = self.history.len() - self.settings.history_limit;
            self.history.drain(..excess);
        }
        if self.history.is_empty() {
            self.history_state.select(None);
        } else {
            self.history_state
                .select(Some(self.history.len().saturating_sub(1)));
        }
    }

    pub fn to_session(&self) -> Session {
        Session {
            version: 1,
            active_tab: self.active_tab,
            tabs: self.tabs.iter().map(RequestPane::to_session_pane).collect(),
            expanded_groups: Some(self.expanded_groups.iter().cloned().collect()),
            group_filter: self.group_filter.clone(),
            sidebar_query: self.sidebar_query.clone(),
        }
    }

    pub fn save_session(&self) -> anyhow::Result<()> {
        storage::save_session(&storage::session_path(&self.store_path), &self.to_session())
    }

    fn persist_history(&mut self) {
        if let Err(err) =
            storage::save_history(&storage::history_path(&self.store_path), &self.history)
        {
            self.status = Some(StatusMessage::error(format!(
                "Gagal menyimpan riwayat: {err}"
            )));
        }
    }

    fn record_history(&mut self, spec: &RequestSpec) -> u64 {
        let id = self.next_history_id;
        self.next_history_id += 1;
        self.history.push(HistoryEntry {
            id,
            timestamp: now_ms(),
            method: spec.method,
            url: spec.url.clone(),
            params: spec.params.clone(),
            headers: spec.headers.clone(),
            body: spec.body.clone(),
            body_mode: spec.body_mode,
            status: None,
            duration_ms: None,
            error: None,
        });
        if self.history.len() > self.settings.history_limit {
            let excess = self.history.len() - self.settings.history_limit;
            self.history.drain(..excess);
        }
        self.persist_history();
        id
    }

    fn complete_history(
        &mut self,
        id: u64,
        status: Option<u16>,
        duration_ms: Option<u128>,
        error: Option<String>,
    ) {
        if let Some(entry) = self.history.iter_mut().find(|entry| entry.id == id) {
            entry.status = status;
            entry.duration_ms = duration_ms;
            entry.error = error;
            self.persist_history();
        }
    }

    fn open_history(&mut self) {
        self.history_open = true;
        self.history_filter.clear();
        self.history_input = None;
        let len = self.history_indices().len();
        if len == 0 {
            self.history_state.select(None);
        } else {
            self.history_state.select(Some(len - 1));
        }
    }

    pub fn history_indices(&self) -> Vec<usize> {
        let query = self
            .history_input
            .as_ref()
            .map(|input| input.value().to_string())
            .unwrap_or_else(|| self.history_filter.clone())
            .trim()
            .to_lowercase();
        self.history
            .iter()
            .enumerate()
            .filter(|(_, entry)| {
                query.is_empty()
                    || entry.url.to_lowercase().contains(&query)
                    || entry.method.as_str().to_lowercase().contains(&query)
                    || entry
                        .status
                        .map(|status| status.to_string().contains(&query))
                        .unwrap_or(false)
                    || entry
                        .error
                        .as_deref()
                        .is_some_and(|error| error.to_lowercase().contains(&query))
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn handle_history(&mut self, event: &Event, key: &KeyEvent) {
        if self.history_input.is_some() {
            match key.code {
                KeyCode::Esc => {
                    self.history_input = None;
                    self.history_filter.clear();
                    self.reset_history_selection();
                }
                KeyCode::Enter => {
                    self.history_filter = self
                        .history_input
                        .as_ref()
                        .map(|input| input.value().trim().to_string())
                        .unwrap_or_default();
                    self.history_input = None;
                    self.clamp_history_selection();
                }
                _ => {
                    if let Some(input) = &mut self.history_input {
                        input.handle_event(event);
                    }
                    self.reset_history_selection();
                }
            }
            return;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('H') => self.history_open = false,
            KeyCode::Char('/') => {
                self.history_input = Some(Input::new(self.history_filter.clone()));
                self.reset_history_selection();
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_history(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_history(1),
            KeyCode::PageUp => {
                let page = self.history_view_height.max(1) as isize;
                self.move_history(-page);
            }
            KeyCode::PageDown => {
                let page = self.history_view_height.max(1) as isize;
                self.move_history(page);
            }
            KeyCode::Home | KeyCode::Char('g') => {
                if !self.history_indices().is_empty() {
                    self.history_state.select(Some(0));
                }
            }
            KeyCode::End | KeyCode::Char('G') => {
                let len = self.history_indices().len();
                if len > 0 {
                    self.history_state.select(Some(len - 1));
                }
            }
            KeyCode::Enter => {
                if let Some(index) = self.history_state.selected() {
                    self.open_history_entry(index);
                }
            }
            KeyCode::Char('d') => self.delete_history_entry(),
            KeyCode::Char('D') => self.request_clear_history(),
            _ => {}
        }
    }

    fn reset_history_selection(&mut self) {
        let len = self.history_indices().len();
        self.history_state.select((len > 0).then_some(0));
    }

    fn clamp_history_selection(&mut self) {
        let len = self.history_indices().len();
        if len == 0 {
            self.history_state.select(None);
        } else {
            let index = self.history_state.selected().unwrap_or(0).min(len - 1);
            self.history_state.select(Some(index));
        }
    }

    fn move_history(&mut self, delta: isize) {
        let len = self.history_indices().len();
        if len == 0 {
            return;
        }
        let current = self.history_state.selected().unwrap_or(len - 1);
        let next = (current as isize + delta).clamp(0, len as isize - 1);
        self.history_state.select(Some(next as usize));
    }

    fn open_history_entry(&mut self, visible_index: usize) {
        let Some(entry_index) = self.history_indices().get(visible_index).copied() else {
            return;
        };
        let Some(entry) = self.history.get(entry_index).cloned() else {
            return;
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut pane = RequestPane::blank(id);
        pane.method = entry.method;
        pane.url = Input::new(entry.url);
        pane.params = entry.params;
        pane.headers = entry.headers;
        pane.body = textarea_from_text(&entry.body);
        pane.draft_title = Some("History".to_string());
        pane.dirty = false;
        *pane.param_state.selected_mut() = (!pane.params.is_empty()).then_some(0);
        *pane.header_state.selected_mut() = (!pane.headers.is_empty()).then_some(0);
        self.tabs.push(pane);
        self.active_tab = self.tabs.len() - 1;
        self.history_open = false;
        self.focus = Focus::Url;
        self.status = Some(StatusMessage::info("Riwayat dimuat ke tab baru"));
    }

    fn delete_history_entry(&mut self) {
        let Some(visible_index) = self.history_state.selected() else {
            return;
        };
        let Some(index) = self.history_indices().get(visible_index).copied() else {
            return;
        };
        self.history.remove(index);
        let len = self.history_indices().len();
        if len == 0 {
            self.history_state.select(None);
        } else {
            self.history_state.select(Some(visible_index.min(len - 1)));
        }
        self.persist_history();
    }

    fn request_clear_history(&mut self) {
        if self.history.is_empty() {
            self.status = Some(StatusMessage::info("Riwayat kosong"));
            return;
        }
        self.history_open = false;
        self.history_input = None;
        self.confirm = Some(ConfirmKind::ClearHistory);
    }

    fn clear_history(&mut self) {
        self.history.clear();
        self.history_filter.clear();
        self.history_input = None;
        self.history_state.select(None);
        self.history_open = false;
        self.persist_history();
        self.status = Some(StatusMessage::success("Riwayat dihapus"));
    }

    pub fn pane(&self) -> &RequestPane {
        &self.tabs[self.active_tab]
    }

    pub fn pane_mut(&mut self) -> &mut RequestPane {
        &mut self.tabs[self.active_tab]
    }

    pub fn needs_cursor(&self) -> bool {
        if self.confirm.is_some() {
            return false;
        }
        self.save_dialog.is_some()
            || self.import_dialog.is_some()
            || self.rename_group.is_some()
            || self.rename_collection.is_some()
            || self.auth_dialog.as_ref().is_some_and(|dialog| {
                matches!(
                    dialog.field,
                    AuthField::Username
                        | AuthField::Password
                        | AuthField::Token
                        | AuthField::Key
                        | AuthField::Value
                )
            })
            || self.settings_dialog.as_ref().is_some_and(|dialog| {
                matches!(
                    dialog.field,
                    SettingsField::Timeout | SettingsField::HistoryLimit
                )
            })
            || self
                .move_dialog
                .as_ref()
                .is_some_and(|dialog| dialog.creating)
            || matches!(self.pane().mode, PaneMode::Editing(_))
    }

    pub fn handle_event(
        &mut self,
        event: &Event,
        client: &Client,
        tx: &Sender<(u64, ResponseData)>,
    ) {
        match event {
            Event::Key(key) => {
                if key.kind == KeyEventKind::Release {
                    return;
                }
                if is_ctrl(key, 'c') {
                    self.quit = true;
                    self.abort_all();
                    return;
                }
                if let Some(kind) = self.confirm.clone() {
                    self.handle_confirm(key, kind);
                    return;
                }
                if self.save_dialog.is_some() {
                    self.handle_save_dialog(event, key);
                    return;
                }
                if self.import_dialog.is_some() {
                    self.handle_import_dialog(key);
                    return;
                }
                if self.move_dialog.is_some() {
                    self.handle_move_dialog(event, key);
                    return;
                }
                if self.export_dialog.is_some() {
                    self.handle_export_dialog(key);
                    return;
                }
                if self.help_open {
                    self.handle_help(key);
                    return;
                }
                if self.history_open {
                    self.handle_history(event, key);
                    return;
                }
                if self.rename_group.is_some() {
                    self.handle_rename_group(event, key);
                    return;
                }
                if self.rename_collection.is_some() {
                    self.handle_rename_collection(event, key);
                    return;
                }
                if self.auth_dialog.is_some() {
                    self.handle_auth_dialog(event, key);
                    return;
                }
                if self.settings_dialog.is_some() {
                    self.handle_settings_dialog(event, key);
                    return;
                }
                if self.save_response_dialog.is_some() {
                    self.handle_save_response_dialog(event, key);
                    return;
                }
                if self.postman_dialog.is_some() {
                    self.handle_postman_dialog(event, key);
                    return;
                }
                if self.sidebar_input.is_some() {
                    self.handle_sidebar_search(event, key);
                    return;
                }
                if self.pane().search_input.is_some() {
                    self.handle_search_input(event, key);
                    return;
                }
                match self.pane().mode {
                    PaneMode::Normal => self.handle_normal(key, client, tx),
                    PaneMode::Editing(target) => {
                        self.handle_editing(event, key, target, client, tx);
                    }
                    PaneMode::Loading => self.handle_loading(key),
                }
            }
            Event::Paste(text) => self.handle_paste(text),
            Event::Mouse(mouse) => self.handle_mouse(*mouse),
            _ => {}
        }
    }

    pub fn handle_response(&mut self, tab_id: u64, data: ResponseData) {
        let Some(pane) = self.tabs.iter_mut().find(|pane| pane.id == tab_id) else {
            return;
        };
        if !matches!(pane.mode, PaneMode::Loading) {
            return;
        }
        let pending = pane.pending_history.take();
        let status = data.status;
        let duration_ms = Some(data.duration_ms);
        let error = data.error.clone();
        pane.response = Some(data);
        pane.mode = PaneMode::Normal;
        pane.abort_handle = None;
        pane.response_scroll = 0;
        pane.response_hscroll = 0;
        pane.search = None;
        pane.search_input = None;
        if let Some(id) = pending {
            self.complete_history(id, status, duration_ms, error);
        }
    }

    pub fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
        if self.status.as_ref().is_some_and(StatusMessage::is_expired) {
            self.status = None;
        }
    }

    pub fn abort_all(&mut self) {
        let mut pending = Vec::new();
        for pane in &mut self.tabs {
            if let Some(handle) = pane.abort_handle.take() {
                handle.abort();
            }
            if let Some(id) = pane.pending_history.take() {
                pending.push(id);
            }
        }
        for id in pending {
            self.complete_history(id, None, None, Some("Dibatalkan".to_string()));
        }
    }

    fn request_spec(&self) -> RequestSpec {
        let pane = self.pane();
        RequestSpec {
            method: pane.method,
            url: pane.url.value().to_string(),
            params: pane.params.clone(),
            headers: pane.headers.clone(),
            body: pane.body_text(),
            body_mode: pane.body_mode,
            timeout_secs: self.settings.timeout_secs,
        }
    }

    fn toggle_body_mode(&mut self) {
        let mode = match self.pane().body_mode {
            BodyMode::Raw => BodyMode::Multipart,
            BodyMode::Multipart => BodyMode::Raw,
        };
        let pane = self.pane_mut();
        pane.body_mode = mode;
        pane.dirty = true;
        self.status = Some(StatusMessage::info(match mode {
            BodyMode::Raw => "Body: Raw".to_string(),
            BodyMode::Multipart => "Body: Multipart · name=value atau name=@path".to_string(),
        }));
    }

    fn send(&mut self, client: &Client, tx: &Sender<(u64, ResponseData)>) {
        if !matches!(self.pane().mode, PaneMode::Normal) {
            return;
        }

        let spec = self.request_spec();
        let tab_id = self.pane().id;
        let history_id = self.record_history(&spec);

        self.pane_mut().pending_history = Some(history_id);
        self.pane_mut().mode = PaneMode::Loading;
        self.pane_mut().abort_handle = None;

        let client = client.clone();
        let tx = tx.clone();
        let handle = tokio::spawn(async move {
            let data = http::execute(&client, spec).await;
            let _ = tx.send((tab_id, data)).await;
        });
        self.pane_mut().abort_handle = Some(handle.abort_handle());
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) {
        if self.confirm.is_some()
            || self.save_dialog.is_some()
            || self.import_dialog.is_some()
            || self.move_dialog.is_some()
            || self.export_dialog.is_some()
            || self.help_open
            || self.history_open
            || self.rename_group.is_some()
            || self.rename_collection.is_some()
            || self.auth_dialog.as_ref().is_some_and(|dialog| {
                matches!(
                    dialog.field,
                    AuthField::Username
                        | AuthField::Password
                        | AuthField::Token
                        | AuthField::Key
                        | AuthField::Value
                )
            })
            || self.settings_dialog.as_ref().is_some_and(|dialog| {
                matches!(
                    dialog.field,
                    SettingsField::Timeout | SettingsField::HistoryLimit
                )
            })
            || self.sidebar_input.is_some()
            || self.pane().search_input.is_some()
        {
            return;
        }
        match mouse.kind {
            MouseEventKind::Down(MouseButton::Left) => {
                self.drag_tab = None;
                self.drag_sidebar = None;
                self.commit_active_edit();
                self.handle_click(mouse.column, mouse.row);
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if self.drag_tab.is_some() {
                    self.handle_tab_drag(mouse.column, mouse.row);
                } else {
                    self.handle_sidebar_drag(mouse.column, mouse.row);
                }
            }
            MouseEventKind::Up(MouseButton::Left) => {
                self.drag_tab = None;
                self.drag_sidebar = None;
            }
            MouseEventKind::ScrollUp => self.handle_wheel(mouse.column, mouse.row, -1),
            MouseEventKind::ScrollDown => self.handle_wheel(mouse.column, mouse.row, 1),
            _ => {}
        }
    }

    fn handle_tab_drag(&mut self, column: u16, row: u16) {
        if self.drag_tab.is_none() {
            return;
        }
        let position = Position { x: column, y: row };
        if let Some((_, index)) = self
            .hit
            .pane_tabs
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
            && index != self.active_tab
        {
            self.move_tab_to(index);
            self.drag_tab = Some(index);
        }
    }

    fn handle_sidebar_drag(&mut self, column: u16, row: u16) {
        let Some(drag) = self.drag_sidebar.clone() else {
            return;
        };
        let position = Position { x: column, y: row };
        let Some((_, index)) = self
            .hit
            .sidebar_rows
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
        else {
            return;
        };
        let Some(target) = self.sidebar_rows().get(index).cloned() else {
            return;
        };
        match (drag, target) {
            (SidebarDrag::Group(source), SidebarRow::Group(target)) if source != target => {
                self.move_group_to(&source, &target);
            }
            (SidebarDrag::Collection(source), SidebarRow::Collection(target))
                if source != target =>
            {
                self.move_collection_to(source, target);
                if let Some(SidebarRow::Collection(index)) = self.selected_sidebar_row() {
                    self.drag_sidebar = Some(SidebarDrag::Collection(index));
                }
            }
            (SidebarDrag::Collection(source), SidebarRow::Group(target)) => {
                self.move_collection_to_group(source, &target);
                if let Some(SidebarRow::Collection(index)) = self.selected_sidebar_row() {
                    self.drag_sidebar = Some(SidebarDrag::Collection(index));
                }
            }
            _ => {}
        }
    }

    fn commit_active_edit(&mut self) {
        if let PaneMode::Editing(target) = self.pane().mode {
            self.pane_mut().commit_edit(target);
            self.pane_mut().mode = PaneMode::Normal;
        }
    }

    fn handle_click(&mut self, column: u16, row: u16) {
        let position = Position { x: column, y: row };

        if let Some((_, index)) = self
            .hit
            .sidebar_rows
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
        {
            *self.sidebar_state.selected_mut() = Some(index);
            if let Some(tree_row) = self.sidebar_rows().get(index).cloned() {
                match tree_row {
                    SidebarRow::Group(group) => {
                        self.drag_sidebar = Some(SidebarDrag::Group(group.clone()));
                        self.toggle_group(&group);
                    }
                    SidebarRow::Collection(collection) => {
                        self.drag_sidebar = Some(SidebarDrag::Collection(collection));
                        self.open_collection(collection);
                    }
                }
            }
            return;
        }

        if let Some((_, index)) = self
            .hit
            .pane_tabs
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
        {
            if index < self.tabs.len() {
                self.active_tab = index;
                self.drag_tab = Some(index);
            }
            return;
        }

        if self.hit.method.contains(position) {
            self.focus = Focus::Method;
            return;
        }

        if self.hit.url.contains(position) {
            self.focus = Focus::Url;
            if !matches!(self.pane().mode, PaneMode::Loading) {
                self.pane_mut().mode = PaneMode::Editing(EditTarget::Url);
            }
            return;
        }

        if let Some((_, section)) = self
            .hit
            .section_tabs
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
        {
            self.pane_mut().section = section;
            self.focus = Focus::RequestContent;
            return;
        }

        if let Some(table) = self.hit.table.clone()
            && table.area.contains(position)
        {
            {
                let header_end = table.area.y.saturating_add(table.header_height);
                if row < header_end {
                    return;
                }
                let relative = (row - header_end) as usize;
                let index = table.offset + relative;
                if index >= table.rows {
                    return;
                }

                self.pane_mut().section = table.section;
                self.focus = Focus::RequestContent;
                if let Some(state) = self.pane_mut().table_state_mut(table.section) {
                    *state.selected_mut() = Some(index);
                }
                if matches!(self.pane().mode, PaneMode::Loading) {
                    return;
                }

                let column_index = if column < table.col_x[1] {
                    0
                } else if column < table.col_x[2] {
                    1
                } else {
                    2
                };
                match column_index {
                    0 => self.pane_mut().toggle_row(table.section),
                    1 => self
                        .pane_mut()
                        .begin_cell_edit_at(table.section, index, Col::Key),
                    _ => self
                        .pane_mut()
                        .begin_cell_edit_at(table.section, index, Col::Value),
                }
                return;
            }
        }

        if self.hit.body.contains(position) {
            self.focus = Focus::RequestContent;
            if !matches!(self.pane().mode, PaneMode::Loading) {
                self.pane_mut().mode = PaneMode::Editing(EditTarget::Body);
            }
            return;
        }

        if let Some((_, view)) = self
            .hit
            .response_tabs
            .iter()
            .find(|(rect, _)| rect.contains(position))
            .cloned()
        {
            self.pane_mut().response_view = view;
            self.pane_mut().response_scroll = 0;
            self.pane_mut().response_hscroll = 0;
            self.focus = Focus::Response;
            return;
        }

        if self.hit.response.contains(position) {
            self.focus = Focus::Response;
        }
    }

    fn handle_wheel(&mut self, column: u16, row: u16, direction: isize) {
        let position = Position { x: column, y: row };

        if self
            .hit
            .sidebar_rows
            .iter()
            .any(|(rect, _)| rect.contains(position))
        {
            self.move_sidebar(direction);
            return;
        }

        if let Some(table) = self.hit.table.clone()
            && table.area.contains(position)
        {
            self.pane_mut().move_table_row(table.section, direction);
            self.focus = Focus::RequestContent;
            return;
        }

        if self.hit.body.contains(position) {
            self.pane_mut().scroll_body(direction * 3);
            return;
        }

        if self.hit.response.contains(position) {
            self.pane_mut().scroll_response(direction * 3);
            self.focus = Focus::Response;
        }
    }

    fn handle_normal(&mut self, key: &KeyEvent, client: &Client, tx: &Sender<(u64, ResponseData)>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        if self.focus == Focus::Sidebar
            && key.code == KeyCode::Esc
            && !self.sidebar_query.is_empty()
        {
            self.sidebar_query.clear();
            self.sidebar_input = None;
            self.select_first_sidebar_row();
            return;
        }
        if self.focus == Focus::Response {
            match key.code {
                KeyCode::Char('/') => {
                    self.open_search();
                    return;
                }
                KeyCode::Char('v') => {
                    self.toggle_response_view();
                    return;
                }
                KeyCode::Char('n') if self.pane().search.is_some() => {
                    self.next_search(true);
                    return;
                }
                KeyCode::Char('N') if self.pane().search.is_some() => {
                    self.next_search(false);
                    return;
                }
                KeyCode::Esc if self.pane().search.is_some() => {
                    self.pane_mut().search = None;
                    return;
                }
                _ => {}
            }
        }
        match key.code {
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.prev(),
            KeyCode::F(5) => self.send(client, tx),
            KeyCode::F(6) => self.toggle_body_mode(),
            KeyCode::Char('s') if ctrl => self.send(client, tx),
            KeyCode::Char('s') => self.open_save(),
            KeyCode::Char('q') => {
                if self.tabs.iter().any(|pane| pane.dirty) {
                    self.confirm = Some(ConfirmKind::Quit);
                } else {
                    self.quit = true;
                    self.abort_all();
                }
            }
            KeyCode::Char('n') if !ctrl => self.new_tab(),
            KeyCode::Char('x') if !ctrl => self.request_close_tab(),
            KeyCode::Char('X') if !ctrl => self.request_close_other_tabs(),
            KeyCode::Char('w') if ctrl => self.request_close_tab(),
            KeyCode::Char('D') if !ctrl => self.duplicate_tab(),
            KeyCode::Char('I') if !ctrl => self.open_import(),
            KeyCode::Char('E') if !ctrl => self.open_export(),
            KeyCode::Char('H') if !ctrl => self.open_history(),
            KeyCode::Char('A') if !ctrl => self.open_auth(),
            KeyCode::Char('S') if !ctrl => self.open_settings(),
            KeyCode::Char('W') if !ctrl => self.open_save_response(),
            KeyCode::Char('P') if !ctrl => self.open_postman(),
            KeyCode::Char('y') if !ctrl => self.copy_current(),
            KeyCode::Char('?') if !ctrl => {
                self.help_open = true;
                self.help_scroll = 0;
            }
            KeyCode::Left if ctrl && key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.move_tab(-1)
            }
            KeyCode::Right if ctrl && key.modifiers.contains(KeyModifiers::SHIFT) => {
                self.move_tab(1)
            }
            KeyCode::Left if ctrl => self.switch_tab(-1),
            KeyCode::Right if ctrl => self.switch_tab(1),
            KeyCode::PageUp if ctrl => self.switch_tab(-1),
            KeyCode::PageDown if ctrl => self.switch_tab(1),
            KeyCode::Esc => {}
            _ => self.handle_focus_key(key),
        }
    }

    fn handle_focus_key(&mut self, key: &KeyEvent) {
        match self.focus {
            Focus::Sidebar => match key.code {
                KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.move_sidebar_row(-1)
                }
                KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                    self.move_sidebar_row(1)
                }
                KeyCode::Up | KeyCode::Char('k') => self.move_sidebar(-1),
                KeyCode::Down | KeyCode::Char('j') => self.move_sidebar(1),
                KeyCode::Enter | KeyCode::Char(' ') => self.open_selected(),
                KeyCode::Left | KeyCode::Char('h') => match self.selected_sidebar_row() {
                    Some(SidebarRow::Group(group)) => self.collapse_group(&group),
                    Some(SidebarRow::Collection(index)) => self.select_parent_group(index),
                    None => {}
                },
                KeyCode::Right | KeyCode::Char('l') => {
                    if let Some(SidebarRow::Group(group)) = self.selected_sidebar_row() {
                        self.expand_group(&group);
                    }
                }
                KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.page_sidebar(true)
                }
                KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.page_sidebar(false)
                }
                KeyCode::Char('d') => match self.selected_sidebar_row() {
                    Some(SidebarRow::Collection(index)) => self.confirm_delete(index),
                    Some(SidebarRow::Group(group)) => self.request_delete_group(&group),
                    None => {}
                },
                KeyCode::Char('r') => match self.selected_sidebar_row() {
                    Some(SidebarRow::Group(group)) => self.open_rename_group(&group),
                    Some(SidebarRow::Collection(index)) => self.open_rename_collection(index),
                    None => {}
                },
                KeyCode::Char('c') => {
                    if let Some(SidebarRow::Collection(index)) = self.selected_sidebar_row() {
                        self.duplicate_collection(index);
                    }
                }
                KeyCode::Char('o') => match self.selected_sidebar_row() {
                    Some(SidebarRow::Group(group)) => self.sort_group_collections(&group),
                    Some(SidebarRow::Collection(index)) => {
                        if let Some(collection) = self.collections.get(index) {
                            let group = collection.group.clone();
                            self.sort_group_collections(&group);
                        }
                    }
                    None => {}
                },
                KeyCode::Char('O') => self.sort_groups(),
                KeyCode::Char('g') => self.open_move_dialog(),
                KeyCode::Char('/') => self.open_sidebar_search(),
                KeyCode::Char('[') => self.cycle_group_filter(-1),
                KeyCode::Char(']') => self.cycle_group_filter(1),
                _ => {}
            },
            Focus::Method => match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Char('m') => {
                    let method = self.pane().method.next();
                    self.pane_mut().method = method;
                    self.pane_mut().dirty = true;
                }
                _ => {}
            },
            Focus::Url => match key.code {
                KeyCode::Char('i') | KeyCode::Enter => {
                    self.pane_mut().mode = PaneMode::Editing(EditTarget::Url);
                }
                KeyCode::Char('m') => {
                    let method = self.pane().method.next();
                    self.pane_mut().method = method;
                    self.pane_mut().dirty = true;
                }
                _ => {}
            },
            Focus::Sections => match key.code {
                KeyCode::Left | KeyCode::Char('h') => {
                    let section = self.pane().section.prev();
                    self.pane_mut().section = section;
                }
                KeyCode::Right | KeyCode::Char('l') => {
                    let section = self.pane().section.next();
                    self.pane_mut().section = section;
                }
                KeyCode::Enter => self.focus = Focus::RequestContent,
                _ => {}
            },
            Focus::RequestContent => self.handle_content_key(key),
            Focus::Response => self.handle_response_key(key),
        }
    }

    fn handle_content_key(&mut self, key: &KeyEvent) {
        let section = self.pane().section;
        match section {
            RequestSection::Params | RequestSection::Headers => {
                self.handle_table_key(key, section);
            }
            RequestSection::Body => match key.code {
                KeyCode::Char('i') | KeyCode::Enter => {
                    self.pane_mut().mode = PaneMode::Editing(EditTarget::Body);
                }
                KeyCode::Char('f') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                    self.format_body();
                }
                KeyCode::Char('j') | KeyCode::Down => self.pane_mut().scroll_body(1),
                KeyCode::Char('k') | KeyCode::Up => self.pane_mut().scroll_body(-1),
                KeyCode::PageDown => {
                    let page = self.pane().body_view_height.max(1) as isize;
                    self.pane_mut().scroll_body(page);
                }
                KeyCode::PageUp => {
                    let page = self.pane().body_view_height.max(1) as isize;
                    self.pane_mut().scroll_body(-page);
                }
                KeyCode::Char('g') => self.pane_mut().body_scroll = 0,
                KeyCode::Char('G') => {
                    let max = self.pane().body_max_scroll();
                    self.pane_mut().body_scroll = max;
                }
                _ => {}
            },
        }
    }

    fn handle_table_key(&mut self, key: &KeyEvent, section: RequestSection) {
        let pane = self.pane_mut();
        match key.code {
            KeyCode::Up if key.modifiers.contains(KeyModifiers::SHIFT) => {
                pane.move_row_order(section, -1)
            }
            KeyCode::Down if key.modifiers.contains(KeyModifiers::SHIFT) => {
                pane.move_row_order(section, 1)
            }
            KeyCode::Up => pane.move_table_row(section, -1),
            KeyCode::Down => pane.move_table_row(section, 1),
            KeyCode::Left => pane.set_col(section, Col::Key),
            KeyCode::Right => pane.set_col(section, Col::Value),
            KeyCode::Char('i') | KeyCode::Enter => pane.begin_cell_edit(section),
            KeyCode::Char('a') => pane.add_row(section),
            KeyCode::Char('d') => pane.delete_row(section),
            KeyCode::Char(' ') => pane.toggle_row(section),
            _ => {}
        }
    }

    fn handle_response_key(&mut self, key: &KeyEvent) {
        let pane = self.pane_mut();
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => pane.scroll_response(1),
            KeyCode::Char('k') | KeyCode::Up => pane.scroll_response(-1),
            KeyCode::PageDown => {
                let page = pane.response_view_height.max(1) as isize;
                pane.scroll_response(page);
            }
            KeyCode::PageUp => {
                let page = pane.response_view_height.max(1) as isize;
                pane.scroll_response(-page);
            }
            KeyCode::Char('g') => pane.response_scroll = 0,
            KeyCode::Char('G') => pane.response_scroll = pane.response_max_scroll(),
            KeyCode::Char('h') | KeyCode::Left => {
                pane.response_hscroll = pane.response_hscroll.saturating_sub(1);
            }
            KeyCode::Char('l') | KeyCode::Right => {
                pane.response_hscroll =
                    (pane.response_hscroll + 1).min(pane.response_max_hscroll());
            }
            KeyCode::Char('w') => {
                pane.response_wrap = !pane.response_wrap;
                if pane.response_wrap {
                    pane.response_hscroll = 0;
                }
            }
            _ => {}
        }
    }

    fn handle_loading(&mut self, key: &KeyEvent) {
        if key.code == KeyCode::Esc {
            self.abort_active();
        }
    }

    fn format_body(&mut self) {
        let text = self.pane().body_text();
        if text.trim().is_empty() {
            self.status = Some(StatusMessage::error("Body kosong"));
            return;
        }
        let value = match serde_json::from_str::<serde_json::Value>(&text) {
            Ok(value) => value,
            Err(err) => {
                self.status = Some(StatusMessage::error(format!(
                    "JSON body tidak valid: {err}"
                )));
                return;
            }
        };
        let pretty = match serde_json::to_string_pretty(&value) {
            Ok(pretty) => pretty,
            Err(err) => {
                self.status = Some(StatusMessage::error(format!("Gagal format JSON: {err}")));
                return;
            }
        };
        let pane = self.pane_mut();
        pane.body = textarea_from_text(&pretty);
        pane.body_scroll = 0;
        pane.dirty = true;
        self.status = Some(StatusMessage::success("Body JSON diformat"));
    }

    fn handle_editing(
        &mut self,
        event: &Event,
        key: &KeyEvent,
        target: EditTarget,
        client: &Client,
        tx: &Sender<(u64, ResponseData)>,
    ) {
        if is_ctrl(key, 's') || key.code == KeyCode::F(5) {
            self.pane_mut().commit_edit(target);
            self.pane_mut().mode = PaneMode::Normal;
            self.send(client, tx);
            return;
        }
        if target == EditTarget::Body && is_ctrl(key, 'f') {
            self.format_body();
            return;
        }
        if target == EditTarget::Body && key.code == KeyCode::F(6) {
            self.pane_mut().commit_edit(target);
            self.pane_mut().mode = PaneMode::Normal;
            self.toggle_body_mode();
            return;
        }

        match key.code {
            KeyCode::Esc => {
                self.pane_mut().commit_edit(target);
                self.pane_mut().mode = PaneMode::Normal;
            }
            KeyCode::Enter if target == EditTarget::Body => {
                self.pane_mut().body.input(TextInput::from(*key));
                self.pane_mut().dirty = true;
            }
            KeyCode::Enter => {
                self.pane_mut().commit_edit(target);
                self.pane_mut().mode = PaneMode::Normal;
            }
            KeyCode::Tab => self.advance_edit(target, true),
            KeyCode::BackTab => self.advance_edit(target, false),
            _ => self.pane_mut().apply_text_input(event, target, key),
        }
    }

    fn advance_edit(&mut self, target: EditTarget, forward: bool) {
        match target {
            EditTarget::Url => {
                self.pane_mut().mode = PaneMode::Normal;
                self.focus = if forward {
                    Focus::Sections
                } else {
                    Focus::Method
                };
            }
            EditTarget::Body => {
                self.pane_mut().mode = PaneMode::Normal;
                self.focus = Focus::Sections;
            }
            EditTarget::ParamCell { row, col } => {
                self.advance_cell(RequestSection::Params, row, col, forward);
            }
            EditTarget::HeaderCell { row, col } => {
                self.advance_cell(RequestSection::Headers, row, col, forward);
            }
        }
    }

    fn advance_cell(&mut self, section: RequestSection, row: usize, col: Col, forward: bool) {
        let pane = self.pane_mut();
        pane.advance_cell(section, row, col, forward);
        if pane.mode == PaneMode::Normal {
            self.focus = Focus::RequestContent;
        }
    }

    fn handle_confirm(&mut self, key: &KeyEvent, kind: ConfirmKind) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.apply_confirm(kind),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.cancel_confirm(kind),
            _ => {}
        }
    }

    pub fn open_postman(&mut self) {
        self.postman_dialog = Some(PostmanDialog {
            path: Input::default(),
        });
    }

    fn handle_postman_dialog(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.postman_dialog = None,
            KeyCode::Enter => self.import_postman(),
            _ => {
                if let Some(dialog) = &mut self.postman_dialog {
                    dialog.path.handle_event(event);
                }
            }
        }
    }

    fn import_postman(&mut self) {
        let Some(dialog) = self.postman_dialog.as_ref() else {
            return;
        };
        let path = dialog.path.value().trim().to_string();
        if path.is_empty() {
            self.status = Some(StatusMessage::error("Path tidak boleh kosong"));
            return;
        }
        let imported = match crate::postman::import_file(PathBuf::from(&path).as_path()) {
            Ok(imported) => imported,
            Err(err) => {
                self.status = Some(StatusMessage::error(format!(
                    "Gagal import Postman: {err:#}"
                )));
                return;
            }
        };
        let count = imported.collections.len();
        let skipped = imported.skipped;
        let first_index = self.collections.len();
        for mut collection in imported.collections {
            collection.name = self.unique_import_name(&collection.name);
            self.collections.push(collection);
        }
        for group in imported.groups {
            self.remember_group(&group);
        }
        self.postman_dialog = None;
        self.persist(Some(format!(
            "Postman: {count} request diimpor{}",
            if skipped > 0 {
                format!(", {skipped} dilewati")
            } else {
                String::new()
            }
        )));
        if count > 0 {
            self.select_collection_visible(first_index);
        }
    }

    fn unique_import_name(&self, name: &str) -> String {
        let base = name.trim();
        let base = if base.is_empty() {
            "Imported request"
        } else {
            base
        };
        let truncate =
            |value: &str| -> String { value.chars().take(MAX_SAVE_NAME).collect::<String>() };
        let candidate = truncate(base);
        if !self
            .collections
            .iter()
            .any(|collection| collection.name == candidate)
        {
            return candidate;
        }
        let mut counter = 1;
        loop {
            let suffix = if counter == 1 {
                " (import)".to_string()
            } else {
                format!(" (import {counter})")
            };
            let available = MAX_SAVE_NAME.saturating_sub(suffix.chars().count());
            let stem: String = base.chars().take(available).collect();
            let candidate = format!("{}{}", stem.trim_end(), suffix);
            if !self
                .collections
                .iter()
                .any(|collection| collection.name == candidate)
            {
                return candidate;
            }
            counter += 1;
        }
    }

    pub fn open_save_response(&mut self) {
        let Some(response) = &self.pane().response else {
            self.status = Some(StatusMessage::info("Tidak ada response"));
            return;
        };
        if response.error.is_some() {
            self.status = Some(StatusMessage::info("Response error tidak bisa disimpan"));
            return;
        }
        let extension = if response.is_json {
            "json"
        } else if response.is_binary {
            "bin"
        } else {
            "txt"
        };
        self.save_response_dialog = Some(SaveResponseDialog {
            path: Input::new(format!("rpost-response-{}.{extension}", now_ms())),
        });
    }

    fn handle_save_response_dialog(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.save_response_dialog = None,
            KeyCode::Enter => self.save_response(),
            _ => {
                if let Some(dialog) = &mut self.save_response_dialog {
                    dialog.path.handle_event(event);
                }
            }
        }
    }

    fn save_response(&mut self) {
        let Some(dialog) = self.save_response_dialog.as_ref() else {
            return;
        };
        let path = dialog.path.value().trim().to_string();
        if path.is_empty() {
            self.status = Some(StatusMessage::error("Path tidak boleh kosong"));
            return;
        }
        let Some(response) = &self.pane().response else {
            self.save_response_dialog = None;
            return;
        };
        match std::fs::write(&path, &response.raw_body) {
            Ok(()) => {
                let truncated = response.truncated;
                self.save_response_dialog = None;
                self.status = Some(if truncated {
                    StatusMessage::info(format!("Response disimpan (dipotong): {path}"))
                } else {
                    StatusMessage::success(format!("Response disimpan: {path}"))
                });
            }
            Err(err) => {
                self.status = Some(StatusMessage::error(format!(
                    "Gagal menyimpan response: {err}"
                )));
            }
        }
    }

    pub fn open_settings(&mut self) {
        self.settings_dialog = Some(SettingsDialog {
            timeout: Input::new(self.settings.timeout_secs.to_string()),
            history_limit: Input::new(self.settings.history_limit.to_string()),
            highlight_json: self.settings.highlight_json,
            field: SettingsField::Timeout,
        });
    }

    fn handle_settings_dialog(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.settings_dialog = None,
            KeyCode::Enter => self.save_settings(),
            KeyCode::Tab | KeyCode::Down => {
                if let Some(dialog) = &mut self.settings_dialog {
                    dialog.field = match dialog.field {
                        SettingsField::Timeout => SettingsField::HistoryLimit,
                        SettingsField::HistoryLimit => SettingsField::Highlight,
                        SettingsField::Highlight => SettingsField::Timeout,
                    };
                }
            }
            KeyCode::BackTab | KeyCode::Up => {
                if let Some(dialog) = &mut self.settings_dialog {
                    dialog.field = match dialog.field {
                        SettingsField::Timeout => SettingsField::Highlight,
                        SettingsField::HistoryLimit => SettingsField::Timeout,
                        SettingsField::Highlight => SettingsField::HistoryLimit,
                    };
                }
            }
            KeyCode::Left | KeyCode::Right | KeyCode::Char(' ')
                if self
                    .settings_dialog
                    .as_ref()
                    .is_some_and(|dialog| dialog.field == SettingsField::Highlight) =>
            {
                if let Some(dialog) = &mut self.settings_dialog {
                    dialog.highlight_json = !dialog.highlight_json;
                }
            }
            _ => {
                if let Some(dialog) = &mut self.settings_dialog {
                    match dialog.field {
                        SettingsField::Timeout => {
                            dialog.timeout.handle_event(event);
                        }
                        SettingsField::HistoryLimit => {
                            dialog.history_limit.handle_event(event);
                        }
                        SettingsField::Highlight => {}
                    }
                }
            }
        }
    }

    fn save_settings(&mut self) {
        let Some(dialog) = self.settings_dialog.as_ref() else {
            return;
        };
        let timeout = dialog.timeout.value().trim().parse::<u64>();
        let history_limit = dialog.history_limit.value().trim().parse::<usize>();
        let Ok(timeout) = timeout else {
            self.status = Some(StatusMessage::error("Timeout harus berupa angka"));
            return;
        };
        if !(1..=crate::model::MAX_TIMEOUT_SECS).contains(&timeout) {
            self.status = Some(StatusMessage::error(format!(
                "Timeout harus antara 1 dan {}",
                crate::model::MAX_TIMEOUT_SECS
            )));
            return;
        }
        let Ok(history_limit) = history_limit else {
            self.status = Some(StatusMessage::error("Batas riwayat harus berupa angka"));
            return;
        };
        if !(1..=crate::model::MAX_HISTORY_LIMIT).contains(&history_limit) {
            self.status = Some(StatusMessage::error(format!(
                "Batas riwayat harus antara 1 dan {}",
                crate::model::MAX_HISTORY_LIMIT
            )));
            return;
        }
        let highlight_json = dialog.highlight_json;
        self.settings = Settings {
            timeout_secs: timeout,
            history_limit,
            highlight_json,
        }
        .sanitized();
        if self.history.len() > self.settings.history_limit {
            let excess = self.history.len() - self.settings.history_limit;
            self.history.drain(..excess);
        }
        self.history_state.select(if self.history.is_empty() {
            None
        } else {
            Some(self.history.len().saturating_sub(1))
        });
        let path = storage::settings_path(&self.store_path);
        match storage::save_settings(&path, &self.settings) {
            Ok(()) => {
                self.settings_dialog = None;
                self.status = Some(StatusMessage::success("Settings disimpan"));
            }
            Err(err) => {
                self.status = Some(StatusMessage::error(format!(
                    "Gagal menyimpan settings: {err:#}"
                )));
            }
        }
    }

    pub fn open_auth(&mut self) {
        let mut kind = AuthKind::None;
        let mut username = Input::default();
        let mut password = Input::default();
        let mut token = Input::default();

        if let Some(row) = self
            .pane()
            .headers
            .iter()
            .find(|row| row.enabled && row.key.eq_ignore_ascii_case("Authorization"))
        {
            let value = row.value.trim();
            if let Some(value) = value.strip_prefix("Bearer ") {
                kind = AuthKind::Bearer;
                token = Input::new(value.to_string());
            } else if let Some(value) = value.strip_prefix("Basic ")
                && let Some(decoded) = curl::base64_decode(value)
                && let Ok(decoded) = String::from_utf8(decoded)
            {
                kind = AuthKind::Basic;
                if let Some((user, pass)) = decoded.split_once(':') {
                    username = Input::new(user.to_string());
                    password = Input::new(pass.to_string());
                } else {
                    username = Input::new(decoded);
                }
            }
        }

        self.auth_dialog = Some(AuthDialog {
            kind,
            username,
            password,
            token,
            key: Input::default(),
            value: Input::default(),
            location: ApiKeyLocation::Header,
            field: AuthField::Kind,
        });
    }

    pub fn auth_fields(kind: AuthKind) -> Vec<AuthField> {
        let mut fields = vec![AuthField::Kind];
        match kind {
            AuthKind::None => {}
            AuthKind::Basic => {
                fields.push(AuthField::Username);
                fields.push(AuthField::Password);
            }
            AuthKind::Bearer => fields.push(AuthField::Token),
            AuthKind::ApiKey => {
                fields.push(AuthField::Key);
                fields.push(AuthField::Value);
                fields.push(AuthField::Location);
            }
        }
        fields
    }

    fn cycle_auth_field(&mut self, delta: isize) {
        let Some(dialog) = &mut self.auth_dialog else {
            return;
        };
        let fields = Self::auth_fields(dialog.kind);
        let current = fields
            .iter()
            .position(|field| *field == dialog.field)
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(fields.len() as isize) as usize;
        dialog.field = fields[next];
    }

    fn handle_auth_dialog(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.auth_dialog = None,
            KeyCode::Enter => self.save_auth(),
            KeyCode::Tab => self.cycle_auth_field(1),
            KeyCode::BackTab => self.cycle_auth_field(-1),
            KeyCode::Left | KeyCode::Right => {
                let forward = key.code == KeyCode::Right;
                if let Some(dialog) = &mut self.auth_dialog {
                    match dialog.field {
                        AuthField::Kind => {
                            dialog.kind = if forward {
                                dialog.kind.next()
                            } else {
                                dialog.kind.prev()
                            };
                            if !Self::auth_fields(dialog.kind).contains(&dialog.field) {
                                dialog.field = AuthField::Kind;
                            }
                        }
                        AuthField::Location => dialog.location = dialog.location.toggle(),
                        _ => {}
                    }
                }
            }
            _ => {
                if let Some(dialog) = &mut self.auth_dialog {
                    let visible = Self::auth_fields(dialog.kind).contains(&dialog.field);
                    if visible {
                        match dialog.field {
                            AuthField::Username => {
                                dialog.username.handle_event(event);
                            }
                            AuthField::Password => {
                                dialog.password.handle_event(event);
                            }
                            AuthField::Token => {
                                dialog.token.handle_event(event);
                            }
                            AuthField::Key => {
                                dialog.key.handle_event(event);
                            }
                            AuthField::Value => {
                                dialog.value.handle_event(event);
                            }
                            AuthField::Kind | AuthField::Location => {}
                        }
                    }
                }
            }
        }
    }

    fn save_auth(&mut self) {
        let Some(dialog) = self.auth_dialog.as_ref() else {
            return;
        };
        let kind = dialog.kind;
        let username = dialog.username.value().to_string();
        let password = dialog.password.value().to_string();
        let token = dialog.token.value().trim().to_string();
        let key = dialog.key.value().trim().to_string();
        let value = dialog.value.value().to_string();
        let location = dialog.location;

        if kind == AuthKind::Bearer && token.is_empty() {
            self.status = Some(StatusMessage::error("Token Bearer tidak boleh kosong"));
            return;
        }
        if kind == AuthKind::ApiKey && key.is_empty() {
            self.status = Some(StatusMessage::error("Nama API key tidak boleh kosong"));
            return;
        }

        let pane = self.pane_mut();
        pane.headers
            .retain(|row| !row.key.eq_ignore_ascii_case("Authorization"));
        match kind {
            AuthKind::None => {}
            AuthKind::Basic => {
                let credentials = format!("{username}:{password}");
                pane.headers.push(Row {
                    key: "Authorization".to_string(),
                    value: format!("Basic {}", curl::base64(credentials.as_bytes())),
                    enabled: true,
                });
            }
            AuthKind::Bearer => {
                pane.headers.push(Row {
                    key: "Authorization".to_string(),
                    value: format!("Bearer {token}"),
                    enabled: true,
                });
            }
            AuthKind::ApiKey => match location {
                ApiKeyLocation::Header => {
                    pane.headers.push(Row {
                        key: key.clone(),
                        value: value.clone(),
                        enabled: true,
                    });
                }
                ApiKeyLocation::Query => {
                    if let Some(row) = pane.params.iter_mut().find(|row| row.key == key) {
                        row.value = value.clone();
                        row.enabled = true;
                    } else {
                        pane.params.push(Row {
                            key: key.clone(),
                            value: value.clone(),
                            enabled: true,
                        });
                    }
                }
            },
        }
        pane.dirty = true;
        self.auth_dialog = None;
        self.status = Some(StatusMessage::success(format!(
            "Auth disimpan: {}",
            kind.label()
        )));
    }

    fn handle_save_dialog(&mut self, event: &Event, key: &KeyEvent) {
        if is_ctrl(key, 's') || key.code == KeyCode::F(5) {
            self.finish_save();
            return;
        }
        match key.code {
            KeyCode::Esc => self.save_dialog = None,
            KeyCode::Enter => self.finish_save(),
            KeyCode::Tab | KeyCode::BackTab => {
                if let Some(dialog) = &mut self.save_dialog {
                    dialog.field = match dialog.field {
                        SaveField::Name => SaveField::Group,
                        SaveField::Group => SaveField::Name,
                    };
                }
            }
            _ => {
                if let Some(dialog) = &mut self.save_dialog {
                    match dialog.field {
                        SaveField::Name => {
                            dialog.name.handle_event(event);
                        }
                        SaveField::Group => {
                            dialog.group.handle_event(event);
                        }
                    }
                }
            }
        }
    }

    fn handle_import_dialog(&mut self, key: &KeyEvent) {
        if key.code == KeyCode::Esc {
            self.import_dialog = None;
            return;
        }
        let import = is_ctrl(key, 's')
            || key.code == KeyCode::F(5)
            || (key.code == KeyCode::Enter && key.modifiers.contains(KeyModifiers::CONTROL));
        if import {
            let text = self
                .import_dialog
                .as_ref()
                .map(|dialog| dialog.input.lines().join("\n"))
                .unwrap_or_default();
            match curl::parse(&text) {
                Ok(request) => {
                    self.import_dialog = None;
                    self.import_request(request);
                }
                Err(error) => {
                    self.status = Some(StatusMessage::error(error));
                }
            }
            return;
        }
        if let Some(dialog) = &mut self.import_dialog {
            dialog.input.input(TextInput::from(*key));
        }
    }

    fn handle_paste(&mut self, text: &str) {
        if let Some(dialog) = &mut self.save_dialog {
            match dialog.field {
                SaveField::Name => insert_paste(&mut dialog.name, text),
                SaveField::Group => insert_paste(&mut dialog.group, text),
            }
            return;
        }
        if let Some(dialog) = &mut self.rename_group {
            insert_paste(&mut dialog.input, text);
            return;
        }
        if let Some(dialog) = &mut self.rename_collection {
            insert_paste(&mut dialog.input, text);
            return;
        }
        if let Some(dialog) = &mut self.import_dialog {
            dialog.input.insert_str(text);
            return;
        }
        if let Some(dialog) = &mut self.move_dialog {
            if dialog.creating {
                insert_paste(&mut dialog.input, text);
            }
            return;
        }
        if self.export_dialog.is_some() {
            return;
        }

        let target = match self.pane().mode {
            PaneMode::Editing(target) => Some(target),
            _ => None,
        };
        let Some(target) = target else {
            return;
        };
        let pane = self.pane_mut();
        match target {
            EditTarget::Url => {
                insert_paste(&mut pane.url, text);
                pane.dirty = true;
            }
            EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. } => {
                insert_paste(&mut pane.cell_editor, text);
                pane.dirty = true;
            }
            EditTarget::Body => {
                pane.body.insert_str(text);
                pane.dirty = true;
            }
        }
    }

    fn effective_sidebar_query(&self) -> String {
        self.sidebar_input
            .as_ref()
            .map(|input| input.value().to_string())
            .unwrap_or_else(|| self.sidebar_query.clone())
    }

    fn collection_matches(&self, collection: &Collection, needle: &str) -> bool {
        collection.name.to_lowercase().contains(needle)
            || collection.url.to_lowercase().contains(needle)
            || collection.method.as_str().to_lowercase().contains(needle)
    }

    pub fn sidebar_group_count(&self, group: &str) -> usize {
        let query = self.effective_sidebar_query().trim().to_lowercase();
        let group_matches = !query.is_empty() && group.to_lowercase().contains(&query);
        self.collections
            .iter()
            .filter(|collection| {
                collection.group == group
                    && (query.is_empty()
                        || group_matches
                        || self.collection_matches(collection, &query))
            })
            .count()
    }

    fn open_sidebar_search(&mut self) {
        self.sidebar_input = Some(Input::new(self.sidebar_query.clone()));
        self.focus = Focus::Sidebar;
    }

    fn handle_sidebar_search(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.sidebar_input = None;
                self.sidebar_query.clear();
                self.select_first_sidebar_row();
            }
            KeyCode::Enter => {
                self.sidebar_query = self
                    .sidebar_input
                    .as_ref()
                    .map(|input| input.value().trim().to_string())
                    .unwrap_or_default();
                self.sidebar_input = None;
                self.select_first_sidebar_row();
            }
            _ => {
                if let Some(input) = &mut self.sidebar_input {
                    input.handle_event(event);
                }
                self.select_first_sidebar_row();
            }
        }
    }

    fn open_rename_group(&mut self, group: &str) {
        self.rename_group = Some(RenameGroupDialog {
            old: group.to_string(),
            input: Input::new(group.to_string()),
        });
    }

    fn handle_rename_group(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.rename_group = None,
            KeyCode::Enter => self.finish_rename_group(),
            _ => {
                if let Some(dialog) = &mut self.rename_group {
                    dialog.input.handle_event(event);
                }
            }
        }
    }

    fn finish_rename_group(&mut self) {
        let Some(dialog) = self.rename_group.as_ref() else {
            return;
        };
        let old = dialog.old.clone();
        let new = dialog.input.value().trim().to_string();

        if new.is_empty() {
            self.status = Some(StatusMessage::error("Nama group tidak boleh kosong"));
            return;
        }
        if new.chars().count() > MAX_SAVE_NAME {
            self.status = Some(StatusMessage::error(format!(
                "Nama maksimal {MAX_SAVE_NAME} karakter"
            )));
            return;
        }
        if new == old {
            self.rename_group = None;
            return;
        }
        if self.all_groups().iter().any(|group| group == &new) {
            self.status = Some(StatusMessage::error(format!("Group '{new}' sudah ada")));
            return;
        }

        for collection in &mut self.collections {
            if collection.group == old {
                collection.group = new.clone();
                collection.updated_at = now_ms();
            }
        }
        for pane in &mut self.tabs {
            if pane.group == old {
                pane.group = new.clone();
            }
        }

        if let Some(position) = self.groups.iter().position(|group| group == &old) {
            self.groups[position] = new.clone();
        } else {
            self.groups.push(new.clone());
        }
        self.expanded_groups.remove(&old);
        self.expanded_groups.insert(new.clone());
        if self.group_filter.as_deref() == Some(old.as_str()) {
            self.group_filter = Some(new.clone());
        }

        self.rename_group = None;
        self.persist(Some(format!("Group diganti: {old} → {new}")));
        self.select_group_row(&new);
    }

    fn open_rename_collection(&mut self, index: usize) {
        let Some(collection) = self.collections.get(index) else {
            return;
        };
        self.rename_collection = Some(RenameCollectionDialog {
            index,
            old: collection.name.clone(),
            input: Input::new(collection.name.clone()),
        });
    }

    fn handle_rename_collection(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.rename_collection = None,
            KeyCode::Enter => self.finish_rename_collection(),
            _ => {
                if let Some(dialog) = &mut self.rename_collection {
                    dialog.input.handle_event(event);
                }
            }
        }
    }

    fn finish_rename_collection(&mut self) {
        let Some(dialog) = self.rename_collection.as_ref() else {
            return;
        };
        let index = dialog.index;
        let old = dialog.old.clone();
        let new = dialog.input.value().trim().to_string();

        if new.is_empty() {
            self.status = Some(StatusMessage::error("Nama collection tidak boleh kosong"));
            return;
        }
        if new.chars().count() > MAX_SAVE_NAME {
            self.status = Some(StatusMessage::error(format!(
                "Nama maksimal {MAX_SAVE_NAME} karakter"
            )));
            return;
        }
        if new == old {
            self.rename_collection = None;
            return;
        }
        if self
            .collections
            .iter()
            .enumerate()
            .any(|(other_index, collection)| other_index != index && collection.name == new)
        {
            self.status = Some(StatusMessage::error(format!(
                "Collection '{new}' sudah ada"
            )));
            return;
        }
        let Some(collection) = self.collections.get_mut(index) else {
            self.rename_collection = None;
            return;
        };
        collection.name = new.clone();
        collection.updated_at = now_ms();

        for pane in &mut self.tabs {
            if pane.current_name.as_deref() == Some(old.as_str()) {
                pane.current_name = Some(new.clone());
            }
        }

        self.rename_collection = None;
        self.persist(Some(format!("Collection diganti: {old} → {new}")));
        self.select_collection_visible(index);
    }

    fn select_collection_visible(&mut self, index: usize) {
        let rows = self.sidebar_rows();
        if let Some(position) = rows
            .iter()
            .position(|row| row == &SidebarRow::Collection(index))
        {
            *self.sidebar_state.selected_mut() = Some(position);
        } else {
            self.clamp_sidebar();
        }
    }

    fn request_delete_group(&mut self, group: &str) {
        let count = self
            .collections
            .iter()
            .filter(|collection| collection.group == group)
            .count();
        if count > 0 {
            self.status = Some(StatusMessage::error(format!(
                "Group '{group}' masih berisi {count} collection"
            )));
            return;
        }
        self.confirm = Some(ConfirmKind::DeleteGroup(group.to_string()));
    }

    fn delete_group(&mut self, group: &str) {
        self.groups.retain(|existing| existing != group);
        self.expanded_groups.remove(group);
        if self.group_filter.as_deref() == Some(group) {
            self.group_filter = None;
        }
        self.persist(Some(format!("Group dihapus: {group}")));
        self.clamp_sidebar();
    }

    pub fn all_groups(&self) -> Vec<String> {
        normalize_groups(self.groups.clone(), &self.collections)
    }

    fn visible_groups(&self) -> Vec<String> {
        self.all_groups()
            .into_iter()
            .filter(|group| {
                self.group_filter
                    .as_ref()
                    .is_none_or(|filter| group == filter)
            })
            .collect()
    }

    pub fn sidebar_rows(&self) -> Vec<SidebarRow> {
        let query = self.effective_sidebar_query().trim().to_lowercase();
        let mut rows = Vec::new();

        for group in self.visible_groups() {
            let group_matches = !query.is_empty() && group.to_lowercase().contains(&query);
            let children: Vec<usize> = self
                .collections
                .iter()
                .enumerate()
                .filter(|(_, collection)| {
                    collection.group == group
                        && (query.is_empty()
                            || group_matches
                            || self.collection_matches(collection, &query))
                })
                .map(|(index, _)| index)
                .collect();

            if !query.is_empty() && children.is_empty() && !group_matches {
                continue;
            }

            rows.push(SidebarRow::Group(group.clone()));
            if self.expanded_groups.contains(&group) {
                for index in children {
                    rows.push(SidebarRow::Collection(index));
                }
            }
        }

        rows
    }

    fn selected_sidebar_row(&self) -> Option<SidebarRow> {
        let index = self.sidebar_state.selected()?;
        self.sidebar_rows().into_iter().nth(index)
    }

    fn select_first_sidebar_row(&mut self) {
        let rows = self.sidebar_rows();
        if rows.is_empty() {
            *self.sidebar_state.selected_mut() = None;
            return;
        }
        let index = rows
            .iter()
            .position(|row| matches!(row, SidebarRow::Collection(_)))
            .unwrap_or(0);
        *self.sidebar_state.selected_mut() = Some(index);
    }

    fn remember_group(&mut self, group: &str) {
        let group = group.trim();
        if group.is_empty() {
            return;
        }
        if !self.groups.iter().any(|existing| existing == group) {
            self.groups.push(group.to_string());
        }
        self.expanded_groups.insert(group.to_string());
    }

    fn toggle_group(&mut self, group: &str) {
        if !self.expanded_groups.remove(group) {
            self.expanded_groups.insert(group.to_string());
        }
        self.select_group_row(group);
    }

    fn expand_group(&mut self, group: &str) {
        self.expanded_groups.insert(group.to_string());
        self.select_group_row(group);
    }

    fn collapse_group(&mut self, group: &str) {
        self.expanded_groups.remove(group);
        self.select_group_row(group);
    }

    fn select_group_row(&mut self, group: &str) {
        let rows = self.sidebar_rows();
        if let Some(index) = rows
            .iter()
            .position(|row| matches!(row, SidebarRow::Group(name) if name == group))
        {
            *self.sidebar_state.selected_mut() = Some(index);
        } else {
            self.clamp_sidebar();
        }
    }

    fn select_parent_group(&mut self, collection: usize) {
        let Some(item) = self.collections.get(collection) else {
            return;
        };
        let group = item.group.clone();
        self.select_group_row(&group);
    }

    fn open_move_dialog(&mut self) {
        if let Some(SidebarRow::Collection(index)) = self.selected_sidebar_row() {
            self.open_move_dialog_for(index);
        }
    }

    fn open_move_dialog_for(&mut self, collection: usize) {
        if collection >= self.collections.len() {
            return;
        }
        let options = self.all_groups();
        let current = self.collections[collection].group.clone();
        let selected = options
            .iter()
            .position(|group| group == &current)
            .unwrap_or(0);
        self.move_dialog = Some(MoveDialog {
            collection,
            options,
            selected,
            input: Input::default(),
            creating: false,
        });
    }

    fn handle_move_dialog(&mut self, event: &Event, key: &KeyEvent) {
        let creating = self
            .move_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.creating);

        if creating {
            match key.code {
                KeyCode::Esc => {
                    if let Some(dialog) = &mut self.move_dialog {
                        dialog.creating = false;
                    }
                }
                KeyCode::Enter => {
                    let group = self
                        .move_dialog
                        .as_ref()
                        .map(|dialog| dialog.input.value().trim().to_string())
                        .unwrap_or_default();
                    self.apply_move_group(group);
                }
                _ => {
                    if let Some(dialog) = &mut self.move_dialog {
                        dialog.input.handle_event(event);
                    }
                }
            }
            return;
        }

        match key.code {
            KeyCode::Esc => self.move_dialog = None,
            KeyCode::Up | KeyCode::Char('k') => {
                if let Some(dialog) = &mut self.move_dialog {
                    dialog.selected = dialog.selected.saturating_sub(1);
                }
            }
            KeyCode::Down | KeyCode::Char('j') => {
                if let Some(dialog) = &mut self.move_dialog {
                    dialog.selected = (dialog.selected + 1).min(dialog.options.len());
                }
            }
            KeyCode::Char('n') => {
                if let Some(dialog) = &mut self.move_dialog {
                    dialog.creating = true;
                    dialog.input = Input::default();
                }
            }
            KeyCode::Enter => {
                let choice = self
                    .move_dialog
                    .as_ref()
                    .and_then(|dialog| dialog.options.get(dialog.selected).cloned());
                if let Some(group) = choice {
                    self.apply_move_group(group);
                } else if let Some(dialog) = &mut self.move_dialog {
                    dialog.creating = true;
                    dialog.input = Input::default();
                }
            }
            _ => {}
        }
    }

    fn apply_move_group(&mut self, group: String) {
        let Some(dialog) = self.move_dialog.take() else {
            return;
        };
        let index = dialog.collection;
        if index >= self.collections.len() {
            return;
        }

        let group = group.trim();
        let group = if group.is_empty() {
            DEFAULT_GROUP.to_string()
        } else {
            group.to_string()
        };
        if self.collections[index].group == group {
            self.status = Some(StatusMessage::info("Group tidak berubah"));
            return;
        }

        let name = self.collections[index].name.clone();
        let old_group = self.collections[index].group.clone();
        self.remember_group(&old_group);
        self.remember_group(&group);
        self.collections[index].group = group.clone();
        self.collections[index].updated_at = now_ms();
        for pane in &mut self.tabs {
            if pane.current_name.as_deref() == Some(name.as_str()) {
                pane.group = group.clone();
            }
        }
        self.persist(Some(format!("Dipindah: {name} → {group}")));
        self.select_visible_collection(index);
    }

    fn select_visible_collection(&mut self, collection: usize) {
        let Some(item) = self.collections.get(collection) else {
            return;
        };
        let group = item.group.clone();
        if self
            .group_filter
            .as_ref()
            .is_none_or(|filter| filter == &group)
        {
            self.expanded_groups.insert(group);
            let rows = self.sidebar_rows();
            if let Some(position) = rows
                .iter()
                .position(|row| row == &SidebarRow::Collection(collection))
            {
                *self.sidebar_state.selected_mut() = Some(position);
                return;
            }
        }
        self.clamp_sidebar();
    }

    fn open_export(&mut self) {
        let spec = self.request_spec();
        match curl::export(&spec) {
            Ok(command) => {
                self.export_dialog = Some(ExportDialog { command, scroll: 0 });
                self.export_view_height = 1;
            }
            Err(error) => {
                self.status = Some(StatusMessage::error(error));
            }
        }
    }

    fn handle_export_dialog(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.export_dialog = None,
            KeyCode::Enter | KeyCode::Char('c') | KeyCode::Char('y') => self.copy_export(),
            KeyCode::Char('j') | KeyCode::Down => self.scroll_export(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_export(-1),
            KeyCode::PageDown => {
                self.scroll_export(self.export_view_height.max(1) as isize);
            }
            KeyCode::PageUp => {
                self.scroll_export(-(self.export_view_height.max(1) as isize));
            }
            KeyCode::Char('g') => {
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.scroll = 0;
                }
            }
            KeyCode::Char('G') => {
                let max = self.export_max_scroll();
                if let Some(dialog) = &mut self.export_dialog {
                    dialog.scroll = max;
                }
            }
            _ => {}
        }
    }

    fn scroll_export(&mut self, delta: isize) {
        let max = self.export_max_scroll() as isize;
        if let Some(dialog) = &mut self.export_dialog {
            dialog.scroll = (dialog.scroll as isize + delta).clamp(0, max) as u16;
        }
    }

    fn export_max_scroll(&self) -> u16 {
        let lines = self
            .export_dialog
            .as_ref()
            .map_or(0, |dialog| dialog.command.lines().count());
        lines
            .saturating_sub(self.export_view_height.max(1) as usize)
            .min(u16::MAX as usize) as u16
    }

    fn handle_help(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc | KeyCode::Char('?') => self.help_open = false,
            KeyCode::Char('j') | KeyCode::Down => self.scroll_help(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_help(-1),
            KeyCode::PageDown => {
                self.scroll_help(self.help_view_height.max(1) as isize);
            }
            KeyCode::PageUp => {
                self.scroll_help(-(self.help_view_height.max(1) as isize));
            }
            KeyCode::Char('g') => self.help_scroll = 0,
            KeyCode::Char('G') => self.help_scroll = self.help_max_scroll(),
            _ => {}
        }
    }

    fn scroll_help(&mut self, delta: isize) {
        let max = self.help_max_scroll() as isize;
        self.help_scroll = (self.help_scroll as isize + delta).clamp(0, max) as u16;
    }

    fn help_max_scroll(&self) -> u16 {
        let lines = HELP_TEXT.lines().count();
        lines
            .saturating_sub(self.help_view_height.max(1) as usize)
            .min(u16::MAX as usize) as u16
    }

    fn open_search(&mut self) {
        let Some(response) = &self.pane().response else {
            self.status = Some(StatusMessage::info("Tidak ada response"));
            return;
        };
        if response.error.is_some() {
            self.status = Some(StatusMessage::info("Response error tidak bisa dicari"));
            return;
        }
        if response.rendered.is_empty() {
            self.status = Some(StatusMessage::info("Response kosong"));
            return;
        }
        let query = self
            .pane()
            .search
            .as_ref()
            .map(|search| search.query.clone())
            .unwrap_or_default();
        self.pane_mut().response_view = ResponseView::Body;
        self.pane_mut().search_input = Some(Input::new(query));
        self.focus = Focus::Response;
    }

    fn handle_search_input(&mut self, event: &Event, key: &KeyEvent) {
        if key.code == KeyCode::Esc {
            self.pane_mut().search_input = None;
            return;
        }
        if key.code == KeyCode::Enter {
            let query = self
                .pane()
                .search_input
                .as_ref()
                .map(|input| input.value().trim().to_string())
                .unwrap_or_default();
            let matches = self.compute_matches(&query);
            self.pane_mut().search_input = None;

            if query.is_empty() {
                self.pane_mut().search = None;
                return;
            }
            if matches.is_empty() {
                self.pane_mut().search = None;
                self.status = Some(StatusMessage::info("Tidak ditemukan"));
                return;
            }

            let line = matches[0];
            let total = matches.len();
            self.pane_mut().search = Some(ResponseSearch {
                query,
                matches,
                current: 0,
            });
            self.scroll_to_match(line);
            self.status = Some(StatusMessage::info(format!("1/{total}")));
            return;
        }
        if let Some(input) = &mut self.pane_mut().search_input {
            input.handle_event(event);
        }
    }

    fn compute_matches(&self, query: &str) -> Vec<usize> {
        let needle = query.to_lowercase();
        if needle.is_empty() {
            return Vec::new();
        }
        self.pane()
            .response
            .as_ref()
            .map(|response| {
                response
                    .rendered
                    .lines()
                    .enumerate()
                    .filter(|(_, line)| line.to_lowercase().contains(&needle))
                    .map(|(index, _)| index)
                    .collect()
            })
            .unwrap_or_default()
    }

    fn scroll_to_match(&mut self, line: usize) {
        let max = self.pane().response_max_scroll();
        let target = (line.min(u16::MAX as usize) as u16).min(max);
        self.pane_mut().response_scroll = target;
    }

    fn next_search(&mut self, forward: bool) {
        let Some(search) = self.pane().search.as_ref() else {
            return;
        };
        let total = search.matches.len();
        if total == 0 {
            return;
        }
        let next = if forward {
            (search.current + 1) % total
        } else {
            (search.current + total - 1) % total
        };
        let line = search.matches[next];
        self.pane_mut().search.as_mut().unwrap().current = next;
        self.scroll_to_match(line);
        self.status = Some(StatusMessage::info(format!("{}/{}", next + 1, total)));
    }

    fn toggle_response_view(&mut self) {
        let view = match self.pane().response_view {
            ResponseView::Body => ResponseView::Headers,
            ResponseView::Headers => ResponseView::Body,
        };
        self.pane_mut().response_view = view;
        self.pane_mut().response_scroll = 0;
        self.pane_mut().response_hscroll = 0;
    }

    fn copy_export(&mut self) {
        let Some(dialog) = self.export_dialog.as_ref() else {
            return;
        };
        let command = dialog.command.clone();
        if self.copy_text(command, "Curl") {
            self.export_dialog = None;
        }
    }

    fn copy_current(&mut self) {
        match self.copy_target() {
            Some((text, label)) => {
                self.copy_text(text, label);
            }
            None => {
                self.status = Some(StatusMessage::info("Tidak ada teks untuk disalin"));
            }
        }
    }

    fn copy_target(&self) -> Option<(String, &'static str)> {
        match self.focus {
            Focus::Url => {
                let url = self.pane().url.value().to_string();
                (!url.is_empty()).then_some((url, "URL"))
            }
            Focus::RequestContent if self.pane().section == RequestSection::Body => {
                let body = self.pane().body_text();
                (!body.is_empty()).then_some((body, "Body"))
            }
            Focus::Response => {
                let response = self.pane().response.as_ref()?;
                if self.pane().response_view == ResponseView::Headers {
                    let text = response.headers_text();
                    return (!text.is_empty()).then_some((text, "Headers"));
                }
                if let Some(error) = &response.error {
                    (!error.is_empty()).then_some((error.clone(), "Response"))
                } else {
                    (!response.rendered.is_empty())
                        .then_some((response.rendered.clone(), "Response"))
                }
            }
            _ => None,
        }
    }

    fn copy_text(&mut self, text: String, label: &str) -> bool {
        if text.is_empty() {
            self.status = Some(StatusMessage::info(format!("{label} kosong")));
            return false;
        }
        match execute!(stdout(), CopyToClipboard::to_clipboard_from(text)) {
            Ok(()) => {
                self.status = Some(StatusMessage::success(format!(
                    "{label} disalin ke clipboard"
                )));
                true
            }
            Err(error) => {
                self.status = Some(StatusMessage::error(format!(
                    "Gagal menyalin ke clipboard: {error}"
                )));
                false
            }
        }
    }

    fn open_save(&mut self) {
        let pane = self.pane();
        let name = pane
            .current_name
            .clone()
            .or_else(|| pane.draft_title.clone())
            .unwrap_or_default();
        let group = if pane.current_name.is_none() {
            self.group_filter
                .clone()
                .unwrap_or_else(|| pane.group.clone())
        } else {
            pane.group.clone()
        };
        let group = if group.trim().is_empty() {
            DEFAULT_GROUP.to_string()
        } else {
            group
        };
        self.save_dialog = Some(SaveDialog {
            name: Input::new(name),
            group: Input::new(group),
            field: SaveField::Name,
        });
    }

    fn finish_save(&mut self) {
        let Some(dialog) = self.save_dialog.as_ref() else {
            return;
        };
        let name = dialog.name.value().trim().to_string();
        let group = dialog.group.value().trim().to_string();
        let group = if group.is_empty() {
            DEFAULT_GROUP.to_string()
        } else {
            group
        };

        if name.is_empty() {
            self.status = Some(StatusMessage::error("Nama koleksi tidak boleh kosong"));
            return;
        }
        if name.chars().count() > MAX_SAVE_NAME {
            self.status = Some(StatusMessage::error(format!(
                "Nama maksimal {MAX_SAVE_NAME} karakter"
            )));
            return;
        }

        let collection = self.pane().to_collection(name.clone(), group.clone());
        let existing = self.collections.iter().position(|item| item.name == name);
        let same_name = self.pane().current_name.as_deref() == Some(name.as_str());

        if existing.is_some() && !same_name {
            self.pending_save = Some(collection);
            self.confirm = Some(ConfirmKind::OverwriteCollection(name));
            return;
        }

        if let Some(index) = existing {
            self.collections[index] = collection;
        } else {
            self.collections.push(collection);
        }

        self.save_dialog = None;
        self.remember_group(&group);
        let pane = self.pane_mut();
        pane.current_name = Some(name.clone());
        pane.group = group;
        pane.dirty = false;
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection_by_name(&name);
    }

    fn overwrite_confirmed(&mut self) {
        let Some(collection) = self.pending_save.take() else {
            self.confirm = None;
            return;
        };
        let name = collection.name.clone();
        let group = collection.group.clone();

        if let Some(index) = self.collections.iter().position(|item| item.name == name) {
            self.collections[index] = collection;
        } else {
            self.collections.push(collection);
        }

        self.save_dialog = None;
        self.confirm = None;
        self.remember_group(&group);
        let pane = self.pane_mut();
        pane.current_name = Some(name.clone());
        pane.group = group;
        pane.dirty = false;
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection_by_name(&name);
    }

    fn apply_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::DeleteCollection(index) => self.delete_collection(index),
            ConfirmKind::OverwriteCollection(_) => self.overwrite_confirmed(),
            ConfirmKind::DeleteGroup(name) => {
                self.delete_group(&name);
                self.confirm = None;
            }
            ConfirmKind::ClearHistory => {
                self.confirm = None;
                self.clear_history();
            }
            ConfirmKind::CloseOtherTabs => {
                self.confirm = None;
                self.close_other_tabs();
            }
            ConfirmKind::ClosePane(id) => {
                self.confirm = None;
                self.close_pane(id);
            }
            ConfirmKind::Quit => {
                self.confirm = None;
                self.quit = true;
                self.abort_all();
            }
        }
    }

    fn cancel_confirm(&mut self, _kind: ConfirmKind) {
        self.confirm = None;
    }

    fn delete_collection(&mut self, index: usize) {
        if index >= self.collections.len() {
            self.confirm = None;
            return;
        }
        let removed = self.collections.remove(index);
        for pane in &mut self.tabs {
            if pane.current_name.as_deref() == Some(removed.name.as_str()) {
                pane.current_name = None;
                pane.dirty = true;
            }
        }
        self.persist(Some(format!("Dihapus: {}", removed.name)));
        self.confirm = None;
        self.clamp_sidebar();
    }

    fn persist(&mut self, success: Option<String>) {
        match storage::save(&self.store_path, &self.collections, &self.groups) {
            Ok(()) => {
                if let Some(message) = success {
                    self.status = Some(StatusMessage::success(message));
                }
            }
            Err(err) => {
                self.status = Some(StatusMessage::error(format!("Gagal menyimpan: {err:#}")));
            }
        }
    }

    fn move_group_to(&mut self, source: &str, target: &str) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk menggeser group",
            ));
            return;
        }
        self.groups = self.all_groups();
        let Some(from) = self.groups.iter().position(|group| group == source) else {
            return;
        };
        let Some(to) = self.groups.iter().position(|group| group == target) else {
            return;
        };
        if from == to {
            return;
        }
        let group = self.groups.remove(from);
        self.groups.insert(to, group);
        self.persist(Some(format!("Group digeser: {source}")));
        self.select_group_row(source);
    }

    fn move_collection_to(&mut self, source: usize, target: usize) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk menggeser collection",
            ));
            return;
        }
        let Some(source_collection) = self.collections.get(source) else {
            return;
        };
        let Some(target_collection) = self.collections.get(target) else {
            return;
        };
        if source_collection.group != target_collection.group {
            return;
        }
        let group = source_collection.group.clone();
        let dragged_name = source_collection.name.clone();
        let indices: Vec<usize> = self
            .collections
            .iter()
            .enumerate()
            .filter(|(_, collection)| collection.group == group)
            .map(|(index, _)| index)
            .collect();
        let Some(from) = indices.iter().position(|&index| index == source) else {
            return;
        };
        let Some(to) = indices.iter().position(|&index| index == target) else {
            return;
        };
        if from == to {
            return;
        }
        let mut items: Vec<Collection> = indices
            .iter()
            .filter_map(|&index| self.collections.get(index).cloned())
            .collect();
        let item = items.remove(from);
        items.insert(to, item);
        for (slot, item) in indices.into_iter().zip(items) {
            self.collections[slot] = item;
        }
        self.persist(Some(format!("Collection digeser: {dragged_name}")));
        if let Some(index) = self
            .collections
            .iter()
            .position(|collection| collection.name == dragged_name)
        {
            self.select_collection_visible(index);
        }
    }

    fn move_collection_to_group(&mut self, index: usize, group: &str) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk memindahkan collection",
            ));
            return;
        }
        let Some(collection) = self.collections.get_mut(index) else {
            return;
        };
        if collection.group == group {
            return;
        }
        collection.group = group.to_string();
        collection.updated_at = now_ms();
        let name = collection.name.clone();
        for pane in &mut self.tabs {
            if pane.current_name.as_deref() == Some(name.as_str()) {
                pane.group = group.to_string();
            }
        }
        self.remember_group(group);
        self.persist(Some(format!("Collection dipindah: {name} → {group}")));
        self.select_collection_visible(index);
    }

    fn sort_groups(&mut self) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk mengurutkan group",
            ));
            return;
        }
        self.groups = self.all_groups();
        if self.groups.len() < 2 {
            self.status = Some(StatusMessage::info("Tidak ada yang perlu diurutkan"));
            return;
        }
        let selected = self.selected_sidebar_row();
        let selected_collection = match selected {
            Some(SidebarRow::Collection(index)) => self
                .collections
                .get(index)
                .map(|collection| collection.name.clone()),
            _ => None,
        };
        self.groups.sort_by(|left, right| {
            left.to_lowercase()
                .cmp(&right.to_lowercase())
                .then_with(|| left.cmp(right))
        });
        self.persist(Some("Group diurutkan".to_string()));
        if let Some(name) = selected_collection {
            if let Some(index) = self
                .collections
                .iter()
                .position(|collection| collection.name == name)
            {
                self.select_collection_visible(index);
            }
        } else if let Some(SidebarRow::Group(group)) = selected {
            self.select_group_row(&group);
        } else {
            self.clamp_sidebar();
        }
    }

    fn sort_group_collections(&mut self, group: &str) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk mengurutkan collection",
            ));
            return;
        }
        let indices: Vec<usize> = self
            .collections
            .iter()
            .enumerate()
            .filter(|(_, collection)| collection.group == group)
            .map(|(index, _)| index)
            .collect();
        if indices.len() < 2 {
            self.status = Some(StatusMessage::info("Tidak ada yang perlu diurutkan"));
            return;
        }
        let selected_name = match self.selected_sidebar_row() {
            Some(SidebarRow::Collection(index)) => self
                .collections
                .get(index)
                .map(|collection| collection.name.clone()),
            _ => None,
        };
        let mut items: Vec<Collection> = indices
            .iter()
            .filter_map(|&index| self.collections.get(index).cloned())
            .collect();
        items.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.name.cmp(&right.name))
        });
        for (slot, item) in indices.into_iter().zip(items) {
            self.collections[slot] = item;
        }
        self.persist(Some(format!("Collection di group '{group}' diurutkan")));
        if let Some(name) = selected_name {
            if let Some(index) = self
                .collections
                .iter()
                .position(|collection| collection.name == name)
            {
                self.select_collection_visible(index);
            }
        } else {
            self.select_group_row(group);
        }
    }

    fn move_sidebar_row(&mut self, delta: isize) {
        match self.selected_sidebar_row() {
            Some(SidebarRow::Group(group)) => self.move_group(&group, delta),
            Some(SidebarRow::Collection(_)) => self.move_sidebar_collection(delta),
            None => {}
        }
    }

    fn move_group(&mut self, group: &str, delta: isize) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk menggeser group",
            ));
            return;
        }
        self.groups = self.all_groups();
        let Some(position) = self.groups.iter().position(|item| item == group) else {
            return;
        };
        let target = (position as isize + delta).clamp(0, self.groups.len() as isize - 1) as usize;
        if target == position {
            return;
        }
        self.groups.swap(position, target);
        self.persist(Some(format!("Group digeser: {group}")));
        self.select_group_row(group);
    }

    fn move_sidebar_collection(&mut self, delta: isize) {
        if !self.sidebar_query.trim().is_empty() || self.sidebar_input.is_some() {
            self.status = Some(StatusMessage::info(
                "Hapus filter pencarian untuk menggeser collection",
            ));
            return;
        }
        let Some(SidebarRow::Collection(index)) = self.selected_sidebar_row() else {
            return;
        };
        let Some(collection) = self.collections.get(index) else {
            return;
        };
        let group = collection.group.clone();
        let indices: Vec<usize> = self
            .collections
            .iter()
            .enumerate()
            .filter(|(_, item)| item.group == group)
            .map(|(index, _)| index)
            .collect();
        let Some(position) = indices.iter().position(|&item| item == index) else {
            return;
        };
        let target_position =
            (position as isize + delta).clamp(0, indices.len() as isize - 1) as usize;
        if target_position == position {
            return;
        }
        let other = indices[target_position];
        self.collections.swap(index, other);
        let name = self.collections[other].name.clone();
        self.collections[other].updated_at = now_ms();
        self.persist(Some(format!("Collection digeser: {name}")));
        self.select_collection_visible(other);
    }

    fn page_sidebar(&mut self, up: bool) {
        let delta = if up { -SIDEBAR_PAGE } else { SIDEBAR_PAGE };
        self.move_sidebar(delta)
    }

    fn move_sidebar(&mut self, delta: isize) {
        let len = self.sidebar_rows().len();
        if len == 0 {
            return;
        }
        let current = self.sidebar_state.selected().unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, len as isize - 1) as usize;
        *self.sidebar_state.selected_mut() = Some(next);
    }

    fn clamp_sidebar(&mut self) {
        let len = self.sidebar_rows().len();
        if len == 0 {
            *self.sidebar_state.selected_mut() = None;
            return;
        }
        let index = self.sidebar_state.selected().unwrap_or(0).min(len - 1);
        *self.sidebar_state.selected_mut() = Some(index);
    }

    fn cycle_group_filter(&mut self, delta: isize) {
        let mut options: Vec<Option<String>> = vec![None];
        options.extend(self.all_groups().into_iter().map(Some));

        let current = options
            .iter()
            .position(|option| option == &self.group_filter)
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(options.len() as isize) as usize;
        self.group_filter = options[next].clone();
        self.select_first_sidebar_row();
    }

    fn select_collection_by_name(&mut self, name: &str) {
        if let Some(index) = self.collections.iter().position(|item| item.name == name) {
            self.select_collection(index);
        }
    }

    fn select_collection(&mut self, index: usize) {
        let Some(item) = self.collections.get(index) else {
            return;
        };
        let group = item.group.clone();
        self.group_filter = None;
        self.sidebar_query.clear();
        self.sidebar_input = None;
        self.expanded_groups.insert(group);
        let rows = self.sidebar_rows();
        if let Some(position) = rows
            .iter()
            .position(|row| row == &SidebarRow::Collection(index))
        {
            *self.sidebar_state.selected_mut() = Some(position);
        } else {
            self.clamp_sidebar();
        }
    }

    fn open_selected(&mut self) {
        match self.selected_sidebar_row() {
            Some(SidebarRow::Group(group)) => self.toggle_group(&group),
            Some(SidebarRow::Collection(index)) => self.open_collection(index),
            None => {}
        }
    }

    fn open_collection(&mut self, collection_index: usize) {
        let Some(collection) = self.collections.get(collection_index).cloned() else {
            return;
        };

        if let Some(index) = self
            .tabs
            .iter()
            .position(|pane| pane.current_name.as_deref() == Some(collection.name.as_str()))
        {
            self.active_tab = index;
        } else {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs
                .push(RequestPane::from_collection(id, collection.clone()));
            self.active_tab = self.tabs.len() - 1;
        }
        self.status = Some(StatusMessage::info(format!("Dibuka: {}", collection.name)));
    }

    fn confirm_delete(&mut self, index: usize) {
        if index < self.collections.len() {
            self.confirm = Some(ConfirmKind::DeleteCollection(index));
        }
    }

    fn duplicate_collection(&mut self, index: usize) {
        let Some(original) = self.collections.get(index).cloned() else {
            return;
        };
        let name = self.duplicate_collection_name(&original.name);
        let mut copy = original;
        copy.name = name.clone();
        copy.updated_at = now_ms();
        let group = copy.group.clone();
        self.collections.push(copy);
        self.remember_group(&group);
        let new_index = self.collections.len() - 1;
        self.persist(Some(format!("Collection disalin: {name}")));
        self.select_collection_visible(new_index);
    }

    fn duplicate_collection_name(&self, name: &str) -> String {
        let mut counter = 1;
        loop {
            let suffix = if counter == 1 {
                " (copy)".to_string()
            } else {
                format!(" (copy {counter})")
            };
            let available = MAX_SAVE_NAME.saturating_sub(suffix.chars().count());
            let base: String = name.chars().take(available).collect();
            let candidate = format!("{}{}", base.trim_end(), suffix);
            if !self
                .collections
                .iter()
                .any(|collection| collection.name == candidate)
            {
                return candidate;
            }
            counter += 1;
        }
    }

    fn duplicate_tab(&mut self) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let duplicate = self.pane().duplicate(id);
        let insert_at = self.active_tab + 1;
        self.tabs.insert(insert_at, duplicate);
        self.active_tab = insert_at;
        self.focus = Focus::Url;
        self.status = Some(StatusMessage::info("Tab diduplikasi"));
    }

    pub fn new_tab(&mut self) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(RequestPane::blank(id));
        self.active_tab = self.tabs.len() - 1;
        self.focus = Focus::Url;
        self.status = Some(StatusMessage::info("Tab baru"));
    }

    fn request_close_tab(&mut self) {
        let pane = self.pane();
        if pane.dirty {
            self.confirm = Some(ConfirmKind::ClosePane(pane.id));
        } else {
            self.close_pane(pane.id);
        }
    }

    fn request_close_other_tabs(&mut self) {
        if self.tabs.len() <= 1 {
            self.status = Some(StatusMessage::info("Tidak ada tab lain"));
            return;
        }
        let active = self.pane().id;
        let dirty = self.tabs.iter().any(|pane| pane.id != active && pane.dirty);
        if dirty {
            self.confirm = Some(ConfirmKind::CloseOtherTabs);
        } else {
            self.close_other_tabs();
        }
    }

    fn close_other_tabs(&mut self) {
        let keep_id = self.pane().id;
        let mut pending = Vec::new();
        for pane in &mut self.tabs {
            if pane.id == keep_id {
                continue;
            }
            if let Some(handle) = pane.abort_handle.take() {
                handle.abort();
            }
            if let Some(id) = pane.pending_history.take() {
                pending.push(id);
            }
        }
        self.tabs.retain(|pane| pane.id == keep_id);
        self.active_tab = 0;
        for id in pending {
            self.complete_history(id, None, None, Some("Dibatalkan".to_string()));
        }
        self.status = Some(StatusMessage::info("Tab lain ditutup"));
    }

    fn close_pane(&mut self, id: u64) {
        let Some(index) = self.tabs.iter().position(|pane| pane.id == id) else {
            return;
        };
        if let Some(handle) = self.tabs[index].abort_handle.take() {
            handle.abort();
        }
        let pending = self.tabs[index].pending_history.take();
        self.tabs.remove(index);
        if let Some(id) = pending {
            self.complete_history(id, None, None, Some("Dibatalkan".to_string()));
        }

        if self.tabs.is_empty() {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            self.tabs.push(RequestPane::blank(id));
        }
        self.active_tab = index.min(self.tabs.len() - 1);
    }

    fn move_tab_to(&mut self, target: usize) {
        if target >= self.tabs.len() || target == self.active_tab {
            return;
        }
        let tab = self.tabs.remove(self.active_tab);
        self.tabs.insert(target, tab);
        self.active_tab = target;
        self.status = Some(StatusMessage::info("Tab dipindah"));
    }

    fn move_tab(&mut self, delta: isize) {
        let len = self.tabs.len();
        if len <= 1 {
            return;
        }
        let target = (self.active_tab as isize + delta).clamp(0, len as isize - 1) as usize;
        if target == self.active_tab {
            return;
        }
        self.tabs.swap(self.active_tab, target);
        self.active_tab = target;
        self.status = Some(StatusMessage::info("Tab dipindah"));
    }

    fn switch_tab(&mut self, delta: isize) {
        let len = self.tabs.len();
        if len <= 1 {
            return;
        }
        self.active_tab = (self.active_tab as isize + delta).rem_euclid(len as isize) as usize;
    }

    fn open_import(&mut self) {
        let mut input = TextArea::default();
        input.set_placeholder_text(
            "curl -X POST https://api.example.com \\\n  -H 'Content-Type: application/json' \\\n  -d '{\"key\": \"value\"}'",
        );
        self.import_dialog = Some(ImportDialog { input });
    }

    fn import_request(&mut self, request: ImportedRequest) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut pane = RequestPane::blank(id);
        pane.method = request.method;
        pane.url = Input::new(request.url);
        pane.params = request.params;
        pane.headers = request.headers;
        pane.body = textarea_from_text(&request.body);
        pane.body_mode = request.body_mode;
        pane.draft_title = Some("Imported".to_string());
        pane.dirty = true;
        pane.group = self
            .group_filter
            .clone()
            .unwrap_or_else(|| DEFAULT_GROUP.to_string());
        *pane.param_state.selected_mut() = (!pane.params.is_empty()).then_some(0);
        *pane.header_state.selected_mut() = (!pane.headers.is_empty()).then_some(0);
        self.tabs.push(pane);
        self.active_tab = self.tabs.len() - 1;
        self.focus = Focus::Url;
        self.status = Some(StatusMessage::success("Curl diimpor"));
    }

    fn abort_active(&mut self) {
        let pane = self.pane_mut();
        if let Some(handle) = pane.abort_handle.take() {
            handle.abort();
        }
        let pending = pane.pending_history.take();
        pane.mode = PaneMode::Normal;
        pane.response = Some(ResponseData {
            error: Some("Dibatalkan".to_string()),
            ..ResponseData::default()
        });
        pane.response_scroll = 0;
        pane.response_hscroll = 0;
        pane.search = None;
        pane.search_input = None;
        if let Some(id) = pending {
            self.complete_history(id, None, None, Some("Dibatalkan".to_string()));
        }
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

fn textarea_from_text(text: &str) -> TextArea<'static> {
    let mut textarea = if text.is_empty() {
        TextArea::default()
    } else {
        TextArea::new(text.split('\n').map(ToString::to_string).collect())
    };
    textarea.set_placeholder_text("{\n  \"key\": \"value\"\n}");
    textarea
}

fn is_ctrl(key: &KeyEvent, ch: char) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char(ch)
}

fn insert_paste(input: &mut Input, text: &str) {
    for ch in text.chars() {
        let ch = if ch == '\n' || ch == '\r' { ' ' } else { ch };
        input.handle(InputRequest::InsertChar(ch));
    }
}

pub const HELP_TEXT: &str = "\
GLOBAL
  q, Ctrl+C        Keluar
  ?                Buka/tutup bantuan
  Tab / Shift+Tab  Pindah fokus
  Ctrl+S / F5      Kirim request
  F6               Toggle body Raw/Multipart
  s                Simpan collection
  n                Tab request baru
  D                Duplikasi tab aktif
  x / Ctrl+W       Tutup tab aktif (konfirmasi jika dirty)
  X                Tutup semua tab lain
  q                Keluar (konfirmasi jika ada tab dirty)
  Ctrl+Left/Right  Pindah tab request
  Ctrl+Shift+Left/Right  Geser tab aktif
  E                Preview export curl
  I                Import curl
  H                Riwayat request
  A                Auth Basic/Bearer/API key
  S                Settings (timeout, history, highlight)
  W                Simpan response body ke file
  P                Import Postman Collection
  y                Copy URL/body/response sesuai fokus

SIDEBAR
  Ctrl+U/Ctrl+D    Pindah halaman
  Up/Down, j/k     Pindah baris pohon
  Shift+Up/Down    Geser urutan collection/group
  Enter / Space    Buka/lipat group; buka collection
  Left/Right, h/l  Lipat/buka group
  /                Cari collection (nama/URL/method/group)
  Esc              Hapus filter pencarian
  r                Rename collection/group
  c                Salin collection
  o                Urutkan collection dalam group
  O                Urutkan semua group
  g                Pindah collection ke group
  d                Hapus collection/group kosong
  [ / ]            Filter group

REQUEST
  i / Enter        Edit URL / sel / body
  Ctrl+F           Format JSON body (saat fokus Body)
  F6               Toggle Raw/Multipart
  m                Ganti method
  Left/Right       Pilih Params/Headers/Body
  a / d / Space    Tambah / hapus / toggle baris
  Shift+Up/Down    Geser urutan baris
  Tab / Shift+Tab  Pindah kolom atau field
  Esc              Simpan buffer dan kembali
  Ctrl+S           Kirim

RESPONSE
  j/k, PgUp/PgDn   Scroll
  g/G              Atas/bawah
  h/l              Scroll horizontal
  w                Toggle wrap
  v                Toggle Body/Headers
  /                Cari di body
  n / N            Hasil berikutnya/sebelumnya
  Esc              Hapus pencarian
  y                Copy response/headers

MOUSE
  Klik             Fokus/aksi pada elemen
  Drag tab         Geser urutan tab
  Drag sidebar     Geser urutan collection/group
  Wheel            Scroll sidebar/tabel/body/response
";

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        )
    }

    fn visible_collections(app: &App) -> Vec<usize> {
        app.sidebar_rows()
            .into_iter()
            .filter_map(|row| match row {
                SidebarRow::Collection(index) => Some(index),
                SidebarRow::Group(_) => None,
            })
            .collect()
    }

    fn select_collection_row(app: &mut App, collection: usize) {
        let position = app
            .sidebar_rows()
            .iter()
            .position(|row| row == &SidebarRow::Collection(collection))
            .expect("collection row");
        *app.sidebar_state.selected_mut() = Some(position);
    }

    fn collection(name: &str, group: &str) -> Collection {
        Collection {
            name: name.to_string(),
            group: group.to_string(),
            method: Method::Patch,
            url: "https://example.com/items".to_string(),
            params: vec![Row {
                key: "page".to_string(),
                value: "2".to_string(),
                enabled: true,
            }],
            headers: vec![Row {
                key: "Accept".to_string(),
                value: "application/json".to_string(),
                enabled: true,
            }],
            body: "{\n  \"name\": \"x\"\n}".to_string(),
            body_mode: BodyMode::Raw,
            updated_at: 0,
        }
    }

    #[test]
    fn pane_collection_roundtrip_includes_group() {
        let mut app = app();
        let pane = app.pane_mut();
        pane.method = Method::Post;
        pane.url = Input::new("https://example.com".to_string());
        pane.params = collection("x", "Demo").params;
        pane.body = textarea_from_text("{\n  \"a\": 1\n}");

        let collection = pane.to_collection("saved".to_string(), "Demo".to_string());
        assert_eq!(collection.name, "saved");
        assert_eq!(collection.group, "Demo");
        assert_eq!(collection.method, Method::Post);
        assert_eq!(collection.body, "{\n  \"a\": 1\n}");
    }

    #[test]
    fn opening_collection_creates_and_reuses_tabs() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo"), collection("two", "Other")],
            Vec::new(),
            None,
        );

        app.open_selected();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.pane().current_name.as_deref(), Some("one"));

        app.open_selected();
        assert_eq!(app.tabs.len(), 2);

        select_collection_row(&mut app, 1);
        app.open_selected();
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.pane().current_name.as_deref(), Some("two"));
    }

    #[test]
    fn group_filter_limits_visible_collections() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo"), collection("two", "Other")],
            Vec::new(),
            None,
        );
        assert_eq!(visible_collections(&app), vec![0, 1]);

        app.group_filter = Some("Demo".to_string());
        assert_eq!(visible_collections(&app), vec![0]);

        app.cycle_group_filter(1);
        assert_eq!(app.group_filter, Some("Other".to_string()));
        assert_eq!(visible_collections(&app), vec![1]);
    }

    #[test]
    fn add_delete_and_toggle_rows() {
        let mut app = app();
        let pane = app.pane_mut();
        pane.add_row(RequestSection::Params);
        assert_eq!(pane.params.len(), 1);
        assert_eq!(pane.param_state.selected(), Some(0));

        pane.toggle_row(RequestSection::Params);
        assert!(!pane.params[0].enabled);

        pane.add_row(RequestSection::Params);
        assert_eq!(pane.params.len(), 2);
        assert_eq!(pane.param_state.selected(), Some(1));

        pane.delete_row(RequestSection::Params);
        assert_eq!(pane.params.len(), 1);
        assert_eq!(pane.param_state.selected(), Some(0));
    }

    #[test]
    fn cell_advance_walks_key_value_then_next_row() {
        let mut app = app();
        app.pane_mut().params = vec![Row::default(), Row::default()];

        app.advance_cell(RequestSection::Params, 0, Col::Key, true);
        assert_eq!(
            app.pane().mode,
            PaneMode::Editing(EditTarget::ParamCell {
                row: 0,
                col: Col::Value
            })
        );

        app.advance_cell(RequestSection::Params, 0, Col::Value, true);
        assert_eq!(
            app.pane().mode,
            PaneMode::Editing(EditTarget::ParamCell {
                row: 1,
                col: Col::Key
            })
        );

        app.advance_cell(RequestSection::Params, 1, Col::Value, true);
        assert_eq!(app.pane().mode, PaneMode::Normal);
        assert_eq!(app.focus, Focus::RequestContent);
    }

    #[test]
    fn response_scroll_clamps_to_content() {
        let mut app = app();
        app.pane_mut().response = Some(ResponseData {
            rendered: "a\nb\nc".to_string(),
            ..ResponseData::default()
        });
        app.pane_mut().scroll_response(10);
        assert_eq!(app.pane().response_scroll, 2);
        app.pane_mut().scroll_response(-10);
        assert_eq!(app.pane().response_scroll, 0);
    }

    #[test]
    fn new_and_close_tabs_keep_one_blank_pane() {
        let mut app = app();
        assert_eq!(app.tabs.len(), 1);
        app.new_tab();
        assert_eq!(app.tabs.len(), 2);
        app.request_close_tab();
        assert_eq!(app.tabs.len(), 1);
        app.request_close_tab();
        assert_eq!(app.tabs.len(), 1);
        assert!(app.pane().current_name.is_none());
    }

    #[test]
    fn saving_writes_group_and_persists() {
        let path = temp_path("group-save");
        let mut app = App::new(path.clone(), Vec::new(), Vec::new(), None);
        app.focus = Focus::Url;
        app.pane_mut().url = Input::new("https://example.com".to_string());
        app.open_save();
        if let Some(dialog) = &mut app.save_dialog {
            dialog.name = Input::new("Grouped".to_string());
            dialog.group = Input::new("Demo".to_string());
        }
        app.finish_save();

        assert!(app.save_dialog.is_none());
        assert_eq!(app.pane().current_name.as_deref(), Some("Grouped"));
        assert_eq!(app.pane().group, "Demo");
        assert!(path.exists());
        assert!(!app.pane().dirty);

        let loaded = crate::storage::load(&path);
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].group, "Demo");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn overwrite_requires_confirmation_and_keeps_dialog() {
        let path = temp_path("overwrite-dialog");
        let mut app = App::new(
            path.clone(),
            vec![collection("one", "Demo")],
            Vec::new(),
            None,
        );
        app.pane_mut().current_name = Some("other".to_string());
        app.open_save();
        if let Some(dialog) = &mut app.save_dialog {
            dialog.name = Input::new("one".to_string());
        }
        app.finish_save();

        assert!(matches!(
            app.confirm,
            Some(ConfirmKind::OverwriteCollection(ref name)) if name == "one"
        ));
        assert!(app.save_dialog.is_some());

        app.confirm = None;
        assert!(app.save_dialog.is_some());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn switching_tabs_wraps_both_directions() {
        let mut app = app();
        app.new_tab();
        app.active_tab = 0;
        app.switch_tab(1);
        assert_eq!(app.active_tab, 1);
        app.switch_tab(1);
        assert_eq!(app.active_tab, 0);
        app.switch_tab(-1);
        assert_eq!(app.active_tab, 1);
    }

    #[test]
    fn moving_collection_from_sidebar_updates_open_tab_and_persists() {
        let path = temp_path("move-group");
        let mut app = App::new(
            path.clone(),
            vec![collection("one", "Demo")],
            Vec::new(),
            None,
        );
        app.open_collection(0);
        select_collection_row(&mut app, 0);

        app.open_move_dialog();
        let dialog = app.move_dialog.as_ref().expect("dialog");
        assert_eq!(dialog.options, vec!["Demo".to_string()]);
        assert_eq!(dialog.selected, 0);

        app.apply_move_group("Staging".to_string());
        assert!(app.move_dialog.is_none());
        assert_eq!(app.collections[0].group, "Staging");
        assert_eq!(app.pane().group, "Staging");

        let loaded = crate::storage::load(&path);
        assert_eq!(loaded.collections[0].group, "Staging");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn moving_out_of_filtered_group_clamps_sidebar_selection() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo"), collection("two", "Other")],
            Vec::new(),
            None,
        );
        app.group_filter = Some("Demo".to_string());
        app.open_move_dialog_for(0);
        app.apply_move_group("Other".to_string());

        assert_eq!(app.collections[0].group, "Other");
        assert!(visible_collections(&app).is_empty());
        assert!(app.all_groups().contains(&"Demo".to_string()));
        assert!(matches!(
            app.selected_sidebar_row(),
            Some(SidebarRow::Group(ref group)) if group == "Demo"
        ));
    }

    #[test]
    fn tree_shows_empty_groups_and_collapse_hides_children() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo")],
            vec!["Empty".to_string()],
            None,
        );

        let rows = app.sidebar_rows();
        assert!(rows.contains(&SidebarRow::Group("Empty".to_string())));
        assert!(rows.contains(&SidebarRow::Group("Demo".to_string())));
        assert!(rows.contains(&SidebarRow::Collection(0)));

        let demo = rows
            .iter()
            .position(|row| row == &SidebarRow::Group("Demo".to_string()))
            .unwrap();
        *app.sidebar_state.selected_mut() = Some(demo);
        app.open_selected();
        assert!(!app.sidebar_rows().contains(&SidebarRow::Collection(0)));

        app.open_selected();
        assert!(app.sidebar_rows().contains(&SidebarRow::Collection(0)));
    }

    #[test]
    fn export_dialog_generates_curl_for_active_request() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo")],
            Vec::new(),
            None,
        );
        app.open_collection(0);
        app.open_export();

        let command = app
            .export_dialog
            .as_ref()
            .expect("export dialog")
            .command
            .clone();
        assert!(command.contains("curl -X PATCH"));
        assert!(command.contains("--data-raw"));
    }

    #[test]
    fn copy_target_follows_focus() {
        let mut app = app();
        app.focus = Focus::Url;
        app.pane_mut().url = Input::new("https://example.com".to_string());
        assert_eq!(
            app.copy_target(),
            Some(("https://example.com".to_string(), "URL"))
        );

        app.pane_mut().section = RequestSection::Body;
        app.pane_mut().body = textarea_from_text("{\n  \"a\": 1\n}");
        app.focus = Focus::RequestContent;
        assert_eq!(
            app.copy_target(),
            Some(("{\n  \"a\": 1\n}".to_string(), "Body"))
        );

        app.pane_mut().response = Some(ResponseData {
            rendered: "{\"ok\": true}".to_string(),
            ..ResponseData::default()
        });
        app.focus = Focus::Response;
        assert_eq!(
            app.copy_target(),
            Some(("{\"ok\": true}".to_string(), "Response"))
        );

        app.focus = Focus::Sidebar;
        assert!(app.copy_target().is_none());
    }

    #[test]
    fn search_matches_and_navigates_lines() {
        let mut app = app();
        app.pane_mut().response = Some(ResponseData {
            rendered: "alpha\nbeta\nalpha".to_string(),
            ..ResponseData::default()
        });
        assert_eq!(app.compute_matches("alpha"), vec![0, 2]);

        app.pane_mut().search = Some(ResponseSearch {
            query: "alpha".to_string(),
            matches: vec![0, 2],
            current: 0,
        });
        app.next_search(true);
        assert_eq!(app.pane().search.as_ref().unwrap().current, 1);
        assert_eq!(app.pane().response_scroll, 2);
        app.next_search(false);
        assert_eq!(app.pane().search.as_ref().unwrap().current, 0);
        assert_eq!(app.pane().response_scroll, 0);
    }

    #[test]
    fn copy_target_uses_response_headers_view() {
        let mut app = app();
        app.focus = Focus::Response;
        app.pane_mut().response_view = ResponseView::Headers;
        app.pane_mut().response = Some(ResponseData {
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            ..ResponseData::default()
        });
        assert_eq!(
            app.copy_target(),
            Some(("Content-Type: application/json".to_string(), "Headers"))
        );
    }

    #[test]
    fn help_scroll_clamps_to_content() {
        let mut app = app();
        app.help_open = true;
        app.help_view_height = 5;
        let max = app.help_max_scroll();
        app.scroll_help(10_000);
        assert_eq!(app.help_scroll, max);
        app.scroll_help(-10_000);
        assert_eq!(app.help_scroll, 0);
    }

    #[test]
    fn edits_mark_pane_dirty() {
        let mut app = app();
        assert!(!app.pane().dirty);
        app.pane_mut().add_row(RequestSection::Params);
        assert!(app.pane().dirty);
    }

    #[test]
    fn duplicate_tab_copies_builder_but_not_identity() {
        let mut app = app();
        app.pane_mut().method = Method::Post;
        app.pane_mut().url = Input::new("https://example.com".to_string());
        app.pane_mut().body = textarea_from_text("{\n  \"a\": 1\n}");
        app.pane_mut().current_name = Some("One".to_string());
        app.pane_mut().dirty = false;

        app.duplicate_tab();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://example.com");
        assert_eq!(app.pane().body_text(), "{\n  \"a\": 1\n}");
        assert!(app.pane().current_name.is_none());
        assert!(app.pane().dirty);
        assert!(app.pane().title().contains("copy"));
    }

    #[test]
    fn dirty_tab_requires_close_confirmation() {
        let mut app = app();
        app.pane_mut().dirty = true;
        let id = app.pane().id;
        app.request_close_tab();
        assert_eq!(app.confirm, Some(ConfirmKind::ClosePane(id)));
        assert_eq!(app.tabs.len(), 1);

        app.apply_confirm(ConfirmKind::ClosePane(id));
        assert!(app.confirm.is_none());
        assert_eq!(app.tabs.len(), 1);
        assert_ne!(app.pane().id, id);
        assert!(!app.pane().dirty);
    }

    #[test]
    fn clean_tab_closes_immediately() {
        let mut app = app();
        app.new_tab();
        app.request_close_tab();
        assert!(app.confirm.is_none());
        assert_eq!(app.tabs.len(), 1);
    }

    #[test]
    fn sidebar_search_filters_collections_and_groups() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Empty".to_string()],
            None,
        );

        app.sidebar_query = "beta".to_string();
        assert_eq!(visible_collections(&app), vec![1]);
        assert!(
            !app.sidebar_rows()
                .contains(&SidebarRow::Group("Empty".to_string()))
        );

        app.sidebar_query = "demo".to_string();
        assert_eq!(visible_collections(&app), vec![0]);

        app.sidebar_query = "patch".to_string();
        assert_eq!(visible_collections(&app), vec![0, 1]);

        app.sidebar_query.clear();
        assert_eq!(visible_collections(&app), vec![0, 1]);
        assert!(
            app.sidebar_rows()
                .contains(&SidebarRow::Group("Empty".to_string()))
        );
    }

    #[test]
    fn sidebar_group_count_respects_filter() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            Vec::new(),
            None,
        );
        assert_eq!(app.sidebar_group_count("Demo"), 1);

        app.sidebar_query = "beta".to_string();
        assert_eq!(app.sidebar_group_count("Demo"), 0);
        assert_eq!(app.sidebar_group_count("Other"), 1);
    }

    #[test]
    fn postman_import_adds_collections_and_groups_with_unique_names() {
        let path = temp_path("postman-import");
        let json_path = path.parent().unwrap().join("collection.json");
        std::fs::write(
            &json_path,
            r#"{"item":[{"name":"Folder","item":[{"name":"Alpha","request":{"method":"GET","url":"https://import.example/a"}}]},{"name":"Alpha","request":{"method":"GET","url":"https://import.example/b"}}]}"#,
        )
        .unwrap();
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo")],
            vec!["Demo".to_string()],
            None,
        );
        app.open_postman();
        app.postman_dialog.as_mut().unwrap().path =
            Input::new(json_path.to_string_lossy().to_string());
        app.import_postman();

        assert_eq!(app.collections.len(), 3);
        assert_eq!(app.collections[0].name, "Alpha");
        assert_eq!(app.collections[1].name, "Alpha (import)");
        assert_eq!(app.collections[1].group, "Folder");
        assert_eq!(app.collections[2].name, "Alpha (import 2)");
        assert!(app.all_groups().contains(&"Folder".to_string()));
        assert!(app.postman_dialog.is_none());
        assert!(app.status.as_ref().unwrap().text.contains("2 request"));

        let loaded = storage::load(&path);
        assert_eq!(loaded.collections.len(), 3);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn save_response_writes_raw_body() {
        let mut app = app();
        app.pane_mut().response = Some(ResponseData {
            status: Some(200),
            raw_body: vec![0x00, 0xff, b'A'],
            is_binary: true,
            ..ResponseData::default()
        });
        app.open_save_response();
        let path = std::env::temp_dir().join(format!(
            "rpost-response-{}-{}.bin",
            std::process::id(),
            now_ms()
        ));
        app.save_response_dialog.as_mut().unwrap().path =
            Input::new(path.to_string_lossy().to_string());
        app.save_response();

        assert_eq!(std::fs::read(&path).unwrap(), vec![0x00, 0xff, b'A']);
        assert!(app.save_response_dialog.is_none());
        assert!(app.status.as_ref().unwrap().text.contains("disimpan"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn save_response_rejects_missing_or_error_response() {
        let mut app = app();
        app.open_save_response();
        assert!(app.save_response_dialog.is_none());
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("Tidak ada response")
        );

        app.pane_mut().response = Some(ResponseData {
            error: Some("failed".to_string()),
            ..ResponseData::default()
        });
        app.open_save_response();
        assert!(app.save_response_dialog.is_none());
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("tidak bisa disimpan")
        );
    }

    #[test]
    fn settings_dialog_saves_and_trims_history() {
        let path = temp_path("settings-save");
        let mut app = App::restore(
            path.clone(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            (0..4).map(history_entry).collect(),
        );
        app.open_settings();
        {
            let dialog = app.settings_dialog.as_mut().unwrap();
            dialog.timeout = Input::new("45".to_string());
            dialog.history_limit = Input::new("2".to_string());
            dialog.highlight_json = false;
        }
        app.save_settings();

        assert_eq!(app.settings.timeout_secs, 45);
        assert_eq!(app.settings.history_limit, 2);
        assert!(!app.settings.highlight_json);
        assert_eq!(app.history.len(), 2);
        assert!(app.settings_dialog.is_none());
        assert_eq!(app.request_spec().timeout_secs, 45);

        let loaded = storage::load_settings(&storage::settings_path(&path));
        assert_eq!(loaded.settings.timeout_secs, 45);
        assert_eq!(loaded.settings.history_limit, 2);
        assert!(!loaded.settings.highlight_json);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn settings_dialog_rejects_invalid_values() {
        let mut app = app();
        app.open_settings();
        {
            let dialog = app.settings_dialog.as_mut().unwrap();
            dialog.timeout = Input::new("0".to_string());
        }
        app.save_settings();
        assert!(app.settings_dialog.is_some());
        assert!(app.status.as_ref().unwrap().text.contains("Timeout"));

        {
            let dialog = app.settings_dialog.as_mut().unwrap();
            dialog.timeout = Input::new("30".to_string());
            dialog.history_limit = Input::new("1001".to_string());
        }
        app.save_settings();
        assert!(app.settings_dialog.is_some());
        assert!(app.status.as_ref().unwrap().text.contains("Batas riwayat"));
    }

    #[test]
    fn body_mode_toggle_marks_dirty_and_persists() {
        let mut app = app();
        app.pane_mut().body = textarea_from_text("name=Ada\nfile=@/tmp/a.txt");
        app.toggle_body_mode();
        assert_eq!(app.pane().body_mode, BodyMode::Multipart);
        assert!(app.pane().dirty);
        assert!(app.to_session().tabs[0].body_mode == BodyMode::Multipart);
        assert_eq!(
            app.pane()
                .to_collection("x".to_string(), "General".to_string())
                .body_mode,
            BodyMode::Multipart
        );

        app.toggle_body_mode();
        assert_eq!(app.pane().body_mode, BodyMode::Raw);
    }

    #[test]
    fn auth_dialog_applies_basic_and_bearer_headers() {
        let mut app = app();
        app.open_auth();
        {
            let dialog = app.auth_dialog.as_mut().unwrap();
            dialog.kind = AuthKind::Basic;
            dialog.username = Input::new("ada".to_string());
            dialog.password = Input::new("secret".to_string());
        }
        app.save_auth();
        let value = app
            .pane()
            .headers
            .iter()
            .find(|row| row.key == "Authorization")
            .map(|row| row.value.clone())
            .unwrap();
        let encoded = value.strip_prefix("Basic ").unwrap();
        assert_eq!(
            String::from_utf8(curl::base64_decode(encoded).unwrap()).unwrap(),
            "ada:secret"
        );
        assert!(app.pane().dirty);

        app.open_auth();
        assert_eq!(app.auth_dialog.as_ref().unwrap().kind, AuthKind::Basic);
        {
            let dialog = app.auth_dialog.as_mut().unwrap();
            dialog.kind = AuthKind::Bearer;
            dialog.token = Input::new("token-123".to_string());
        }
        app.save_auth();
        assert!(
            app.pane()
                .headers
                .iter()
                .any(|row| row.key == "Authorization" && row.value == "Bearer token-123")
        );
        assert_eq!(
            app.pane()
                .headers
                .iter()
                .filter(|row| row.key == "Authorization")
                .count(),
            1
        );
    }

    #[test]
    fn auth_dialog_applies_api_key_header_and_query() {
        let mut app = app();
        app.open_auth();
        {
            let dialog = app.auth_dialog.as_mut().unwrap();
            dialog.kind = AuthKind::ApiKey;
            dialog.key = Input::new("X-API-Key".to_string());
            dialog.value = Input::new("abc".to_string());
            dialog.location = ApiKeyLocation::Header;
        }
        app.save_auth();
        assert!(
            app.pane()
                .headers
                .iter()
                .any(|row| row.key == "X-API-Key" && row.value == "abc")
        );

        app.open_auth();
        {
            let dialog = app.auth_dialog.as_mut().unwrap();
            dialog.kind = AuthKind::ApiKey;
            dialog.key = Input::new("api_key".to_string());
            dialog.value = Input::new("xyz".to_string());
            dialog.location = ApiKeyLocation::Query;
        }
        app.save_auth();
        assert!(
            app.pane()
                .params
                .iter()
                .any(|row| row.key == "api_key" && row.value == "xyz")
        );
    }

    #[test]
    fn auth_dialog_validates_empty_bearer_and_clears_authorization() {
        let mut app = app();
        app.open_auth();
        {
            let dialog = app.auth_dialog.as_mut().unwrap();
            dialog.kind = AuthKind::Bearer;
            dialog.token = Input::default();
        }
        app.save_auth();
        assert!(app.auth_dialog.is_some());
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("tidak boleh kosong")
        );

        app.pane_mut().headers.push(Row {
            key: "Authorization".to_string(),
            value: "Bearer old".to_string(),
            enabled: true,
        });
        app.auth_dialog.as_mut().unwrap().kind = AuthKind::None;
        app.save_auth();
        assert!(
            !app.pane()
                .headers
                .iter()
                .any(|row| row.key.eq_ignore_ascii_case("Authorization"))
        );
    }

    #[test]
    fn move_tab_to_reorders_at_target_index() {
        let mut app = app();
        app.new_tab();
        app.new_tab();
        app.active_tab = 0;
        app.move_tab_to(2);

        assert_eq!(app.active_tab, 2);
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![1, 2, 0]
        );
        assert_eq!(app.status.as_ref().unwrap().text, "Tab dipindah");
    }

    #[test]
    fn close_other_tabs_keeps_only_active_tab() {
        let mut app = app();
        app.new_tab();
        app.new_tab();
        let keep = app.pane().id;
        app.close_other_tabs();

        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].id, keep);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.status.as_ref().unwrap().text, "Tab lain ditutup");
    }

    #[test]
    fn close_other_tabs_requires_confirmation_for_dirty_tabs() {
        let mut app = app();
        app.new_tab();
        app.tabs[0].dirty = true;
        let keep = app.pane().id;

        app.request_close_other_tabs();
        assert!(matches!(app.confirm, Some(ConfirmKind::CloseOtherTabs)));
        assert_eq!(app.tabs.len(), 2);

        app.apply_confirm(ConfirmKind::CloseOtherTabs);
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.tabs[0].id, keep);
        assert!(app.confirm.is_none());
    }

    #[test]
    fn close_other_tabs_with_single_tab_is_noop() {
        let mut app = app();
        app.request_close_other_tabs();
        assert!(app.confirm.is_none());
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.status.as_ref().unwrap().text, "Tidak ada tab lain");
    }

    #[test]
    fn sort_groups_is_case_insensitive_and_persists() {
        let path = temp_path("sort-groups");
        let mut app = App::new(
            path.clone(),
            Vec::new(),
            vec!["Gamma".to_string(), "alpha".to_string(), "Beta".to_string()],
            None,
        );
        app.select_group_row("Gamma");
        app.sort_groups();

        assert_eq!(
            app.all_groups(),
            vec!["alpha".to_string(), "Beta".to_string(), "Gamma".to_string()]
        );
        assert_eq!(
            app.selected_sidebar_row(),
            Some(SidebarRow::Group("Gamma".to_string()))
        );
        let loaded = storage::load(&path);
        assert_eq!(
            loaded.groups,
            vec!["alpha".to_string(), "Beta".to_string(), "Gamma".to_string()]
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn sort_groups_rejects_active_search() {
        let path = temp_path("sort-groups-search");
        let mut app = App::new(
            path.clone(),
            Vec::new(),
            vec!["Gamma".to_string(), "Alpha".to_string()],
            None,
        );
        app.sidebar_query = "a".to_string();
        app.sort_groups();
        assert_eq!(
            app.all_groups(),
            vec!["Gamma".to_string(), "Alpha".to_string()]
        );
        assert!(app.status.as_ref().unwrap().text.contains("Hapus filter"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn sort_group_collections_is_case_insensitive_and_keeps_selection() {
        let path = temp_path("sort-group");
        let mut app = App::new(
            path.clone(),
            vec![
                collection("Gamma", "Demo"),
                collection("alpha", "Demo"),
                collection("Beta", "Demo"),
                collection("Other", "Other"),
            ],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        select_collection_row(&mut app, 2);
        app.sort_group_collections("Demo");

        assert_eq!(
            app.collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "Beta", "Gamma", "Other"]
        );
        assert_eq!(app.selected_sidebar_row(), Some(SidebarRow::Collection(1)));

        let loaded = storage::load(&path);
        assert_eq!(
            loaded
                .collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["alpha", "Beta", "Gamma", "Other"]
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn sort_group_collections_rejects_active_search() {
        let path = temp_path("sort-group-search");
        let mut app = App::new(
            path.clone(),
            vec![collection("Gamma", "Demo"), collection("Alpha", "Demo")],
            vec!["Demo".to_string()],
            None,
        );
        app.sidebar_query = "a".to_string();
        app.sort_group_collections("Demo");

        assert_eq!(app.collections[0].name, "Gamma");
        assert!(app.status.as_ref().unwrap().text.contains("Hapus filter"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_group_to_inserts_at_target_position() {
        let path = temp_path("move-group-to");
        let mut app = App::new(
            path.clone(),
            Vec::new(),
            vec!["Alpha".to_string(), "Beta".to_string(), "Gamma".to_string()],
            None,
        );
        app.move_group_to("Alpha", "Gamma");
        assert_eq!(
            app.all_groups(),
            vec!["Beta".to_string(), "Gamma".to_string(), "Alpha".to_string()]
        );
        let loaded = storage::load(&path);
        assert_eq!(
            loaded.groups,
            vec!["Beta".to_string(), "Gamma".to_string(), "Alpha".to_string()]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_collection_to_group_updates_open_tab_and_persists() {
        let path = temp_path("move-collection-group");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.open_collection(0);
        app.move_collection_to_group(0, "Other");

        assert_eq!(app.collections[0].group, "Other");
        assert_eq!(app.pane().group, "Other");
        assert!(app.status.as_ref().unwrap().text.contains("Alpha → Other"));
        let loaded = storage::load(&path);
        assert_eq!(loaded.collections[0].group, "Other");
        assert!(loaded.groups.contains(&"Other".to_string()));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_collection_to_group_rejects_active_search() {
        let path = temp_path("move-collection-group-search");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.sidebar_query = "a".to_string();
        app.move_collection_to_group(0, "Other");
        assert_eq!(app.collections[0].group, "Demo");
        assert!(app.status.as_ref().unwrap().text.contains("Hapus filter"));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_collection_to_inserts_within_group_and_keeps_selection() {
        let path = temp_path("move-collection-to");
        let mut app = App::new(
            path.clone(),
            vec![
                collection("Alpha", "Demo"),
                collection("Beta", "Demo"),
                collection("Gamma", "Demo"),
                collection("Other", "Other"),
            ],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.move_collection_to(0, 2);
        assert_eq!(
            app.collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Gamma", "Alpha", "Other"]
        );
        assert_eq!(app.selected_sidebar_row(), Some(SidebarRow::Collection(2)));
        let loaded = storage::load(&path);
        assert_eq!(
            loaded
                .collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Gamma", "Alpha", "Other"]
        );
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_group_reorders_and_persists_order() {
        let path = temp_path("move-group");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string(), "Empty".to_string()],
            None,
        );
        app.select_group_row("Demo");
        app.move_group("Demo", 1);

        assert_eq!(
            app.all_groups(),
            vec!["Other".to_string(), "Demo".to_string(), "Empty".to_string()]
        );
        assert_eq!(
            app.selected_sidebar_row(),
            Some(SidebarRow::Group("Demo".to_string()))
        );

        let loaded = storage::load(&path);
        assert_eq!(
            loaded.groups,
            vec!["Other".to_string(), "Demo".to_string(), "Empty".to_string()]
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_group_rejects_active_search() {
        let path = temp_path("move-group-search");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.sidebar_query = "a".to_string();
        app.move_group("Demo", 1);

        assert_eq!(
            app.all_groups(),
            vec!["Demo".to_string(), "Other".to_string()]
        );
        assert!(app.status.as_ref().unwrap().text.contains("Hapus filter"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_sidebar_collection_swaps_within_group_and_persists() {
        let path = temp_path("move-sidebar-collection");
        let mut app = App::new(
            path.clone(),
            vec![
                collection("Alpha", "Demo"),
                collection("Beta", "Demo"),
                collection("Gamma", "Demo"),
                collection("Delta", "Other"),
            ],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        select_collection_row(&mut app, 1);
        app.move_sidebar_collection(-1);

        assert_eq!(
            app.collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Alpha", "Gamma", "Delta"]
        );
        assert_eq!(app.selected_sidebar_row(), Some(SidebarRow::Collection(0)));
        assert!(app.collections[0].updated_at > 0);

        let loaded = storage::load(&path);
        assert_eq!(
            loaded
                .collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Alpha", "Gamma", "Delta"]
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_sidebar_collection_rejects_active_search() {
        let path = temp_path("move-sidebar-collection-search");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Demo")],
            vec!["Demo".to_string()],
            None,
        );
        select_collection_row(&mut app, 1);
        app.sidebar_query = "b".to_string();
        app.move_sidebar_collection(-1);

        assert_eq!(app.collections[0].name, "Alpha");
        assert_eq!(app.collections[1].name, "Beta");
        assert!(app.status.as_ref().unwrap().text.contains("Hapus filter"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn move_row_order_swaps_rows_and_marks_dirty() {
        let mut app = app();
        let pane = app.pane_mut();
        pane.params = vec![
            Row {
                key: "a".to_string(),
                value: "1".to_string(),
                enabled: true,
            },
            Row {
                key: "b".to_string(),
                value: "2".to_string(),
                enabled: true,
            },
            Row {
                key: "c".to_string(),
                value: "3".to_string(),
                enabled: true,
            },
        ];
        *pane.param_state.selected_mut() = Some(1);

        pane.move_row_order(RequestSection::Params, -1);
        assert_eq!(
            pane.params
                .iter()
                .map(|row| row.key.as_str())
                .collect::<Vec<_>>(),
            vec!["b", "a", "c"]
        );
        assert_eq!(pane.param_state.selected(), Some(0));
        assert!(pane.dirty);

        pane.move_row_order(RequestSection::Params, 1);
        assert_eq!(
            pane.params
                .iter()
                .map(|row| row.key.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "b", "c"]
        );
        assert_eq!(pane.param_state.selected(), Some(1));

        pane.move_row_order(RequestSection::Params, 1);
        assert_eq!(
            pane.params
                .iter()
                .map(|row| row.key.as_str())
                .collect::<Vec<_>>(),
            vec!["a", "c", "b"]
        );
        assert_eq!(pane.param_state.selected(), Some(2));
    }

    #[test]
    fn history_filter_maps_visible_selection_and_deletes_original() {
        let path = temp_path("history-filter");
        let mut get = history_entry(1);
        get.method = Method::Get;
        get.url = "https://alpha.example".to_string();
        let mut post = history_entry(2);
        post.method = Method::Post;
        post.url = "https://beta.example".to_string();
        let mut app = App::restore(
            path.clone(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            vec![get, post],
        );

        app.open_history();
        app.history_filter = "post".to_string();
        app.reset_history_selection();
        assert_eq!(app.history_indices(), vec![1]);

        app.open_history_entry(0);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://beta.example");

        app.open_history();
        app.history_filter = "post".to_string();
        app.reset_history_selection();
        app.delete_history_entry();
        assert_eq!(app.history.len(), 1);
        assert_eq!(app.history[0].method, Method::Get);
        let loaded = storage::load_history(&storage::history_path(&path));
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].method, Method::Get);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn history_filter_without_matches_clears_selection() {
        let mut app = app();
        app.history = vec![history_entry(1)];
        app.open_history();
        app.history_filter = "no-match".to_string();
        app.reset_history_selection();
        assert!(app.history_indices().is_empty());
        assert!(app.history_state.selected().is_none());
    }

    #[test]
    fn clear_history_requires_confirmation_and_persists() {
        let path = temp_path("clear-history");
        let mut app = App::restore(
            path.clone(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            vec![history_entry(1), history_entry(2)],
        );
        app.open_history();
        app.request_clear_history();

        assert!(!app.history_open);
        assert!(matches!(app.confirm, Some(ConfirmKind::ClearHistory)));
        assert_eq!(app.history.len(), 2);

        app.apply_confirm(ConfirmKind::ClearHistory);
        assert!(app.history.is_empty());
        assert!(app.history_state.selected().is_none());
        assert!(app.confirm.is_none());
        assert_eq!(app.status.as_ref().unwrap().text, "Riwayat dihapus");
        let loaded = storage::load_history(&storage::history_path(&path));
        assert!(loaded.entries.is_empty());

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn clear_empty_history_is_a_noop() {
        let mut app = app();
        app.open_history();
        app.request_clear_history();
        assert!(app.confirm.is_none());
        assert_eq!(app.status.as_ref().unwrap().text, "Riwayat kosong");
    }

    #[test]
    fn move_tab_reorders_tabs_and_tracks_active() {
        let mut app = app();
        app.new_tab();
        app.new_tab();
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![0, 1, 2]
        );
        assert_eq!(app.active_tab, 2);

        app.move_tab(-1);
        assert_eq!(app.active_tab, 1);
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![0, 2, 1]
        );

        app.move_tab(-1);
        assert_eq!(app.active_tab, 0);
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![2, 0, 1]
        );

        app.move_tab(-1);
        assert_eq!(app.active_tab, 0);
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![2, 0, 1]
        );
    }

    #[test]
    fn formats_valid_json_body_and_marks_dirty() {
        let mut app = app();
        app.pane_mut().body = textarea_from_text(r#"{"b":2,"a":[1,true]}"#);
        app.pane_mut().mode = PaneMode::Editing(EditTarget::Body);
        app.format_body();

        assert_eq!(
            app.pane().body_text(),
            "{\n  \"a\": [\n    1,\n    true\n  ],\n  \"b\": 2\n}"
        );
        assert!(app.pane().dirty);
        assert_eq!(app.pane().mode, PaneMode::Editing(EditTarget::Body));
        assert_eq!(app.status.as_ref().unwrap().text, "Body JSON diformat");
    }

    #[test]
    fn format_body_rejects_invalid_or_empty_json_without_changes() {
        let mut app = app();
        app.pane_mut().body = textarea_from_text("{invalid");
        app.format_body();
        assert_eq!(app.pane().body_text(), "{invalid");
        assert!(!app.pane().dirty);
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("JSON body tidak valid")
        );

        app.pane_mut().body = textarea_from_text("  ");
        app.format_body();
        assert_eq!(app.pane().body_text(), "  ");
        assert_eq!(app.status.as_ref().unwrap().text, "Body kosong");
    }

    #[test]
    fn duplicate_collection_copies_fields_and_persists() {
        let path = temp_path("duplicate-collection");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.duplicate_collection(0);

        assert_eq!(app.collections.len(), 3);
        let copy = &app.collections[2];
        assert_eq!(copy.name, "Alpha (copy)");
        assert_eq!(copy.group, "Demo");
        assert_eq!(copy.url, "https://example.com/items");
        assert_eq!(copy.params.len(), 1);
        assert_eq!(copy.headers.len(), 1);
        assert!(copy.updated_at > 0);

        let loaded = storage::load(&path);
        assert_eq!(loaded.collections.len(), 3);
        assert_eq!(loaded.collections[2].name, "Alpha (copy)");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn duplicate_collection_names_increment_and_fit_limit() {
        let path = temp_path("duplicate-collection-name");
        let mut long_name = "x".repeat(MAX_SAVE_NAME);
        let mut app = App::new(
            path.clone(),
            vec![
                collection("Alpha", "Demo"),
                collection("Alpha (copy)", "Demo"),
            ],
            vec!["Demo".to_string()],
            None,
        );
        app.duplicate_collection(0);
        assert_eq!(app.collections[2].name, "Alpha (copy 2)");

        long_name.truncate(MAX_SAVE_NAME);
        app.collections[0].name = long_name.clone();
        app.duplicate_collection(0);
        let copy = &app.collections[app.collections.len() - 1];
        assert!(copy.name.chars().count() <= MAX_SAVE_NAME);
        assert!(copy.name.ends_with(" (copy)"));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rename_collection_updates_open_tab_and_persists() {
        let path = temp_path("rename-collection");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        app.open_collection(0);
        app.open_rename_collection(0);
        if let Some(dialog) = &mut app.rename_collection {
            dialog.input = Input::new("Gamma".to_string());
        }
        app.finish_rename_collection();

        assert_eq!(app.collections[0].name, "Gamma");
        assert_eq!(app.pane().title(), "Gamma");
        assert_eq!(app.pane().current_name.as_deref(), Some("Gamma"));
        assert!(app.rename_collection.is_none());

        let loaded = storage::load(&path);
        assert_eq!(loaded.collections[0].name, "Gamma");

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rename_collection_rejects_duplicate_and_empty_names() {
        let path = temp_path("rename-collection-invalid");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );

        app.open_rename_collection(0);
        if let Some(dialog) = &mut app.rename_collection {
            dialog.input = Input::new("Beta".to_string());
        }
        app.finish_rename_collection();
        assert!(app.rename_collection.is_some());
        assert_eq!(app.collections[0].name, "Alpha");
        assert!(app.status.as_ref().unwrap().text.contains("sudah ada"));

        if let Some(dialog) = &mut app.rename_collection {
            dialog.input = Input::new("  ".to_string());
        }
        app.finish_rename_collection();
        assert!(app.rename_collection.is_some());
        assert!(
            app.status
                .as_ref()
                .unwrap()
                .text
                .contains("tidak boleh kosong")
        );

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rename_group_updates_collections_tabs_and_persists() {
        let path = temp_path("rename-group");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Empty".to_string()],
            None,
        );
        app.open_collection(0);
        app.open_rename_group("Demo");
        if let Some(dialog) = &mut app.rename_group {
            dialog.input = Input::new("Staging".to_string());
        }
        app.finish_rename_group();

        assert_eq!(app.collections[0].group, "Staging");
        assert_eq!(app.pane().group, "Staging");
        assert_eq!(
            app.all_groups(),
            vec![
                "Empty".to_string(),
                "Staging".to_string(),
                "Other".to_string()
            ]
        );

        let loaded = crate::storage::load(&path);
        assert_eq!(loaded.collections[0].group, "Staging");
        assert!(loaded.groups.contains(&"Empty".to_string()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn rename_group_rejects_existing_name() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            Vec::new(),
            None,
        );
        app.open_rename_group("Demo");
        if let Some(dialog) = &mut app.rename_group {
            dialog.input = Input::new("Other".to_string());
        }
        app.finish_rename_group();

        assert!(app.rename_group.is_some());
        assert_eq!(app.collections[0].group, "Demo");
        assert!(app.status.is_some());
    }

    #[test]
    fn delete_empty_group_requires_confirmation() {
        let path = temp_path("delete-group");
        let mut app = App::new(
            path.clone(),
            vec![collection("Alpha", "Demo")],
            vec!["Empty".to_string()],
            None,
        );
        app.request_delete_group("Empty");
        assert_eq!(
            app.confirm,
            Some(ConfirmKind::DeleteGroup("Empty".to_string()))
        );
        app.apply_confirm(ConfirmKind::DeleteGroup("Empty".to_string()));

        assert!(!app.all_groups().contains(&"Empty".to_string()));
        let loaded = crate::storage::load(&path);
        assert!(!loaded.groups.contains(&"Empty".to_string()));
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn delete_nonempty_group_is_rejected() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("Alpha", "Demo")],
            Vec::new(),
            None,
        );
        app.request_delete_group("Demo");
        assert!(app.confirm.is_none());
        assert!(app.status.is_some());
    }

    #[test]
    fn history_entry_loads_into_a_new_tab() {
        let mut app = app();
        app.history = vec![history_entry(7)];
        app.open_history_entry(0);

        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab, 1);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://history.example/items");
        assert_eq!(app.pane().params.len(), 1);
        assert_eq!(app.pane().headers.len(), 1);
        assert_eq!(app.pane().body_text(), "{\"x\":1}");
        assert_eq!(app.pane().title(), "History");
        assert!(!app.pane().dirty);
        assert_eq!(app.focus, Focus::Url);
    }

    #[test]
    fn delete_history_entry_updates_file_and_selection() {
        let path = temp_path("history-delete");
        let mut app = App::restore(
            path.clone(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            vec![history_entry(1), history_entry(2)],
        );
        app.history_state.select(Some(0));
        app.delete_history_entry();

        assert_eq!(app.history.len(), 1);
        assert_eq!(app.history[0].id, 2);
        assert_eq!(app.history_state.selected(), Some(0));
        let loaded = storage::load_history(&storage::history_path(&path));
        assert_eq!(loaded.entries.len(), 1);
        assert_eq!(loaded.entries[0].id, 2);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn complete_history_sets_status_and_duration() {
        let path = temp_path("history-complete");
        let mut app = App::restore(
            path.clone(),
            Vec::new(),
            Vec::new(),
            None,
            None,
            vec![history_entry(9)],
        );
        app.complete_history(9, Some(204), Some(31), None);

        let entry = &app.history[0];
        assert_eq!(entry.status, Some(204));
        assert_eq!(entry.duration_ms, Some(31));
        let loaded = storage::load_history(&storage::history_path(&path));
        assert_eq!(loaded.entries[0].status, Some(204));

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn restores_session_tabs_and_sidebar_state() {
        let path = temp_path("restore-session");
        let session = Session {
            version: 1,
            active_tab: 5,
            tabs: vec![
                SessionPane {
                    method: Method::Get,
                    url: "https://one.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    group: "Demo".to_string(),
                    current_name: Some("Alpha".to_string()),
                    draft_title: None,
                    section: RequestSection::Params,
                    dirty: false,
                },
                SessionPane {
                    method: Method::Post,
                    url: "https://two.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: "{\"x\":1}".to_string(),
                    body_mode: BodyMode::Raw,
                    group: "Other".to_string(),
                    current_name: None,
                    draft_title: Some("Draft".to_string()),
                    section: RequestSection::Body,
                    dirty: true,
                },
            ],
            expanded_groups: Some(vec!["Demo".to_string(), "Missing".to_string()]),
            group_filter: Some("Demo".to_string()),
            sidebar_query: String::new(),
        };
        let app = App::restore(
            path.clone(),
            vec![collection("Alpha", "Demo"), collection("Beta", "Other")],
            vec!["Demo".to_string(), "Other".to_string(), "Empty".to_string()],
            None,
            Some(session),
            Vec::new(),
        );

        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.active_tab, 1);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://two.example");
        assert_eq!(app.pane().body_text(), "{\"x\":1}");
        assert_eq!(app.pane().title(), "Draft");
        assert!(app.pane().dirty);
        assert!(app.expanded_groups.contains("Demo"));
        assert!(!app.expanded_groups.contains("Missing"));
        assert_eq!(app.group_filter.as_deref(), Some("Demo"));
        assert_eq!(app.focus, Focus::Sidebar);

        app.save_session().unwrap();
        let loaded = storage::load_session(&storage::session_path(&path));
        let saved = loaded.session.unwrap();
        assert_eq!(saved.tabs.len(), 2);
        assert_eq!(saved.active_tab, 1);
        assert_eq!(saved.tabs[1].body, "{\"x\":1}");
        assert!(saved.tabs[1].dirty);

        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn restore_clears_deleted_collection_name_and_marks_dirty() {
        let session = Session {
            version: 1,
            active_tab: 0,
            tabs: vec![SessionPane {
                method: Method::Get,
                url: "https://stale.example".to_string(),
                params: Vec::new(),
                headers: Vec::new(),
                body: String::new(),
                body_mode: BodyMode::Raw,
                group: "General".to_string(),
                current_name: Some("Gone".to_string()),
                draft_title: None,
                section: RequestSection::Params,
                dirty: false,
            }],
            expanded_groups: None,
            group_filter: None,
            sidebar_query: String::new(),
        };
        let app = App::restore(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
            Some(session),
            Vec::new(),
        );

        assert!(app.pane().current_name.is_none());
        assert!(app.pane().dirty);
        assert_eq!(app.pane().title(), "New request");
    }

    #[test]
    fn empty_session_falls_back_to_blank_tab() {
        let session = Session {
            version: 1,
            active_tab: 9,
            tabs: Vec::new(),
            expanded_groups: None,
            group_filter: None,
            sidebar_query: String::new(),
        };
        let app = App::restore(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
            Some(session),
            Vec::new(),
        );
        assert_eq!(app.tabs.len(), 1);
        assert_eq!(app.active_tab, 0);
        assert_eq!(app.pane().title(), "New request");
    }

    #[test]
    fn imported_request_creates_a_tab() {
        let mut app = app();
        let request = curl::parse("curl -X POST https://x.test -d 'a=1'").unwrap();
        app.import_request(request);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://x.test");
        assert_eq!(app.pane().body_text(), "a=1");
    }

    #[test]
    fn sidebar_page_move_ten_rows_and_clamps() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            (0..25)
                .map(|index| collection(&format!("Item {index:02}"), "Demo"))
                .collect(),
            vec!["Demo".to_string()],
            None,
        );

        *app.sidebar_state.selected_mut() = Some(0);

        app.page_sidebar(false);
        assert_eq!(app.sidebar_state.selected(), Some(10));

        app.page_sidebar(false);
        assert_eq!(app.sidebar_state.selected(), Some(20));

        app.page_sidebar(false);
        assert_eq!(
            app.sidebar_state.selected(),
            Some(app.sidebar_rows().len() - 1)
        );

        app.page_sidebar(true);
        assert_eq!(app.sidebar_state.selected(), Some(15));
    }

    #[test]
    fn sidebar_page_handles_empty_sidebar() {
        let mut app = app();

        assert!(app.sidebar_rows().is_empty());
        assert_eq!(app.sidebar_state.selected(), None);

        app.page_sidebar(true);
        assert_eq!(app.sidebar_state.selected(), None);

        app.page_sidebar(false);
        assert_eq!(app.sidebar_state.selected(), None);
    }

    fn history_entry(id: u64) -> HistoryEntry {
        HistoryEntry {
            id,
            timestamp: 1,
            method: Method::Post,
            url: "https://history.example/items".to_string(),
            params: vec![Row {
                key: "page".to_string(),
                value: "2".to_string(),
                enabled: true,
            }],
            headers: vec![Row {
                key: "Accept".to_string(),
                value: "application/json".to_string(),
                enabled: true,
            }],
            body: "{\"x\":1}".to_string(),
            body_mode: BodyMode::Raw,
            status: Some(200),
            duration_ms: Some(15),
            error: None,
        }
    }

    fn temp_path(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "rpost-app-{}-{}-{tag}",
            std::process::id(),
            crate::model::now_ms()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("collections.json")
    }
}
