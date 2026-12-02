//! In-document navigation over the visible text of rendered rows.

use std::ops::Range;

use crate::render::{Line, Span};

fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

pub fn matches(text: &str, query: &str) -> Vec<Range<usize>> {
    if query.is_empty() {
        return Vec::new();
    }
    let mut folded = String::new();
    let mut boundaries = vec![(0, 0)];
    for (offset, ch) in text.char_indices() {
        folded.extend(ch.to_lowercase());
        boundaries.push((folded.len(), offset + ch.len_utf8()));
    }
    folded
        .match_indices(&fold(query))
        .filter_map(|(start, hit)| {
            let end = start + hit.len();
            let start = boundaries
                .binary_search_by_key(&start, |pair| pair.0)
                .ok()?;
            let end = boundaries.binary_search_by_key(&end, |pair| pair.0).ok()?;
            Some(boundaries[start].1..boundaries[end].1)
        })
        .collect()
}

pub fn highlighted(line: &[Span], query: &str) -> Option<Line> {
    let text: String = line.iter().map(|span| span.text.as_str()).collect();
    let hits = matches(&text, query);
    if hits.is_empty() {
        return None;
    }
    let mut offset = 0;
    let mut painted = Vec::new();
    for span in line {
        let end = offset + span.text.len();
        let mut cursor = offset;
        for hit in hits
            .iter()
            .filter(|hit| hit.start < end && hit.end > offset)
        {
            let start = hit.start.max(offset);
            let stop = hit.end.min(end);
            if cursor < start {
                painted.push(Span::new(
                    &span.text[cursor - offset..start - offset],
                    span.style.clone(),
                ));
            }
            if start < stop {
                let mut style = span.style.clone();
                style.highlight = true;
                painted.push(Span::new(&span.text[start - offset..stop - offset], style));
            }
            cursor = stop;
        }
        if cursor < end {
            painted.push(Span::new(&span.text[cursor - offset..], span.style.clone()));
        }
        offset = end;
    }
    Some(painted)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::Style;

    #[test]
    fn highlights_unicode_matches_across_style_boundaries() {
        let lines = [
            Span::new("é ", Style::default()),
            Span::new(
                "Ca",
                Style {
                    bold: true,
                    ..Style::default()
                },
            ),
            Span::new("fé!", Style::default()),
        ];
        let line = highlighted(&lines, "CAFÉ").unwrap();
        let selected: String = line
            .iter()
            .filter(|span| span.style.highlight)
            .map(|span| span.text.as_str())
            .collect();
        assert_eq!(selected, "Café");
        assert!(
            line.iter()
                .any(|span| span.style.highlight && span.style.bold)
        );
        assert_eq!(matches("İ", "\u{307}"), Vec::<Range<usize>>::new());
    }
}
