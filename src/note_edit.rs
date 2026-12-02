//! Source-preserving operations on Markdown text and single-file updates.

use std::{
    fs,
    io::{self, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::vault::markdown_options;

pub fn toggle_task(source: &str, line: usize) -> Result<String> {
    let (checked, range) = Parser::new_ext(source, markdown_options())
        .into_offset_iter()
        .find_map(|(event, range)| match event {
            Event::TaskListMarker(checked) if line_number(source, range.start) == line => {
                Some((checked, range))
            }
            _ => None,
        })
        .with_context(|| format!("no Markdown task on line {line}"))?;
    let mut output = source.to_owned();
    output.replace_range(range, if checked { "[ ]" } else { "[x]" });
    Ok(output)
}

fn line_number(source: &str, offset: usize) -> usize {
    source.as_bytes()[..offset]
        .iter()
        .filter(|&&byte| byte == b'\n')
        .count()
        + 1
}

pub fn annotate(source: &str, line: usize, text: &str) -> Result<String> {
    let marked = line
        .checked_sub(1)
        .and_then(|line| source.lines().nth(line))
        .with_context(|| format!("line {line} is outside the note"))?;
    if text.trim().is_empty() {
        bail!("annotation cannot be empty");
    }
    let escaped = |line: &str| {
        let mut result = String::new();
        for ch in line.chars().filter(|ch| !ch.is_control()) {
            if ch.is_ascii_punctuation() {
                result.push('\\');
            }
            result.push(ch);
        }
        result
    };
    let mut result = source.to_owned();
    result.push_str(&format!(
        "\n\n> **Annotation on line {line}**\n> {}\n>\n",
        escaped(marked)
    ));
    for line in text.lines() {
        result.push_str(&format!("> {}\n", escaped(line)));
    }
    Ok(result)
}

pub fn replace(path: &Path, expected: &str, updated: &str) -> Result<()> {
    if fs::read_to_string(path)? != expected {
        bail!("{} changed while editing", path.display());
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let name = format!(".mdui-{}-{nonce}.tmp", std::process::id());
    let temp = path.with_file_name(name);
    let mut file = fs::OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&temp)?;
    let result = (|| -> io::Result<()> {
        file.set_permissions(fs::metadata(path)?.permissions())?;
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.with_context(|| format!("updating {}", path.display()))
}

pub fn metadata(source: &str) -> Option<merman_core::preprocess::FrontmatterBlock<'_>> {
    merman_core::preprocess::split_frontmatter_block(source)
}

pub fn matches_property(source: &str, property: &str, expected: &str) -> Result<bool> {
    let Some(frontmatter) = metadata(source) else {
        return Ok(false);
    };
    let fields = merman_core::preprocess::parse_frontmatter_yaml_fields(&frontmatter.dedented_body)
        .map_err(anyhow::Error::msg)?;
    let Some(value) = fields.get(property) else {
        return Ok(false);
    };
    let matches = |value: &serde_json::Value| {
        value.as_str().map_or_else(
            || value.to_string().eq_ignore_ascii_case(expected),
            |value| value.eq_ignore_ascii_case(expected),
        )
    };
    Ok(if let Some(values) = value.as_array() {
        values.iter().any(matches)
    } else {
        matches(value)
    })
}

pub fn has_tag(source: &str, tag: &str) -> Result<bool> {
    let tag = tag.trim_start_matches('#');
    if tag.is_empty() {
        bail!("tag cannot be empty");
    }
    if matches_property(source, "tags", tag)?
        || matches_property(source, "tags", &format!("#{tag}"))?
    {
        return Ok(true);
    }
    let mut literal = false;
    for event in Parser::new_ext(source, markdown_options()) {
        match event {
            Event::Start(Tag::CodeBlock(_) | Tag::MetadataBlock(_)) => literal = true,
            Event::End(TagEnd::CodeBlock | TagEnd::MetadataBlock(_)) => literal = false,
            Event::Text(text)
                if !literal
                    && text
                        .split_whitespace()
                        .filter_map(|word| {
                            word.trim_start_matches(['(', '[', '{']).strip_prefix('#')
                        })
                        .any(|word| {
                            word.trim_end_matches(['.', ',', ';', ':', '!', '?', ')', ']', '}'])
                                .eq_ignore_ascii_case(tag)
                        }) =>
            {
                return Ok(true);
            }
            _ => (),
        }
    }
    Ok(false)
}
