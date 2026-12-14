// wstrace - Terminal Event Loop & Crossterm Engine

pub mod app;
pub mod clipboard;
pub mod ui;

use std::fs::File;
use std::io::{stdout, BufWriter, Result, Write};
use std::time::{Duration, Instant};

use crossterm::{
    event::{self, Event as CEvent, KeyCode, KeyEventKind, KeyModifiers},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;
use std::sync::mpsc::Receiver;

use crate::event::TraceEvent;
use app::App;

pub fn run_tui(app: App, rx: Receiver<TraceEvent>) -> Result<Vec<TraceEvent>> {
    run_tui_with_options(app, rx, None, None)
}

pub fn run_tui_with_options(
    mut app: App,
    rx: Receiver<TraceEvent>,
    duration_secs: Option<u64>,
    output_path: Option<&str>,
) -> Result<Vec<TraceEvent>> {
    let mut file_writer: Option<BufWriter<File>> =
        output_path.and_then(|path| match File::create(path) {
            Ok(f) => Some(BufWriter::new(f)),
            Err(e) => {
                eprintln!("[ERROR] Failed to create output file '{}': {}", path, e);
                None
            }
        });
    let deadline = duration_secs.map(|d| Instant::now() + Duration::from_secs(d));

    enable_raw_mode()?;
    let mut stdout = stdout();
    execute!(
        stdout,
        EnterAlternateScreen,
        crossterm::terminal::Clear(crossterm::terminal::ClearType::All)
    )?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;

    let res = run_loop(&mut terminal, &mut app, rx, deadline, &mut file_writer);

    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;

    if let Some(mut writer) = file_writer.take() {
        let _ = writer.flush();
    }

    res?;
    Ok(app
        .filtered_events()
        .into_iter()
        .map(|(_, ev)| ev.clone())
        .collect())
}

const MAX_TUI_EVENTS_PER_FRAME: usize = 1024;

fn run_loop(
    terminal: &mut Terminal<CrosstermBackend<std::io::Stdout>>,
    app: &mut App,
    rx: Receiver<TraceEvent>,
    deadline: Option<Instant>,
    file_writer: &mut Option<BufWriter<File>>,
) -> Result<()> {
    while !app.should_quit {
        if let Some(end) = deadline {
            if Instant::now() >= end {
                app.should_quit = true;
                break;
            }
        }

        // Bound per-frame drain so high-rate event floods cannot starve rendering or input
        let mut drained = 0usize;
        while drained < MAX_TUI_EVENTS_PER_FRAME {
            let Ok(ev) = rx.try_recv() else {
                break;
            };
            if let Some(ref mut writer) = file_writer {
                if app.matches_filters(&ev) && serde_json::to_writer(&mut *writer, &ev).is_ok() {
                    let _ = writer.write_all(b"\n");
                }
            }
            app.push_event(ev);
            drained += 1;
        }

        terminal.draw(|f| ui::render(f, app))?;

        // 60 FPS polling window (~16ms)
        if event::poll(Duration::from_millis(16))? {
            if let CEvent::Key(key) = event::read()? {
                // Ignore key release events on Windows console to prevent double-stepping
                if key.kind != KeyEventKind::Press {
                    continue;
                }

                // Windows-native Process Monitor Control key combinations
                if key.modifiers.contains(KeyModifiers::CONTROL) {
                    match key.code {
                        KeyCode::Char('c') => {
                            app.copy_selected_to_clipboard();
                        }
                        KeyCode::Char('a') => {
                            app.copy_all_to_clipboard();
                        }
                        KeyCode::Char('e') => {
                            app.toggle_pause();
                        }
                        KeyCode::Char('x') => {
                            app.clear_events();
                        }
                        KeyCode::Char('q') => {
                            app.should_quit = true;
                            break;
                        }
                        _ => {}
                    }
                    continue;
                }

                // Standard navigational shortcuts
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => app.should_quit = true,
                    KeyCode::Char(' ') => app.toggle_pause(),
                    KeyCode::Char('f') => app.toggle_failures_only(),
                    KeyCode::Tab => app.cycle_category(),
                    KeyCode::Down | KeyCode::Char('j') => app.select_next(),
                    KeyCode::Up | KeyCode::Char('k') => app.select_previous(),
                    _ => {}
                }
            }
        }
    }
    Ok(())
}
