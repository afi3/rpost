use std::path::PathBuf;

use crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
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
    Col, Collection, ConfirmKind, DEFAULT_GROUP, EditTarget, Focus, Method, PaneMode,
    RequestSection, ResponseData, Row, SaveField, StatusMessage, now_ms,
};
use crate::storage;

const MAX_SAVE_NAME: usize = 80;

pub struct SaveDialog {
    pub name: Input,
    pub group: Input,
    pub field: SaveField,
}

pub struct ImportDialog {
    pub input: Input,
}

pub struct RequestPane {
    pub id: u64,
    pub method: Method,
    pub url: Input,
    pub params: Vec<Row>,
    pub headers: Vec<Row>,
    pub body: TextArea<'static>,
    pub section: RequestSection,
    pub mode: PaneMode,
    pub response: Option<ResponseData>,
    pub current_name: Option<String>,
    pub draft_title: Option<String>,
    pub group: String,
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
            section: RequestSection::Params,
            mode: PaneMode::Normal,
            response: None,
            current_name: None,
            draft_title: None,
            group: DEFAULT_GROUP.to_string(),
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
            abort_handle: None,
        }
    }

    fn from_collection(id: u64, collection: Collection) -> Self {
        let mut pane = Self::blank(id);
        pane.apply_collection(collection);
        pane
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
            ..
        } = collection;

        self.method = method;
        self.url = Input::new(url);
        self.params = params;
        self.headers = headers;
        self.body = textarea_from_text(&body);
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

    fn to_collection(&self, name: String, group: String) -> Collection {
        Collection {
            name,
            group,
            method: self.method,
            url: self.url.value().to_string(),
            params: self.params.clone(),
            headers: self.headers.clone(),
            body: self.body_text(),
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

pub struct App {
    pub focus: Focus,
    pub tabs: Vec<RequestPane>,
    pub active_tab: usize,
    pub collections: Vec<Collection>,
    pub group_filter: Option<String>,
    pub sidebar_state: ListState,
    pub status: Option<StatusMessage>,
    pub spinner_tick: usize,
    pub quit: bool,
    pub save_dialog: Option<SaveDialog>,
    pub confirm: Option<ConfirmKind>,
    pub import_dialog: Option<ImportDialog>,
    store_path: PathBuf,
    pending_save: Option<Collection>,
    next_tab_id: u64,
}

impl App {
    pub fn new(store_path: PathBuf, collections: Vec<Collection>, warning: Option<String>) -> Self {
        let mut sidebar_state = ListState::default();
        if !collections.is_empty() {
            *sidebar_state.selected_mut() = Some(0);
        }

        Self {
            focus: Focus::Sidebar,
            tabs: vec![RequestPane::blank(0)],
            active_tab: 0,
            collections,
            group_filter: None,
            sidebar_state,
            status: warning.map(StatusMessage::error),
            spinner_tick: 0,
            quit: false,
            save_dialog: None,
            confirm: None,
            import_dialog: None,
            store_path,
            pending_save: None,
            next_tab_id: 1,
        }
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
                    self.handle_import_dialog(event, key);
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
        pane.response = Some(data);
        pane.mode = PaneMode::Normal;
        pane.abort_handle = None;
        pane.response_scroll = 0;
        pane.response_hscroll = 0;
    }

    pub fn tick(&mut self) {
        self.spinner_tick = self.spinner_tick.wrapping_add(1);
        if self.status.as_ref().is_some_and(StatusMessage::is_expired) {
            self.status = None;
        }
    }

    pub fn abort_all(&mut self) {
        for pane in &mut self.tabs {
            if let Some(handle) = pane.abort_handle.take() {
                handle.abort();
            }
        }
    }

    fn send(&mut self, client: &Client, tx: &Sender<(u64, ResponseData)>) {
        if !matches!(self.pane().mode, PaneMode::Normal) {
            return;
        }

        let pane = self.pane();
        let spec = RequestSpec {
            method: pane.method,
            url: pane.url.value().to_string(),
            params: pane.params.clone(),
            headers: pane.headers.clone(),
            body: pane.body_text(),
        };
        let tab_id = pane.id;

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

    fn handle_normal(&mut self, key: &KeyEvent, client: &Client, tx: &Sender<(u64, ResponseData)>) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::BackTab => self.focus = self.focus.prev(),
            KeyCode::F(5) => self.send(client, tx),
            KeyCode::Char('s') if ctrl => self.send(client, tx),
            KeyCode::Char('s') => self.open_save(),
            KeyCode::Char('q') => {
                self.quit = true;
                self.abort_all();
            }
            KeyCode::Char('n') if !ctrl => self.new_tab(),
            KeyCode::Char('x') if !ctrl => self.close_tab(),
            KeyCode::Char('w') if ctrl => self.close_tab(),
            KeyCode::Char('I') if !ctrl => self.open_import(),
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
                KeyCode::Up | KeyCode::Char('k') => self.move_sidebar(-1),
                KeyCode::Down | KeyCode::Char('j') => self.move_sidebar(1),
                KeyCode::Enter => self.open_selected(),
                KeyCode::Char('d') => self.confirm_delete(),
                KeyCode::Char('[') => self.cycle_group_filter(-1),
                KeyCode::Char(']') => self.cycle_group_filter(1),
                _ => {}
            },
            Focus::Method => match key.code {
                KeyCode::Left | KeyCode::Right | KeyCode::Char('m') => {
                    let method = self.pane().method.next();
                    self.pane_mut().method = method;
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

        match key.code {
            KeyCode::Esc => {
                self.pane_mut().commit_edit(target);
                self.pane_mut().mode = PaneMode::Normal;
            }
            KeyCode::Enter if target == EditTarget::Body => {
                self.pane_mut().body.input(TextInput::from(*key));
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

    fn handle_import_dialog(&mut self, event: &Event, key: &KeyEvent) {
        match key.code {
            KeyCode::Esc => self.import_dialog = None,
            KeyCode::Enter => {
                let text = self
                    .import_dialog
                    .as_ref()
                    .map(|dialog| dialog.input.value().to_string())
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
            }
            _ => {
                if let Some(dialog) = &mut self.import_dialog {
                    dialog.input.handle_event(event);
                }
            }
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
        if let Some(dialog) = &mut self.import_dialog {
            insert_paste(&mut dialog.input, text);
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
            EditTarget::Url => insert_paste(&mut pane.url, text),
            EditTarget::ParamCell { .. } | EditTarget::HeaderCell { .. } => {
                insert_paste(&mut pane.cell_editor, text);
            }
            EditTarget::Body => {
                pane.body.insert_str(text);
            }
        }
    }

    fn open_save(&mut self) {
        let pane = self.pane();
        let name = pane.current_name.clone().unwrap_or_default();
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
        let pane = self.pane_mut();
        pane.current_name = Some(name.clone());
        pane.group = group;
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection(&name);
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
        let pane = self.pane_mut();
        pane.current_name = Some(name.clone());
        pane.group = group;
        self.persist(Some(format!("Tersimpan: {name}")));
        self.select_collection(&name);
    }

    fn apply_confirm(&mut self, kind: ConfirmKind) {
        match kind {
            ConfirmKind::DeleteCollection(index) => self.delete_collection(index),
            ConfirmKind::OverwriteCollection(_) => self.overwrite_confirmed(),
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
            }
        }
        self.persist(Some(format!("Dihapus: {}", removed.name)));
        self.confirm = None;
        self.clamp_sidebar();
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

    pub fn visible_indices(&self) -> Vec<usize> {
        self.collections
            .iter()
            .enumerate()
            .filter(|(_, collection)| {
                self.group_filter
                    .as_ref()
                    .is_none_or(|group| &collection.group == group)
            })
            .map(|(index, _)| index)
            .collect()
    }

    fn move_sidebar(&mut self, delta: isize) {
        let len = self.visible_indices().len();
        if len == 0 {
            return;
        }
        let current = self.sidebar_state.selected().unwrap_or(0) as isize;
        let next = (current + delta).clamp(0, len as isize - 1) as usize;
        *self.sidebar_state.selected_mut() = Some(next);
    }

    fn clamp_sidebar(&mut self) {
        let len = self.visible_indices().len();
        if len == 0 {
            *self.sidebar_state.selected_mut() = None;
            return;
        }
        let index = self.sidebar_state.selected().unwrap_or(0).min(len - 1);
        *self.sidebar_state.selected_mut() = Some(index);
    }

    fn cycle_group_filter(&mut self, delta: isize) {
        let mut groups: Vec<String> = self
            .collections
            .iter()
            .map(|collection| collection.group.clone())
            .filter(|group| !group.is_empty())
            .collect();
        groups.sort();
        groups.dedup();

        let mut options: Vec<Option<String>> = vec![None];
        options.extend(groups.into_iter().map(Some));

        let current = options
            .iter()
            .position(|option| option == &self.group_filter)
            .unwrap_or(0);
        let next = (current as isize + delta).rem_euclid(options.len() as isize) as usize;
        self.group_filter = options[next].clone();
        *self.sidebar_state.selected_mut() = (!self.visible_indices().is_empty()).then_some(0);
    }

    fn select_collection(&mut self, name: &str) {
        if let Some(index) = self.collections.iter().position(|item| item.name == name) {
            self.group_filter = None;
            *self.sidebar_state.selected_mut() = Some(index);
        }
    }

    fn open_selected(&mut self) {
        let visible = self.visible_indices();
        let Some(&collection_index) = visible.get(self.sidebar_state.selected().unwrap_or(0))
        else {
            return;
        };
        let collection = self.collections[collection_index].clone();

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

    fn confirm_delete(&mut self) {
        let visible = self.visible_indices();
        let Some(&index) = visible.get(self.sidebar_state.selected().unwrap_or(0)) else {
            return;
        };
        self.confirm = Some(ConfirmKind::DeleteCollection(index));
    }

    pub fn new_tab(&mut self) {
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(RequestPane::blank(id));
        self.active_tab = self.tabs.len() - 1;
        self.focus = Focus::Url;
        self.status = Some(StatusMessage::info("Tab baru"));
    }

    fn close_tab(&mut self) {
        let pane = &mut self.tabs[self.active_tab];
        if let Some(handle) = pane.abort_handle.take() {
            handle.abort();
        }
        self.tabs.remove(self.active_tab);

        if self.tabs.is_empty() {
            self.tabs.push(RequestPane::blank(0));
            self.next_tab_id = 1;
        }
        self.active_tab = self.active_tab.min(self.tabs.len() - 1);
    }

    fn switch_tab(&mut self, delta: isize) {
        let len = self.tabs.len();
        if len <= 1 {
            return;
        }
        self.active_tab = (self.active_tab as isize + delta).rem_euclid(len as isize) as usize;
    }

    fn open_import(&mut self) {
        self.import_dialog = Some(ImportDialog {
            input: Input::default(),
        });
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
        pane.draft_title = Some("Imported".to_string());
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
        pane.mode = PaneMode::Normal;
        pane.response = Some(ResponseData {
            error: Some("Dibatalkan".to_string()),
            ..ResponseData::default()
        });
        pane.response_scroll = 0;
        pane.response_hscroll = 0;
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
            None,
        );

        app.open_selected();
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.pane().current_name.as_deref(), Some("one"));

        app.open_selected();
        assert_eq!(app.tabs.len(), 2);

        *app.sidebar_state.selected_mut() = Some(1);
        app.open_selected();
        assert_eq!(app.tabs.len(), 3);
        assert_eq!(app.pane().current_name.as_deref(), Some("two"));
    }

    #[test]
    fn group_filter_limits_visible_collections() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![collection("one", "Demo"), collection("two", "Other")],
            None,
        );
        assert_eq!(app.visible_indices(), vec![0, 1]);

        app.group_filter = Some("Demo".to_string());
        assert_eq!(app.visible_indices(), vec![0]);

        app.cycle_group_filter(1);
        assert_eq!(app.group_filter, Some("Other".to_string()));
        assert_eq!(app.visible_indices(), vec![1]);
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
        app.close_tab();
        assert_eq!(app.tabs.len(), 1);
        app.close_tab();
        assert_eq!(app.tabs.len(), 1);
        assert!(app.pane().current_name.is_none());
    }

    #[test]
    fn saving_writes_group_and_persists() {
        let path = temp_path("group-save");
        let mut app = App::new(path.clone(), Vec::new(), None);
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

        let loaded = crate::storage::load(&path);
        assert_eq!(loaded.collections.len(), 1);
        assert_eq!(loaded.collections[0].group, "Demo");
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn overwrite_requires_confirmation_and_keeps_dialog() {
        let path = temp_path("overwrite-dialog");
        let mut app = App::new(path.clone(), vec![collection("one", "Demo")], None);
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
    fn imported_request_creates_a_tab() {
        let mut app = app();
        let request = curl::parse("curl -X POST https://x.test -d 'a=1'").unwrap();
        app.import_request(request);
        assert_eq!(app.tabs.len(), 2);
        assert_eq!(app.pane().method, Method::Post);
        assert_eq!(app.pane().url.value(), "https://x.test");
        assert_eq!(app.pane().body_text(), "a=1");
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
