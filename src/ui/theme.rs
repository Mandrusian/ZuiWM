use crate::config::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Color(pub u8, pub u8, pub u8);

#[derive(Debug, Clone, Copy)]
pub struct Palette {
    pub desktop: Color,
    pub bg: Color,
    pub raised: Color,
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub danger: Color,
}

/// The window buttons look the same in both themes.
pub const MINIMIZE: Color = Color(244, 191, 79);
pub const MAXIMIZE: Color = Color(97, 197, 84);

impl Palette {
    pub fn for_theme(theme: Theme) -> Palette {
        match theme {
            Theme::Dark => Palette {
                desktop: Color(36, 46, 58), bg: Color(30, 33, 41), raised: Color(46, 50, 61), text: Color(232, 234, 240),
                muted: Color(139, 144, 158), accent: Color(230, 160, 94), danger: Color(237, 106, 94),
            },
            Theme::Light => Palette {
                desktop: Color(188, 204, 218), bg: Color(246, 247, 249), raised: Color(228, 232, 237), text: Color(28, 32, 38),
                muted: Color(110, 118, 128), accent: Color(184, 108, 40), danger: Color(222, 82, 70),
            },
        }
    }
}
