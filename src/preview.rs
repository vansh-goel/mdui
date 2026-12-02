//! Decode local image attachments and display two pixels per terminal cell.

use std::path::Path;

use anyhow::Result;
use crossterm::style::Color;
use image::{DynamicImage, ImageReader, Limits, Rgba, imageops::FilterType};

use crate::render::{Line, Span, Style};

pub fn open(path: &Path) -> Result<Option<DynamicImage>> {
    let mut reader = ImageReader::open(path)?.with_guessed_format()?;
    if !matches!(
        reader.format(),
        Some(
            image::ImageFormat::Png
                | image::ImageFormat::Jpeg
                | image::ImageFormat::Gif
                | image::ImageFormat::WebP
        )
    ) {
        return Ok(None);
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(96 * 1024 * 1024);
    reader.limits(limits);
    Ok(Some(reader.decode()?))
}

pub fn rows(
    image: &DynamicImage,
    width: u16,
    height: u16,
    background: Option<Color>,
    color: bool,
) -> Vec<Line> {
    if width == 0 || height == 0 {
        return Vec::new();
    }
    let pixels = image
        .resize(
            u32::from(width).min(image.width()),
            (u32::from(height) * 2).min(image.height()),
            FilterType::Triangle,
        )
        .to_rgba8();
    let background = match background {
        Some(Color::Rgb { r, g, b }) => [r, g, b],
        _ => [22, 22, 24],
    };
    (0..pixels.height())
        .step_by(2)
        .map(|y| {
            (0..pixels.width())
                .map(|x| {
                    let top = composite(*pixels.get_pixel(x, y), background);
                    let bottom = pixels
                        .get_pixel_checked(x, y + 1)
                        .map_or(background, |pixel| composite(*pixel, background));
                    if color {
                        let [r, g, b] = top;
                        let fg = Some(Color::Rgb { r, g, b });
                        let [r, g, b] = bottom;
                        let bg = Some(Color::Rgb { r, g, b });
                        Span::new(
                            "▀",
                            Style {
                                fg,
                                bg,
                                ..Style::default()
                            },
                        )
                    } else {
                        const RAMP: &[&str] = &[" ", "░", "▒", "▓", "█"];
                        let intensity: u16 = top.into_iter().chain(bottom).map(u16::from).sum();
                        Span::new(RAMP[usize::from(intensity) * 4 / 1530], Style::default())
                    }
                })
                .collect()
        })
        .collect()
}

fn composite(pixel: Rgba<u8>, background: [u8; 3]) -> [u8; 3] {
    let alpha = u16::from(pixel[3]);
    std::array::from_fn(|index| {
        ((u16::from(pixel[index]) * alpha + u16::from(background[index]) * (255 - alpha)) / 255)
            as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_pairs_rows_and_blends_transparent_pixels() {
        let image = DynamicImage::ImageRgba8(image::RgbaImage::from_fn(2, 2, |x, y| {
            if x == 0 && y == 0 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([255, 255, 255, 0])
            }
        }));
        let bg = Color::Rgb { r: 3, g: 4, b: 5 };
        let lines = rows(&image, 2, 1, Some(bg), true);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].len(), 2);
        assert_eq!(
            lines[0][0].style.fg,
            Some(Color::Rgb { r: 255, g: 0, b: 0 })
        );
        assert_eq!(lines[0][0].style.bg, Some(bg));
        assert_eq!(lines[0][1].style.fg, Some(bg));
        assert_eq!(rows(&image, 2, 1, Some(bg), false)[0][0].style.fg, None);
    }
}
