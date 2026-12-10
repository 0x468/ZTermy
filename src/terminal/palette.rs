use alacritty_terminal::{
    term::color::Colors,
    vte::ansi::{Color, NamedColor, Rgb},
};

const ANSI: [u32; 16] = [
    0x252c35, 0xf18083, 0x87c996, 0xe8c378, 0x83acf3, 0xc5a1e5, 0x72c5cd, 0xd2d9e2, 0x778494,
    0xff9e9f, 0xa5dfb1, 0xf6d99e, 0xa7c6ff, 0xdeb9ff, 0x9edfe4, 0xf3f5f8,
];

pub fn default_rgb(index: usize) -> Rgb {
    let value = match index {
        0..16 => ANSI[index],
        16..232 => {
            let i = index as u32 - 16;
            let ramp = [0, 95, 135, 175, 215, 255];
            let level = |n: u32| ramp[n as usize];
            level(i / 36) << 16 | level(i / 6 % 6) << 8 | level(i % 6)
        }
        232..256 => ((index as u32 - 232) * 10 + 8) * 0x010101,
        256 => 0xd2d9e2,
        257 => 0x171c23,
        258 => 0xb8cfff,
        259..267 => {
            let base = ANSI[index - 259];
            ((base >> 1) & 0x7f7f7f) + ((base >> 2) & 0x3f3f3f)
        }
        267 => 0xf3f5f8,
        268 => 0x9ca6b1,
        _ => 0xd2d9e2,
    };
    Rgb {
        r: (value >> 16) as u8,
        g: (value >> 8) as u8,
        b: value as u8,
    }
}

pub fn resolve(color: Color, overrides: &Colors) -> Rgb {
    let index = match color {
        Color::Spec(rgb) => return rgb,
        Color::Named(name) => name as usize,
        Color::Indexed(index) => index.into(),
    };
    overrides[index].unwrap_or_else(|| default_rgb(index))
}

pub fn background(overrides: &Colors) -> Rgb {
    resolve(Color::Named(NamedColor::Background), overrides)
}
