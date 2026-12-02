use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    process::Command,
};

use anyhow::{Context, Result, bail};
use clap::Subcommand;

use crate::{note_edit, render, theme::Theme, vault::Vault};

#[derive(Subcommand, Debug)]
pub enum Action {
    /// List Markdown files in the workspace
    List {
        #[arg(long)]
        tag: Option<String>,
        /// Filter by a YAML property using KEY=VALUE
        #[arg(long, value_name = "KEY=VALUE")]
        property: Option<String>,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Print the Markdown file tree
    Tree(Workspace),
    /// Find text across Markdown files
    Search {
        query: String,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// List notes that link to a note
    Backlinks {
        note: PathBuf,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Print the workspace's links as a Mermaid flowchart
    Graph(Workspace),
    /// Create a note, optionally copying a Markdown template
    New {
        note: PathBuf,
        #[arg(long)]
        template: Option<PathBuf>,
        /// Append captured text to the note
        #[arg(long, conflicts_with = "stdin")]
        text: Option<String>,
        /// Append Markdown from standard input
        #[arg(long)]
        stdin: bool,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Rename a note in its folder and update links to it
    Rename {
        note: PathBuf,
        new_name: PathBuf,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Print a note's YAML front matter
    Properties {
        note: PathBuf,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Toggle a Markdown checkbox by source line number
    Task {
        note: PathBuf,
        line: usize,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Append a portable Markdown annotation referring to a source line
    Annotate {
        note: PathBuf,
        line: usize,
        text: String,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Export a note as rendered text or standalone HTML
    Export {
        note: PathBuf,
        #[arg(long)]
        html: bool,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Run an explicitly named mdui-plugin-NAME executable
    Plugin {
        name: String,
        #[arg(last = true)]
        args: Vec<String>,
        #[command(flatten)]
        workspace: Workspace,
    },
    /// Fast-forward and push the workspace's committed changes with Git
    Sync(Workspace),
}

#[derive(clap::Args, Debug)]
pub struct Workspace {
    #[arg(long, default_value = ".")]
    root: PathBuf,
}

impl Action {
    pub fn run(self, width: usize, theme: &Theme) -> Result<()> {
        let workspace = match &self {
            Self::List { workspace, .. }
            | Self::Tree(workspace)
            | Self::Graph(workspace)
            | Self::Sync(workspace)
            | Self::Properties { workspace, .. }
            | Self::Task { workspace, .. }
            | Self::Annotate { workspace, .. }
            | Self::Rename { workspace, .. }
            | Self::Search { workspace, .. }
            | Self::Backlinks { workspace, .. }
            | Self::New { workspace, .. }
            | Self::Export { workspace, .. }
            | Self::Plugin { workspace, .. } => workspace,
        };
        let vault = Vault::open(&workspace.root)?;
        let mut out = io::stdout().lock();
        match self {
            Self::List { tag, property, .. } => {
                let property = property
                    .as_deref()
                    .map(|property| {
                        property
                            .split_once('=')
                            .filter(|(key, _)| !key.is_empty())
                            .context("property filter must use KEY=VALUE")
                    })
                    .transpose()?;
                for note in &vault.notes {
                    if tag.is_some() || property.is_some() {
                        let source = vault.read(note)?;
                        if let Some(tag) = &tag
                            && !note_edit::has_tag(&source, tag)?
                        {
                            continue;
                        }
                        if let Some((key, value)) = property
                            && !note_edit::matches_property(&source, key, value)?
                        {
                            continue;
                        }
                    }
                    writeln!(out, "{}", note.display())?;
                }
            }
            Self::Tree(_) => {
                for row in vault.tree() {
                    writeln!(out, "{row}")?;
                }
            }
            Self::Search { query, .. } => {
                for (note, line, text) in vault.search(&query)? {
                    writeln!(out, "{}:{line}:{text}", note.display())?;
                }
            }
            Self::Backlinks { note, .. } => {
                for source in vault.backlinks(vault.note(&note)?)? {
                    writeln!(out, "{}", source.display())?;
                }
            }
            Self::Graph(_) => write!(out, "{}", vault.graph()?)?,
            Self::New {
                note,
                template,
                text,
                stdin,
                ..
            } => {
                let mut source = template
                    .map(fs::read_to_string)
                    .transpose()?
                    .unwrap_or_default();
                if text.is_some() || stdin {
                    if !source.is_empty() && !source.ends_with('\n') {
                        source.push('\n');
                    }
                    if let Some(text) = text {
                        source.push_str(&text);
                        source.push('\n');
                    } else {
                        io::stdin().read_to_string(&mut source)?;
                    }
                }
                vault.create(&note, &source)?;
            }
            Self::Rename { note, new_name, .. } => {
                crate::rename::note(&vault, vault.note(&note)?, &new_name)?;
            }
            Self::Properties { note, .. } => {
                let source = vault.read(vault.note(&note)?)?;
                if let Some(block) = note_edit::metadata(&source) {
                    writeln!(out, "{}", block.dedented_body)?;
                }
            }
            Self::Task { note, line, .. } => {
                let note = vault.note(&note)?;
                let source = vault.read(note)?;
                let updated = note_edit::toggle_task(&source, line)?;
                note_edit::replace(&vault.root.join(note), &source, &updated)?;
            }
            Self::Annotate {
                note, line, text, ..
            } => {
                let note = vault.note(&note)?;
                let source = vault.read(note)?;
                let updated = note_edit::annotate(&source, line, &text)?;
                note_edit::replace(&vault.root.join(note), &source, &updated)?;
            }
            Self::Export { note, html, .. } => {
                let note = vault.note(&note)?;
                let source = vault.expand_embeds(note, &vault.read(note)?);
                if html {
                    writeln!(
                        out,
                        "<!doctype html><html lang=\"en\"><meta charset=\"utf-8\"><title>Markdown export</title><body>"
                    )?;
                    let mut content = String::new();
                    let events =
                        pulldown_cmark::Parser::new_ext(&source, crate::vault::markdown_options())
                            .map(safe_html_event);
                    pulldown_cmark::html::push_html(&mut content, events);
                    writeln!(out, "{content}</body></html>")?;
                } else {
                    render::print_plain(&render::render(&source, width, theme), &mut out)?;
                }
            }
            Self::Plugin { name, args, .. } => {
                if name.is_empty()
                    || !name
                        .bytes()
                        .all(|ch| ch.is_ascii_alphanumeric() || ch == b'-')
                {
                    bail!("plugin names use ASCII letters, digits, and hyphens");
                }
                drop(out);
                run_command(
                    Command::new(format!("mdui-plugin-{name}"))
                        .env("MDUI_ROOT", &vault.root)
                        .args(args),
                )?;
            }
            Self::Sync(_) => {
                drop(out);
                let top = Command::new("git")
                    .current_dir(&vault.root)
                    .args(["rev-parse", "--show-toplevel"])
                    .output()?;
                if !top.status.success()
                    || Path::new(std::str::from_utf8(&top.stdout)?.trim()).canonicalize()?
                        != vault.root
                {
                    bail!("sync requires the workspace root to be a Git repository");
                }
                run_command(
                    Command::new("git")
                        .current_dir(&vault.root)
                        .args(["pull", "--ff-only"]),
                )?;
                run_command(Command::new("git").current_dir(&vault.root).arg("push"))?;
            }
        }
        Ok(())
    }
}

pub fn run_command(command: &mut Command) -> Result<()> {
    let status = command
        .status()
        .with_context(|| format!("starting {:?}", command.get_program()))?;
    if !status.success() {
        bail!("{:?} exited with {status}", command.get_program());
    }
    Ok(())
}

fn safe_html_event(event: pulldown_cmark::Event<'_>) -> pulldown_cmark::Event<'_> {
    use pulldown_cmark::{Event, Tag};

    fn safe_url(url: &str) -> bool {
        if url.contains(|ch: char| ch.is_control() || ch == '\\') {
            return false;
        }
        let url = url.trim_start();
        let head = url.split(['/', '?', '#']).next().unwrap_or("");
        head.split_once(':').is_none_or(|(scheme, _)| {
            ["http", "https", "mailto"]
                .iter()
                .any(|ok| scheme.eq_ignore_ascii_case(ok))
        })
    }

    match event {
        Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) if !safe_url(&dest_url) => Event::Start(Tag::Link {
            link_type,
            dest_url: "".into(),
            title,
            id,
        }),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            title,
            id,
        }) if !safe_url(&dest_url) => Event::Start(Tag::Image {
            link_type,
            dest_url: "".into(),
            title,
            id,
        }),
        event => event,
    }
}
