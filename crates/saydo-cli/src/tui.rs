//! Optional pure-Rust terminal UI (`saydo tui`, built with `--features tui`) rendering
//! persisted A2UI v1.0 surfaces from `<cell>/.saydo/surfaces/*.json` via `ratatui`
//! without native `libchafa`/C dependencies.

use anyhow::{Context, Result};
use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::layout::{Constraint, Direction, Layout};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph, Wrap};
use saydo_ui::A2uiSurfaceState;
use serde_json::Value;
use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::time::Duration;

fn read_pointer<'a>(root: &'a Value, pointer: &str) -> Option<&'a Value> {
    let trimmed = pointer.trim();
    if trimmed.is_empty() || trimmed == "/" {
        return Some(root);
    }
    let mut cur = root;
    for seg in trimmed.trim_start_matches('/').split('/') {
        let key = seg.replace("~1", "/").replace("~0", "~");
        cur = cur.get(&key)?;
    }
    Some(cur)
}

fn resolve_text(raw: Option<&Value>, data_model: &Value) -> String {
    let Some(val) = raw else {
        return String::new();
    };
    match val {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        Value::Object(map) => {
            if let Some(p) = map
                .get("path")
                .or_else(|| map.get("@path"))
                .and_then(Value::as_str)
            {
                return read_pointer(data_model, p).map_or_else(String::new, |v| match v {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                });
            }
            map.get("literalString")
                .or_else(|| map.get("literal"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned()
        }
        _ => String::new(),
    }
}

fn component_type(comp: &Value) -> &str {
    comp.get("component")
        .and_then(Value::as_str)
        .or_else(|| {
            comp.get("component")
                .and_then(Value::as_object)
                .and_then(|o| o.keys().next().map(String::as_str))
        })
        .unwrap_or("")
}

fn render_node_lines(
    id: &str,
    by_id: &HashMap<&str, &Value>,
    data_model: &Value,
    indent: usize,
    depth: usize,
    out: &mut Vec<Line<'static>>,
) {
    if depth > 24 {
        return;
    }
    let Some(comp) = by_id.get(id).copied() else {
        return;
    };
    let pad = "  ".repeat(indent);
    let kind = component_type(comp);
    match kind {
        "Card" | "Column" | "Row" | "List" => {
            if kind == "Card" {
                out.push(Line::from(Span::styled(
                    format!("{pad}┌─ Card"),
                    Style::default().fg(Color::DarkGray),
                )));
            }
            let next_indent = if kind == "Card" { indent + 1 } else { indent };
            if let Some(kids) = comp.get("children").and_then(Value::as_array) {
                for kid in kids.iter().filter_map(Value::as_str) {
                    render_node_lines(kid, by_id, data_model, next_indent, depth + 1, out);
                }
            } else if let Some(child) = comp.get("child").and_then(Value::as_str) {
                render_node_lines(child, by_id, data_model, next_indent, depth + 1, out);
            }
        }
        "Divider" => {
            out.push(Line::from(Span::styled(
                format!("{pad}────────────────────────────"),
                Style::default().fg(Color::DarkGray),
            )));
        }
        "Text" => {
            let text = resolve_text(comp.get("text"), data_model);
            let is_heading = comp
                .get("variant")
                .and_then(Value::as_str)
                .is_some_and(|v| v.starts_with('h'));
            let style = if is_heading {
                Style::default().add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            out.push(Line::from(Span::styled(format!("{pad}{text}"), style)));
        }
        "Button" => {
            let label = resolve_text(comp.get("label"), data_model);
            let color = if comp.get("variant").and_then(Value::as_str) == Some("primary") {
                Color::Red
            } else {
                Color::Cyan
            };
            out.push(Line::from(Span::styled(
                format!("{pad}[ {label} ]"),
                Style::default().fg(color).add_modifier(Modifier::BOLD),
            )));
        }
        "TextField" | "ChoicePicker" | "Slider" | "DateTimeInput" => {
            let label = resolve_text(comp.get("label"), data_model);
            let value = resolve_text(comp.get("value").or_else(|| comp.get("text")), data_model);
            out.push(Line::from(format!("{pad}{label}: [{value}]")));
        }
        "CheckBox" => {
            let label = resolve_text(comp.get("label"), data_model);
            let checked = resolve_text(comp.get("value"), data_model) == "true";
            let mark = if checked { "x" } else { " " };
            out.push(Line::from(format!("{pad}[{mark}] {label}")));
        }
        "SaydoMetricsRow" => {
            out.push(Line::from(Span::styled(
                format!("{pad}[Metrics: real workspace & activity log state]"),
                Style::default().fg(Color::Green),
            )));
        }
        "SaydoDiffCard" => {
            out.push(Line::from(Span::styled(
                format!("{pad}[Git diff summary]"),
                Style::default().fg(Color::Yellow),
            )));
        }
        "SaydoFileRef" => {
            let p = resolve_text(comp.get("path"), data_model);
            out.push(Line::from(Span::styled(
                format!("{pad}File: {p}"),
                Style::default().fg(Color::Cyan),
            )));
        }
        "SaydoPlanCard" => {
            let title = resolve_text(comp.get("title"), data_model);
            out.push(Line::from(Span::styled(
                format!("{pad}Plan: {title}"),
                Style::default()
                    .fg(Color::Yellow)
                    .add_modifier(Modifier::BOLD),
            )));
            if let Some(kids) = comp.get("children").and_then(Value::as_array) {
                for kid in kids.iter().filter_map(Value::as_str) {
                    render_node_lines(kid, by_id, data_model, indent + 1, depth + 1, out);
                }
            }
        }
        other => {
            out.push(Line::from(Span::styled(
                format!("{pad}[{other}]"),
                Style::default().fg(Color::DarkGray),
            )));
        }
    }
}

fn format_surface_lines(surface: &A2uiSurfaceState) -> Vec<Line<'static>> {
    let by_id: HashMap<&str, &Value> = surface
        .components
        .iter()
        .filter_map(|c| c.get("id").and_then(Value::as_str).map(|id| (id, c)))
        .collect();
    let root = if by_id.contains_key("root") {
        Some("root")
    } else {
        surface
            .components
            .first()
            .and_then(|c| c.get("id").and_then(Value::as_str))
    };
    let mut lines = Vec::new();
    if let Some(r) = root {
        render_node_lines(r, &by_id, &surface.data_model, 0, 0, &mut lines);
    }
    lines
}

fn load_filtered(cell_dir: &Path, only_surface: Option<&str>) -> Result<Vec<A2uiSurfaceState>> {
    let all =
        saydo_ui::a2ui::load_surfaces(cell_dir, None).context("failed to read A2UI surfaces")?;
    Ok(all
        .into_iter()
        .filter(|s| only_surface.is_none_or(|id| s.surface_id == id))
        .collect())
}

pub fn run_tui(cell_dir: &Path, only_surface: Option<&str>) -> Result<()> {
    let mut surfaces = load_filtered(cell_dir, only_surface)?;
    let mut selected = 0usize;

    enable_raw_mode().context("enable terminal raw mode")?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen).context("enter alternate screen")?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend).context("create ratatui terminal")?;

    let result = (|| -> Result<()> {
        loop {
            terminal.draw(|frame| {
                let chunks = Layout::default()
                    .direction(Direction::Vertical)
                    .constraints([
                        Constraint::Length(3),
                        Constraint::Min(1),
                        Constraint::Length(1),
                    ])
                    .split(frame.area());

                let title = if surfaces.is_empty() {
                    "Saydo A2UI Terminal — no surfaces found".to_owned()
                } else {
                    let s = &surfaces[selected.min(surfaces.len() - 1)];
                    format!(
                        "Saydo A2UI Terminal — {} ({}/{}) [{}]",
                        s.surface_id,
                        selected + 1,
                        surfaces.len(),
                        s.actor
                    )
                };
                frame.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        title,
                        Style::default()
                            .fg(Color::White)
                            .add_modifier(Modifier::BOLD),
                    )))
                    .block(Block::default().borders(Borders::ALL)),
                    chunks[0],
                );

                if let Some(surface) = surfaces.get(selected) {
                    let body = format_surface_lines(surface);
                    frame.render_widget(
                        Paragraph::new(body)
                            .block(Block::default().borders(Borders::ALL))
                            .wrap(Wrap { trim: false }),
                        chunks[1],
                    );
                } else {
                    frame.render_widget(
                        Paragraph::new(
                            "No persisted A2UI surfaces in .saydo/surfaces/. Use the `ui` tool in Saydo chat or press r to reload.",
                        )
                        .wrap(Wrap { trim: false }),
                        chunks[1],
                    );
                }

                frame.render_widget(
                    Paragraph::new("Tab/←/→: switch surface  •  r: reload  •  q/Esc: quit")
                        .style(Style::default().fg(Color::DarkGray)),
                    chunks[2],
                );
            })?;

            if event::poll(Duration::from_millis(200))?
                && let Event::Key(key) = event::read()?
                && key.kind == KeyEventKind::Press
            {
                match key.code {
                    KeyCode::Char('q') | KeyCode::Esc => break,
                    KeyCode::Char('r') => {
                        if let Ok(next) = load_filtered(cell_dir, only_surface) {
                            surfaces = next;
                            if selected >= surfaces.len() {
                                selected = 0;
                            }
                        }
                    }
                    KeyCode::Tab | KeyCode::Right if !surfaces.is_empty() => {
                        selected = (selected + 1) % surfaces.len();
                    }
                    KeyCode::BackTab | KeyCode::Left if !surfaces.is_empty() => {
                        selected = selected.checked_sub(1).unwrap_or(surfaces.len() - 1);
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    })();

    let _ = disable_raw_mode();
    let _ = execute!(terminal.backend_mut(), LeaveAlternateScreen);
    let _ = terminal.show_cursor();
    result
}
