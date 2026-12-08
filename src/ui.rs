use std::collections::HashMap;

use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span, Text};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, ListState, Paragraph, Row as TableRow, Table, Tabs, Wrap,
};
use tui_input::Input;

use crate::app::{
    App, AuthField, HELP_TEXT, HitAreas, RequestPane, SettingsField, SidebarRow, TableHit,
};
use crate::model::{
    Col, ConfirmKind, EditTarget, Focus, PaneMode, RequestSection, ResponseView, SaveField,
    StatusLevel, format_age, now_ms,
};

const MIN_TERMINAL_WIDTH: u16 = 60;
const MIN_TERMINAL_HEIGHT: u16 = 24;
const SIDEBAR_WIDTH: u16 = 28;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn draw(frame: &mut Frame, app: &mut App) {
    app.hit = HitAreas::default();
    let area = frame.area();
    if area.width < MIN_TERMINAL_WIDTH || area.height < MIN_TERMINAL_HEIGHT {
        let [_, row, _] = Layout::vertical([
            Constraint::Fill(1),
            Constraint::Length(1),
            Constraint::Fill(1),
        ])
        .areas(area);
        frame.render_widget(
            Paragraph::new(format!(
                "Terminal terlalu kecil (min {MIN_TERMINAL_WIDTH}x{MIN_TERMINAL_HEIGHT})"
            ))
            .alignment(Alignment::Center)
            .style(Style::default().fg(Color::Yellow)),
            row,
        );
        return;
    }

    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(area);
    let [sidebar_area, main_area] =
        Layout::horizontal([Constraint::Length(SIDEBAR_WIDTH), Constraint::Min(0)])
            .areas(body_area);
    let [tab_bar_area, panes_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(main_area);
    let [request_area, response_area] =
        Layout::vertical([Constraint::Percentage(45), Constraint::Min(8)]).areas(panes_area);

    draw_sidebar(frame, app, sidebar_area);
    let tabs = &app.tabs;
    let active = app.active_tab;
    let tick = app.spinner_tick;
    let hit = &mut app.hit;
    draw_pane_tabs(frame, tabs, active, tick, hit, tab_bar_area);
    draw_request(frame, app, request_area);
    draw_response(frame, app, response_area);
    draw_footer(frame, app, footer_area);

    if app.import_dialog.is_some() {
        draw_import_popup(frame, app, area);
    }
    if app.move_dialog.is_some() {
        draw_move_popup(frame, app, area);
    }
    if app.rename_group.is_some() {
        draw_rename_group_popup(frame, app, area);
    }
    if app.rename_collection.is_some() {
        draw_rename_collection_popup(frame, app, area);
    }
    if app.auth_dialog.is_some() {
        draw_auth_popup(frame, app, area);
    }
    if app.settings_dialog.is_some() {
        draw_settings_popup(frame, app, area);
    }
    if app.save_response_dialog.is_some() {
        draw_save_response_popup(frame, app, area);
    }
    if app.postman_dialog.is_some() {
        draw_postman_popup(frame, app, area);
    }
    if app.export_dialog.is_some() {
        draw_export_popup(frame, app, area);
    }
    if app.confirm.is_none() && app.save_dialog.is_some() {
        draw_save_popup(frame, app, area);
    }
    if let Some(kind) = &app.confirm {
        draw_confirm_popup(frame, app, area, kind);
    }
    if app.help_open {
        draw_help_popup(frame, app, area);
    }
    if app.history_open {
        draw_history_popup(frame, app, area);
    }
}

fn draw_sidebar(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Sidebar;
    let group = app.group_filter.as_deref().unwrap_or("All");
    let block = Block::bordered()
        .title(format!("Collections [{group}]"))
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let searching = app.sidebar_input.is_some() || !app.sidebar_query.is_empty();
    let (search_area, list_area) = if searching {
        let [search, list] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
        (Some(search), list)
    } else {
        (None, inner)
    };

    if let Some(search_area) = search_area {
        if let Some(input) = &app.sidebar_input {
            draw_input_line(frame, search_area, input, "Cari: ", true);
        } else {
            frame.render_widget(
                Paragraph::new(format!("Filter: {}  (Esc hapus)", app.sidebar_query))
                    .style(Style::default().fg(Color::DarkGray)),
                search_area,
            );
        }
    }

    let rows = app.sidebar_rows();
    if rows.is_empty() {
        frame.render_widget(
            Paragraph::new("Tidak ada collection yang cocok")
                .style(Style::default().fg(Color::DarkGray)),
            list_area,
        );
        return;
    }

    let collections = &app.collections;
    let expanded_groups = &app.expanded_groups;
    let counts: HashMap<String, usize> = app
        .all_groups()
        .into_iter()
        .map(|group| {
            let count = app.sidebar_group_count(&group);
            (group, count)
        })
        .collect();

    let items: Vec<ListItem> = rows
        .iter()
        .map(|row| match row {
            SidebarRow::Group(group) => {
                let expanded = expanded_groups.contains(group);
                let count = counts.get(group).copied().unwrap_or(0);
                let marker = if expanded { "▾" } else { "▸" };
                let style = if count == 0 {
                    Style::default().fg(Color::DarkGray)
                } else {
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD)
                };
                ListItem::new(Line::from(vec![
                    Span::styled(format!("{marker} "), style),
                    Span::styled(group.clone(), style),
                    Span::styled(format!(" ({count})"), Style::default().fg(Color::DarkGray)),
                ]))
            }
            SidebarRow::Collection(index) => {
                let collection = &collections[*index];
                let method = collection.method.as_str();
                let name = collection.name.as_str();
                let url = collection.url.as_str();
                ListItem::new(Line::from(vec![
                    Span::raw("  "),
                    Span::styled(
                        format!("{method:<6} "),
                        Style::default()
                            .fg(Color::Cyan)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::raw(name),
                    Span::styled(format!(" — {url}"), Style::default().fg(Color::DarkGray)),
                ]))
            }
        })
        .collect();

    let list = List::new(items).highlight_symbol("> ").highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_stateful_widget(list, list_area, &mut app.sidebar_state);

    let offset = app.sidebar_state.offset();
    for visible in 0..list_area.height as usize {
        let index = offset + visible;
        if index >= rows.len() {
            break;
        }
        let rect = Rect {
            x: list_area.x,
            y: list_area.y + visible as u16,
            width: list_area.width,
            height: 1,
        };
        app.hit.sidebar_rows.push((rect, index));
    }
}

fn push_tab_hits(hit: &mut Vec<(Rect, usize)>, area: Rect, labels: &[String]) {
    let mut x = area.x;
    for (index, label) in labels.iter().enumerate() {
        let width = label.chars().count() as u16;
        if width == 0 || x >= area.x.saturating_add(area.width) {
            break;
        }
        let visible = width.min(area.x.saturating_add(area.width).saturating_sub(x));
        hit.push((
            Rect {
                x,
                y: area.y,
                width: visible,
                height: 1,
            },
            index,
        ));
        x = x.saturating_add(width).saturating_add(3);
    }
}

fn draw_pane_tabs(
    frame: &mut Frame,
    panes: &[RequestPane],
    active: usize,
    tick: usize,
    hit: &mut HitAreas,
    area: Rect,
) {
    let labels: Vec<String> = panes
        .iter()
        .map(|pane| {
            let name = if pane.dirty {
                format!("* {}", pane.title())
            } else {
                pane.title().to_string()
            };
            if matches!(pane.mode, PaneMode::Loading) {
                format!("{} {name}", spinner(tick))
            } else {
                name
            }
        })
        .collect();
    let titles: Vec<Line> = labels
        .iter()
        .map(|label| Line::from(label.clone()))
        .collect();
    push_tab_hits(&mut hit.pane_tabs, area, &labels);

    let tabs = Tabs::new(titles)
        .select(active)
        .divider(" | ")
        .style(Style::default().fg(Color::DarkGray))
        .highlight_style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        );
    frame.render_widget(tabs, area);
}

fn draw_request(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = matches!(
        app.focus,
        Focus::Method | Focus::Url | Focus::Sections | Focus::RequestContent
    );
    let block = Block::bordered()
        .title("Request")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [top_area, sections_area, content_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);

    let active = app.active_tab;
    let focus = app.focus;
    let highlight_json = app.settings.highlight_json;
    let (pane, hit) = (&mut app.tabs[active], &mut app.hit);
    draw_method_url(frame, pane, hit, focus, top_area);
    draw_sections(frame, pane, hit, focus, sections_area);
    draw_request_content(frame, pane, hit, focus, content_area, highlight_json);
}

fn draw_method_url(
    frame: &mut Frame,
    pane: &RequestPane,
    hit: &mut HitAreas,
    focus: Focus,
    area: Rect,
) {
    let [method_area, url_area] =
        Layout::horizontal([Constraint::Length(11), Constraint::Min(0)]).areas(area);
    hit.method = method_area;
    hit.url = url_area;

    let method_block = Block::bordered()
        .title("Method")
        .border_style(border_style(focus == Focus::Method));
    let method_inner = method_block.inner(method_area);
    frame.render_widget(method_block, method_area);
    frame.render_widget(
        Paragraph::new(Span::styled(
            pane.method.as_str(),
            Style::default()
                .fg(Color::Cyan)
                .add_modifier(Modifier::BOLD),
        )),
        method_inner,
    );

    let editing = matches!(pane.mode, PaneMode::Editing(EditTarget::Url));
    let url_block = Block::bordered().title("URL").border_style(if editing {
        Style::default().fg(Color::Yellow)
    } else {
        border_style(focus == Focus::Url)
    });
    let url_inner = url_block.inner(url_area);
    frame.render_widget(url_block, url_area);

    if pane.url.value().is_empty() && !editing {
        frame.render_widget(
            Paragraph::new("https://api.example.com/...")
                .style(Style::default().fg(Color::DarkGray)),
            url_inner,
        );
        return;
    }

    let width = url_inner.width.max(1) as usize;
    let scroll = pane.url.visual_scroll(width);
    let style = if editing {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    };
    frame.render_widget(
        Paragraph::new(pane.url.value())
            .style(style)
            .scroll((0, scroll as u16)),
        url_inner,
    );

    if editing && url_inner.height > 0 {
        let x = pane.url.visual_cursor().max(scroll) - scroll;
        let x = x.min(width.saturating_sub(1)) as u16;
        frame.set_cursor_position((url_inner.x + x, url_inner.y));
    }
}

fn draw_sections(
    frame: &mut Frame,
    pane: &RequestPane,
    hit: &mut HitAreas,
    focus: Focus,
    area: Rect,
) {
    let labels = ["Params", "Headers", "Body"];
    let mut x = area.x;
    for (index, label) in labels.iter().enumerate() {
        let width = label.chars().count() as u16;
        if width == 0 || x >= area.x.saturating_add(area.width) {
            break;
        }
        let visible = width.min(area.x.saturating_add(area.width).saturating_sub(x));
        let section = match index {
            0 => RequestSection::Params,
            1 => RequestSection::Headers,
            _ => RequestSection::Body,
        };
        hit.section_tabs.push((
            Rect {
                x,
                y: area.y,
                width: visible,
                height: 1,
            },
            section,
        ));
        x = x.saturating_add(width).saturating_add(3);
    }

    let tabs = Tabs::new(labels)
        .select(pane.section.index())
        .divider(" | ")
        .style(if focus == Focus::Sections {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default().fg(Color::DarkGray)
        })
        .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
    frame.render_widget(tabs, area);
}

fn draw_request_content(
    frame: &mut Frame,
    pane: &mut RequestPane,
    hit: &mut HitAreas,
    focus: Focus,
    area: Rect,
    highlight_json: bool,
) {
    let focused = focus == Focus::RequestContent;
    let title = if pane.section == RequestSection::Body {
        format!("Body · {}", pane.body_mode.label())
    } else {
        pane.section.title().to_string()
    };
    let block = Block::bordered()
        .title(title)
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    match pane.section {
        RequestSection::Params | RequestSection::Headers => {
            draw_table(frame, pane, hit, inner, pane.section);
        }
        RequestSection::Body => draw_body(frame, pane, hit, inner, highlight_json),
    }
}

fn draw_table(
    frame: &mut Frame,
    pane: &mut RequestPane,
    hit: &mut HitAreas,
    area: Rect,
    section: RequestSection,
) {
    let editing = match &pane.mode {
        PaneMode::Editing(EditTarget::ParamCell { row, col })
            if section == RequestSection::Params =>
        {
            Some((*row, *col))
        }
        PaneMode::Editing(EditTarget::HeaderCell { row, col })
            if section == RequestSection::Headers =>
        {
            Some((*row, *col))
        }
        _ => None,
    };

    let (table_area, editor_area) = if editing.is_some() {
        let [table_area, editor_area] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);
        (table_area, Some(editor_area))
    } else {
        (area, None)
    };

    {
        let (rows, state, selected_col) = match section {
            RequestSection::Params => (&pane.params, &mut pane.param_state, pane.param_col),
            RequestSection::Headers => (&pane.headers, &mut pane.header_state, pane.header_col),
            RequestSection::Body => return,
        };
        let selected_row = state.selected();

        let items: Vec<TableRow> = rows
            .iter()
            .enumerate()
            .map(|(index, row)| {
                let marker = if row.enabled { "[x]" } else { "[ ]" };
                let is_selected = selected_row == Some(index);
                let key_style = if is_selected && selected_col == Col::Key {
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                let value_style = if is_selected && selected_col == Col::Value {
                    Style::default()
                        .fg(Color::Yellow)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };

                TableRow::new(vec![
                    Cell::from(marker),
                    Cell::from(Span::styled(row.key.as_str(), key_style)),
                    Cell::from(Span::styled(row.value.as_str(), value_style)),
                ])
            })
            .collect();

        let header = TableRow::new(vec!["on", "Key", "Value"]).style(
            Style::default()
                .fg(Color::DarkGray)
                .add_modifier(Modifier::BOLD),
        );
        let table = Table::new(
            items,
            [
                Constraint::Length(3),
                Constraint::Percentage(40),
                Constraint::Min(0),
            ],
        )
        .header(header)
        .column_spacing(0)
        .highlight_symbol("> ")
        .row_highlight_style(Style::default().bg(Color::DarkGray));

        frame.render_stateful_widget(table, table_area, state);

        let offset = state.offset();
        let symbol_width = 2;
        let inner = Rect {
            x: table_area.x.saturating_add(symbol_width),
            y: table_area.y,
            width: table_area.width.saturating_sub(symbol_width),
            height: table_area.height,
        };
        let columns = Layout::horizontal([
            Constraint::Length(3),
            Constraint::Percentage(40),
            Constraint::Min(0),
        ])
        .split(inner);
        hit.table = Some(TableHit {
            area: table_area,
            section,
            rows: rows.len(),
            offset,
            col_x: [columns[0].x, columns[1].x, columns[2].x],
            header_height: 1,
        });
    }

    if let Some(editor_area) = editor_area {
        let prefix = match editing {
            Some((_, Col::Key)) => "Key: ",
            Some((_, Col::Value)) => "Value: ",
            None => "",
        };
        draw_input_line(frame, editor_area, &pane.cell_editor, prefix, true);
    }
}

fn draw_body(
    frame: &mut Frame,
    pane: &mut RequestPane,
    hit: &mut HitAreas,
    area: Rect,
    highlight_json: bool,
) {
    hit.body = area;
    if matches!(pane.mode, PaneMode::Editing(EditTarget::Body)) {
        frame.render_widget(&pane.body, area);
        if area.width > 0 && area.height > 0 {
            let cursor = pane.body.screen_cursor();
            let x = area.x + (cursor.col as u16).min(area.width.saturating_sub(1));
            let y = area.y + (cursor.row as u16).min(area.height.saturating_sub(1));
            frame.set_cursor_position((x, y));
        }
    } else {
        let text = pane.body_text();
        let body = if highlight_json
            && pane.body_mode == crate::model::BodyMode::Raw
            && serde_json::from_str::<serde_json::Value>(&text).is_ok()
        {
            Text::from(json_lines(&text))
        } else {
            Text::raw(text)
        };
        frame.render_widget(Paragraph::new(body).scroll((pane.body_scroll, 0)), area);
        pane.body_view_height = area.height;
    }
}

fn json_lines(text: &str) -> Vec<Line<'static>> {
    text.lines().map(json_line).collect()
}

fn json_line(line: &str) -> Line<'static> {
    let chars: Vec<char> = line.chars().collect();
    let mut spans = Vec::new();
    let mut index = 0;
    while index < chars.len() {
        let current = chars[index];
        if current == '"' {
            let start = index;
            index += 1;
            while index < chars.len() {
                if chars[index] == '\\' {
                    index = (index + 2).min(chars.len());
                } else if chars[index] == '"' {
                    index += 1;
                    break;
                } else {
                    index += 1;
                }
            }
            let token: String = chars[start..index].iter().collect();
            let mut lookahead = index;
            while lookahead < chars.len() && chars[lookahead].is_whitespace() {
                lookahead += 1;
            }
            let is_key = lookahead < chars.len() && chars[lookahead] == ':';
            let style = if is_key {
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Color::Green)
            };
            spans.push(Span::styled(token, style));
        } else if current.is_ascii_digit() || current == '-' {
            let start = index;
            index += 1;
            while index < chars.len()
                && (chars[index].is_ascii_digit()
                    || chars[index] == '.'
                    || chars[index] == 'e'
                    || chars[index] == 'E'
                    || chars[index] == '+'
                    || chars[index] == '-')
            {
                index += 1;
            }
            spans.push(Span::styled(
                chars[start..index].iter().collect::<String>(),
                Style::default().fg(Color::Yellow),
            ));
        } else if current.is_alphabetic() {
            let start = index;
            index += 1;
            while index < chars.len() && chars[index].is_alphabetic() {
                index += 1;
            }
            let token: String = chars[start..index].iter().collect();
            let style = if matches!(token.as_str(), "true" | "false" | "null") {
                Style::default().fg(Color::Magenta)
            } else {
                Style::default()
            };
            spans.push(Span::styled(token, style));
        } else if current.is_whitespace() {
            spans.push(Span::raw(current.to_string()));
            index += 1;
        } else {
            spans.push(Span::styled(
                current.to_string(),
                Style::default().fg(Color::DarkGray),
            ));
            index += 1;
        }
    }
    Line::from(spans)
}

fn draw_response(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Response;
    let block = Block::bordered()
        .title("Response")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let spinner_tick = app.spinner_tick;
    let view = app.pane().response_view;
    app.hit.response = area;

    let [meta_area, tabs_area, content_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);

    let labels = ["Body", "Headers"];
    let mut x = tabs_area.x;
    for (index, label) in labels.iter().enumerate() {
        let width = label.chars().count() as u16;
        if width == 0 || x >= tabs_area.x.saturating_add(tabs_area.width) {
            break;
        }
        let visible = width.min(
            tabs_area
                .x
                .saturating_add(tabs_area.width)
                .saturating_sub(x),
        );
        let response_view = if index == 0 {
            ResponseView::Body
        } else {
            ResponseView::Headers
        };
        app.hit.response_tabs.push((
            Rect {
                x,
                y: tabs_area.y,
                width: visible,
                height: 1,
            },
            response_view,
        ));
        x = x.saturating_add(width).saturating_add(3);
    }
    let tabs = Tabs::new(labels)
        .select(view.index())
        .divider(" | ")
        .style(if focused {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default().fg(Color::DarkGray)
        })
        .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
    frame.render_widget(tabs, tabs_area);

    let highlight_json = app.settings.highlight_json;
    let pane = app.pane_mut();
    let (content_area, prompt_area) = if pane.search_input.is_some() {
        let [content, prompt] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(content_area);
        (content, Some(prompt))
    } else {
        (content_area, None)
    };
    pane.response_view_height = content_area.height;

    let loading = matches!(pane.mode, PaneMode::Loading);
    let (meta, color) = if loading {
        (
            format!("{} Mengirim…", spinner(spinner_tick)),
            Color::Yellow,
        )
    } else if let Some(response) = &pane.response {
        let status = response
            .status
            .map_or_else(|| "ERROR".to_string(), |code| code.to_string());
        let mut meta = format!(
            "{status} · {} · {}",
            format_duration(response.duration_ms),
            format_size(response.size_bytes)
        );
        if response.truncated {
            meta.push_str(" (dipotong)");
        }
        if response.is_binary {
            meta.push_str(" · BINARY");
        } else if response.is_json {
            meta.push_str(" · JSON");
        }
        (meta, status_color(response.status))
    } else {
        (String::new(), Color::DarkGray)
    };
    frame.render_widget(
        Paragraph::new(meta).style(Style::default().fg(color)),
        meta_area,
    );

    if let Some(response) = &pane.response {
        if let Some(error) = &response.error {
            frame.render_widget(
                Paragraph::new(error.as_str())
                    .style(Style::default().fg(Color::Red))
                    .wrap(Wrap { trim: false })
                    .scroll((pane.response_scroll, 0)),
                content_area,
            );
        } else if pane.response_view == ResponseView::Headers {
            let headers = response.headers_text();
            if headers.is_empty() {
                frame.render_widget(
                    Paragraph::new("Tidak ada header").style(Style::default().fg(Color::DarkGray)),
                    content_area,
                );
            } else {
                let mut paragraph =
                    Paragraph::new(headers).scroll((pane.response_scroll, pane.response_hscroll));
                if pane.response_wrap {
                    paragraph = paragraph.wrap(Wrap { trim: false });
                }
                frame.render_widget(paragraph, content_area);
            }
        } else if let Some(search) = &pane.search {
            let current = search.matches.get(search.current).copied();
            let lines: Vec<Line> = response
                .rendered
                .lines()
                .enumerate()
                .map(|(index, line)| {
                    let style = if current == Some(index) {
                        Style::default().fg(Color::Black).bg(Color::Yellow)
                    } else if search.matches.binary_search(&index).is_ok() {
                        Style::default().bg(Color::DarkGray)
                    } else {
                        Style::default()
                    };
                    Line::from(Span::styled(line, style))
                })
                .collect();
            let mut paragraph =
                Paragraph::new(lines).scroll((pane.response_scroll, pane.response_hscroll));
            if pane.response_wrap {
                paragraph = paragraph.wrap(Wrap { trim: false });
            }
            frame.render_widget(paragraph, content_area);
        } else {
            let body = if response.is_json && highlight_json {
                Text::from(json_lines(&response.rendered))
            } else {
                Text::raw(response.rendered.as_str())
            };
            let mut paragraph =
                Paragraph::new(body).scroll((pane.response_scroll, pane.response_hscroll));
            if pane.response_wrap {
                paragraph = paragraph.wrap(Wrap { trim: false });
            }
            frame.render_widget(paragraph, content_area);
        }
    } else {
        frame.render_widget(
            Paragraph::new("Ctrl+S untuk mengirim request")
                .alignment(Alignment::Center)
                .style(Style::default().fg(Color::DarkGray)),
            content_area,
        );
    }

    if let (Some(input), Some(prompt_area)) = (&pane.search_input, prompt_area) {
        draw_input_line(frame, prompt_area, input, "Cari: ", true);
    }
}

fn draw_footer(frame: &mut Frame, app: &App, area: Rect) {
    let hint = hints(app);
    let hint_width = (hint.chars().count() as u16).min(area.width / 2);
    let [status_area, hint_area] =
        Layout::horizontal([Constraint::Min(0), Constraint::Length(hint_width)]).areas(area);

    if let Some(status) = &app.status {
        let color = match status.level {
            StatusLevel::Info => Color::Gray,
            StatusLevel::Success => Color::Green,
            StatusLevel::Error => Color::Red,
        };
        frame.render_widget(
            Paragraph::new(status.text.as_str()).style(Style::default().fg(color)),
            status_area,
        );
    }

    frame.render_widget(
        Paragraph::new(hint)
            .alignment(Alignment::Right)
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_save_popup(frame: &mut Frame, app: &App, area: Rect) {
    let width = (area.width * 4 / 5).clamp(24, 64).min(area.width);
    let rect = centered_rect(width, 6, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Simpan koleksi");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.save_dialog else {
        return;
    };
    let [name_area, group_area, hint_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);

    let name_focused = dialog.field == SaveField::Name;
    draw_input_line(frame, name_area, &dialog.name, "Name:  ", name_focused);
    let group_focused = dialog.field == SaveField::Group;
    draw_input_line(frame, group_area, &dialog.group, "Group: ", group_focused);
    frame.render_widget(
        Paragraph::new("Tab ganti field · Enter simpan · Esc batal")
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_help_popup(frame: &mut Frame, app: &mut App, area: Rect) {
    let width = (area.width * 9 / 10).clamp(50, 110).min(area.width);
    let height = (area.height * 4 / 5).clamp(10, 30).min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Help · Keybindings");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let [text_area, hint_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    app.help_view_height = text_area.height;
    frame.render_widget(
        Paragraph::new(HELP_TEXT).scroll((app.help_scroll, 0)),
        text_area,
    );
    frame.render_widget(
        Paragraph::new("j/k scroll · PgUp/PgDn · Esc/? tutup")
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_rename_group_popup(frame: &mut Frame, app: &App, area: Rect) {
    let width = (area.width * 3 / 5).clamp(30, 54).min(area.width);
    let rect = centered_rect(width, 3, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Rename group");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.rename_group else {
        return;
    };
    draw_input_line(frame, inner, &dialog.input, "Nama: ", true);
}

fn draw_history_popup(frame: &mut Frame, app: &mut App, area: Rect) {
    let width = (area.width * 9 / 10).clamp(50, 110).min(area.width);
    let height = (area.height * 3 / 4).clamp(8, 28).min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("History · request terkirim");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let has_filter = app.history_input.is_some() || !app.history_filter.is_empty();
    let (filter_area, list_area, hint_area) = if has_filter {
        let areas = Layout::vertical([
            Constraint::Length(1),
            Constraint::Min(0),
            Constraint::Length(1),
        ])
        .split(inner);
        (Some(areas[0]), areas[1], areas[2])
    } else {
        let areas = Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).split(inner);
        (None, areas[0], areas[1])
    };
    app.history_view_height = list_area.height;

    if let Some(filter_area) = filter_area {
        if let Some(input) = &app.history_input {
            draw_input_line(frame, filter_area, input, "Cari: ", true);
        } else {
            frame.render_widget(
                Paragraph::new(format!("Filter: {} (Esc hapus)", app.history_filter))
                    .style(Style::default().fg(Color::DarkGray)),
                filter_area,
            );
        }
    }

    let indices = app.history_indices();
    let items: Vec<ListItem> = if indices.is_empty() {
        let message = if app.history.is_empty() {
            "Belum ada riwayat request."
        } else {
            "Tidak ada riwayat yang cocok."
        };
        vec![ListItem::new(message)]
    } else {
        indices
            .iter()
            .map(|&index| {
                let entry = &app.history[index];
                let status = match (entry.status, entry.error.is_some()) {
                    (Some(status), _) => status.to_string(),
                    (None, true) => "ERR".to_string(),
                    (None, false) => "—".to_string(),
                };
                let duration = entry
                    .duration_ms
                    .map(|duration| format!("{duration}ms"))
                    .unwrap_or_default();
                let age = format_age(entry.timestamp, now_ms());
                ListItem::new(format!(
                    "{:<6} {:>4} {:>7} {:>5}  {}",
                    entry.method.as_str(),
                    status,
                    duration,
                    age,
                    entry.url
                ))
            })
            .collect()
    };
    let list = List::new(items)
        .highlight_symbol("> ")
        .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
    frame.render_stateful_widget(list, list_area, &mut app.history_state);
    let hint = if app.history_input.is_some() {
        "Enter terapkan · Esc hapus"
    } else if !app.history_filter.is_empty() {
        "Esc hapus filter · / ubah · Enter buka · d hapus"
    } else {
        "Enter buka · d hapus · D hapus semua · / cari · Esc/H tutup"
    };
    frame.render_widget(
        Paragraph::new(hint).style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_rename_collection_popup(frame: &mut Frame, app: &App, area: Rect) {
    let width = (area.width * 3 / 5).clamp(30, 60).min(area.width);
    let rect = centered_rect(width, 3, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Rename collection");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.rename_collection else {
        return;
    };
    draw_input_line(frame, inner, &dialog.input, "Nama: ", true);
}

fn draw_auth_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.auth_dialog else {
        return;
    };
    let fields = App::auth_fields(dialog.kind);
    let width = (area.width * 3 / 5).clamp(40, 64).min(area.width);
    let height = (fields.len() as u16 + 3).min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Auth");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let mut constraints: Vec<Constraint> = fields.iter().map(|_| Constraint::Length(1)).collect();
    constraints.push(Constraint::Min(0));
    let rows = Layout::vertical(constraints).split(inner);
    for (index, field) in fields.iter().enumerate() {
        let focused = dialog.field == *field;
        match field {
            AuthField::Kind => {
                let style = if focused {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled("Kind: ", Style::default().fg(Color::DarkGray)),
                        Span::styled("◀ ", style),
                        Span::styled(dialog.kind.label(), style),
                        Span::styled(" ▶", style),
                    ])),
                    rows[index],
                );
            }
            AuthField::Location => {
                let style = if focused {
                    Style::default().fg(Color::Yellow)
                } else {
                    Style::default()
                };
                frame.render_widget(
                    Paragraph::new(Line::from(vec![
                        Span::styled("Location: ", Style::default().fg(Color::DarkGray)),
                        Span::styled("◀ ", style),
                        Span::styled(dialog.location.label(), style),
                        Span::styled(" ▶", style),
                    ])),
                    rows[index],
                );
            }
            AuthField::Username => {
                draw_input_line(frame, rows[index], &dialog.username, "Username: ", focused)
            }
            AuthField::Password => {
                draw_input_line(frame, rows[index], &dialog.password, "Password: ", focused)
            }
            AuthField::Token => {
                draw_input_line(frame, rows[index], &dialog.token, "Token: ", focused)
            }
            AuthField::Key => draw_input_line(frame, rows[index], &dialog.key, "Key: ", focused),
            AuthField::Value => {
                draw_input_line(frame, rows[index], &dialog.value, "Value: ", focused)
            }
        }
    }
    frame.render_widget(
        Paragraph::new("Tab/↑↓ ganti field · ←/→ ubah · Enter simpan · Esc batal")
            .style(Style::default().fg(Color::DarkGray)),
        rows[fields.len()],
    );
}

fn draw_settings_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.settings_dialog else {
        return;
    };
    let width = (area.width * 3 / 5).clamp(40, 64).min(area.width);
    let rect = centered_rect(width, 6, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Settings");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let rows = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .split(inner);
    draw_input_line(
        frame,
        rows[0],
        &dialog.timeout,
        "Timeout (detik): ",
        dialog.field == SettingsField::Timeout,
    );
    draw_input_line(
        frame,
        rows[1],
        &dialog.history_limit,
        "Batas riwayat: ",
        dialog.field == SettingsField::HistoryLimit,
    );
    let style = if dialog.field == SettingsField::Highlight {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Highlight JSON: ", Style::default().fg(Color::DarkGray)),
            Span::styled(
                if dialog.highlight_json {
                    "[x] aktif"
                } else {
                    "[ ] nonaktif"
                },
                style,
            ),
        ])),
        rows[2],
    );
    frame.render_widget(
        Paragraph::new("Tab/↑↓ ganti field · Space toggle · Enter simpan · Esc batal")
            .style(Style::default().fg(Color::DarkGray)),
        rows[3],
    );
}

fn draw_save_response_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.save_response_dialog else {
        return;
    };
    let width = (area.width * 4 / 5).clamp(30, 80).min(area.width);
    let rect = centered_rect(width, 4, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Simpan response");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(inner);
    draw_input_line(frame, rows[0], &dialog.path, "Path: ", true);
    frame.render_widget(
        Paragraph::new("Enter simpan · Esc batal").style(Style::default().fg(Color::DarkGray)),
        rows[1],
    );
}

fn draw_postman_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.postman_dialog else {
        return;
    };
    let width = (area.width * 4 / 5).clamp(36, 84).min(area.width);
    let rect = centered_rect(width, 4, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Import Postman");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).split(inner);
    draw_input_line(frame, rows[0], &dialog.path, "Path JSON: ", true);
    frame.render_widget(
        Paragraph::new("Enter import · Esc batal").style(Style::default().fg(Color::DarkGray)),
        rows[1],
    );
}

fn draw_export_popup(frame: &mut Frame, app: &mut App, area: Rect) {
    let width = (area.width * 9 / 10).clamp(40, 110).min(area.width);
    let height = 18.min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Export curl");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.export_dialog else {
        return;
    };
    let [text_area, hint_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    app.export_view_height = text_area.height;
    frame.render_widget(
        Paragraph::new(dialog.command.as_str()).scroll((dialog.scroll, 0)),
        text_area,
    );
    frame.render_widget(
        Paragraph::new("Enter/c copy · j/k scroll · Esc tutup")
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_move_popup(frame: &mut Frame, app: &App, area: Rect) {
    let Some(dialog) = &app.move_dialog else {
        return;
    };
    let name = app
        .collections
        .get(dialog.collection)
        .map_or("?", |collection| collection.name.as_str());
    let current = app
        .collections
        .get(dialog.collection)
        .map_or("", |collection| collection.group.as_str());

    let width = (area.width * 3 / 5).clamp(30, 54).min(area.width);
    let height = if dialog.creating {
        5
    } else {
        (dialog.options.len() as u16 + 4).clamp(6, 14)
    }
    .min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title(format!("Pindah '{name}'"));
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    if dialog.creating {
        let [input_area, hint_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
        draw_input_line(frame, input_area, &dialog.input, "Group: ", true);
        frame.render_widget(
            Paragraph::new("Enter pindah · Esc kembali")
                .style(Style::default().fg(Color::DarkGray)),
            hint_area,
        );
        return;
    }

    let [list_area, hint_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);

    let mut items: Vec<ListItem> = dialog
        .options
        .iter()
        .map(|group| {
            if group == current {
                ListItem::new(format!("{group}  (sekarang)"))
            } else {
                ListItem::new(group.clone())
            }
        })
        .collect();
    items.push(ListItem::new(Span::styled(
        "+ Group baru…",
        Style::default().fg(Color::Cyan),
    )));

    let mut state = ListState::default();
    state.select(Some(dialog.selected.min(items.len().saturating_sub(1))));
    let list = List::new(items).highlight_symbol("> ").highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_stateful_widget(list, list_area, &mut state);
    frame.render_widget(
        Paragraph::new("↑/↓ pilih · Enter pindah · n group baru · Esc")
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_import_popup(frame: &mut Frame, app: &App, area: Rect) {
    let width = (area.width * 9 / 10).clamp(40, 110).min(area.width);
    let height = 12.min(area.height);
    let rect = centered_rect(width, height, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Import curl");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.import_dialog else {
        return;
    };
    let [editor_area, hint_area] =
        Layout::vertical([Constraint::Min(0), Constraint::Length(1)]).areas(inner);
    frame.render_widget(&dialog.input, editor_area);
    if editor_area.width > 0 && editor_area.height > 0 {
        let cursor = dialog.input.screen_cursor();
        let x = editor_area.x + (cursor.col as u16).min(editor_area.width.saturating_sub(1));
        let y = editor_area.y + (cursor.row as u16).min(editor_area.height.saturating_sub(1));
        frame.set_cursor_position((x, y));
    }
    frame.render_widget(
        Paragraph::new("Ctrl+S/F5 import · Enter baris baru · Esc batal")
            .style(Style::default().fg(Color::DarkGray)),
        hint_area,
    );
}

fn draw_confirm_popup(frame: &mut Frame, app: &App, area: Rect, kind: &ConfirmKind) {
    let (title, message) = match kind {
        ConfirmKind::DeleteCollection(index) => {
            let name = app
                .collections
                .get(*index)
                .map_or("?", |collection| collection.name.as_str());
            ("Hapus koleksi", format!("Hapus '{name}'?"))
        }
        ConfirmKind::OverwriteCollection(name) => ("Timpa koleksi", format!("Timpa '{name}'?")),
        ConfirmKind::DeleteGroup(name) => ("Hapus group", format!("Hapus group kosong '{name}'?")),
        ConfirmKind::ClosePane(id) => {
            let name = app
                .tabs
                .iter()
                .find(|pane| pane.id == *id)
                .map_or("?", |pane| pane.title());
            (
                "Tutup tab",
                format!("Tutup '{name}'? Perubahan belum disimpan."),
            )
        }
        ConfirmKind::ClearHistory => ("Hapus riwayat", "Hapus semua riwayat request?".to_string()),
        ConfirmKind::CloseOtherTabs => (
            "Tutup tab lain",
            "Tutup semua tab lain? Perubahan akan hilang.".to_string(),
        ),
        ConfirmKind::Quit => (
            "Keluar",
            "Ada perubahan belum disimpan. Keluar?".to_string(),
        ),
    };

    let width = (area.width * 3 / 5).clamp(24, 50).min(area.width);
    let rect = centered_rect(width, 5, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title(title);
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let text = vec![
        Line::from(message),
        Line::from(""),
        Line::from("y = ya · n = batal"),
    ];
    frame.render_widget(Paragraph::new(text).alignment(Alignment::Center), inner);
}

fn draw_input_line(frame: &mut Frame, area: Rect, input: &Input, prefix: &str, focused: bool) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let prefix_width = prefix.chars().count() as u16;
    let width = area.width.saturating_sub(prefix_width).max(1) as usize;
    let scroll = input.visual_scroll(width);
    let style = if focused {
        Style::default().fg(Color::Yellow)
    } else {
        Style::default()
    };
    let line = Line::from(vec![
        Span::styled(prefix, Style::default().fg(Color::DarkGray)),
        Span::raw(input.value()),
    ]);
    frame.render_widget(
        Paragraph::new(line).style(style).scroll((0, scroll as u16)),
        area,
    );

    if !focused {
        return;
    }
    let x = input.visual_cursor().max(scroll) - scroll;
    let x = x.min(width.saturating_sub(1)) as u16;
    let cursor_x = (area.x + prefix_width + x).min(area.x + area.width.saturating_sub(1));
    frame.set_cursor_position((cursor_x, area.y));
}

fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
    }
}

fn border_style(focused: bool) -> Style {
    if focused {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default().fg(Color::DarkGray)
    }
}

fn hints(app: &App) -> String {
    if app.sidebar_input.is_some() {
        return "Enter terapkan · Esc hapus".to_string();
    }
    if app.pane().search_input.is_some() {
        return "Enter cari · Esc batal".to_string();
    }
    if app.help_open {
        return "j/k scroll · Esc/? tutup".to_string();
    }
    if app.history_open {
        if app.history_input.is_some() {
            return "Enter terapkan · Esc hapus".to_string();
        }
        if !app.history_filter.is_empty() {
            return "Esc hapus filter · / ubah · Enter buka · d hapus".to_string();
        }
        return "Enter buka · d hapus · D hapus semua · / cari · Esc/H tutup".to_string();
    }
    if app.save_dialog.is_some() {
        return "Tab ganti field · Enter simpan · Esc batal".to_string();
    }
    if app.rename_group.is_some() || app.rename_collection.is_some() {
        return "Enter rename · Esc batal".to_string();
    }
    if app.auth_dialog.is_some() {
        return "Tab/↑↓ ganti field · ←/→ ubah · Enter simpan · Esc batal".to_string();
    }
    if app.settings_dialog.is_some() {
        return "Tab/↑↓ ganti field · Space toggle · Enter simpan · Esc batal".to_string();
    }
    if app.save_response_dialog.is_some() {
        return "Enter simpan · Esc batal".to_string();
    }
    if app.postman_dialog.is_some() {
        return "Enter import · Esc batal".to_string();
    }
    if app.import_dialog.is_some() {
        return "Ctrl+S/F5 import · Enter baris baru · Esc batal".to_string();
    }
    if app.export_dialog.is_some() {
        return "Enter/c copy · j/k scroll · Esc tutup".to_string();
    }
    if let Some(dialog) = &app.move_dialog {
        return if dialog.creating {
            "Enter pindah · Esc kembali".to_string()
        } else {
            "↑/↓ pilih · Enter pindah · n baru · Esc".to_string()
        };
    }
    if app.confirm.is_some() {
        return "y konfirmasi · n batal".to_string();
    }

    match app.pane().mode {
        PaneMode::Editing(EditTarget::Body) => {
            "Esc simpan · Enter baris baru · F6 mode · Ctrl+F format · Ctrl+S kirim".to_string()
        }
        PaneMode::Editing(_) => "Esc simpan · Tab berikutnya · Ctrl+S kirim".to_string(),
        PaneMode::Loading => "Esc batalkan".to_string(),
        PaneMode::Normal => {
            let base = match app.focus {
                Focus::Sidebar => {
                    "Enter buka · / cari · r rename · c salin · o urut · Shift+↑/↓ geser · g pindah · d hapus".to_string()
                }
                Focus::Method => "←/→ atau m ganti method · Tab fokus".to_string(),
                Focus::Url => "i edit · m method · y copy · E export · Ctrl+S kirim".to_string(),
                Focus::Sections => "←/→ pilih bagian · Enter konten".to_string(),
                Focus::RequestContent => match app.pane().section {
                    RequestSection::Params | RequestSection::Headers => {
                        "a tambah · d hapus · Space aktif · i edit · Shift+↑/↓ geser".to_string()
                    }
                    RequestSection::Body => {
                        "i edit · Ctrl+F format · y copy · j/k scroll".to_string()
                    }
                },
                Focus::Response => "j/k · w wrap · v headers · / cari · n/N · y copy".to_string(),
            };
            format!("{base} · ? help")
        }
    }
}

fn spinner(tick: usize) -> &'static str {
    SPINNER[tick % SPINNER.len()]
}

fn status_color(status: Option<u16>) -> Color {
    match status {
        Some(100..=199) => Color::Blue,
        Some(200..=299) => Color::Green,
        Some(300..=399) => Color::Cyan,
        Some(400..=499) => Color::Yellow,
        Some(500..=599) => Color::Red,
        _ => Color::Red,
    }
}

fn format_duration(ms: u128) -> String {
    format!("{ms} ms")
}

fn format_size(bytes: usize) -> String {
    const KIB: usize = 1024;
    const MIB: usize = 1024 * 1024;

    if bytes < KIB {
        format!("{bytes} B")
    } else if bytes < MIB {
        format!("{:.1} KiB", bytes as f64 / KIB as f64)
    } else {
        format!("{:.1} MiB", bytes as f64 / MIB as f64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::{App, ExportDialog, MoveDialog, RenameCollectionDialog, RenameGroupDialog};
    use crate::model::{
        BodyMode, Collection, EditTarget, Focus, HistoryEntry, Method, PaneMode, ResponseData, Row,
    };
    use crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::path::PathBuf;

    fn click(app: &mut App, column: u16, row: u16) {
        app.handle_mouse(MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column,
            row,
            modifiers: KeyModifiers::NONE,
        });
    }

    fn scroll(app: &mut App, column: u16, row: u16, up: bool) {
        app.handle_mouse(MouseEvent {
            kind: if up {
                MouseEventKind::ScrollUp
            } else {
                MouseEventKind::ScrollDown
            },
            column,
            row,
            modifiers: KeyModifiers::NONE,
        });
    }

    fn render_text(app: &mut App, width: u16, height: u16) -> String {
        let backend = TestBackend::new(width, height);
        let mut terminal = Terminal::new(backend).unwrap();
        terminal.draw(|frame| draw(frame, app)).unwrap();
        terminal
            .backend()
            .buffer()
            .content()
            .iter()
            .map(|cell| cell.symbol())
            .collect()
    }

    #[test]
    fn status_colors_cover_all_classes() {
        assert_eq!(status_color(Some(101)), Color::Blue);
        assert_eq!(status_color(Some(200)), Color::Green);
        assert_eq!(status_color(Some(301)), Color::Cyan);
        assert_eq!(status_color(Some(404)), Color::Yellow);
        assert_eq!(status_color(Some(500)), Color::Red);
        assert_eq!(status_color(None), Color::Red);
    }

    #[test]
    fn formats_sizes() {
        assert_eq!(format_size(0), "0 B");
        assert_eq!(format_size(1023), "1023 B");
        assert_eq!(format_size(1536), "1.5 KiB");
        assert_eq!(format_size(2 * 1024 * 1024), "2.0 MiB");
    }

    #[test]
    fn formats_durations() {
        assert_eq!(format_duration(0), "0 ms");
        assert_eq!(format_duration(999), "999 ms");
        assert_eq!(format_duration(1500), "1500 ms");
    }

    #[test]
    fn renders_error_meta_and_body() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().response = Some(ResponseData {
            status: None,
            duration_ms: 30001,
            error: Some("Timeout 30 detik".to_string()),
            ..ResponseData::default()
        });

        let text = render_text(&mut app, 120, 30);
        assert!(text.contains("ERROR"));
        assert!(text.contains("30001 ms"));
        assert!(text.contains("Timeout 30 detik"));
    }

    #[test]
    fn renders_url_label_and_placeholder() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        let text = render_text(&mut app, 120, 30);
        assert!(text.contains("URL"));
        assert!(text.contains("https://api.example.com/..."));
    }

    #[test]
    fn renders_minimum_size_message() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        let text = render_text(&mut app, 50, 15);
        assert!(text.contains("Terminal terlalu kecil"));
        assert!(!text.contains("Collections"));
    }

    #[test]
    fn mouse_click_url_starts_editing() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        render_text(&mut app, 120, 34);

        let rect = app.hit.url;
        click(&mut app, rect.x + 2, rect.y + 1);
        assert_eq!(app.focus, Focus::Url);
        assert_eq!(app.pane().mode, PaneMode::Editing(EditTarget::Url));
    }

    #[test]
    fn mouse_click_switches_request_tab() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.new_tab();
        render_text(&mut app, 120, 34);

        let (rect, _) = app.hit.pane_tabs[1];
        click(&mut app, rect.x + 1, rect.y);
        assert_eq!(app.active_tab, 1);
    }

    #[test]
    fn mouse_click_collapses_group() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![Collection {
                name: "one".to_string(),
                group: "Demo".to_string(),
                method: Method::Get,
                url: "https://example.com".to_string(),
                params: Vec::new(),
                headers: Vec::new(),
                body: String::new(),
                body_mode: BodyMode::Raw,
                updated_at: 0,
            }],
            Vec::new(),
            None,
        );
        render_text(&mut app, 120, 34);

        let rows = app.sidebar_rows();
        let index = rows
            .iter()
            .position(|row| row == &SidebarRow::Group("Demo".to_string()))
            .unwrap();
        let (rect, _) = *app
            .hit
            .sidebar_rows
            .iter()
            .find(|(_, row)| *row == index)
            .unwrap();
        click(&mut app, rect.x + 1, rect.y);
        assert!(!app.sidebar_rows().contains(&SidebarRow::Collection(0)));
    }

    #[test]
    fn mouse_click_table_cell_starts_editing() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().params = vec![Row::default()];
        render_text(&mut app, 120, 34);

        let table = app.hit.table.clone().expect("table hit");
        let row = table.area.y + table.header_height;
        click(&mut app, table.col_x[1] + 1, row);
        assert_eq!(
            app.pane().mode,
            PaneMode::Editing(EditTarget::ParamCell {
                row: 0,
                col: crate::model::Col::Key
            })
        );
    }

    #[test]
    fn mouse_wheel_scrolls_response() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().response = Some(ResponseData {
            rendered: (0..50)
                .map(|index| index.to_string())
                .collect::<Vec<_>>()
                .join("\n"),
            ..ResponseData::default()
        });
        render_text(&mut app, 120, 34);

        let rect = app.hit.response;
        scroll(&mut app, rect.x + 2, rect.y + 2, false);
        assert!(app.pane().response_scroll > 0);
    }

    #[test]
    fn renders_response_headers_view() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().response_view = ResponseView::Headers;
        app.pane_mut().response = Some(ResponseData {
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            ..ResponseData::default()
        });

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Headers"));
        assert!(text.contains("Content-Type: application/json"));
    }

    #[test]
    fn renders_response_search_prompt() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().response = Some(ResponseData {
            rendered: "alpha\nbeta".to_string(),
            ..ResponseData::default()
        });
        app.pane_mut().search_input = Some(Input::new("alpha".to_string()));

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Cari:"));
    }

    #[test]
    fn renders_rename_group_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.rename_group = Some(RenameGroupDialog {
            old: "Demo".to_string(),
            input: Input::new("Staging".to_string()),
        });
        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Rename group"));
        assert!(text.contains("Nama: Staging"));
    }

    #[test]
    fn renders_sidebar_filter_line() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![Collection {
                name: "Alpha".to_string(),
                group: "Demo".to_string(),
                method: Method::Get,
                url: "https://alpha.example".to_string(),
                params: Vec::new(),
                headers: Vec::new(),
                body: String::new(),
                body_mode: BodyMode::Raw,
                updated_at: 0,
            }],
            Vec::new(),
            None,
        );
        app.sidebar_query = "alpha".to_string();
        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Filter: alpha"));
        assert!(text.contains("Alpha"));
    }

    #[test]
    fn renders_sidebar_search_prompt() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.sidebar_input = Some(Input::new("alp".to_string()));
        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Cari: alp"));
    }

    #[test]
    fn renders_dirty_tab_marker() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().dirty = true;
        app.pane_mut().draft_title = Some("Edited".to_string());
        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("* Edited"));
    }

    #[test]
    fn renders_help_overlay() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.help_open = true;
        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Help · Keybindings"));
        assert!(text.contains("GLOBAL"));
        assert!(text.contains("Ctrl+S"));
    }

    #[test]
    fn renders_history_relative_age() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.history = vec![HistoryEntry {
            id: 1,
            timestamp: now_ms().saturating_sub(12_000),
            method: Method::Get,
            url: "https://age.example".to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::Raw,
            status: Some(200),
            duration_ms: Some(5),
            error: None,
        }];
        app.history_open = true;
        app.history_state.select(Some(0));

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("12s"));
    }

    #[test]
    fn renders_history_filter_and_matching_entry() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        let mut get = HistoryEntry {
            id: 1,
            timestamp: 1,
            method: Method::Get,
            url: "https://alpha.example".to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::Raw,
            status: Some(200),
            duration_ms: Some(1),
            error: None,
        };
        let mut post = get.clone();
        post.id = 2;
        post.method = Method::Post;
        post.url = "https://beta.example".to_string();
        get.id = 1;
        app.history = vec![get, post];
        app.history_open = true;
        app.history_filter = "post".to_string();
        app.history_state.select(Some(0));

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Filter: post"));
        assert!(text.contains("https://beta.example"));
        assert!(!text.contains("https://alpha.example"));
    }

    fn sidebar_rect(app: &App, row: usize) -> ratatui::layout::Rect {
        app.hit
            .sidebar_rows
            .iter()
            .find(|(_, index)| *index == row)
            .expect("sidebar row")
            .0
    }

    fn mouse_event(kind: MouseEventKind, rect: ratatui::layout::Rect) -> MouseEvent {
        MouseEvent {
            kind,
            column: rect.x + rect.width / 2,
            row: rect.y + rect.height / 2,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn mouse_drag_reorders_collections() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![
                Collection {
                    name: "Alpha".to_string(),
                    group: "Demo".to_string(),
                    method: Method::Get,
                    url: "https://alpha.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    updated_at: 0,
                },
                Collection {
                    name: "Beta".to_string(),
                    group: "Demo".to_string(),
                    method: Method::Get,
                    url: "https://beta.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    updated_at: 0,
                },
                Collection {
                    name: "Gamma".to_string(),
                    group: "Demo".to_string(),
                    method: Method::Get,
                    url: "https://gamma.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    updated_at: 0,
                },
            ],
            vec!["Demo".to_string()],
            None,
        );
        let _ = render_text(&mut app, 120, 34);
        let source = sidebar_rect(&app, 1);
        let target = sidebar_rect(&app, 3);
        app.handle_mouse(mouse_event(MouseEventKind::Down(MouseButton::Left), source));
        app.handle_mouse(mouse_event(MouseEventKind::Drag(MouseButton::Left), target));
        app.handle_mouse(mouse_event(MouseEventKind::Up(MouseButton::Left), target));

        assert_eq!(
            app.collections
                .iter()
                .map(|collection| collection.name.as_str())
                .collect::<Vec<_>>(),
            vec!["Beta", "Gamma", "Alpha"]
        );
    }

    #[test]
    fn mouse_drag_collection_to_group_moves_it() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![
                Collection {
                    name: "Alpha".to_string(),
                    group: "Demo".to_string(),
                    method: Method::Get,
                    url: "https://alpha.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    updated_at: 0,
                },
                Collection {
                    name: "Beta".to_string(),
                    group: "Other".to_string(),
                    method: Method::Get,
                    url: "https://beta.example".to_string(),
                    params: Vec::new(),
                    headers: Vec::new(),
                    body: String::new(),
                    body_mode: BodyMode::Raw,
                    updated_at: 0,
                },
            ],
            vec!["Demo".to_string(), "Other".to_string()],
            None,
        );
        let _ = render_text(&mut app, 120, 34);
        let source = sidebar_rect(&app, 1);
        let target = sidebar_rect(&app, 2);
        app.handle_mouse(mouse_event(MouseEventKind::Down(MouseButton::Left), source));
        app.handle_mouse(mouse_event(MouseEventKind::Drag(MouseButton::Left), target));
        app.handle_mouse(mouse_event(MouseEventKind::Up(MouseButton::Left), target));

        assert_eq!(app.collections[0].group, "Other");
        assert_eq!(app.pane().group, "Other");
    }

    #[test]
    fn mouse_drag_reorders_groups() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            vec!["Alpha".to_string(), "Beta".to_string()],
            None,
        );
        let _ = render_text(&mut app, 120, 34);
        let source = sidebar_rect(&app, 0);
        let target = sidebar_rect(&app, 1);
        app.handle_mouse(mouse_event(MouseEventKind::Down(MouseButton::Left), source));
        app.handle_mouse(mouse_event(MouseEventKind::Drag(MouseButton::Left), target));
        app.handle_mouse(mouse_event(MouseEventKind::Up(MouseButton::Left), target));

        assert_eq!(
            app.all_groups(),
            vec!["Beta".to_string(), "Alpha".to_string()]
        );
    }

    #[test]
    fn mouse_drag_reorders_tabs() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.new_tab();
        app.new_tab();
        let _ = render_text(&mut app, 120, 34);
        let first = app.hit.pane_tabs[0].0;
        let third = app.hit.pane_tabs[2].0;
        let center =
            |rect: ratatui::layout::Rect| (rect.x + rect.width / 2, rect.y + rect.height / 2);
        let (x0, y0) = center(first);
        let (x2, y2) = center(third);
        let event = |kind, column, row| MouseEvent {
            kind,
            column,
            row,
            modifiers: KeyModifiers::NONE,
        };

        app.handle_mouse(event(MouseEventKind::Down(MouseButton::Left), x0, y0));
        app.handle_mouse(event(MouseEventKind::Drag(MouseButton::Left), x2, y2));
        app.handle_mouse(event(MouseEventKind::Up(MouseButton::Left), x2, y2));

        assert_eq!(app.active_tab, 2);
        assert_eq!(
            app.tabs.iter().map(|pane| pane.id).collect::<Vec<_>>(),
            vec![1, 2, 0]
        );
    }

    #[test]
    fn renders_close_other_tabs_confirmation() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.confirm = Some(crate::model::ConfirmKind::CloseOtherTabs);

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Tutup tab lain"));
        assert!(text.contains("Tutup semua tab lain?"));
    }

    #[test]
    fn renders_clear_history_confirmation() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.confirm = Some(crate::model::ConfirmKind::ClearHistory);

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Hapus riwayat"));
        assert!(text.contains("Hapus semua riwayat request?"));
    }

    #[test]
    fn renders_history_popup() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.history = vec![HistoryEntry {
            id: 1,
            timestamp: 1,
            method: Method::Post,
            url: "https://history.example/items".to_string(),
            params: Vec::new(),
            headers: Vec::new(),
            body: String::new(),
            body_mode: BodyMode::Raw,
            status: Some(200),
            duration_ms: Some(17),
            error: None,
        }];
        app.history_open = true;
        app.history_state.select(Some(0));

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("History · request terkirim"));
        assert!(text.contains("POST"));
        assert!(text.contains("200"));
        assert!(text.contains("https://history.example/items"));
        assert!(text.contains("Enter buka"));
    }

    #[test]
    fn json_highlight_styles_keys_values_and_literals() {
        let line = json_line(r#"{"a": 1, "b": true, "c": null, "d": "x"}"#);
        let mut key_cyan = false;
        let mut number_yellow = false;
        let mut literal_magenta = false;
        let mut string_green = false;
        for span in &line.spans {
            match span.content.as_ref() {
                "\"a\"" | "\"b\"" | "\"c\"" | "\"d\"" => {
                    key_cyan |= span.style.fg == Some(Color::Cyan);
                }
                "1" => number_yellow |= span.style.fg == Some(Color::Yellow),
                "true" | "null" => literal_magenta |= span.style.fg == Some(Color::Magenta),
                "\"x\"" => string_green |= span.style.fg == Some(Color::Green),
                _ => {}
            }
        }
        assert!(key_cyan);
        assert!(number_yellow);
        assert!(literal_magenta);
        assert!(string_green);
    }

    #[test]
    fn renders_body_multipart_mode_title() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().section = RequestSection::Body;
        app.pane_mut().body_mode = BodyMode::Multipart;

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Body · Multipart"));
    }

    #[test]
    fn renders_postman_import_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.open_postman();

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Import Postman"));
        assert!(text.contains("Path JSON:"));
    }

    #[test]
    fn renders_save_response_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.pane_mut().response = Some(ResponseData::default());
        app.open_save_response();

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Simpan response"));
        assert!(text.contains("Path:"));
    }

    #[test]
    fn renders_settings_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.open_settings();

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Settings"));
        assert!(text.contains("Timeout (detik): 30"));
        assert!(text.contains("Batas riwayat: 100"));
        assert!(text.contains("Highlight JSON"));
    }

    #[test]
    fn renders_auth_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.open_auth();
        if let Some(dialog) = &mut app.auth_dialog {
            dialog.kind = crate::app::AuthKind::ApiKey;
            dialog.key = tui_input::Input::new("X-API-Key".to_string());
            dialog.value = tui_input::Input::new("secret".to_string());
        }

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Auth"));
        assert!(text.contains("API key"));
        assert!(text.contains("X-API-Key"));
        assert!(text.contains("secret"));
    }

    #[test]
    fn renders_rename_collection_popup() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.rename_collection = Some(RenameCollectionDialog {
            index: 0,
            old: "Alpha".to_string(),
            input: tui_input::Input::new("Gamma".to_string()),
        });

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Rename collection"));
        assert!(text.contains("Nama: Gamma"));
    }

    #[test]
    fn renders_export_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.export_dialog = Some(ExportDialog {
            command: "curl -X POST 'https://example.com' \\\n  -d '{}'".to_string(),
            scroll: 0,
        });

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Export curl"));
        assert!(text.contains("curl -X POST"));
    }

    #[test]
    fn renders_collection_tree_with_empty_group() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![Collection {
                name: "one".to_string(),
                group: "Demo".to_string(),
                method: Method::Get,
                url: "https://example.com".to_string(),
                params: Vec::new(),
                headers: Vec::new(),
                body: String::new(),
                body_mode: BodyMode::Raw,
                updated_at: 0,
            }],
            vec!["Empty".to_string()],
            None,
        );

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Demo"));
        assert!(text.contains("Empty"));
        assert!(text.contains("(0)"));
        assert!(text.contains("▾"));
    }

    #[test]
    fn renders_move_group_dialog() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            vec![Collection {
                name: "one".to_string(),
                group: "Demo".to_string(),
                method: Method::Get,
                url: "https://example.com".to_string(),
                params: Vec::new(),
                headers: Vec::new(),
                body: String::new(),
                body_mode: BodyMode::Raw,
                updated_at: 0,
            }],
            Vec::new(),
            None,
        );
        app.move_dialog = Some(MoveDialog {
            collection: 0,
            options: vec!["Demo".to_string(), "Other".to_string()],
            selected: 0,
            input: Input::default(),
            creating: false,
        });

        let text = render_text(&mut app, 120, 34);
        assert!(text.contains("Pindah 'one'"));
        assert!(text.contains("(sekarang)"));
        assert!(text.contains("Group baru"));
    }

    #[test]
    fn renders_at_minimum_size() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        let text = render_text(&mut app, 60, 24);
        assert!(text.contains("Collections [All]"));
        assert!(text.contains("URL"));
        assert!(text.contains("Params"));
    }

    #[test]
    fn renders_open_request_tabs() {
        let mut app = App::new(
            PathBuf::from("/tmp/rpost-unused.json"),
            Vec::new(),
            Vec::new(),
            None,
        );
        app.new_tab();
        app.pane_mut().current_name = Some("Second".to_string());
        let text = render_text(&mut app, 120, 30);
        assert!(text.contains("New request"));
        assert!(text.contains("Second"));
    }
}
