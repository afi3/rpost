mod app;
mod cli;
mod curl;
mod http;
mod model;
mod postman;
mod storage;
mod ui;

use std::time::Duration;

use std::io::stdout;
use std::process;

use crossterm::event::{
    DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    EventStream,
};
use crossterm::execute;
use futures::StreamExt;
use ratatui::DefaultTerminal;
use reqwest::Client;

use crate::app::App;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let action = match cli::parse(std::env::args().skip(1)) {
        Ok(action) => action,
        Err(err) => {
            eprintln!("{err}");
            process::exit(2);
        }
    };

    let store_path = match action {
        cli::Action::Version => {
            println!("rpost {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        cli::Action::Help => {
            println!("{}", cli::HELP);
            return Ok(());
        }
        cli::Action::Run => storage::default_path(),
        cli::Action::Config(path) => path,
    };
    let client = http::build_client()?;
    let loaded = storage::load(&store_path);
    let loaded_session = storage::load_session(&storage::session_path(&store_path));
    let loaded_history = storage::load_history(&storage::history_path(&store_path));
    let loaded_settings = storage::load_settings(&storage::settings_path(&store_path));
    let warnings: Vec<String> = [
        loaded.warning,
        loaded_session.warning,
        loaded_history.warning,
        loaded_settings.warning,
    ]
    .into_iter()
    .flatten()
    .collect();
    let warning = (!warnings.is_empty()).then(|| warnings.join("; "));
    let mut app = App::restore(
        store_path,
        loaded.collections,
        loaded.groups,
        warning,
        loaded_session.session,
        loaded_history.entries,
    );
    let mut settings = loaded_settings.settings;
    match http::timeout_from_env() {
        Ok(Some(seconds)) => settings.timeout_secs = seconds,
        Ok(None) => {}
        Err(err) => return Err(err.context("RP_TIMEOUT_SECS tidak valid")),
    }
    app.set_settings(settings);

    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(err) => {
            ratatui::restore();
            return Err(anyhow::Error::new(err).context("gagal menginisialisasi terminal"));
        }
    };
    if let Err(err) = execute!(stdout(), EnableMouseCapture, EnableBracketedPaste) {
        ratatui::restore();
        return Err(err.into());
    }
    let previous_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture);
        previous_hook(info);
    }));

    let result = run(&mut terminal, &client, &mut app).await;
    let session_result = app.save_session();
    let _ = execute!(stdout(), DisableBracketedPaste, DisableMouseCapture);
    ratatui::restore();
    if let Err(err) = session_result {
        eprintln!("Peringatan: gagal menyimpan session: {err:#}");
    }
    result
}

async fn run(terminal: &mut DefaultTerminal, client: &Client, app: &mut App) -> anyhow::Result<()> {
    let (tx, mut rx) = tokio::sync::mpsc::channel(8);
    let mut events = EventStream::new();
    let mut tick = tokio::time::interval(Duration::from_millis(100));

    loop {
        if app.needs_cursor() {
            terminal.show_cursor()?;
        } else {
            terminal.hide_cursor()?;
        }
        terminal.draw(|frame| ui::draw(frame, app))?;

        tokio::select! {
            maybe_event = events.next() => match maybe_event {
                Some(Ok(event)) => app.handle_event(&event, client, &tx),
                Some(Err(err)) => return Err(err.into()),
                None => break,
            },
            Some((tab_id, response)) = rx.recv() => app.handle_response(tab_id, response),
            _ = tick.tick() => app.tick(),
        }

        if app.quit {
            break;
        }
    }

    app.abort_all();
    Ok(())
}
