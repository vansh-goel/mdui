//! Color themes for the pager.
//!
//! A [`Theme`] maps every role `mdui` renders to a color. `bg`/`fg` of `None`
//! keep the terminal's own colors; concrete [`Color`]s (RGB) paint over them.
//! RGB colors need truecolor support — kitty, Alacritty, iTerm2, WezTerm and
//! most modern terminals handle it.

use crossterm::style::Color;

#[derive(Clone, Copy, Debug)]
pub struct Theme {
    pub name: &'static str,
    /// Screen background; `None` keeps the terminal's own.
    pub bg: Option<Color>,
    /// Default text color; `None` keeps the terminal's own.
    pub fg: Option<Color>,
    pub h1: Color,
    pub h2: Color,
    pub h3: Color,
    pub h4: Color,
    pub h5: Color,
    pub h6: Color,
    /// Inline code.
    pub code: Color,
    /// Fenced code block text.
    pub code_block: Color,
    pub syntax_theme: &'static str,
    pub link: Color,
    /// Block-quote bars.
    pub quote: Color,
    /// Table borders, code fences.
    pub border: Color,
    /// List bullets and line prefixes.
    pub marker: Color,
    /// Horizontal rules and dimmed front matter.
    pub rule: Color,
    pub task_done: Color,
    pub task_todo: Color,
    pub image: Color,
    /// Header/footer/popup background.
    pub bar_bg: Color,
    pub bar_fg: Color,
    /// Accent inside bars (title, selected item).
    pub bar_accent: Color,
}

/// The original look: terminal palette, no painted background.
pub const DEFAULT: Theme = Theme {
    name: "default",
    bg: None,
    fg: None,
    h1: Color::White,
    h2: Color::Cyan,
    h3: Color::Blue,
    h4: Color::Green,
    h5: Color::Yellow,
    h6: Color::DarkGrey,
    code: Color::AnsiValue(141),
    code_block: Color::AnsiValue(141),
    syntax_theme: "base16-ocean.dark",
    link: Color::Cyan,
    quote: Color::DarkGrey,
    border: Color::DarkGrey,
    marker: Color::DarkGrey,
    rule: Color::DarkGrey,
    task_done: Color::Green,
    task_todo: Color::DarkGrey,
    image: Color::Magenta,
    bar_bg: Color::DarkGrey,
    bar_fg: Color::White,
    bar_accent: Color::White,
};

/// ayu dark: dark background, light foreground, light borders.
pub const AYU: Theme = Theme {
    name: "ayu",
    bg: Some(Color::Rgb {
        r: 0x0B,
        g: 0x0E,
        b: 0x14,
    }),
    fg: Some(Color::Rgb {
        r: 0xBF,
        g: 0xBD,
        b: 0xB6,
    }),
    h1: Color::Rgb {
        r: 0xFF,
        g: 0xB4,
        b: 0x54,
    }, // #FFB454 orange-gold
    h2: Color::Rgb {
        r: 0xFF,
        g: 0x8F,
        b: 0x40,
    }, // #FF8F40 orange
    h3: Color::Rgb {
        r: 0x39,
        g: 0xBA,
        b: 0xE6,
    }, // #39BAE6 blue
    h4: Color::Rgb {
        r: 0xAA,
        g: 0xD9,
        b: 0x4C,
    }, // #AAD94C green
    h5: Color::Rgb {
        r: 0xD2,
        g: 0xA6,
        b: 0xFF,
    }, // #D2A6FF purple
    h6: Color::Rgb {
        r: 0x8A,
        g: 0x91,
        b: 0x99,
    }, // #8A9199 grey
    code: Color::Rgb {
        r: 0xD2,
        g: 0xA6,
        b: 0xFF,
    }, // #D2A6FF purple
    code_block: Color::Rgb {
        r: 0xAA,
        g: 0xD9,
        b: 0x4C,
    }, // #AAD94C green
    syntax_theme: "base16-ocean.dark",
    link: Color::Rgb {
        r: 0x39,
        g: 0xBA,
        b: 0xE6,
    }, // #39BAE6 blue
    quote: Color::Rgb {
        r: 0x8A,
        g: 0x91,
        b: 0x99,
    }, // #8A9199 light grey
    border: Color::Rgb {
        r: 0x8C,
        g: 0x94,
        b: 0x9E,
    }, // #8C949E light border
    rule: Color::Rgb {
        r: 0x3E,
        g: 0x4B,
        b: 0x59,
    }, // #3E4B59 subtle
    marker: Color::Rgb {
        r: 0xFF,
        g: 0xB4,
        b: 0x54,
    }, // #FFB454
    task_done: Color::Rgb {
        r: 0xAA,
        g: 0xD9,
        b: 0x4C,
    }, // #AAD94C
    task_todo: Color::Rgb {
        r: 0x6C,
        g: 0x73,
        b: 0x80,
    }, // #6C7380
    image: Color::Rgb {
        r: 0xD2,
        g: 0xA6,
        b: 0xFF,
    }, // #D2A6FF
    bar_bg: Color::Rgb {
        r: 0x1A,
        g: 0x1F,
        b: 0x29,
    }, // #1A1F29 panel
    bar_fg: Color::Rgb {
        r: 0xBF,
        g: 0xBD,
        b: 0xB6,
    },
    bar_accent: Color::Rgb {
        r: 0xFF,
        g: 0xB4,
        b: 0x54,
    }, // #FFB454
};

const fn rgb(hex: u32) -> Color {
    Color::Rgb {
        r: (hex >> 16) as u8,
        g: (hex >> 8) as u8,
        b: hex as u8,
    }
}

const NORD: Theme = Theme {
    name: "nord",
    bg: Some(rgb(0x2e3440)),
    fg: Some(rgb(0xe5e9f0)),
    h1: rgb(0x88c0d0),
    h2: rgb(0x8fbcbb),
    h3: rgb(0x81a1c1),
    h4: rgb(0xd8dee9),
    h5: rgb(0xd8dee9),
    h6: rgb(0xaab8cd),
    code: rgb(0xebcb8b),
    code_block: rgb(0xe5e9f0),
    syntax_theme: "base16-ocean.dark",
    link: rgb(0x88c0d0),
    quote: rgb(0x8797af),
    border: rgb(0x7c8da6),
    marker: rgb(0x8fbcbb),
    rule: rgb(0x8797af),
    task_done: rgb(0xa3be8c),
    task_todo: rgb(0xaab8cd),
    image: rgb(0xb48ead),
    bar_bg: rgb(0x3b4252),
    bar_fg: rgb(0xe5e9f0),
    bar_accent: rgb(0x88c0d0),
};

const MOCHA: Theme = Theme {
    name: "mocha",
    bg: Some(rgb(0x1e1e2e)),
    fg: Some(rgb(0xcdd6f4)),
    h1: rgb(0xcba6f7),
    h2: rgb(0xb4befe),
    h3: rgb(0x89b4fa),
    h4: rgb(0xcdd6f4),
    h5: rgb(0xcdd6f4),
    h6: rgb(0xa6adc8),
    code: rgb(0xfab387),
    code_block: rgb(0xcdd6f4),
    syntax_theme: "base16-ocean.dark",
    link: rgb(0x89b4fa),
    quote: rgb(0x9399b2),
    border: rgb(0x7f849c),
    marker: rgb(0xb4befe),
    rule: rgb(0x9399b2),
    task_done: rgb(0xa6e3a1),
    task_todo: rgb(0xa6adc8),
    image: rgb(0xf5c2e7),
    bar_bg: rgb(0x313244),
    bar_fg: rgb(0xcdd6f4),
    bar_accent: rgb(0xcba6f7),
};

const PAPER: Theme = Theme {
    name: "paper",
    bg: Some(rgb(0xfaf6ed)),
    fg: Some(rgb(0x302a24)),
    h1: rgb(0x683e29),
    h2: rgb(0x275c55),
    h3: rgb(0x4d5277),
    h4: rgb(0x302a24),
    h5: rgb(0x302a24),
    h6: rgb(0x63584d),
    code: rgb(0x763b57),
    code_block: rgb(0x302a24),
    syntax_theme: "InspiredGitHub",
    link: rgb(0x245976),
    quote: rgb(0x736354),
    border: rgb(0x8a7967),
    marker: rgb(0x683e29),
    rule: rgb(0x736354),
    task_done: rgb(0x36603a),
    task_todo: rgb(0x63584d),
    image: rgb(0x763b57),
    bar_bg: rgb(0xece3d3),
    bar_fg: rgb(0x302a24),
    bar_accent: rgb(0x683e29),
};

/// All built-in themes, in picker order.
pub const THEMES: &[Theme] = &[DEFAULT, AYU, NORD, MOCHA, PAPER];
