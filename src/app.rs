use std::path::PathBuf;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use ratatui::widgets::{ListState, TableState};
use ratatui_textarea::{Input as TextInput, TextArea};
use reqwest::Client;
use tokio::sync::mpsc::Sender;
use tui_input::Input;
use tui_input::InputRequest;
use tui_input::backend::crossterm::EventHandler;

use crate::http::{self, RequestSpec};
use crate::model::{
    Col, Collection, ConfirmKind, EditTarget, Focus, Method, Mode, RequestTab, ResponseData, Row,
    StatusMessage,
};
use crate::storage;

const MAX_SAVE_NAME: usize = 80;

pub struct App {
    pub focus: Focus,
    pub mode: Mode,
    pub method: Method,
    pub url: Input,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: TextArea<'static>,
    pub tab: RequestTab,
    pub cell_editor: Input,
    pub save_name: Input,
    pub collections: Vec<Collection>,
    pub sidebar_state: ListState,
    pub current_name: Option<String>,
    pub response: Option<ResponseData>,
    pub status: Option<StatusMessage>,
    pub spinner_tick: usize,
    pub quit: bool,
    pub param_state: TableState,
    pub header_state: TableState,
    pub param_col: Col,
    pub header_col: Col,
    pub response_scroll: u16,
    pub response_hscroll: u16,
    pub response_wrap: bool,
    pub response_view_height: u16,
    pub body_scroll: u16,
    pub body_view_height: u16,
    abort_handle: Option<tokio::task::AbortHandle>,
    store_path: PathBuf,
    pending_save: Option<Collection>,
    pending_delete: Option<usize>,
}

impl App {
    pub fn new(store_path: PathBuf, collections: Vec<Collection>, warning: Option<String>) -> Self {
        let mut sidebar_state = ListState::default();
        if !collections.is_empty() {
            *sidebar_state.selected_mut() = Some(0);
        }

        Self {
            focus: Focus::Sidebar,
            mode: Mode::Normal,
            method: Method::Get,
            url: Input::default(),
            params: Vec::new(),
            headers: Vec::new(),
            body: textarea_from_text(""),
            tab: RequestTab::Params,
            cell_editor: Input::default(),
            save_name: Input::default(),
            collections,
            sidebar_state,
            current_name: None,
            response: None,
            status: warning.map(StatusMessage::error),
            spinner_tick: 0,
            quit: false,
            param_state: TableState::default(),
            header_state: TableState::default(),
            param_col: Col::Key,
            header_col: Col::Key,
            response_scroll: 0,
            response_hscroll: 0,
            response_wrap: false,
            response_view_height: 1,
            body_scroll: 0,
            body_view_height: 1,
            abort_handle: None,
            store_path,
            pending_save: None,
            pending_delete: None,
        }
    }

    pub fn is_editing(&self) -> bool {
        matches!(&self.mode, Mode::Editing(_))
    }

    pub fn handle_event(&mut self, event: &Event, client: &Client, tx: &Sender<ResponseData>) {
        match event {
            Event::Key(key) => {
                if key.kind == KeyEventKind::Release {
                    return;
                }
                if is_ctrl(key, 'c') {
                    self.quit = true;
                    return;
                }
                match self.mode.clone() {
                    Mode::Normal => self.handle_normal(key, client, tx),
                    Mode::Editing(target) => self.handle_editing(event, key, target, client, tx),
                    Mode::Loading => self.handle_loading(key),
                    Mode::Confirm(kind) => self.handle_confirm(key, kind),
                }
            }
            Event::Paste(text) => self.handle_paste(text),
            _ => {}
        }
    }

    pub fn handle_response(&mut self, data: ResponseData) {
        if !matches!(&self.mode, Mode::Loading) {
            return;
        }
        self.response = Some(data);
        self.mode = Mode::Normal;
        self.abort_handle = None;
        self.response_scroll = 0;
        self.response_hscroll = 0;
    }

    pub fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
        if self.status.as_ref().is_some_and(StatusMessage::is_expired) {
            self.status = None;
        }
    }

    pub fn send(&mut self, client: &Client, tx: &Sender<ResponseData>) {
        if !matches!(&self.mode, Mode::Normal) {
            return;
        }

        let spec = RequestSpec {
            method: self.method,
            url: self.url.value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: self.body_text(),
        };

        self.mode = Mode::Loading;
        self.abort_handle = None;

        let client = client.clone();
        let tx = tx.clone();
        let handle = tokio::spawn(async move {
            let data = http::execute(&client, spec).await;
            let _ = tx.send(data).await;
        });
        self.abort_handle = Some(handle.abort_handle());
    }

    pub fn body_text(&self) -> String {
        self.body.lines().join("\n")
    }

    fn handle_normal(&mut self, key: &KeyEvent, client: &Client, tx: &Sender<ResponseData>) {
        match key.code {
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.prev(),
            KeyCode::F(5) => self.send(client, tx),
            KeyCode::Char('s') if is_ctrl(key, 's') => self.send(client, tx),
            KeyCode::Char('s') => self.open_save(),
            KeyCode::Char('q') => self.quit = true,
            KeyCode::Esc => {}
            _ => self.handle_focus_key(key),
        }
    }

    fn handle_focus_key(&mut self, key: &KeyEvent) {
        match self.focus {
            Focus::Sidebar => match key.code {
                KeyCode::Up | KeyCode::Char('k') => self.move_sidebar(-1),
                KeyCode::Down | KeyCode::Char('j') => self.move_sidebar(1),
                KeyCode::Enter => self.load_selected(),
                KeyCode::Char('d') => self.confirm_delete(),
                _ => {}
            },
            Focus::Method => match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Char('m') => {
                    self.method = self.method.next();
                }
                _ => {}
            },
            Focus::Url => match key.code {
                KeyCode::Char('i') | KeyCode::Enter => {
                    self.mode = Mode::Editing(EditTarget::Url);
                }
                KeyCode::Char('m') => self.method = self.method.next(),
                _ => {}
            },
            Focus::Tabs => match key.code {
                KeyCode::Left | KeyCode::Char('h') => self.tab = self.tab.prev(),
                KeyCode::Right | KeyCode::Char('l') => self.tab = self.tab.next(),
                KeyCode::Enter => self.focus = Focus::RequestContent,
                _ => {}
            },
            Focus::RequestContent => self.handle_content_key(key),
            Focus::Response => self.handle_response_key(key),
        }
    }

    fn handle_content_key(&mut self, key: &KeyEvent) {
        match self.tab {
            RequestTab::Params | RequestTab::Headers => self.handle_table_key(key, self.tab),
            RequestTab::Body => match key.code {
                KeyCode::Char('i') | KeyCode::Enter => {
                    self.mode = Mode::Editing(EditTarget::Body);
                }
                KeyCode::Char('j') | KeyCode::Down => self.scroll_body(1),
                KeyCode::Char('k') | KeyCode::Up => self.scroll_body(-1),
                KeyCode::PageDown => self.scroll_body(self.body_view_height.max(1) as isize),
                KeyCode::PageUp => self.scroll_body(-(self.body_view_height.max(1) as isize)),
                KeyCode::Char('g') => self.body_scroll = 0,
                KeyCode::Char('G') => self.body_scroll = self.body_max_scroll(),
                _ => {}
            },
        }
    }

    fn handle_table_key(&mut self, key: &KeyEvent, tab: RequestTab) {
        match key.code {
            KeyCode::Up => self.move_table_row(tab, -1),
            KeyCode::Down => self.move_table_row(tab, 1),
            KeyCode::Left => self.set_col(tab, Col::Key),
            KeyCode::Right => self.set_col(tab, Col::Value),
            KeyCode::Char('i') | KeyCode::Enter => self.begin_cell_edit(tab),
            KeyCode::Char('a') => self.add_row(tab),
            KeyCode::Char('d') => self.delete_row(tab),
            KeyCode::Char(' ') => self.toggle_row(tab),
            _ => {}
        }
    }

    fn handle_response_key(&mut self, key: &KeyEvent) {
        match key.code {
            KeyCode::Char('j') | KeyCode::Down => self.scroll_response(1),
            KeyCode::Char('k') | KeyCode::Up => self.scroll_response(-1),
            KeyCode::PageDown => {
                self.scroll_response(self.response_view_height.max(1) as isize);
            }
            KeyCode::PageUp => {
                self.scroll_response(-(self.response_view_height.max(1) as isize));
            }
            KeyCode::Char('g') => self.response_scroll = 0,
            KeyCode::Char('G') => self.response_scroll = self.response_max_scroll(),
            KeyCode::Char('h') | KeyCode::Left => {
                self.response_hscroll = self.response_hscroll.saturating_sub(1);
            }
            KeyCode::Char('l') | KeyCode::Right => {
                self.response_hscroll =
                    (self.response_hscroll + 1).min(self.response_max_hscroll());
            }
            KeyCode::Char('w') => {
                self.response_wrap = !self.response_wrap;
                if self.response_wrap {
                    self.response_hscroll = 0;
                }
            }
            _ => {}
        }
    }

    fn handle_loading(&mut self, key: &KeyEvent) {
        if key.code == KeyCode::Esc {
            self.abort_request();
        }
    }

    fn handle_confirm(&mut self, key: &KeyEvent, kind: ConfirmKind) {
        match key.code {
            KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => self.apply_confirm(kind),
            KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => self.cancel_confirm(kind),
            _ => {}
        }
    }

    fn handle_editing(
        &mut self,
        event: &Event,
        key: &KeyEvent,
        target: EditTarget,
        client: &Client,
        tx: &Sender<ResponseData>,
    ) {
        if is_ctrl(key, 's') || key.code == KeyCode::F(5) {
            if matches!(target, EditTarget::SaveName) {
                self.finish_save();
                if matches!(&self.mode, Mode::Normal) {
                    self.send(client, tx);
                }
            } else {
                self.commit_edit(target);
                self.mode = Mode::Normal;
                self.send(client, tx);
            }
            return;
        }

        match key.code {
            KeyCode::Esc => {
                if matches!(target, EditTarget::SaveName) {
                    self.mode = Mode::Normal;
                } else {
                    self.commit_edit(target);
                    self.mode = Mode::Normal;
                }
            }
            KeyCode::Enter if matches!(target, EditTarget::SaveName) => self.finish_save(),
            KeyCode::Enter if matches!(target, EditTarget::Body) => {
                self.body.input(TextInput::from(*key));
            }
            KeyCode::Enter => {
                self.commit_edit(target);
                self.mode = Mode::Normal;
            }
            KeyCode::Tab => self.advance_edit(target, true),
            KeyCode::BackTab => self.advance_edit(target, false),
            _ => self.apply_text_input(event, target, key),
        }
    }

    fn apply_text_input(&mut self, event: &Event, target: EditTarget, key: &KeyEvent) {
        match target {
            EditTarget::Url => {
                self.url.handle_event(event);
            }
            EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. } => {
                self.cell_editor.handle_event(event);
            }
            EditTarget::SaveName => {
                self.save_name.handle_event(event);
            }
            EditTarget::Body => {
                self.body.input(TextInput::from(*key));
            }
        }
    }

    fn advance_edit(&mut self, target: EditTarget, forward: bool) {
        match target {
            EditTarget::Url => {
                self.mode = Mode::Normal;
                self.focus = if forward { Focus::Tabs } else { Focus::Method };
            }
            EditTarget::Body => {
                self.mode = Mode::Normal;
                self.focus = Focus::Tabs;
            }
            EditTarget::SaveName => self.finish_save(),
            EditTarget::ParamCell { row, col } => {
                self.advance_cell(RequestTab::Params, row, col, forward);
            }
            EditTarget::HeaderCell { row, col } => {
                self.advance_cell(RequestTab::Headers, row, col, forward);
            }
        }
    }

    fn advance_cell(&mut self, tab: RequestTab, row: usize, col: Col, forward: bool) {
        let len = self.rows(tab).len();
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
            Some((row, col)) => self.begin_cell_edit_at(tab, row, col),
            None => {
                self.mode = Mode::Normal;
                self.focus = Focus::RequestContent;
            }
        }
    }

    fn handle_paste(&mut self, text: &str) {
        let target = match &self.mode {
            Mode::Editing(target) => Some(*target),
            _ => None,
        };
        match target {
            Some(EditTarget::Url) => insert_paste(&mut self.url, text),
            Some(EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. }) => {
                insert_paste(&mut self.cell_editor, text);
            }
            Some(EditTarget::SaveName) => insert_paste(&mut self.save_name, text),
            Some(EditTarget::Body) => {
                self.body.insert_str(text);
            }
            None => {}
        }
    }

    fn apply_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::DeleteCollection(_) => self.delete_confirmed(),
            ConfirmKind::OverwriteCollection(_) => self.overwrite_confirmed(),
        }
    }

    fn cancel_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::DeleteCollection(_) => {
                self.pending_delete = None;
                self.mode = Mode::Normal;
            }
            ConfirmKind::OverwriteCollection(_) => {
                self.pending_save = None;
                self.mode = Mode::Editing(EditTarget::SaveName);
            }
        }
    }

    fn move_sidebar(&mut self, delta: isize) {
        let len = self.collections.len();
        if len == 0 {
            return;
        }
        let current = self.sidebar_state.selected().unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, len as isize - 1) as usize;
        *self.sidebar_state.selected_mut() = Some(next);
    }

    fn load_selected(&mut self) {
        let Some(index) = self.sidebar_state.selected() else {
            return;
        };
        let Some(collection) = self.collections.get(index).cloned() else {
            return;
        };

        self.method = collection.method;
        self.url = Input::new(collection.url);
        self.params = collection.params;
        self.headers = collection.headers;
        self.body = textarea_from_text(&collection.body);
        self.body_scroll = 0;
        self.current_name = Some(collection.name.clone());
        *self.param_state.selected_mut() = (!self.params.is_empty()).then_some(0);
        *self.header_state.selected_mut() = (!self.headers.is_empty()).then_some(0);
        self.status = Some(StatusMessage::info(format!("Dimuat: {}", collection.name)));
    }

    fn confirm_delete(&mut self) {
        let Some(index) = self.sidebar_state.selected() else {
            return;
        };
        if index >= self.collections.len() {
            return;
        }
        self.pending_delete = Some(index);
        self.mode = Mode::Confirm(ConfirmKind::DeleteCollection(index));
    }

    fn delete_confirmed(&mut self) {
        let Some(index) = self.pending_delete.take() else {
            self.mode = Mode::Normal;
            return;
        };
        if index >= self.collections.len() {
            self.mode = Mode::Normal;
            return;
        }

        let removed = self.collections.remove(index);
        if self.current_name.as_deref() == Some(removed.name.as_str()) {
            self.current_name = None;
        }
        self.persist(Some(format!("Dihapus: {}", removed.name)));
        self.clamp_sidebar();
        self.mode = Mode::Normal;
    }

    fn clamp_sidebar(&mut self) {
        let len = self.collections.len();
        if len == 0 {
            *self.sidebar_state.selected_mut() = None;
            return;
        }
        let index = self.sidebar_state.selected().unwrap_or(0).min(len - 1);
        *self.sidebar_state.selected_mut() = Some(index);
    }

    fn open_save(&mut self) {
        self.save_name = Input::new(self.current_name.clone().unwrap_or_default());
        self.mode = Mode::Editing(EditTarget::SaveName);
    }

    fn finish_save(&mut self) {
        let name = self.save_name.value().trim().to_string();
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

        let collection = self.to_collection(name.clone());
        let existing = self.collections.iter().position(|item| item.name == name);

        if existing.is_some() && self.current_name.as_deref() != Some(name.as_str()) {
            self.pending_save = Some(collection);
            self.mode = Mode::Confirm(ConfirmKind::OverwriteCollection(name));
            return;
        }

        if let Some(index) = existing {
            self.collections[index] = collection;
        } else {
            self.collections.push(collection);
        }
        self.current_name = Some(name.clone());
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection(&name);
        self.mode = Mode::Normal;
    }

    fn overwrite_confirmed(&mut self) {
        let Some(collection) = self.pending_save.take() else {
            self.mode = Mode::Normal;
            return;
        };
        let name = collection.name.clone();

        if let Some(index) = self.collections.iter().position(|item| item.name == name) {
            self.collections[index] = collection;
        } else {
            self.collections.push(collection);
        }
        self.current_name = Some(name.clone());
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection(&name);
        self.mode = Mode::Normal;
    }

    fn select_collection(&mut self, name: &str) {
        if let Some(index) = self.collections.iter().position(|item| item.name == name) {
            *self.sidebar_state.selected_mut() = Some(index);
        }
    }

    fn persist(&mut self, success: Option<String>) {
        match storage::save(&self.store_path, &self.collections) {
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

    fn to_collection(&self, name: String) -> Collection {
        Collection {
            name,
            method: self.method,
            url: self.url.value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: self.body_text(),
            updated_at: crate::model::now_ms(),
        }
    }

    fn abort_request(&mut self) {
        if let Some(handle) = self.abort_handle.take() {
            handle.abort();
        }
        self.mode = Mode::Normal;
        self.response = Some(ResponseData {
            error: Some("Dibatalkan".to_string()),
            ..ResponseData::default()
        });
        self.response_scroll = 0;
        self.response_hscroll = 0;
    }

    fn move_table_row(&mut self, tab: RequestTab, delta: isize) {
        let len = self.rows(tab).len();
        if len == 0 {
            return;
        }
        let Some(state) = self.table_state_mut(tab) else {
            return;
        };
        let current = state.selected().unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, len as isize - 1) as usize;
        *state.selected_mut() = Some(next);
    }

    fn add_row(&mut self, tab: RequestTab) {
        let len = self.rows(tab).len();
        let index = self
            .table_state(tab)
            .and_then(TableState::selected)
            .map_or(0, |current| current + 1)
            .min(len);

        let Some(rows) = self.rows_mut(tab) else {
            return;
        };
        rows.insert(index, Row::default());

        if let Some(state) = self.table_state_mut(tab) {
            *state.selected_mut() = Some(index);
        }
        self.set_col(tab, Col::Key);
    }

    fn delete_row(&mut self, tab: RequestTab) {
        let len = self.rows(tab).len();
        if len == 0 {
            return;
        }
        let index = self
            .table_state(tab)
            .and_then(TableState::selected)
            .unwrap_or(0)
            .min(len - 1);

        let Some(rows) = self.rows_mut(tab) else {
            return;
        };
        rows.remove(index);
        let new_len = rows.len();

        if let Some(state) = self.table_state_mut(tab) {
            *state.selected_mut() = if new_len == 0 {
                None
            } else {
                Some(index.min(new_len - 1))
            };
        }
    }

    fn toggle_row(&mut self, tab: RequestTab) {
        let len = self.rows(tab).len();
        if len == 0 {
            return;
        }
        let index = self
            .table_state(tab)
            .and_then(TableState::selected)
            .unwrap_or(0)
            .min(len - 1);

        if let Some(row) = self.rows_mut(tab).and_then(|rows| rows.get_mut(index)) {
            row.enabled = !row.enabled;
        }
    }

    fn begin_cell_edit(&mut self, tab: RequestTab) {
        let Some(row) = self.table_state(tab).and_then(TableState::selected) else {
            return;
        };
        let col = self.col(tab);
        self.begin_cell_edit_at(tab, row, col);
    }

    fn begin_cell_edit_at(&mut self, tab: RequestTab, row: usize, col: Col) {
        let value = {
            let Some(item) = self.rows(tab).get(row) else {
                return;
            };
            match col {
                Col::Key => item.key.clone(),
                Col::Value => item.value.clone(),
            }
        };

        self.cell_editor = Input::new(value);
        self.mode = Mode::Editing(match tab {
            RequestTab::Params => EditTarget::ParamCell { row, col },
            RequestTab::Headers => EditTarget::HeaderCell { row, col },
            RequestTab::Body => return,
        });
    }

    fn commit_edit(&mut self, target: EditTarget) {
        let value = self.cell_editor.value().to_string();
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

    fn rows(&self, tab: RequestTab) -> &[Row] {
        match tab {
            RequestTab::Params => &self.params,
            RequestTab::Headers => &self.headers,
            RequestTab::Body => &[],
        }
    }

    fn rows_mut(&mut self, tab: RequestTab) -> Option<&mut Vec<Row>> {
        match tab {
            RequestTab::Params => Some(&mut self.params),
            RequestTab::Headers => Some(&mut self.headers),
            RequestTab::Body => None,
        }
    }

    fn table_state(&self, tab: RequestTab) -> Option<&TableState> {
        match tab {
            RequestTab::Params => Some(&self.param_state),
            RequestTab::Headers => Some(&self.header_state),
            RequestTab::Body => None,
        }
    }

    fn table_state_mut(&mut self, tab: RequestTab) -> Option<&mut TableState> {
        match tab {
            RequestTab::Params => Some(&mut self.param_state),
            RequestTab::Headers => Some(&mut self.header_state),
            RequestTab::Body => None,
        }
    }

    fn col(&self, tab: RequestTab) -> Col {
        match tab {
            RequestTab::Params => self.param_col,
            RequestTab::Headers => self.header_col,
            RequestTab::Body => Col::Key,
        }
    }

    fn set_col(&mut self, tab: RequestTab, col: Col) {
        match tab {
            RequestTab::Params => self.param_col = col,
            RequestTab::Headers => self.header_col = col,
            RequestTab::Body => {}
        }
    }

    fn scroll_response(&mut self, delta: isize) {
        let max = self.response_max_scroll() as isize;
        self.response_scroll = (self.response_scroll as isize + delta).clamp(0, max) as u16;
    }

    fn response_max_scroll(&self) -> u16 {
        let lines = self
            .response
            .as_ref()
            .map_or(0, |response| response.rendered.lines().count());
        lines.saturating_sub(1).min(u16::MAX as usize) as u16
    }

    fn response_max_hscroll(&self) -> u16 {
        let max_chars = self.response.as_ref().map_or(0, |response| {
            response
                .rendered
                .lines()
                .map(|line| line.chars().count())
                .max()
                .unwrap_or(0)
        });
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

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> App {
        App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None)
    }

    fn collection(name: &str) -> Collection {
        Collection {
            name: name.to_string(),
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
            updated_at: 0,
        }
    }

    #[test]
    fn to_collection_roundtrips_builder_state() {
        let mut app = app();
        app.method = Method::Post;
        app.url = Input::new("https://example.com".to_string());
        app.params = collection("x").params;
        app.body = textarea_from_text("{\n  \"a\": 1\n}");

        let collection = app.to_collection("saved".to_string());
        assert_eq!(collection.name, "saved");
        assert_eq!(collection.method, Method::Post);
        assert_eq!(collection.url, "https://example.com");
        assert_eq!(collection.params.len(), 1);
        assert_eq!(collection.body, "{\n  \"a\": 1\n}");
    }

    #[test]
    fn load_selected_populates_builder_and_selection() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one")],
            None,
        );
        app.load_selected();

        assert_eq!(app.current_name.as_deref(), Some("one"));
        assert_eq!(app.method, Method::Patch);
        assert_eq!(app.url.value(), "https://example.com/items");
        assert_eq!(app.body_text(), "{\n  \"name\": \"x\"\n}");
        assert_eq!(app.param_state.selected(), Some(0));
        assert_eq!(app.header_state.selected(), Some(0));
    }

    #[test]
    fn empty_save_name_is_rejected_without_leaving_editor() {
        let mut app = app();
        app.mode = Mode::Editing(EditTarget::SaveName);
        app.save_name = Input::new("   ".to_string());
        app.finish_save();

        assert!(matches!(&app.mode, Mode::Editing(EditTarget::SaveName)));
        assert!(app.collections.is_empty());
        assert!(app.status.is_some());
    }

    #[test]
    fn cell_advance_walks_key_value_then_next_row() {
        let mut app = app();
        app.params = vec![Row::default(), Row::default()];

        app.advance_cell(RequestTab::Params, 0, Col::Key, true);
        assert_eq!(
            app.mode,
            Mode::Editing(EditTarget::ParamCell {
                row: 0,
                col: Col::Value
            })
        );

        app.advance_cell(RequestTab::Params, 0, Col::Value, true);
        assert_eq!(
            app.mode,
            Mode::Editing(EditTarget::ParamCell {
                row: 1,
                col: Col::Key
            })
        );

        app.advance_cell(RequestTab::Params, 1, Col::Value, true);
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.focus, Focus::RequestContent);
    }

    #[test]
    fn response_scroll_clamps_to_content() {
        let mut app = app();
        app.response = Some(ResponseData {
            rendered: "a\nb\nc".to_string(),
            ..ResponseData::default()
        });
        app.scroll_response(10);
        assert_eq!(app.response_scroll, 2);
        app.scroll_response(-10);
        assert_eq!(app.response_scroll, 0);
    }

    #[test]
    fn add_delete_and_toggle_rows() {
        let mut app = app();
        app.add_row(RequestTab::Params);
        assert_eq!(app.params.len(), 1);
        assert_eq!(app.param_state.selected(), Some(0));

        app.toggle_row(RequestTab::Params);
        assert!(!app.params[0].enabled);

        app.add_row(RequestTab::Params);
        assert_eq!(app.params.len(), 2);
        assert_eq!(app.param_state.selected(), Some(1));

        app.delete_row(RequestTab::Params);
        assert_eq!(app.params.len(), 1);
        assert_eq!(app.param_state.selected(), Some(0));
    }

    #[test]
    fn saving_existing_name_requires_confirmation_and_persists() {
        let path = temp_path("overwrite");
        let mut app = App::new(path.clone(), vec![collection("one")], None);
        app.current_name = Some("other".to_string());
        app.mode = Mode::Editing(EditTarget::SaveName);
        app.save_name = Input::new("one".to_string());

        app.finish_save();
        assert!(matches!(
            &app.mode,
            Mode::Confirm(ConfirmKind::OverwriteCollection(name)) if name == "one"
        ));

        app.overwrite_confirmed();
        assert_eq!(app.mode, Mode::Normal);
        assert_eq!(app.current_name.as_deref(), Some("one"));
        assert!(path.exists());

        let loaded = crate::storage::load(&path);
        assert_eq!(loaded.collections.len(), 1);
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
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
