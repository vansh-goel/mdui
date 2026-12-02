//! Interactive full-screen pager (alternate screen + raw mode) with a
//! vim-style theme picker: press `t` to open it, pick with `j/k`, `Enter`
//! applies, `Esc` cancels.

use std::{
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use anyhow::Result;
use crossterm::{
    cursor::{Hide, MoveTo, Show},
    event::{self, Event, KeyCode, KeyEventKind, KeyModifiers},
    execute, queue,
    style::{Attribute, Print, ResetColor, SetAttribute, SetBackgroundColor, SetForegroundColor},
    terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen},
};
use unicode_width::UnicodeWidthStr;

use crate::{
    commands::run_command,
    preview, reading,
    render::{self, Heading, Span, Style},
    session::{Document, Position},
    theme::{THEMES, Theme},
    vault::Vault,
};

/// Run the pager and restore the terminal when drawing or input fails.
pub fn run(vault: Vault, doc: Option<Document>, width: usize, theme_idx: usize) -> Result<()> {
    let mut out = BufWriter::new(io::stdout());
    let mut ui = Ui::new(vault, doc, width, theme_idx);
    enter(&mut out)?;
    let result = event_loop(&mut out, &mut ui);
    let restored = leave(&mut out);
    result?;
    restored?;
    ui.save()
}

fn enter(out: &mut impl Write) -> io::Result<()> {
    terminal::enable_raw_mode()?;
    if let Err(error) = execute!(out, EnterAlternateScreen, Hide) {
        let _ = leave(out);
        return Err(error);
    }
    Ok(())
}

fn leave(out: &mut impl Write) -> io::Result<()> {
    let screen = execute!(out, ResetColor, LeaveAlternateScreen, Show);
    let raw = terminal::disable_raw_mode();
    screen.and(raw)
}

fn event_loop(out: &mut BufWriter<io::Stdout>, ui: &mut Ui) -> Result<()> {
    loop {
        let (cols, rows) = terminal::size().unwrap_or((80, 24));
        let viewport = usize::from(rows.saturating_sub(2).max(1));
        ui.offset = ui.offset.min(ui.lines.len().saturating_sub(1));
        let title = ui
            .doc
            .as_ref()
            .map_or("Workspace", |doc| doc.title.as_str());
        draw(out, ui, title, viewport, cols.into(), &THEMES[ui.theme_idx])?;
        out.flush()?;

        let event = loop {
            if event::poll(Duration::from_millis(750))? {
                break Some(event::read()?);
            }
            if let Some(doc) = &mut ui.doc {
                match doc.reload() {
                    Ok(true) => {
                        ui.refresh();
                        break None;
                    }
                    Err(error) => {
                        let status = format!("Reload: {error}");
                        if status != ui.status {
                            ui.status = status;
                            break None;
                        }
                    }
                    Ok(false) => (),
                }
            }
        };
        let Some(Event::Key(key)) = event else {
            continue;
        };
        if key.kind == KeyEventKind::Release {
            continue;
        }
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            break;
        }

        if ui.image.is_some() {
            if key.code == KeyCode::Esc || key.code == KeyCode::Char('q') {
                ui.image = None;
            }
            continue;
        }
        if let Some(graph) = &mut ui.graph {
            let bottom = graph.lines.len().saturating_sub(viewport);
            match key.code {
                KeyCode::Esc | KeyCode::Char('q') => ui.graph = None,
                KeyCode::Up | KeyCode::Char('k') => graph.offset = graph.offset.saturating_sub(1),
                KeyCode::Down | KeyCode::Char('j') => graph.offset = (graph.offset + 1).min(bottom),
                KeyCode::PageUp | KeyCode::Char('b') => {
                    graph.offset = graph.offset.saturating_sub(viewport)
                }
                KeyCode::PageDown | KeyCode::Char('f' | ' ') => {
                    graph.offset = (graph.offset + viewport).min(bottom)
                }
                KeyCode::Home | KeyCode::Char('g') => graph.offset = 0,
                KeyCode::End | KeyCode::Char('G') => graph.offset = bottom,
                _ => (),
            }
            continue;
        }
        if let Some(mut picker) = ui.picker.take() {
            let selected = picker.key(key.code);
            if let Some(choice) = selected {
                if let Err(error) = ui.choose(choice, out) {
                    ui.status = format!("{error:#}");
                }
            } else if key.code != KeyCode::Esc {
                ui.picker = Some(picker);
            }
            continue;
        }
        if let Some((scope, mut query)) = ui.query_input.take() {
            match key.code {
                KeyCode::Enter => match scope {
                    SearchScope::Document => {
                        ui.query = query;
                        ui.find(true, true);
                    }
                    SearchScope::Workspace => ui.search_vault(&query),
                },
                KeyCode::Esc => (),
                key => {
                    edit_prompt(&mut query, key);
                    ui.query_input = Some((scope, query));
                }
            }
            continue;
        }
        if ui.menu_open {
            match key.code {
                KeyCode::Down | KeyCode::Char('j') => {
                    ui.menu_sel = (ui.menu_sel + 1) % THEMES.len();
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    ui.menu_sel = (ui.menu_sel + THEMES.len() - 1) % THEMES.len();
                }
                KeyCode::Enter | KeyCode::Char(' ') => {
                    ui.theme_idx = ui.menu_sel;
                    ui.refresh();
                    ui.menu_open = false;
                }
                KeyCode::Esc | KeyCode::Char('q') => ui.menu_open = false,
                _ => {}
            }
            continue;
        }

        ui.status.clear();
        let bottom = ui.lines.len().saturating_sub(viewport);
        match key.code {
            KeyCode::Char('q') | KeyCode::Esc => break,
            KeyCode::Down | KeyCode::Char('j') => {
                ui.offset = (ui.offset + 1).min(bottom.max(ui.offset))
            }
            KeyCode::Up | KeyCode::Char('k') => ui.offset = ui.offset.saturating_sub(1),
            KeyCode::PageDown | KeyCode::Char(' ') | KeyCode::Char('f') => {
                ui.offset = (ui.offset + viewport).min(bottom.max(ui.offset));
            }
            KeyCode::PageUp | KeyCode::Char('b') => ui.offset = ui.offset.saturating_sub(viewport),
            KeyCode::Char('d') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                ui.offset = (ui.offset + viewport / 2).min(bottom.max(ui.offset));
            }
            KeyCode::Char('u') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                ui.offset = ui.offset.saturating_sub(viewport / 2);
            }
            KeyCode::Home | KeyCode::Char('g') => ui.offset = 0,
            KeyCode::End | KeyCode::Char('G') => ui.offset = bottom,
            KeyCode::Char('t' | 'T') => {
                ui.menu_open = true;
                ui.menu_sel = ui.theme_idx;
            }
            KeyCode::Char('/') => ui.query_input = Some((SearchScope::Document, String::new())),
            KeyCode::Char('s') => ui.query_input = Some((SearchScope::Workspace, String::new())),
            KeyCode::Char('n') => ui.find(true, false),
            KeyCode::Char('N') => ui.find(false, false),
            KeyCode::Char('o') => ui.outline(),
            KeyCode::Char('m') => ui.toggle_bookmark(),
            KeyCode::Char('M') => ui.bookmarks(),
            KeyCode::Char('p') => ui.files(),
            KeyCode::Char('v') => ui.graph(cols),
            KeyCode::Char('l') => ui.links(false),
            KeyCode::Char('L') => ui.links(true),
            KeyCode::Char('H') => {
                if let Err(error) = ui.go_back() {
                    ui.status = format!("{error:#}");
                }
            }
            KeyCode::Char('e') => {
                if let Err(error) = ui.edit(out) {
                    ui.status = format!("{error:#}");
                }
            }
            _ => (),
        }
    }
    Ok(())
}

struct Ui {
    vault: Vault,
    doc: Option<Document>,
    theme_idx: usize,
    width: usize,
    lines: Vec<render::Line>,
    headings: Vec<Heading>,
    offset: usize,
    position: Position,
    history: Vec<(PathBuf, usize)>,
    query: String,
    query_input: Option<(SearchScope, String)>,
    image: Option<(PathBuf, image::DynamicImage)>,
    graph: Option<GraphView>,
    picker: Option<Picker>,
    status: String,
    menu_open: bool,
    menu_sel: usize,
}

impl Ui {
    fn new(vault: Vault, doc: Option<Document>, width: usize, theme_idx: usize) -> Self {
        let position = Position::load(doc.as_ref().and_then(|doc| doc.path.as_deref()));
        let mut ui = Self {
            vault,
            doc,
            width,
            theme_idx,
            offset: position.row,
            position,
            lines: Vec::new(),
            headings: Vec::new(),
            history: Vec::new(),
            query: String::new(),
            query_input: None,
            image: None,
            graph: None,
            picker: None,
            status: String::new(),
            menu_open: false,
            menu_sel: theme_idx,
        };
        ui.refresh();
        if ui.doc.is_none() {
            ui.files();
        }
        ui
    }

    fn path(&self) -> Option<&Path> {
        self.doc.as_ref()?.path.as_deref()
    }

    fn refresh(&mut self) {
        if let Some(doc) = &self.doc {
            if doc.path.is_some()
                && doc.source.contains("![[")
                && self.vault.notes.is_empty()
                && let Ok(vault) = Vault::open(&self.vault.root)
            {
                self.vault = vault;
            }
            (self.lines, self.headings) = render::document(
                &doc.rendering_source(&self.vault),
                self.width,
                &THEMES[self.theme_idx],
            );
        }
    }

    fn save(&mut self) -> Result<()> {
        self.position.row = self.offset;
        self.position
            .save(self.doc.as_ref().and_then(|doc| doc.path.as_deref()))?;
        Ok(())
    }

    fn open(&mut self, path: &Path, remember: bool) -> Result<()> {
        let doc = Document::open(path)?;
        if let Err(error) = self.save() {
            self.status = format!("Reading position: {error:#}");
        }
        if remember && let Some(first) = self.path() {
            self.history.push((first.to_owned(), self.offset));
        }
        self.position = Position::load(doc.path.as_deref());
        self.offset = self.position.row;
        self.doc = Some(doc);
        self.query.clear();
        self.refresh();
        Ok(())
    }

    fn go_back(&mut self) -> Result<()> {
        if let Some((path, row)) = self.history.last().cloned() {
            self.open(&path, false)?;
            self.offset = row;
            self.history.pop();
        }
        Ok(())
    }

    fn select(&mut self, title: &'static str, items: Vec<(String, Choice)>) {
        if items.is_empty() {
            self.status = format!("{title}: no entries");
        } else {
            self.picker = Some(Picker {
                title,
                items,
                query: String::new(),
                selected: 0,
            });
        }
    }

    fn files(&mut self) {
        match Vault::open(&self.vault.root) {
            Ok(vault) => self.vault = vault,
            Err(error) => {
                self.status = format!("Workspace: {error:#}");
                return;
            }
        }
        let items = self
            .vault
            .notes
            .iter()
            .map(|note| {
                (
                    note.display().to_string(),
                    Choice::Note(self.vault.root.join(note), None),
                )
            })
            .collect();
        self.select("Files", items);
    }

    fn search_vault(&mut self, query: &str) {
        let hits = Vault::open(&self.vault.root).and_then(|vault| {
            self.vault = vault;
            self.vault.search(query)
        });
        match hits {
            Ok(hits) => {
                let mut previous = PathBuf::new();
                let mut occurrence = 0;
                let items = hits
                    .into_iter()
                    .map(|(note, line, text)| {
                        if previous == note {
                            occurrence += 1;
                        } else {
                            previous.clone_from(&note);
                            occurrence = 0;
                        }
                        (
                            format!("{}:{line}: {text}", note.display()),
                            Choice::Search(
                                self.vault.root.join(note),
                                query.to_owned(),
                                occurrence,
                            ),
                        )
                    })
                    .collect();
                self.select("Workspace matches", items);
            }
            Err(error) => self.status = format!("{error:#}"),
        }
    }

    fn graph(&mut self, cols: u16) {
        match Vault::open(&self.vault.root).and_then(|vault| vault.graph()) {
            Ok(graph) => {
                let lines = render::render(
                    &format!("```mermaid\n{graph}```"),
                    self.width.min(usize::from(cols)),
                    &THEMES[self.theme_idx],
                );
                self.graph = Some(GraphView { lines, offset: 0 });
            }
            Err(error) => self.status = format!("Graph: {error:#}"),
        }
    }

    fn outline(&mut self) {
        let items = self
            .headings
            .iter()
            .map(|h| {
                (
                    format!("{}{}", "  ".repeat(h.level.saturating_sub(1)), h.title),
                    Choice::Row(h.row),
                )
            })
            .collect();
        self.select("Outline", items);
    }

    fn links(&mut self, incoming: bool) {
        if self.path().is_none() {
            return;
        }
        match Vault::open(&self.vault.root) {
            Ok(vault) => self.vault = vault,
            Err(error) => {
                self.status = format!("Workspace: {error:#}");
                return;
            }
        }
        let Some(doc) = &self.doc else { return };
        let Some(origin) = self
            .path()
            .and_then(|path| path.strip_prefix(&self.vault.root).ok())
        else {
            return;
        };
        let items = if incoming {
            match self.vault.backlinks(origin) {
                Ok(notes) => notes
                    .into_iter()
                    .map(|note| {
                        (
                            note.display().to_string(),
                            Choice::Note(self.vault.root.join(note), None),
                        )
                    })
                    .collect(),
                Err(error) => {
                    self.status = format!("Backlinks: {error:#}");
                    return;
                }
            }
        } else {
            doc.links()
                .into_iter()
                .filter_map(|link| {
                    let anchor = link
                        .destination
                        .split_once('#')
                        .map(|(_, anchor)| anchor.to_owned());
                    let choice = if link.destination.starts_with('#') {
                        Choice::Note(self.vault.root.join(origin), anchor)
                    } else if let Some(note) = self.vault.resolve(origin, &link) {
                        Choice::Note(self.vault.root.join(note), anchor)
                    } else {
                        Choice::Attachment(self.vault.attachment(origin, &link)?)
                    };
                    Some((link.destination, choice))
                })
                .collect()
        };
        self.select(if incoming { "Backlinks" } else { "Links" }, items);
    }

    fn choose(&mut self, choice: Choice, out: &mut BufWriter<io::Stdout>) -> Result<()> {
        match choice {
            Choice::Row(row) => self.offset = row,
            Choice::Note(path, anchor) => {
                self.open(&path, true)?;
                if let Some(anchor) = anchor {
                    let anchor = anchor.to_lowercase();
                    if let Some(heading) = self.headings.iter().find(|heading| {
                        let title = heading.title.to_lowercase();
                        title == anchor || title.replace(' ', "-") == anchor
                    }) {
                        self.offset = heading.row;
                    }
                }
            }
            Choice::Search(path, query, occurrence) => {
                self.open(&path, true)?;
                self.query = query;
                self.offset = 0;
                let mut rows = self
                    .lines
                    .iter()
                    .enumerate()
                    .filter(|(_, line)| reading::highlighted(line, &self.query).is_some());
                if let Some((first, _)) = rows.next() {
                    self.offset = if occurrence == 0 {
                        first
                    } else {
                        rows.nth(occurrence - 1).map_or(first, |(row, _)| row)
                    };
                }
            }
            Choice::Attachment(path) => {
                if let Some(image) = preview::open(&path)? {
                    self.image = Some((path, image));
                    return Ok(());
                }
                let mut command = if cfg!(target_os = "macos") {
                    Command::new("open")
                } else if cfg!(windows) {
                    Command::new("explorer")
                } else {
                    Command::new("xdg-open")
                };
                command.arg(path);
                outside_pager(out, &mut command)?;
            }
        }
        Ok(())
    }

    fn find(&mut self, forward: bool, include_current: bool) {
        if self.query.is_empty() || self.lines.is_empty() {
            return;
        }
        let count = self.lines.len();
        let offset = self.offset.min(count - 1);
        let hits = (0..count)
            .map(|step| {
                let step = step + usize::from(!include_current);
                if forward {
                    (offset + step) % count
                } else {
                    (offset + count - step) % count
                }
            })
            .find(|row| reading::highlighted(&self.lines[*row], &self.query).is_some());
        if let Some(row) = hits {
            self.offset = row;
        } else {
            self.status = format!("No matches for {}", self.query);
        }
    }

    fn toggle_bookmark(&mut self) {
        if self.doc.is_none() || self.lines.is_empty() {
            return;
        }
        self.status = match self.position.bookmarks.binary_search(&self.offset) {
            Ok(index) => {
                self.position.bookmarks.remove(index);
                "Bookmark removed"
            }
            Err(index) => {
                self.position.bookmarks.insert(index, self.offset);
                "Bookmark added"
            }
        }
        .into();
    }

    fn bookmarks(&mut self) {
        let items = self
            .position
            .bookmarks
            .iter()
            .filter_map(|row| {
                let text: String = self
                    .lines
                    .get(*row)?
                    .iter()
                    .map(|span| span.text.as_str())
                    .collect();
                Some((format!("{}  {text}", row + 1), Choice::Row(*row)))
            })
            .collect();
        self.select("Bookmarks", items);
    }

    fn edit(&mut self, out: &mut BufWriter<io::Stdout>) -> Result<()> {
        let Some(path) = self.path() else {
            anyhow::bail!("Select a file before editing")
        };
        let editor = std::env::var_os("VISUAL")
            .or_else(|| std::env::var_os("EDITOR"))
            .unwrap_or_else(|| {
                if cfg!(windows) {
                    "notepad".into()
                } else {
                    "vi".into()
                }
            });
        if Path::new(&editor).is_file() {
            return outside_pager(out, Command::new(editor).arg(path));
        }
        let parts = shlex::split(&editor.to_string_lossy()).unwrap_or_default();
        let Some((program, args)) = parts.split_first() else {
            anyhow::bail!("Invalid VISUAL or EDITOR")
        };
        outside_pager(out, Command::new(program).args(args).arg(path))
    }
}

fn outside_pager(out: &mut BufWriter<io::Stdout>, command: &mut Command) -> Result<()> {
    leave(out)?;
    let result = run_command(command);
    let restored = enter(out);
    restored?;
    result
}

#[derive(Clone)]
enum Choice {
    Row(usize),
    Note(PathBuf, Option<String>),
    Attachment(PathBuf),
    Search(PathBuf, String, usize),
}

enum SearchScope {
    Document,
    Workspace,
}

struct GraphView {
    lines: Vec<render::Line>,
    offset: usize,
}

struct Picker {
    title: &'static str,
    items: Vec<(String, Choice)>,
    query: String,
    selected: usize,
}

impl Picker {
    fn matches(&self) -> Vec<&(String, Choice)> {
        let query = self.query.to_lowercase();
        let mut matches: Vec<_> = self
            .items
            .iter()
            .filter_map(|item| {
                let name = item.0.to_lowercase();
                let mut letters = name.char_indices();
                let mut end = 0;
                for ch in query.chars() {
                    let (index, ch) = letters.find(|(_, candidate)| *candidate == ch)?;
                    end = index + ch.len_utf8();
                }
                Some((!name.contains(&query), end, item))
            })
            .collect();
        matches.sort_by_key(|(subsequence, end, _)| (*subsequence, *end));
        matches.into_iter().map(|(_, _, item)| item).collect()
    }

    fn key(&mut self, key: KeyCode) -> Option<Choice> {
        let count = self.matches().len();
        match key {
            KeyCode::Up => self.selected = self.selected.saturating_sub(1),
            KeyCode::Down => self.selected = (self.selected + 1).min(count.saturating_sub(1)),
            KeyCode::Enter => {
                return self
                    .matches()
                    .get(self.selected)
                    .map(|(_, choice)| choice.clone());
            }
            key => {
                edit_prompt(&mut self.query, key);
                self.selected = 0;
            }
        }
        None
    }
}

fn edit_prompt(prompt: &mut String, key: KeyCode) {
    match key {
        KeyCode::Char(ch) if !ch.is_control() => prompt.push(ch),
        KeyCode::Backspace => {
            prompt.pop();
        }
        _ => (),
    }
}

fn draw(
    out: &mut BufWriter<io::Stdout>,
    ui: &Ui,
    title: &str,
    viewport: usize,
    cols: usize,
    theme: &Theme,
) -> io::Result<()> {
    if let Some((path, image)) = &ui.image {
        let color = std::env::var_os("NO_COLOR").is_none_or(|value| value.is_empty());
        let image_rows = preview::rows(image, cols as u16, viewport as u16, theme.bg, color);
        write_bar(
            out,
            theme,
            0,
            cols,
            &[Span::new(format!(" {}", path.display()), Style::default())],
        )?;
        for i in 0..viewport {
            queue!(
                out,
                MoveTo(0, (i + 1) as u16),
                Clear(ClearType::UntilNewLine)
            )?;
            if let Some(line) = image_rows.get(i) {
                render::write_line_styled(out, line, cols, theme)?;
            }
        }
        return write_bar(
            out,
            theme,
            (viewport + 1) as u16,
            cols,
            &[Span::new(" Esc close preview ", Style::default())],
        );
    }
    if let Some(graph) = &ui.graph {
        write_bar(
            out,
            theme,
            0,
            cols,
            &[Span::new(" Workspace link graph ", Style::default())],
        )?;
        for row in 0..viewport {
            queue!(
                out,
                MoveTo(0, (row + 1) as u16),
                Clear(ClearType::UntilNewLine)
            )?;
            if let Some(line) = graph.lines.get(graph.offset + row) {
                render::write_line_styled(out, line, cols, theme)?;
            }
        }
        return write_bar(
            out,
            theme,
            (viewport + 1) as u16,
            cols,
            &[Span::new(" ↑↓ scroll · Esc close graph ", Style::default())],
        );
    }
    // Header bar: title + scroll position.
    let shown_end = (ui.offset + viewport).min(ui.lines.len());
    let shown_start = (ui.offset + 1).min(shown_end);
    let position = format!("{shown_start}-{shown_end}/{}", ui.lines.len());
    let title = render::truncate(title, cols.saturating_sub(position.width() + 3));
    let pad = cols.saturating_sub(title.width() + position.width() + 3);
    let header = vec![
        Span::new(
            format!(" {title} "),
            Style {
                bold: true,
                fg: Some(theme.bar_accent),
                ..Style::default()
            },
        ),
        Span::new(" ".repeat(pad), Style::default()),
        Span::new(format!("{position} "), Style::default()),
    ];
    write_bar(out, theme, 0, cols, &header)?;

    // Body rows, painted in the theme background.
    for i in 0..viewport {
        queue!(out, MoveTo(0, (i + 1) as u16))?;
        if let Some(bg) = theme.bg {
            queue!(out, SetBackgroundColor(bg))?;
        }
        queue!(out, Clear(ClearType::UntilNewLine))?;
        if let Some(line) = ui.lines.get(ui.offset + i) {
            let highlighted = (!ui.query.is_empty())
                .then(|| reading::highlighted(line, &ui.query))
                .flatten();
            render::write_line_styled(out, highlighted.as_deref().unwrap_or(line), cols, theme)?;
        }
    }

    // Footer bar: key hints.
    let hints = if let Some((scope, query)) = &ui.query_input {
        match scope {
            SearchScope::Document => format!(" /{query}"),
            SearchScope::Workspace => format!(" Workspace search: {query}"),
        }
    } else if !ui.status.is_empty() {
        format!(" {}", ui.status)
    } else {
        " / search · s workspace · o outline · p files · l links · t theme · q quit ".into()
    };
    let footer = vec![Span::new(hints, Style::default())];
    write_bar(out, theme, (viewport + 1) as u16, cols, &footer)?;

    if let Some(picker) = &ui.picker {
        let matches = picker.matches();
        let count = matches.len();
        let first = picker.selected.saturating_sub(viewport.saturating_sub(1));
        write_bar(
            out,
            theme,
            0,
            cols,
            &[Span::new(
                format!(" {} › {} ({count})", picker.title, picker.query),
                Style::default(),
            )],
        )?;
        for row in 0..viewport {
            let index = first + row;
            let text = matches.get(index).map_or_else(String::new, |(label, _)| {
                format!(
                    "{} {label}",
                    if index == picker.selected { ">" } else { " " }
                )
            });
            write_bar(
                out,
                theme,
                (row + 1) as u16,
                cols,
                &[Span::new(
                    text,
                    Style {
                        bold: index == picker.selected,
                        ..Style::default()
                    },
                )],
            )?;
        }
        write_bar(
            out,
            theme,
            (viewport + 1) as u16,
            cols,
            &[Span::new(
                " Type to filter · ↑↓ select · Enter open · Esc close ",
                Style::default(),
            )],
        )?;
    }

    if ui.menu_open {
        let rows = terminal::size().unwrap_or((80, 24)).1;
        draw_theme_menu(out, theme, ui.theme_idx, ui.menu_sel, cols, rows)?;
    }
    Ok(())
}

/// Write a full-width bar row with the theme's bar background.
fn write_bar(
    out: &mut BufWriter<io::Stdout>,
    theme: &Theme,
    row: u16,
    cols: usize,
    content: &[Span],
) -> io::Result<()> {
    queue!(out, MoveTo(0, row), SetBackgroundColor(theme.bar_bg))?;
    let mut remaining = cols;
    for span in content {
        let text = render::truncate(&span.text, remaining);
        remaining -= text.width();
        let fg = span.style.fg.unwrap_or(theme.bar_fg);
        queue!(out, SetForegroundColor(fg))?;
        if span.style.bold {
            queue!(out, SetAttribute(Attribute::Bold))?;
        }
        queue!(out, Print(&text), SetAttribute(Attribute::NormalIntensity))?;
        if text.len() != span.text.len() || remaining == 0 {
            break;
        }
    }
    queue!(out, Print(" ".repeat(remaining)), ResetColor)
}

/// Centered popup listing themes; the selected row is highlighted.
fn draw_theme_menu(
    out: &mut BufWriter<io::Stdout>,
    theme: &Theme,
    active: usize,
    sel: usize,
    cols: usize,
    rows: u16,
) -> io::Result<()> {
    let hint = "Enter apply · Esc cancel";
    let w = (hint.width() + 4).min(cols);
    if w < 8 || rows == 0 {
        return Ok(());
    }
    let inner = w - 4;
    let frame_rows = if rows >= 4 { 3 } else { 0 };
    let visible = usize::from(rows - frame_rows).min(THEMES.len());
    let first = sel.saturating_sub(visible / 2).min(THEMES.len() - visible);
    let x = (cols - w) / 2;
    let mut y = (rows - visible as u16 - frame_rows) / 2;
    let row = |label: &str| {
        let label: String = label.chars().take(inner).collect();
        format!("│ {label:<inner$} │")
    };

    if frame_rows > 0 {
        let title = if inner >= 5 { " Theme " } else { "" };
        let dashes = "─".repeat(w - 2 - title.width());
        menu_row(out, theme, x, y, &format!("┌{title}{dashes}┐"), false)?;
        y += 1;
    }
    for (i, item) in THEMES.iter().enumerate().skip(first).take(visible) {
        let cursor = if i == sel { '>' } else { ' ' };
        let applied = if i == active { "*" } else { "" };
        let label = format!("{cursor} {} {applied}", item.name);
        menu_row(out, theme, x, y, &row(&label), i == sel)?;
        y += 1;
    }
    if frame_rows > 0 {
        let hint = if inner >= hint.width() {
            hint
        } else {
            "↵ / Esc"
        };
        menu_row(out, theme, x, y, &row(hint), false)?;
        let dashes = "─".repeat(w - 2);
        menu_row(out, theme, x, y + 1, &format!("└{dashes}┘"), false)?;
    }
    Ok(())
}

/// One popup row at an absolute position, on the bar background.
fn menu_row(
    out: &mut BufWriter<io::Stdout>,
    theme: &Theme,
    x: usize,
    y: u16,
    text: &str,
    selected: bool,
) -> io::Result<()> {
    queue!(out, MoveTo(x as u16, y), SetBackgroundColor(theme.bar_bg))?;
    if selected {
        queue!(
            out,
            SetForegroundColor(theme.bar_accent),
            SetAttribute(Attribute::Bold)
        )?;
    } else {
        queue!(out, SetForegroundColor(theme.bar_fg))?;
    }
    queue!(out, Print(text), ResetColor, SetAttribute(Attribute::Reset))
}
