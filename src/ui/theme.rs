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

impl Palette {
    pub fn for_theme(theme: Theme) -> Palette {
        match theme {
            Theme::Dark => Palette {
                desktop: Color(36, 46, 58), bg: Color(24, 27, 31), raised: Color(40, 45, 52), text: Color(236, 239, 243),
                muted: Color(138, 147, 158), accent: Color(74, 163, 223), danger: Color(224, 94, 94),
            },
            Theme::Light => Palette {
                desktop: Color(188, 204, 218), bg: Color(246, 247, 249), raised: Color(228, 232, 237), text: Color(28, 32, 38),
                muted: Color(110, 118, 128), accent: Color(22, 120, 190), danger: Color(196, 58, 58),
            },
        }
    }
}
