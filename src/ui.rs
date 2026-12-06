use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, Paragraph, Row as TableRow, Table, Tabs, Wrap,
};
use tui_input::Input;

use crate::app::{App, RequestPane};
use crate::model::{
    Col, ConfirmKind, EditTarget, Focus, PaneMode, RequestSection, SaveField, StatusLevel,
};

const MIN_TERMINAL_WIDTH: u16 = 60;
const MIN_TERMINAL_HEIGHT: u16 = 24;
const SIDEBAR_WIDTH: u16 = 28;
const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

pub fn draw(frame: &mut Frame, app: &mut App) {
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
    draw_pane_tabs(frame, app, tab_bar_area);
    draw_request(frame, app, request_area);
    draw_response(frame, app, response_area);
    draw_footer(frame, app, footer_area);

    if app.import_dialog.is_some() {
        draw_import_popup(frame, app, area);
    }
    if app.confirm.is_none() && app.save_dialog.is_some() {
        draw_save_popup(frame, app, area);
    }
    if let Some(kind) = &app.confirm {
        draw_confirm_popup(frame, app, area, kind);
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

    let visible = app.visible_indices();
    if visible.is_empty() {
        let message = if app.collections.is_empty() {
            "Belum ada koleksi (s untuk simpan)"
        } else {
            "Tidak ada koleksi di grup ini"
        };
        frame.render_widget(
            Paragraph::new(message).style(Style::default().fg(Color::DarkGray)),
            inner,
        );
        return;
    }

    let show_group = app.group_filter.is_none();
    let items: Vec<ListItem> = visible
        .iter()
        .map(|index| {
            let collection = &app.collections[*index];
            let method = collection.method.as_str();
            let name = collection.name.as_str();
            let url = collection.url.as_str();
            let group = collection.group.as_str();
            let mut spans = Vec::new();
            if show_group {
                spans.push(Span::styled(
                    format!("[{group}] "),
                    Style::default().fg(Color::DarkGray),
                ));
            }
            spans.push(Span::styled(
                format!("{method:<6} "),
                Style::default()
                    .fg(Color::Cyan)
                    .add_modifier(Modifier::BOLD),
            ));
            spans.push(Span::raw(name));
            spans.push(Span::styled(
                format!(" — {url}"),
                Style::default().fg(Color::DarkGray),
            ));
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items).highlight_symbol("> ").highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_stateful_widget(list, inner, &mut app.sidebar_state);
}

fn draw_pane_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let titles: Vec<Line> = app
        .tabs
        .iter()
        .map(|pane| {
            let name = pane.title();
            if matches!(pane.mode, PaneMode::Loading) {
                Line::from(format!("{} {name}", spinner(app.spinner_tick)))
            } else {
                Line::from(name.to_string())
            }
        })
        .collect();

    let tabs = Tabs::new(titles)
        .select(app.active_tab)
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

    let focus = app.focus;
    draw_method_url(frame, app.pane(), focus, top_area);
    draw_sections(frame, app.pane(), focus, sections_area);
    draw_request_content(frame, app.pane_mut(), focus, content_area);
}

fn draw_method_url(frame: &mut Frame, pane: &RequestPane, focus: Focus, area: Rect) {
    let [method_area, url_area] =
        Layout::horizontal([Constraint::Length(11), Constraint::Min(0)]).areas(area);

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

fn draw_sections(frame: &mut Frame, pane: &RequestPane, focus: Focus, area: Rect) {
    let tabs = Tabs::new(["Params", "Headers", "Body"])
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

fn draw_request_content(frame: &mut Frame, pane: &mut RequestPane, focus: Focus, area: Rect) {
    let focused = focus == Focus::RequestContent;
    let block = Block::bordered()
        .title(pane.section.title())
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    match pane.section {
        RequestSection::Params | RequestSection::Headers => {
            draw_table(frame, pane, inner, pane.section);
        }
        RequestSection::Body => draw_body(frame, pane, inner),
    }
}

fn draw_table(frame: &mut Frame, pane: &mut RequestPane, area: Rect, section: RequestSection) {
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

fn draw_body(frame: &mut Frame, pane: &mut RequestPane, area: Rect) {
    if matches!(pane.mode, PaneMode::Editing(EditTarget::Body)) {
        frame.render_widget(&pane.body, area);
        if area.width > 0 && area.height > 0 {
            let cursor = pane.body.screen_cursor();
            let x = area.x + (cursor.col as u16).min(area.width.saturating_sub(1));
            let y = area.y + (cursor.row as u16).min(area.height.saturating_sub(1));
            frame.set_cursor_position((x, y));
        }
    } else {
        let lines: Vec<Line> = pane
            .body
            .lines()
            .iter()
            .map(|line| Line::from(line.as_str()))
            .collect();
        frame.render_widget(Paragraph::new(lines).scroll((pane.body_scroll, 0)), area);
        pane.body_view_height = area.height;
    }
}

fn draw_response(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Response;
    let block = Block::bordered()
        .title("Response")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let spinner_tick = app.spinner_tick;
    let pane = app.pane_mut();
    let [meta_area, body_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    pane.response_view_height = body_area.height;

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
                body_area,
            );
        } else {
            let mut paragraph = Paragraph::new(response.rendered.as_str())
                .scroll((pane.response_scroll, pane.response_hscroll));
            if pane.response_wrap {
                paragraph = paragraph.wrap(Wrap { trim: false });
            }
            frame.render_widget(paragraph, body_area);
        }
    } else {
        frame.render_widget(
            Paragraph::new("Ctrl+S untuk mengirim request")
                .alignment(Alignment::Center)
                .style(Style::default().fg(Color::DarkGray)),
            body_area,
        );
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

fn draw_import_popup(frame: &mut Frame, app: &App, area: Rect) {
    let width = (area.width * 9 / 10).clamp(30, 100).min(area.width);
    let rect = centered_rect(width, 5, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Import curl");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);

    let Some(dialog) = &app.import_dialog else {
        return;
    };
    let [input_area, hint_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    draw_input_line(frame, input_area, &dialog.input, "", true);
    frame.render_widget(
        Paragraph::new("Paste satu baris curl · Enter impor · Esc batal")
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
    if app.save_dialog.is_some() {
        return "Tab ganti field · Enter simpan · Esc batal".to_string();
    }
    if app.import_dialog.is_some() {
        return "Enter impor · Esc batal".to_string();
    }
    if app.confirm.is_some() {
        return "y konfirmasi · n batal".to_string();
    }

    match app.pane().mode {
        PaneMode::Editing(EditTarget::Body) => {
            "Esc simpan · Enter baris baru · Ctrl+S kirim".to_string()
        }
        PaneMode::Editing(_) => "Esc simpan · Tab berikutnya · Ctrl+S kirim".to_string(),
        PaneMode::Loading => "Esc batalkan".to_string(),
        PaneMode::Normal => match app.focus {
            Focus::Sidebar => "Enter buka · d hapus · [/] grup · n tab · I import".to_string(),
            Focus::Method => "←/→ atau m ganti method · Tab fokus".to_string(),
            Focus::Url => "i edit · m method · Ctrl+S kirim".to_string(),
            Focus::Sections => "←/→ pilih bagian · Enter konten".to_string(),
            Focus::RequestContent => match app.pane().section {
                RequestSection::Params | RequestSection::Headers => {
                    "a tambah · d hapus · Space aktif · i edit".to_string()
                }
                RequestSection::Body => "i edit · j/k scroll".to_string(),
            },
            Focus::Response => "j/k scroll · PgUp/PgDn · w wrap · h/l geser".to_string(),
        },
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
    use crate::app::App;
    use crate::model::ResponseData;
    use ratatui::Terminal;
    use ratatui::backend::TestBackend;
    use std::path::PathBuf;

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
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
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
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
        let text = render_text(&mut app, 120, 30);
        assert!(text.contains("URL"));
        assert!(text.contains("https://api.example.com/..."));
    }

    #[test]
    fn renders_minimum_size_message() {
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
        let text = render_text(&mut app, 50, 15);
        assert!(text.contains("Terminal terlalu kecil"));
        assert!(!text.contains("Collections"));
    }

    #[test]
    fn renders_at_minimum_size() {
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
        let text = render_text(&mut app, 60, 24);
        assert!(text.contains("Collections [All]"));
        assert!(text.contains("URL"));
        assert!(text.contains("Params"));
    }

    #[test]
    fn renders_open_request_tabs() {
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
        app.new_tab();
        app.pane_mut().current_name = Some("Second".to_string());
        let text = render_text(&mut app, 120, 30);
        assert!(text.contains("New request"));
        assert!(text.contains("Second"));
    }
}
