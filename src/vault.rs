//! Index and resolve links in a folder of Markdown notes.

use std::{
    fs,
    path::{Component, Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use pulldown_cmark::{Event, LinkType, Options, Parser, Tag};

pub struct Vault {
    pub root: PathBuf,
    pub notes: Vec<PathBuf>,
}

pub struct Reference {
    pub destination: String,
    pub wiki: bool,
    pub link_type: LinkType,
    pub embed: bool,
}

pub fn markdown_options() -> Options {
    Options::ENABLE_TABLES
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_FOOTNOTES
        | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS
        | Options::ENABLE_PLUSES_DELIMITED_METADATA_BLOCKS
        | Options::ENABLE_WIKILINKS
}

pub fn is_note(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| matches!(ext.to_ascii_lowercase().as_str(), "md" | "markdown"))
}

impl Vault {
    pub fn scoped(root: &Path) -> Result<Self> {
        let root = root
            .canonicalize()
            .with_context(|| format!("opening {}", root.display()))?;
        if !root.is_dir() {
            bail!("{} is not a directory", root.display());
        }
        Ok(Self {
            root,
            notes: Vec::new(),
        })
    }

    pub fn open(root: &Path) -> Result<Self> {
        let mut vault = Self::scoped(root)?;
        collect(&vault.root, &vault.root, &mut vault.notes)?;
        vault.notes.sort();
        Ok(vault)
    }

    pub fn read(&self, note: &Path) -> Result<String> {
        let path = self.root.join(note);
        fs::read_to_string(&path).with_context(|| format!("reading {}", path.display()))
    }

    pub fn resolve(&self, origin: &Path, reference: &Reference) -> Option<&Path> {
        let target = reference.destination.split('#').next()?;
        if target.is_empty() || target.contains(':') {
            return None;
        }
        let decoded = percent_encoding::percent_decode_str(target)
            .decode_utf8()
            .ok()?;
        let target = Path::new(decoded.as_ref());
        let relative = origin.parent()?.join(target);
        if let Some(note) = self.find_path(&relative) {
            return Some(note);
        }
        if reference.wiki {
            self.find(target)
        } else {
            None
        }
    }

    pub fn find(&self, target: &Path) -> Option<&Path> {
        self.find_path(target).or_else(|| {
            if target.components().count() != 1 {
                return None;
            }
            let mut matches = self.notes.iter().filter(|note| {
                note.file_stem() == Some(target.as_os_str())
                    || note.file_name() == target.file_name()
            });
            matches
                .next()
                .filter(|_| matches.next().is_none())
                .map(PathBuf::as_path)
        })
    }

    fn find_path(&self, target: &Path) -> Option<&Path> {
        let target = normalize(target)?;
        self.notes
            .iter()
            .find(|note| {
                **note == target || (!is_note(&target) && note.with_extension("") == target)
            })
            .map(PathBuf::as_path)
    }

    pub fn expand_embeds(&self, origin: &Path, source: &str) -> String {
        let mut expanded = String::new();
        let mut cursor = 0;
        for (event, range) in Parser::new_ext(source, markdown_options()).into_offset_iter() {
            let Some(link) = reference(event).filter(|link| link.wiki && link.embed) else {
                continue;
            };
            let Some(note) = self.resolve(origin, &link).filter(|note| *note != origin) else {
                continue;
            };
            let start = source[..range.start]
                .rfind('\n')
                .map_or(0, |index| index + 1);
            let end = source[range.end..]
                .find('\n')
                .map_or(source.len(), |index| range.end + index);
            if start < cursor
                || !source[start..range.start].trim().is_empty()
                || !source[range.end..end].trim().is_empty()
            {
                continue;
            }
            let Ok(body) = self.read(note) else { continue };
            expanded.push_str(&source[cursor..start]);
            expanded.push_str("\n> **");
            expanded.push_str(&note.display().to_string().replace(['\n', '\r', '*'], " "));
            expanded.push_str("**\n>\n");
            for line in body.lines() {
                expanded.push_str("> ");
                expanded.push_str(line);
                expanded.push('\n');
            }
            expanded.push('\n');
            cursor = end;
        }
        expanded.push_str(&source[cursor..]);
        expanded
    }

    pub fn attachment(&self, origin: &Path, link: &Reference) -> Option<PathBuf> {
        let target = link.destination.split('#').next()?;
        if target.is_empty() || target.contains(':') {
            return None;
        }
        let decoded = percent_encoding::percent_decode_str(target)
            .decode_utf8()
            .ok()?;
        let target = Path::new(decoded.as_ref());
        let path = self
            .root
            .join(origin.parent()?)
            .join(target)
            .canonicalize()
            .ok()?;
        (path.starts_with(&self.root) && path.is_file() && !is_note(&path)).then_some(path)
    }

    pub fn search(&self, query: &str) -> Result<Vec<(PathBuf, usize, String)>> {
        if query.is_empty() {
            bail!("search query must not be empty");
        }
        let query = query.to_lowercase();
        let mut hits = Vec::new();
        for note in &self.notes {
            for (line, text) in self.read(note)?.lines().enumerate() {
                if text.to_lowercase().contains(&query) {
                    hits.push((note.clone(), line + 1, text.to_owned()));
                }
            }
        }
        Ok(hits)
    }

    pub fn graph(&self) -> Result<String> {
        use std::fmt::Write as _;

        let mut graph = String::from("flowchart TD\n");
        for (id, note) in self.notes.iter().enumerate() {
            let label = note
                .to_string_lossy()
                .replace('&', "&amp;")
                .replace('"', "&quot;")
                .replace(['<', '>', '\r', '\n'], " ");
            writeln!(graph, "    N{id}[\"{label}\"]")?;
            let mut targets: Vec<_> = references(&self.read(note)?)
                .iter()
                .filter_map(|link| self.resolve(note, link))
                .filter_map(|target| {
                    self.notes
                        .binary_search_by(|path| path.as_path().cmp(target))
                        .ok()
                })
                .collect();
            targets.sort_unstable();
            targets.dedup();
            for target in targets {
                writeln!(graph, "    N{id} --> N{target}")?;
            }
        }
        Ok(graph)
    }

    pub fn tree(&self) -> Vec<String> {
        let mut rows = Vec::new();
        let mut previous = Vec::new();
        for note in &self.notes {
            let dirs: Vec<_> = note
                .parent()
                .into_iter()
                .flat_map(Path::components)
                .collect();
            let common = previous
                .iter()
                .zip(&dirs)
                .take_while(|(a, b)| a == b)
                .count();
            for (index, folder) in dirs.iter().enumerate().skip(common) {
                rows.push(format!(
                    "{}{}/",
                    "  ".repeat(index),
                    folder.as_os_str().to_string_lossy()
                ));
            }
            if let Some(file) = note.file_name() {
                rows.push(format!(
                    "{}{}",
                    "  ".repeat(dirs.len()),
                    file.to_string_lossy()
                ));
            }
            previous = dirs;
        }
        rows
    }

    pub fn backlinks(&self, target: &Path) -> Result<Vec<PathBuf>> {
        let mut hits = Vec::new();
        for note in &self.notes {
            if references(&self.read(note)?)
                .iter()
                .any(|link| self.resolve(note, link) == Some(target))
            {
                hits.push(note.clone());
            }
        }
        Ok(hits)
    }

    pub fn note(&self, target: &Path) -> Result<&Path> {
        self.find(target)
            .with_context(|| format!("note missing or ambiguous: {}", target.display()))
    }

    pub fn create(&self, note: &Path, source: &str) -> Result<()> {
        let path = self.destination(note)?;
        let mut file = fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .with_context(|| format!("creating {}", path.display()))?;
        std::io::Write::write_all(&mut file, source.as_bytes())?;
        Ok(())
    }

    pub fn destination(&self, destination: &Path) -> Result<PathBuf> {
        let relative = normalize(destination)
            .filter(|p| is_note(p))
            .context("expected a Markdown path inside the workspace")?;
        let parent = self
            .root
            .join(relative.parent().unwrap_or(Path::new("")))
            .canonicalize()?;
        if !parent.starts_with(&self.root) {
            bail!("destination escapes the workspace");
        }
        Ok(parent.join(relative.file_name().context("missing filename")?))
    }
}

pub fn reference(event: Event<'_>) -> Option<Reference> {
    let (link_type, dest, image) = match event {
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            ..
        }) => (link_type, dest_url, false),
        Event::Start(Tag::Image {
            link_type,
            dest_url,
            ..
        }) => (link_type, dest_url, true),
        _ => return None,
    };
    let wiki = matches!(link_type, LinkType::WikiLink { .. });
    Some(Reference {
        destination: dest.into_string(),
        wiki,
        link_type,
        embed: image,
    })
}

pub fn references(source: &str) -> Vec<Reference> {
    Parser::new_ext(source, markdown_options())
        .filter_map(reference)
        .collect()
}

pub fn normalize(path: &Path) -> Option<PathBuf> {
    let mut result = PathBuf::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => result.push(name),
            Component::CurDir => (),
            Component::ParentDir if result.pop() => (),
            _ => return None,
        }
    }
    Some(result)
}

fn collect(root: &Path, folder: &Path, notes: &mut Vec<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(folder).with_context(|| format!("listing {}", folder.display()))? {
        let entry = entry?;
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        let kind = entry.file_type()?;
        if kind.is_dir() {
            collect(root, &entry.path(), notes)?;
        } else if kind.is_file() && is_note(&entry.path()) {
            notes.push(entry.path().strip_prefix(root)?.to_owned());
        }
    }
    Ok(())
}
