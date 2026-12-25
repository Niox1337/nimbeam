use cpui::Color;
use std::collections::HashMap;
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Tone {
    pub slot: usize,
}
pub const PAPER: Tone = Tone { slot: 0 };
pub const MIST: Tone = Tone { slot: 1 };
pub const HOVER: Tone = Tone { slot: 2 };
pub const LINE: Tone = Tone { slot: 3 };
pub const OFF: Tone = Tone { slot: 4 };
pub const INK: Tone = Tone { slot: 5 };
pub const INK_HOVER: Tone = Tone { slot: 6 };
pub const SOFT: Tone = Tone { slot: 7 };
pub const FAINT: Tone = Tone { slot: 8 };
pub const ACCENT: Tone = Tone { slot: 9 };
pub const BYPASS: Tone = Tone { slot: 10 };
pub const FAULT: Tone = Tone { slot: 11 };
pub const DONE: Tone = Tone { slot: 12 };
pub const WAIT: Tone = Tone { slot: 13 };
pub const ADDED: Tone = Tone { slot: 14 };
pub const REMOVED: Tone = Tone { slot: 15 };
pub const TYPE_NAME: Tone = Tone { slot: 16 };
pub const CALL: Tone = Tone { slot: 17 };
pub const KEYWORD: Tone = Tone { slot: 18 };
pub const LITERAL: Tone = Tone { slot: 19 };
pub const NUMBER: Tone = Tone { slot: 20 };
pub const KNOB: Tone = Tone { slot: 21 };
pub const SHADES: [Tone; 8] = [
    Tone { slot: 22 },
    Tone { slot: 23 },
    Tone { slot: 24 },
    Tone { slot: 25 },
    Tone { slot: 26 },
    Tone { slot: 27 },
    Tone { slot: 28 },
    Tone { slot: 29 },
];
pub const COLOR_NAMES: [&str; 30] = [
    "background",
    "sidebar",
    "hover",
    "line",
    "switch_off",
    "text",
    "text_hover",
    "text_soft",
    "text_faint",
    "accent",
    "bypass",
    "danger",
    "success",
    "warning",
    "added",
    "removed",
    "syntax_type",
    "syntax_call",
    "syntax_keyword",
    "syntax_literal",
    "syntax_number",
    "switch_knob",
    "shade_1",
    "shade_2",
    "shade_3",
    "shade_4",
    "shade_5",
    "shade_6",
    "shade_7",
    "shade_8",
];
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub rgba: [u32; 30],
}
#[derive(Debug)]
pub struct Swatch {
    pub name: std::borrow::Cow<'static, str>,
    pub light: Palette,
    pub dark: Palette,
}
pub const THEMES: [Swatch; 7] = [
    Swatch {
        name: std::borrow::Cow::Borrowed("Nimbeam"),
        light: Palette {
            rgba: [
                0xffffffff, 0xf7f8faff, 0xeef0f4ff, 0xe6e8edff, 0xcdd1d9ff, 0x15171cff, 0x2c303aff,
                0x535a68ff, 0x606775ff, 0x205bd5ff, 0xd55800ff, 0xbb3228ff, 0x19744cff, 0x905a10ff,
                0xedf8f1ff, 0xfdf0eeff, 0x315e82ff, 0x84466aff, 0x785798ff, 0x27735eff, 0x985622ff,
                0xffffffff, 0x465263ff, 0x566274ff, 0x657184ff, 0x748195ff, 0x8491a4ff, 0x94a0b0ff,
                0xa3adbcff, 0xb2bbc8ff,
            ],
        },
        dark: Palette {
            rgba: [
                0x17191eff, 0x1f2228ff, 0x292d35ff, 0x30343dff, 0x474d59ff, 0xe6e8ecff, 0xc8ccd5ff,
                0xa3aab7ff, 0x959eaeff, 0x6d9bffff, 0xff932eff, 0xf27d70ff, 0x4fc48cff, 0xe6a94cff,
                0x17281fff, 0x2e1d1dff, 0x97c4e2ff, 0xe1aaccff, 0xc4a6e2ff, 0x8ccbb6ff, 0xe3b48aff,
                0xffffffff, 0xcad3dfff, 0xbac4d2ff, 0xaab5c4ff, 0x9aa6b7ff, 0x8a97a9ff, 0x7a8698ff,
                0x6a7687ff, 0x5a6677ff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("Paper"),
        light: Palette {
            rgba: [
                0xfffaf0ff, 0xf7efdfff, 0xf0e5d0ff, 0xdfcfb7ff, 0xcab99eff, 0x372b23ff, 0x523e30ff,
                0x675244ff, 0x786653ff, 0x964524ff, 0xd55800ff, 0xb32b32ff, 0x356538ff, 0x875813ff,
                0xe9f2dfff, 0xfbe5dbff, 0x315c70ff, 0x973e57ff, 0x764577ff, 0x416832ff, 0x9b4b1fff,
                0xffffffff, 0x675244ff, 0x725d4eff, 0x7d6958ff, 0x887462ff, 0x93806cff, 0x9e8b76ff,
                0xa99780ff, 0xb4a28aff,
            ],
        },
        dark: Palette {
            rgba: [
                0x211c18ff, 0x2b241fff, 0x392f28ff, 0x483b30ff, 0x685443ff, 0xf7ead5ff, 0xe9d5b6ff,
                0xcfbca1ff, 0xb39f86ff, 0xf1a16cff, 0xff932eff, 0xff9388ff, 0xa5cf8bff, 0xeac16aff,
                0x293521ff, 0x422725ff, 0x92c6dcff, 0xf4a4b5ff, 0xd9aae5ff, 0xb0d694ff, 0xf0ba80ff,
                0xffffffff, 0xcfbca1ff, 0xc4b097ff, 0xb8a58cff, 0xad9982ff, 0xa18e77ff, 0x96826dff,
                0x8a7762ff, 0x7f6b58ff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("High Contrast"),
        light: Palette {
            rgba: [
                0xffffffff, 0xf5f5f5ff, 0xe0ecffff, 0x545454ff, 0x707070ff, 0x000000ff, 0x222222ff,
                0x252525ff, 0x404040ff, 0x0031acff, 0xd55800ff, 0xa00016ff, 0x005421ff, 0x703700ff,
                0xd6ffdfff, 0xffe0dfff, 0x003391ff, 0x970049ff, 0x5100a8ff, 0x005421ff, 0x882800ff,
                0xffffffff, 0x252525ff, 0x2d2d2dff, 0x363636ff, 0x3e3e3eff, 0x464646ff, 0x4f4f4fff,
                0x575757ff, 0x5f5f5fff,
            ],
        },
        dark: Palette {
            rgba: [
                0x000000ff, 0x0c0c0cff, 0x212c39ff, 0xa0a0a0ff, 0x777777ff, 0xffffffff, 0xe5e5e5ff,
                0xe3e3e3ff, 0xccccccff, 0x69dcffff, 0xff932eff, 0xff8594ff, 0x66ff9cff, 0xffdf55ff,
                0x002b11ff, 0x370810ff, 0x8ae4ffff, 0xff9dd9ff, 0xe8b4ffff, 0x7affb4ff, 0xffd085ff,
                0xffffffff, 0xe3e3e3ff, 0xd7d7d7ff, 0xcbcbcbff, 0xbfbfbfff, 0xb3b3b3ff, 0xa7a7a7ff,
                0x9b9b9bff, 0x8f8f8fff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("Nord"),
        light: Palette {
            rgba: [
                0xeceff4ff, 0xe5e9f0ff, 0xd8dee9ff, 0xb8c2d4ff, 0x99a9beff, 0x2e3440ff, 0x3b4252ff,
                0x434c5eff, 0x526078ff, 0x395d8cff, 0xd55800ff, 0x9f3546ff, 0x456132ff, 0x845124ff,
                0xd9e9dcff, 0xf3dfe4ff, 0x346272ff, 0x80476cff, 0x594e85ff, 0x386253ff, 0x884628ff,
                0xffffffff, 0x434c5eff, 0x4d5669ff, 0x566173ff, 0x606b7eff, 0x697589ff, 0x738093ff,
                0x7c8a9eff, 0x8694a9ff,
            ],
        },
        dark: Palette {
            rgba: [
                0x2e3440ff, 0x343b49ff, 0x3b4252ff, 0x4c566aff, 0x606d83ff, 0xeceff4ff, 0xe5e9f0ff,
                0xd8dee9ff, 0xa7b4c9ff, 0x88c0d0ff, 0xff932eff, 0xe48391ff, 0xa3be8cff, 0xebcb8bff,
                0x313f3bff, 0x493641ff, 0x8fbcbbff, 0x88c0d0ff, 0xb48eadff, 0xa3be8cff, 0xd9a187ff,
                0xffffffff, 0xd8dee9ff, 0xcbd1deff, 0xbdc5d2ff, 0xb0b8c7ff, 0xa3acbcff, 0x959fb0ff,
                0x8893a5ff, 0x7b869aff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("Gruvbox"),
        light: Palette {
            rgba: [
                0xfbf1c7ff, 0xf2e5bcff, 0xebdbb2ff, 0xd5c4a1ff, 0xbdae93ff, 0x3c3836ff, 0x504945ff,
                0x665c54ff, 0x766455ff, 0x076678ff, 0xd55800ff, 0x9d0006ff, 0x5c650bff, 0x8b4b00ff,
                0xe5ebbcff, 0xf8dac0ff, 0x076678ff, 0x8f3f71ff, 0x9d0006ff, 0x536018ff, 0x984400ff,
                0xffffffff, 0x665c54ff, 0x70655bff, 0x796e62ff, 0x837769ff, 0x8d8070ff, 0x968a77ff,
                0xa0937eff, 0xaa9c85ff,
            ],
        },
        dark: Palette {
            rgba: [
                0x282828ff, 0x32302fff, 0x3c3836ff, 0x504945ff, 0x665c54ff, 0xebdbb2ff, 0xd5c4a1ff,
                0xbdae93ff, 0xa89984ff, 0x83a598ff, 0xff932eff, 0xfb7166ff, 0xb8bb26ff, 0xfabd2fff,
                0x333a24ff, 0x472e27ff, 0x8ec07cff, 0xfabd2fff, 0xfb8070ff, 0xb8bb26ff, 0xd3869bff,
                0xffffffff, 0xbdae93ff, 0xb3a58cff, 0xaa9c85ff, 0xa0937eff, 0x968a77ff, 0x8d8070ff,
                0x837769ff, 0x796e62ff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("Solarized"),
        light: Palette {
            rgba: [
                0xfdf6e3ff, 0xeee8d5ff, 0xe4dfccff, 0xd3ccb8ff, 0xb2b1a1ff, 0x073642ff, 0x244951ff,
                0x52676cff, 0x62777aff, 0x17679bff, 0xd55800ff, 0xb3342dff, 0x596900ff, 0x865d00ff,
                0xe5edceff, 0xf7dfceff, 0x136998ff, 0x995182ff, 0x565b9bff, 0x126f66ff, 0xa74420ff,
                0xffffffff, 0x52676cff, 0x5d6f72ff, 0x677778ff, 0x72807eff, 0x7d8884ff, 0x879089ff,
                0x92988fff, 0x9da195ff,
            ],
        },
        dark: Palette {
            rgba: [
                0x002b36ff, 0x073642ff, 0x123f4bff, 0x27515aff, 0x42636aff, 0xeee8d5ff, 0xd5dfd9ff,
                0xa3b6b6ff, 0x93a1a1ff, 0x4ba3dfff, 0xff932eff, 0xff7971ff, 0xb2c63cff, 0xe3b448ff,
                0x103f36ff, 0x402e32ff, 0x62b4ebff, 0xe982b4ff, 0x989ee9ff, 0x50c7b7ff, 0xf58c5cff,
                0xffffffff, 0xa3b6b6ff, 0x98adaeff, 0x8da4a5ff, 0x839a9dff, 0x789194ff, 0x6d888cff,
                0x627f83ff, 0x58757bff,
            ],
        },
    },
    Swatch {
        name: std::borrow::Cow::Borrowed("Catppuccin"),
        light: Palette {
            rgba: [
                0xeff1f5ff, 0xe6e9efff, 0xdce0e8ff, 0xccd0daff, 0xacb0beff, 0x4c4f69ff, 0x5c5f77ff,
                0x5c5f77ff, 0x6c6f85ff, 0x1855caff, 0xd55800ff, 0xd20f39ff, 0x297333ff, 0x925000ff,
                0xdceee0ff, 0xf6dfe6ff, 0x096389ff, 0x1855caff, 0x8234c9ff, 0x277337ff, 0xac470dff,
                0xffffffff, 0x5c5f77ff, 0x65687fff, 0x6e7187ff, 0x777a8fff, 0x808397ff, 0x888c9eff,
                0x9195a6ff, 0x9a9eaeff,
            ],
        },
        dark: Palette {
            rgba: [
                0x1e1e2eff, 0x181825ff, 0x313244ff, 0x45475aff, 0x585b70ff, 0xcdd6f4ff, 0xbac2deff,
                0xa6adc8ff, 0x9399b2ff, 0x89b4faff, 0xff932eff, 0xf38ba8ff, 0xa6e3a1ff, 0xf9e2afff,
                0x253934ff, 0x402736ff, 0x94e2d5ff, 0x89b4faff, 0xcba6f7ff, 0xa6e3a1ff, 0xfab387ff,
                0xffffffff, 0xa6adc8ff, 0x9da4beff, 0x959bb4ff, 0x8c92abff, 0x8389a1ff, 0x7b7f97ff,
                0x72768dff, 0x696d84ff,
            ],
        },
    },
];

pub fn hex_color(text: &str) -> Option<u32> {
    let digits = text.strip_prefix('#')?;
    if !matches!(digits.len(), 6 | 8) || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    Some(if digits.len() == 6 {
        value << 8 | 255
    } else {
        value
    })
}
pub fn colour(value: u32) -> Color {
    Color::hex(value >> 8).alpha((value & 255) as f32 / 255.)
}
impl Swatch {
    pub fn mode(&self, dark: bool) -> Palette {
        if dark { self.dark } else { self.light }
    }
}
pub fn palette(name: &str, dark: bool, own: &[Swatch]) -> Palette {
    THEMES
        .iter()
        .chain(own)
        .find(|t| t.name == name)
        .unwrap_or(&THEMES[0])
        .mode(dark)
}
impl Palette {
    pub fn override_colors(&mut self, values: &HashMap<String, String>) {
        for (slot, name) in COLOR_NAMES.iter().enumerate() {
            if let Some(value) = values.get(*name).and_then(|s| hex_color(s)) {
                self.rgba[slot] = value
            }
        }
    }
    fn read(&mut self, obj: &serde_json::Value) {
        for (slot, name) in COLOR_NAMES.iter().enumerate() {
            if let Some(value) = obj.get(*name).and_then(|v| v.as_str()).and_then(hex_color) {
                self.rgba[slot] = value
            }
        }
    }
}
pub fn theme_file(name: &str, text: &str) -> Option<Swatch> {
    let obj: serde_json::Value = serde_json::from_str(text).ok()?;
    let fields = obj.as_object()?;
    let base = fields
        .get("base")
        .and_then(|v| v.as_str())
        .unwrap_or("Nimbeam");
    let mode = |dark, which: &str| {
        let mut p = palette(base, dark, &[]);
        p.read(&obj);
        if let Some(sub) = fields.get(which) {
            p.read(sub)
        }
        p
    };
    Some(Swatch {
        name: name.to_owned().into(),
        light: mode(false, "light"),
        dark: mode(true, "dark"),
    })
}
