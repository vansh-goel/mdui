//! Rename a note and update parsed references while preserving their labels.

use std::{
    fs,
    ops::Range,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use percent_encoding::{AsciiSet, CONTROLS, utf8_percent_encode};
use pulldown_cmark::{LinkType, Parser};

use crate::{
    note_edit,
    vault::{Reference, Vault, markdown_options, reference},
};

const MARKDOWN_PATH: &AsciiSet = &CONTROLS
    .add(b' ')
    .add(b'%')
    .add(b'#')
    .add(b'?')
    .add(b'(')
    .add(b')')
    .add(b'<')
    .add(b'>')
    .add(b'\\')
    .add(b'"')
    .add(b'&');

pub fn note(vault: &Vault, old: &Path, name: &Path) -> Result<()> {
    if name
        .file_name()
        .is_none_or(|file| file != name.as_os_str() || file.to_string_lossy().starts_with('.'))
    {
        bail!("new name must be a visible Markdown filename in the same folder");
    }
    let parent = old.parent().unwrap_or(Path::new(""));
    let new = parent.join(name);
    let destination = vault.destination(&new)?;
    if destination.exists() {
        bail!("{} already exists", destination.display());
    }

    let mut edits = Vec::new();
    for path in &vault.notes {
        let source = vault.read(path)?;
        if let Some(updated) = rewrite(vault, path, &source, old, &new)
            .with_context(|| format!("planning links in {}", path.display()))?
        {
            let path = if path == old {
                new.clone()
            } else {
                path.clone()
            };
            edits.push((vault.root.join(path), source, updated));
        }
    }
    let original = vault.root.join(old);
    fs::hard_link(&original, &destination)
        .context("creating the new note without overwriting an existing file")?;
    let mut applied = 0;
    let result = (|| -> Result<()> {
        for (path, before, after) in &edits {
            note_edit::replace(path, before, after)?;
            applied += 1;
        }
        fs::remove_file(&original).with_context(|| format!("removing {}", original.display()))?;
        Ok(())
    })();
    if let Err(error) = result {
        let mut cleanup = Vec::new();
        for (path, before, after) in edits[..applied].iter().rev() {
            if path != &destination
                && let Err(error) = note_edit::replace(path, after, before)
            {
                cleanup.push(error.to_string());
            }
        }
        if let Err(error) = fs::remove_file(destination) {
            cleanup.push(error.to_string());
        }
        if !cleanup.is_empty() {
            return Err(error.context(format!("rollback also failed: {}", cleanup.join(", "))));
        }
        return Err(error);
    }
    Ok(())
}

fn rewrite(
    vault: &Vault,
    origin: &Path,
    source: &str,
    old: &Path,
    new: &Path,
) -> Result<Option<String>> {
    let parser = Parser::new_ext(source, markdown_options());
    let mut changes = Vec::new();
    for (_, def) in parser.reference_definitions().iter() {
        let link = Reference {
            destination: def.dest.to_string(),
            link_type: LinkType::Reference,
            wiki: false,
            embed: false,
        };
        if vault.resolve(origin, &link) == Some(old) {
            let raw = &source[def.span.clone()];
            let start = raw
                .find("]:")
                .context("unrecognized reference definition")?
                + 2;
            let span =
                destination_span(raw, start).context("unrecognized reference destination")?;
            changes.push((
                def.span.start + span.start..def.span.start + span.end,
                new_destination(origin, new, &link)?,
            ));
        }
    }
    for (event, span) in parser.into_offset_iter() {
        let Some(link) = reference(event) else {
            continue;
        };
        if vault.resolve(origin, &link) != Some(old) {
            continue;
        }
        let raw = &source[span.clone()];
        let target = match link.link_type {
            LinkType::WikiLink { .. } => {
                let start = raw.find("[[").context("unrecognized wikilink")? + 2;
                let end = raw[start..]
                    .find(['|', ']'])
                    .context("unterminated wikilink")?
                    + start;
                start..end
            }
            LinkType::Inline => raw
                .match_indices("](")
                .filter_map(|(start, _)| destination_span(raw, start + 2))
                .find(|candidate| {
                    let url = format!("[target](<{}>)", &raw[candidate.clone()]);
                    Parser::new_ext(&url, markdown_options())
                        .filter_map(reference)
                        .any(|parsed| parsed.destination == link.destination)
                })
                .context("unrecognized inline destination")?,
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => continue,
            _ => bail!("unsupported link format to {}", old.display()),
        };
        changes.push((
            span.start + target.start..span.start + target.end,
            new_destination(origin, new, &link)?,
        ));
    }
    if changes.is_empty() {
        return Ok(None);
    }
    changes.sort_by_key(|(span, _)| span.start);
    if changes
        .windows(2)
        .any(|items| items[0].0.end > items[1].0.start)
    {
        bail!("overlapping link destinations");
    }
    let mut updated = source.to_owned();
    for (range, destination) in changes.into_iter().rev() {
        updated.replace_range(range, &destination);
    }
    Ok(Some(updated))
}

fn destination_span(text: &str, start: usize) -> Option<Range<usize>> {
    let body = text[start..].trim_start();
    let start = text.len() - body.len();
    if let Some(body) = body.strip_prefix('<') {
        return Some(start + 1..start + 1 + body.find('>')?);
    }
    let mut depth = 0;
    let mut escaped = false;
    for (offset, ch) in body.char_indices() {
        if escaped {
            escaped = false;
        } else {
            match ch {
                '\\' => escaped = true,
                '(' => depth += 1,
                ')' if depth == 0 => return Some(start..start + offset),
                ')' => depth -= 1,
                ch if ch.is_whitespace() => return Some(start..start + offset),
                _ => (),
            }
        }
    }
    (!body.is_empty()).then_some(start..text.len())
}

fn new_destination(origin: &Path, new: &Path, link: &Reference) -> Result<String> {
    let parent = origin.parent().unwrap_or(Path::new(""));
    let mut from = parent.components().peekable();
    let mut to = new.components().peekable();
    while from.peek().is_some() && from.peek() == to.peek() {
        from.next();
        to.next();
    }
    let mut relative = PathBuf::new();
    for _ in from {
        relative.push("..");
    }
    for part in to {
        relative.push(part.as_os_str());
    }
    let relative = relative
        .to_str()
        .context("cannot link to a non-UTF-8 path")?;
    let relative = relative.replace(std::path::MAIN_SEPARATOR, "/");
    let fragment = link
        .destination
        .split_once('#')
        .map_or(String::new(), |(_, frag)| format!("#{frag}"));
    if link.wiki {
        if relative.contains(['[', ']', '|', '#', '%', '\n', '\r']) {
            bail!("new path cannot be represented in a wikilink");
        }
        Ok(format!("{relative}{fragment}"))
    } else {
        Ok(format!(
            "{}{fragment}",
            utf8_percent_encode(&relative, MARKDOWN_PATH)
        ))
    }
}
