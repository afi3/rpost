use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, Cell, Clear, List, ListItem, Paragraph, Row as TableRow, Table, Tabs, Wrap,
};
use tui_input::Input;

use crate::app::App;
use crate::model::{Col, ConfirmKind, EditTarget, Focus, Mode, RequestTab, StatusLevel};

const MIN_TERMINAL_WIDTH: u16 = 60;
const MIN_TERMINAL_HEIGHT: u16 = 20;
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
    let [request_area, response_area] =
        Layout::vertical([Constraint::Percentage(45), Constraint::Min(8)]).areas(main_area);

    draw_sidebar(frame, app, sidebar_area);
    draw_request(frame, app, request_area);
    draw_response(frame, app, response_area);
    draw_footer(frame, app, footer_area);

    if let Mode::Confirm(kind) = &app.mode {
        draw_confirm_popup(frame, app, area, kind);
    }
    if matches!(&app.mode, Mode::Editing(EditTarget::SaveName)) {
        draw_save_popup(frame, app, area);
    }
}

fn draw_sidebar(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Sidebar;
    let block = Block::bordered()
        .title("Collections")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if app.collections.is_empty() {
        frame.render_widget(
            Paragraph::new("Belum ada koleksi (s untuk simpan)")
                .style(Style::default().fg(Color::DarkGray)),
            inner,
        );
        return;
    }

    let items: Vec<ListItem> = app
        .collections
        .iter()
        .map(|collection| {
            let method = collection.method.as_str();
            let name = collection.name.as_str();
            let url = collection.url.as_str();
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{method:<6} "),
                    Style::default()
                        .fg(Color::Cyan)
                        .add_modifier(Modifier::BOLD),
                ),
                Span::raw(name),
                Span::styled(format!(" — {url}"), Style::default().fg(Color::DarkGray)),
            ]))
        })
        .collect();

    let list = List::new(items).highlight_symbol("> ").highlight_style(
        Style::default()
            .bg(Color::DarkGray)
            .add_modifier(Modifier::BOLD),
    );
    frame.render_stateful_widget(list, inner, &mut app.sidebar_state);
}

fn draw_request(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = matches!(
        app.focus,
        Focus::Method | Focus::Url | Focus::Tabs | Focus::RequestContent
    );
    let block = Block::bordered()
        .title("Request")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [top_area, tabs_area, content_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(0),
    ])
    .areas(inner);

    draw_method_url(frame, app, top_area);
    draw_tabs(frame, app, tabs_area);
    draw_request_content(frame, app, content_area);
}

fn draw_method_url(frame: &mut Frame, app: &App, area: Rect) {
    let [method_area, url_area] =
        Layout::horizontal([Constraint::Length(7), Constraint::Min(0)]).areas(area);

    let method_style = if app.focus == Focus::Method {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Cyan)
            .add_modifier(Modifier::BOLD)
    };
    let method = app.method.as_str();
    frame.render_widget(
        Paragraph::new(Span::styled(format!("{method:<6} "), method_style)),
        method_area,
    );

    let editing = matches!(&app.mode, Mode::Editing(EditTarget::Url));
    let url_style = if editing {
        Style::default().fg(Color::Yellow)
    } else if app.focus == Focus::Url {
        Style::default().fg(Color::Cyan)
    } else {
        Style::default()
    };
    let width = url_area.width.max(1) as usize;
    let scroll = app.url.visual_scroll(width);
    frame.render_widget(
        Paragraph::new(app.url.value())
            .style(url_style)
            .scroll((0, scroll as u16)),
        url_area,
    );

    if editing && url_area.height > 0 {
        let x = app.url.visual_cursor().max(scroll) - scroll;
        let x = x.min(width.saturating_sub(1)) as u16;
        frame.set_cursor_position((url_area.x + x, url_area.y));
    }
}

fn draw_tabs(frame: &mut Frame, app: &App, area: Rect) {
    let tabs = Tabs::new(["Params", "Headers", "Body"])
        .select(app.tab.index())
        .divider(" | ")
        .style(if app.focus == Focus::Tabs {
            Style::default().fg(Color::Cyan)
        } else {
            Style::default().fg(Color::DarkGray)
        })
        .highlight_style(Style::default().fg(Color::Black).bg(Color::Cyan));
    frame.render_widget(tabs, area);
}

fn draw_request_content(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::RequestContent;
    let block = Block::bordered()
        .title(app.tab.title())
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    match app.tab {
        RequestTab::Params | RequestTab::Headers => draw_table(frame, app, inner, app.tab),
        RequestTab::Body => draw_body(frame, app, inner),
    }
}

fn draw_table(frame: &mut Frame, app: &mut App, area: Rect, tab: RequestTab) {
    let editing = match &app.mode {
        Mode::Editing(EditTarget::ParamCell { row, col }) if tab == RequestTab::Params => {
            Some((*row, *col))
        }
        Mode::Editing(EditTarget::HeaderCell { row, col }) if tab == RequestTab::Headers => {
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
        let (rows, state, selected_col) = match tab {
            RequestTab::Params => (&app.params, &mut app.param_state, app.param_col),
            RequestTab::Headers => (&app.headers, &mut app.header_state, app.header_col),
            RequestTab::Body => return,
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
        draw_input_line(frame, editor_area, &app.cell_editor, prefix);
    }
}

fn draw_body(frame: &mut Frame, app: &mut App, area: Rect) {
    if matches!(&app.mode, Mode::Editing(EditTarget::Body)) {
        frame.render_widget(&app.body, area);
        if area.width > 0 && area.height > 0 {
            let cursor = app.body.screen_cursor();
            let x = area.x + (cursor.col as u16).min(area.width.saturating_sub(1));
            let y = area.y + (cursor.row as u16).min(area.height.saturating_sub(1));
            frame.set_cursor_position((x, y));
        }
    } else {
        let lines: Vec<Line> = app
            .body
            .lines()
            .iter()
            .map(|line| Line::from(line.as_str()))
            .collect();
        frame.render_widget(Paragraph::new(lines).scroll((app.body_scroll, 0)), area);
        app.body_view_height = area.height;
    }
}

fn draw_response(frame: &mut Frame, app: &mut App, area: Rect) {
    let focused = app.focus == Focus::Response;
    let block = Block::bordered()
        .title("Response")
        .border_style(border_style(focused));
    let inner = block.inner(area);
    frame.render_widget(block, area);

    let [meta_area, body_area] =
        Layout::vertical([Constraint::Length(1), Constraint::Min(0)]).areas(inner);
    app.response_view_height = body_area.height;

    let loading = matches!(&app.mode, Mode::Loading);
    let (meta, color) = if loading {
        (
            format!("{} Mengirim…", spinner(app.spinner_tick)),
            Color::Yellow,
        )
    } else if let Some(response) = &app.response {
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

    if let Some(response) = &app.response {
        if let Some(error) = &response.error {
            frame.render_widget(
                Paragraph::new(error.as_str())
                    .style(Style::default().fg(Color::Red))
                    .wrap(Wrap { trim: false })
                    .scroll((app.response_scroll, 0)),
                body_area,
            );
        } else {
            let mut paragraph = Paragraph::new(response.rendered.as_str())
                .scroll((app.response_scroll, app.response_hscroll));
            if app.response_wrap {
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
    let width = (area.width * 4 / 5).clamp(20, 60).min(area.width);
    let rect = centered_rect(width, 3, area);
    frame.render_widget(Clear, rect);

    let block = Block::bordered().title("Simpan koleksi");
    let inner = block.inner(rect);
    frame.render_widget(block, rect);
    draw_input_line(frame, inner, &app.save_name, "");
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

fn draw_input_line(frame: &mut Frame, area: Rect, input: &Input, prefix: &str) {
    if area.width == 0 || area.height == 0 {
        return;
    }

    let prefix_width = prefix.chars().count() as u16;
    let width = area.width.saturating_sub(prefix_width).max(1) as usize;
    let scroll = input.visual_scroll(width);
    let line = Line::from(vec![Span::raw(prefix), Span::raw(input.value())]);
    frame.render_widget(Paragraph::new(line).scroll((0, scroll as u16)), area);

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
    match &app.mode {
        Mode::Editing(target) => match target {
            EditTarget::SaveName => "Enter simpan · Esc batal".to_string(),
            EditTarget::Body => "Esc simpan · Enter baris baru · Ctrl+S kirim".to_string(),
            _ => "Esc simpan · Tab berikutnya · Ctrl+S kirim".to_string(),
        },
        Mode::Loading => "Esc batalkan".to_string(),
        Mode::Confirm(_) => "y konfirmasi · n batal".to_string(),
        Mode::Normal => match app.focus {
            Focus::Sidebar => "Tab fokus · Enter muat · d hapus · s simpan · q keluar".to_string(),
            Focus::Method => "←/→ atau m ganti method · Tab fokus".to_string(),
            Focus::Url => "i edit · m method · Ctrl+S kirim".to_string(),
            Focus::Tabs => "←/→ pilih tab · Enter konten".to_string(),
            Focus::RequestContent => match app.tab {
                RequestTab::Params | RequestTab::Headers => {
                    "a tambah · d hapus · Space aktif · i edit".to_string()
                }
                RequestTab::Body => "i edit · j/k scroll".to_string(),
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
        app.response = Some(ResponseData {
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
    fn renders_minimum_size_message() {
        let mut app = App::new(PathBuf::from("/tmp/rpost-unused.json"), Vec::new(), None);
        let text = render_text(&mut app, 50, 15);
        assert!(text.contains("Terminal terlalu kecil"));
        assert!(!text.contains("Collections"));
    }
}
