//! `mdui` — read Markdown files comfortably in the terminal.
//!
//! Usage: `mdui ./README.md`, `mdui - < notes.md`, or `cat notes.md | mdui`.

mod commands;
mod note_edit;
mod pager;
mod preview;
mod reading;
mod rename;
mod render;
mod session;
mod theme;
mod vault;

use std::{
    io::{self, IsTerminal, Read},
    process::ExitCode,
};

use anyhow::{Context, Result};
use clap::Parser;

/// Read Markdown files comfortably in the terminal.
#[derive(Parser, Debug)]
#[command(
    name = "mdui",
    version,
    about,
    after_help = "Keys: ↑↓/jk scroll · space/f/b page · Ctrl+d/u half page · g/G top/end · q quit"
)]
struct Cli {
    /// Markdown file or workspace folder ("-" or omitted reads stdin)
    file: Option<String>,

    /// Render as plain text without colors or pager
    #[arg(short, long)]
    plain: bool,

    /// Render styled, but skip the interactive pager
    #[arg(short = 'P', long)]
    no_pager: bool,

    /// Wrap width in columns (default: terminal width)
    #[arg(short, long)]
    width: Option<u16>,

    /// Choose the initial color theme
    #[arg(long, default_value = "default", value_parser = clap::builder::PossibleValuesParser::new(theme::THEMES.iter().map(|theme| theme.name)))]
    theme: String,

    #[command(subcommand)]
    action: Option<commands::Action>,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("mdui: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let cli = Cli::parse();

    let cols = cli
        .width
        .map_or_else(terminal_width, |w| w as usize)
        .max(10);
    let theme_idx = theme::THEMES
        .iter()
        .position(|theme| theme.name == cli.theme)
        .unwrap_or_default();
    let theme = &theme::THEMES[theme_idx];
    if let Some(action) = cli.action {
        return action.run(cols, theme);
    }

    let path = cli
        .file
        .as_deref()
        .filter(|path| *path != "-")
        .map(std::path::Path::new);
    let stdout = io::stdout();
    if let Some(path) = path.filter(|path| path.is_dir()) {
        let vault = vault::Vault::open(path)?;
        if cli.plain || cli.no_pager || !stdout.is_terminal() {
            for note in &vault.notes {
                println!("{}", note.display());
            }
        } else {
            pager::run(vault, None, cols, theme_idx)?;
        }
        return Ok(());
    }
    let doc = if let Some(path) = path {
        session::Document::open(path).with_context(|| format!("opening {}", path.display()))?
    } else {
        let mut source = String::new();
        io::stdin()
            .read_to_string(&mut source)
            .context("reading Markdown from stdin")?;
        session::Document::stdin(source)
    };
    let root = doc
        .path
        .as_deref()
        .and_then(std::path::Path::parent)
        .unwrap_or(std::path::Path::new("."));
    if cli.plain || cli.no_pager || !stdout.is_terminal() {
        let source = if doc.path.is_some() && doc.source.contains("![[") {
            doc.rendering_source(&vault::Vault::open(root)?)
        } else {
            doc.source
        };
        let lines = render::render(&source, cols, theme);
        if cli.plain || !stdout.is_terminal() {
            render::print_plain(&lines, &mut stdout.lock())?;
        } else {
            render::print_styled(&lines, &mut stdout.lock(), theme)?;
        }
    } else {
        let vault = if doc.path.is_some() && doc.source.contains("![[") {
            vault::Vault::open(root)?
        } else {
            vault::Vault::scoped(root)?
        };
        pager::run(vault, Some(doc), cols, theme_idx)?;
    }
    Ok(())
}

fn terminal_width() -> usize {
    crossterm::terminal::size().map_or(80, |(w, _)| w as usize)
}
