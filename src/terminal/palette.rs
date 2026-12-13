use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, Rgb},
};

pub struct Palette {
    ansi: [u32; 16],
    foreground: u32,
    background: u32,
    cursor: u32,
    bright: u32,
    dim: u32,
}

pub static DARK: Palette = Palette {
    ansi: [
        0x252c35, 0xf18083, 0x87c996, 0xe8c378, 0x83acf3, 0xc5a1e5, 0x72c5cd, 0xd2d9e2, 0x778494,
        0xff9e9f, 0xa5dfb1, 0xf6d99e, 0xa7c6ff, 0xdeb9ff, 0x9edfe4, 0xf3f5f8,
    ],
    foreground: 0xd2d9e2,
    background: 0x171c23,
    cursor: 0xb8cfff,
    bright: 0xf3f5f8,
    dim: 0x9ca6b1,
};

pub static LIGHT: Palette = Palette {
    ansi: [
        0x141c28, 0xa82a36, 0x176037, 0x855907, 0x1e4f9a, 0x76368d, 0x00616d, 0xd4dce6, 0x5d6b7d,
        0xc82d41, 0x087649, 0x996300, 0x165fca, 0x9141b1, 0x007582, 0xf5f8fc,
    ],
    foreground: 0x192333,
    background: 0xfbfcfe,
    cursor: 0x1e508d,
    bright: 0x0e1622,
    dim: 0x59677a,
};

impl Palette {
    fn default_rgb(&self, index: usize) -> Rgb {
        let value = match index {
            0..16 => self.ansi[index],
            16..232 => {
                let i = index as u32 - 16;
                let ramp = [0, 95, 135, 175, 215, 255];
                let level = |n: u32| ramp[n as usize];
                level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
            }
            232..=255 => ((index as u32 - 232) * 10 + 8) * 0x010101,
            257 => self.background,
            258 => self.cursor,
            259..267 => {
                let base = self.ansi[index - 259];
                ((base >> 1) & 0x7f7f7f)
                    + ((base >> 2) & 0x3f3f3f)
                    + ((self.background >> 2) & 0x3f3f3f)
            }
            267 => self.bright,
            268 => self.dim,
            _ => self.foreground,
        };
        Rgb {
            r: (value >> 16) as u8,
            g: (value >> 8) as u8,
            b: value as u8,
        }
    }

    pub fn resolve(&self, color: Color, overrides: &Colors) -> Rgb {
        let index = match color {
            Color::Spec(rgb) => return rgb,
            Color::Named(name) => name as usize,
            Color::Indexed(index) => index.into(),
        };
        self.indexed(index, overrides)
    }

    pub(super) fn indexed(&self, index: usize, overrides: &Colors) -> Rgb {
        overrides[index].unwrap_or_else(|| self.default_rgb(index))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::terminal::{GridSize, Screen};

    #[test]
    fn osc_overrides_survive_an_appearance_change_and_reset_to_the_current_palette() {
        let mut screen = Screen::new(GridSize::new(12, 4));
        screen.feed(b"\x1b]4;1;#123456\x07\x1b]11;#654321\x07", |_| {});
        screen.palette = &LIGHT;
        let mut response = String::new();
        let query = b"\x1b]4;1;?\x07\x1b]11;?\x07";
        screen.feed(query, |data| response.push_str(&data));
        assert_eq!(
            response,
            "\x1b]4;1;rgb:1212/3434/5656\x07\x1b]11;rgb:6565/4343/2121\x07"
        );
        screen.feed(b"\x1b]104;1\x07\x1b]111\x07", |_| {});
        response.clear();
        screen.feed(query, |data| response.push_str(&data));
        assert_eq!(
            response,
            "\x1b]4;1;rgb:a8a8/2a2a/3636\x07\x1b]11;rgb:fbfb/fcfc/fefe\x07"
        );
    }
}
