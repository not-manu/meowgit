use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier};

use crate::theme::*;

pub const DEFAULT: &str = "flexoki-dark";
const TERMINAL: &str = "terminal";
const PICTURE: char = '\u{10EEEE}';
const UNSET: u32 = u32::MAX;
const BRANDS: [Color; 5] = [BLUE, CYAN, PURPLE, MAGENTA, ORANGE];

struct Palette {
    name: &'static str,
    column: u32,
    panel: u32,
    text: u32,
    muted: u32,
    faint: u32,
    red: u32,
    orange: u32,
    yellow: u32,
    green: u32,
    cyan: u32,
    blue: u32,
    purple: u32,
    magenta: u32,
    code: Code<u32>,
}

#[derive(Clone, Copy)]
struct Code<T> {
    keyword: T,
    string: T,
    function: T,
    kind: T,
    number: T,
    property: T,
    operator: T,
    builtin: T,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    color: Color,
    text: Option<Color>,
    style: Modifier,
}

#[derive(Default)]
pub struct Theme {
    inks: Vec<(u32, Look)>,
    code: Vec<(u32, Look)>,
    fills: Vec<(u32, Look)>,
    flat_popups: bool,
    pub cursor: Option<Color>,
}

pub fn all() -> impl Iterator<Item = (&'static str, &'static str)> {
    let kind = |p: &Palette| if p.light() { "light" } else { "dark" };
    [(DEFAULT, "dark")].into_iter().chain(PALETTES.iter().map(move |p| (p.name, kind(p)))).chain([(TERMINAL, "ansi")])
}

impl Theme {
    pub fn named(name: &str) -> Theme {
        match PALETTES.iter().find(|p| p.name == name) {
            Some(palette) => palette.theme(),
            None if name == TERMINAL => terminal(),
            None => Theme::default(),
        }
    }

    pub fn paint(&self, buf: &mut Buffer, popup: Option<Rect>) {
        if self.inks.is_empty() {
            return;
        }
        if let Some(popup) = popup.filter(|_| self.flat_popups) {
            for at in popup.intersection(buf.area).positions() {
                let cell = &mut buf[at];
                cell.bg = if cell.bg == UI { PANEL } else { cell.bg };
            }
        }
        let mut fill = (Color::Reset, find(&self.fills, Color::Reset));
        let mut ink = ((Color::Reset, false), self.ink(Color::Reset, false));
        for cell in &mut buf.content {
            if cell.bg != fill.0 {
                fill = (cell.bg, find(&self.fills, cell.bg));
            }
            cell.bg = fill.1.color;
            if cell.symbol().starts_with(PICTURE) {
                continue;
            }
            let key = (cell.fg, cell.modifier.contains(CODE));
            if key != ink.0 {
                ink = (key, self.ink(key.0, key.1));
            }
            cell.modifier.remove(CODE);
            cell.modifier.insert(fill.1.style);
            match fill.1.text {
                Some(text) => cell.fg = text,
                None => {
                    cell.fg = ink.1.color;
                    cell.modifier.insert(ink.1.style);
                }
            }
        }
    }

    pub fn flash(&self, buf: &mut Buffer, area: Rect, percent: u32) {
        let orange = self.ink(ORANGE, false).color;
        for at in area.intersection(buf.area).positions() {
            let cell = &mut buf[at];
            match (cell.bg, orange) {
                (Color::Rgb(..), Color::Rgb(..)) => cell.bg = Color::from_u32(mix(rgb(cell.bg), rgb(orange), percent)),
                _ if percent > 0 => cell.modifier.insert(Modifier::REVERSED),
                _ => {}
            }
        }
    }

    fn ink(&self, color: Color, code: bool) -> Look {
        match code.then(|| lookup(&self.code, color)).flatten() {
            Some(look) => look,
            None => find(&self.inks, color),
        }
    }
}

fn find(table: &[(u32, Look)], color: Color) -> Look {
    lookup(table, color).unwrap_or(plain(color))
}

fn lookup(table: &[(u32, Look)], color: Color) -> Option<Look> {
    let key = match color {
        Color::Reset => UNSET,
        Color::Rgb(..) => rgb(color),
        _ => return None,
    };
    table.binary_search_by_key(&key, |(k, _)| *k).ok().map(|i| table[i].1)
}

fn plain(color: Color) -> Look {
    Look { color, text: None, style: Modifier::empty() }
}

fn table(looks: Vec<(Color, Look)>) -> Vec<(u32, Look)> {
    let mut table: Vec<(u32, Look)> = looks.into_iter().map(|(role, look)| (if role == Color::Reset { UNSET } else { rgb(role) }, look)).collect();
    table.sort_by_key(|(key, _)| *key);
    table.dedup_by_key(|(key, _)| *key);
    table
}

fn code_table<T>(code: Code<T>, comment: T, look: impl Fn(T) -> Look) -> Vec<(u32, Look)> {
    let roles = [
        (GREEN, code.keyword),
        (CYAN, code.string),
        (ORANGE, code.function),
        (YELLOW, code.kind),
        (PURPLE, code.number),
        (BLUE, code.property),
        (RED, code.operator),
        (MAGENTA, code.builtin),
        (TX3, comment),
    ];
    table(roles.into_iter().map(|(role, color)| (role, look(color))).collect())
}

impl Palette {
    fn light(&self) -> bool {
        luminance(self.panel) > luminance(self.text)
    }

    fn theme(&self) -> Theme {
        let pick = |dark: u32, light: u32| if self.light() { light } else { dark };
        let raised = |dark, light| mix(self.column, pick(brightest(self.panel), self.text), pick(dark, light));
        let tinted = |color, dark, light| mix(self.panel, color, pick(dark, light));
        let (ui_faint, ui, ui_2) = (raised(7, 5), raised(14, 10), raised(20, 17));
        let (add, del) = (tinted(self.green, 10, 15), tinted(self.red, 11, 13));
        let (add_word, del_word) = (tinted(self.green, 22, 30), tinted(self.red, 25, 24));
        let base = [self.column, self.panel].map(luminance);
        let raised = [self.column, self.panel, ui_faint, ui].map(luminance);
        let diff = [self.panel, add, del, add_word, del_word].map(luminance);
        let accents = [self.column, self.panel, ui, add, del].map(luminance);
        let vivid = |color, on: &[f32], ratio| readable(color, pick(0xFFFFFF, 0x000000), on, ratio);
        let accent = |color| vivid(color, &accents, 3.0);
        let [red, orange, yellow, green, cyan, blue, purple, magenta] =
            [self.red, self.orange, self.yellow, self.green, self.cyan, self.blue, self.purple, self.magenta].map(accent);
        let softer = |color| accent(mix(color, self.text, 45));
        let cyan = if self.cyan == self.blue { softer(cyan) } else { cyan };
        let magenta = if self.magenta == self.purple { softer(magenta) } else { magenta };
        let muted = [(&base[..], 4.5), (&raised, 4.0), (&diff, 3.0)].into_iter().fold(self.muted, |color, (on, ratio)| readable(color, self.text, on, ratio));
        let faint = readable(self.faint, self.text, &base, 2.6);
        let on_block = pick(self.column, self.panel);
        let solid = [luminance(on_block)];
        let paper = pick(mix(self.text, 0xFFFFFF, 60), self.panel);
        let button = |color| pick(mix(self.panel, color, 38), vivid(color, &solid, 4.5));
        let tag_bg = tinted(purple, 20, 16);

        let roles = [
            (BLACK, self.column),
            (PANEL, self.panel),
            (TX, self.text),
            (TX2, muted),
            (TX3, faint),
            (CYAN, cyan),
            (PURPLE, purple),
            (MAGENTA, magenta),
            (GREY, mix(faint, muted, 50)),
            (UI, ui),
            (UI_FAINT, ui_faint),
            (BLUE, blue),
            (GREEN, green),
            (YELLOW, yellow),
            (RED, red),
            (ORANGE, orange),
            (BLUE_DARK, mix(blue, self.panel, 25)),
            (ADD_BG, add),
            (DEL_BG, del),
            (ADD_WORD_BG, add_word),
            (DEL_WORD_BG, del_word),
            (ADD_BAR, tinted(self.green, 35, 45)),
            (DEL_BAR, tinted(self.red, 35, 45)),
            (TAG, vivid(softer(purple), &[luminance(tag_bg)], 4.5)),
            (TAG_BG, tag_bg),
            (PAPER, paper),
            (UI_2, ui_2),
            (BUTTON, button(blue)),
            (BUTTON_OFF, tinted(blue, 20, 18)),
            (BUTTON_DANGER, button(red)),
        ];
        let look = |color| plain(Color::from_u32(color));
        let brands = [blue, cyan, purple, magenta, orange];
        let brand = |color| (color, look(accent(mix(rgb(color), brands[nearest_brand(color)], 50))));
        let lanes = (0..BRANDS.len()).map(|i| (lane_color(i + BRANDS.len()), look(softer(brands[i]))));
        let mut fills: Vec<(Color, Look)> = roles.iter().map(|&(role, color)| (role, look(color))).collect();
        let mut inks = vec![(BLACK, look(on_block)), (Color::Reset, look(self.text))];
        inks.extend(fills.iter().copied().chain(lanes).chain(extension_colors().map(brand)));
        fills.push((Color::Reset, look(self.panel)));
        let on_diff = |color| look(vivid(color, &diff, 3.0));
        Theme { inks: table(inks), code: code_table(self.code, muted, on_diff), fills: table(fills), flat_popups: false, cursor: Some(Color::from_u32(self.text)) }
    }
}

fn terminal() -> Theme {
    let ink = |role, color| (role, plain(color));
    let dim = |role, color| (role, Look { style: Modifier::DIM, ..plain(color) });
    let block = |role, color| (role, Look { color: Color::Reset, text: Some(color), style: Modifier::REVERSED });
    let brands = [Color::Blue, Color::Cyan, Color::LightBlue, Color::Magenta, Color::LightMagenta];
    let roles = [(RED, Color::Red), (GREEN, Color::Green), (YELLOW, Color::Yellow), (BLUE, Color::Blue), (PURPLE, Color::LightBlue), (TX, Color::Reset)];
    let mut inks: Vec<(Color, Look)> = roles.into_iter().chain(BRANDS.into_iter().zip(brands)).map(|(role, color)| ink(role, color)).collect();
    inks.extend([TX2, TX3, GREY, UI, UI_2].map(|role| dim(role, Color::Reset)));
    inks.extend([ADD_BAR, ADD_WORD_BG].map(|role| dim(role, Color::Green)));
    inks.extend([DEL_BAR, DEL_WORD_BG].map(|role| dim(role, Color::Red)));
    inks.extend([ink(PAPER, Color::Reset), ink(BLUE_DARK, Color::Blue), ink(Color::Reset, Color::Reset)]);
    inks.extend((0..BRANDS.len()).map(|i| ink(lane_color(i + BRANDS.len()), brands[i])));
    inks.extend(extension_colors().map(|color| ink(color, brands[nearest_brand(color)])));
    let mut fills: Vec<(Color, Look)> = [BLACK, PANEL, BUTTON_OFF].map(|role| ink(role, Color::Reset)).to_vec();
    fills.extend(roles.map(|(role, color)| block(role, color)));
    fills.extend([block(UI, Color::Reset), block(UI_2, Color::Reset), block(TAG_BG, Color::Magenta)]);
    fills.extend([block(BUTTON, Color::Blue), block(BUTTON_DANGER, Color::Red), block(ADD_WORD_BG, Color::Green), block(DEL_WORD_BG, Color::Red)]);
    fills.push(block(ORANGE, Color::LightMagenta));
    fills.push((UI_FAINT, Look { style: Modifier::BOLD, ..plain(Color::Reset) }));
    fills.extend([(ADD_BG, Color::Green), (DEL_BG, Color::Red)].map(|(role, color)| (role, Look { text: Some(color), ..plain(Color::Reset) })));
    let code = Code {
        keyword: Color::Magenta,
        string: Color::Green,
        function: Color::Blue,
        kind: Color::Yellow,
        number: Color::Cyan,
        property: Color::Reset,
        operator: Color::Reset,
        builtin: Color::LightMagenta,
    };
    Theme { inks: table(inks), code: code_table(code, Color::Reset, plain), fills: table(fills), flat_popups: true, cursor: None }
}

fn rgb(color: Color) -> u32 {
    match color {
        Color::Rgb(r, g, b) => u32::from_be_bytes([0, r, g, b]),
        _ => 0,
    }
}

fn channels(color: u32) -> [u8; 3] {
    let [_, r, g, b] = color.to_be_bytes();
    [r, g, b]
}

fn mix(from: u32, to: u32, percent: u32) -> u32 {
    let (from, to) = (channels(from), channels(to));
    let blend = |i: usize| ((from[i] as u32 * (100 - percent) + to[i] as u32 * percent + 50) / 100) as u8;
    u32::from_be_bytes([0, blend(0), blend(1), blend(2)])
}

fn brightest(color: u32) -> u32 {
    let [r, g, b] = channels(color).map(u32::from);
    let most = r.max(g).max(b).max(1);
    let [r, g, b] = [r, g, b].map(|c| (c * 255 / most) as u8);
    u32::from_be_bytes([0, r, g, b])
}

fn luminance(color: u32) -> f32 {
    let [r, g, b] = channels(color).map(|c| c as f32 / 255.0).map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn contrast(a: f32, b: f32) -> f32 {
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn readable(color: u32, toward: u32, on: &[f32], ratio: f32) -> u32 {
    let enough = |color: &u32| on.iter().all(|&ground| contrast(luminance(*color), ground) >= ratio);
    (0..100).step_by(5).map(|percent| mix(color, toward, percent)).find(enough).unwrap_or(toward)
}

fn hue(color: u32) -> f32 {
    let [r, g, b] = channels(color).map(f32::from);
    let (most, least) = (r.max(g).max(b), r.min(g).min(b));
    let spread = (most - least).max(1.0);
    let sixth = if most == r { (g - b) / spread } else if most == g { 2.0 + (b - r) / spread } else { 4.0 + (r - g) / spread };
    (sixth * 60.0).rem_euclid(360.0)
}

fn hue_gap(a: u32, b: u32) -> f32 {
    let gap = (hue(a) - hue(b)).abs();
    gap.min(360.0 - gap)
}

fn nearest_brand(color: Color) -> usize {
    let gap = |i: usize| hue_gap(rgb(BRANDS[i]), rgb(color));
    (0..BRANDS.len()).min_by(|&a, &b| gap(a).total_cmp(&gap(b))).unwrap_or(0)
}

#[rustfmt::skip]
const PALETTES: &[Palette] = &[
    Palette {
        name: "flexoki-light", column: 0xF2F0E5, panel: 0xFFFCF0, text: 0x100F0F, muted: 0x6F6E69, faint: 0xB7B5AC,
        red: 0xAF3029, orange: 0xBC5215, yellow: 0xAD8301, green: 0x66800B, cyan: 0x24837B, blue: 0x205EA6, purple: 0x5E409D, magenta: 0xA02F6F,
        code: Code { keyword: 0x66800B, string: 0x24837B, function: 0xBC5215, kind: 0xAD8301, number: 0x5E409D, property: 0x205EA6, operator: 0xAF3029, builtin: 0xA02F6F },
    },
    Palette {
        name: "catppuccin-mocha", column: 0x181825, panel: 0x1E1E2E, text: 0xCDD6F4, muted: 0x9399B2, faint: 0x6C7086,
        red: 0xF38BA8, orange: 0xFAB387, yellow: 0xF9E2AF, green: 0xA6E3A1, cyan: 0x89DCEB, blue: 0x89B4FA, purple: 0xCBA6F7, magenta: 0xF5C2E7,
        code: Code { keyword: 0xCBA6F7, string: 0xA6E3A1, function: 0x89B4FA, kind: 0xF9E2AF, number: 0xFAB387, property: 0xB4BEFE, operator: 0x89DCEB, builtin: 0xF5C2E7 },
    },
    Palette {
        name: "catppuccin-latte", column: 0xE6E9EF, panel: 0xEFF1F5, text: 0x4C4F69, muted: 0x6C6F85, faint: 0x9CA0B0,
        red: 0xD20F39, orange: 0xFE640B, yellow: 0xDF8E1D, green: 0x40A02B, cyan: 0x04A5E5, blue: 0x1E66F5, purple: 0x8839EF, magenta: 0xEA76CB,
        code: Code { keyword: 0x8839EF, string: 0x40A02B, function: 0x1E66F5, kind: 0xDF8E1D, number: 0xFE640B, property: 0x7287FD, operator: 0x04A5E5, builtin: 0xEA76CB },
    },
    Palette {
        name: "gruvbox-dark", column: 0x1D2021, panel: 0x282828, text: 0xEBDBB2, muted: 0xA89984, faint: 0x7C6F64,
        red: 0xFB4934, orange: 0xFE8019, yellow: 0xFABD2F, green: 0xB8BB26, cyan: 0x83A598, blue: 0x83A598, purple: 0xD3869B, magenta: 0xD3869B,
        code: Code { keyword: 0xFB4934, string: 0xB8BB26, function: 0x8EC07C, kind: 0xFABD2F, number: 0xD3869B, property: 0x83A598, operator: 0xFE8019, builtin: 0xFE8019 },
    },
    Palette {
        name: "gruvbox-light", column: 0xF2E5BC, panel: 0xFBF1C7, text: 0x3C3836, muted: 0x7C6F64, faint: 0xA89984,
        red: 0x9D0006, orange: 0xAF3A03, yellow: 0xB57614, green: 0x79740E, cyan: 0x458588, blue: 0x076678, purple: 0x8F3F71, magenta: 0xB16286,
        code: Code { keyword: 0x9D0006, string: 0x79740E, function: 0x427B58, kind: 0xB57614, number: 0x8F3F71, property: 0x076678, operator: 0xAF3A03, builtin: 0xAF3A03 },
    },
    Palette {
        name: "tokyo-night", column: 0x16161E, panel: 0x1A1B26, text: 0xC0CAF5, muted: 0x737AA2, faint: 0x565F89,
        red: 0xF7768E, orange: 0xFF9E64, yellow: 0xE0AF68, green: 0x9ECE6A, cyan: 0x7DCFFF, blue: 0x7AA2F7, purple: 0x9D7CD8, magenta: 0xBB9AF7,
        code: Code { keyword: 0xBB9AF7, string: 0x9ECE6A, function: 0x7AA2F7, kind: 0x2AC3DE, number: 0xFF9E64, property: 0x73DACA, operator: 0x89DDFF, builtin: 0xF7768E },
    },
    Palette {
        name: "nord", column: 0x272C36, panel: 0x2E3440, text: 0xD8DEE9, muted: 0x616E88, faint: 0x616E88,
        red: 0xBF616A, orange: 0xD08770, yellow: 0xEBCB8B, green: 0xA3BE8C, cyan: 0x88C0D0, blue: 0x81A1C1, purple: 0xB48EAD, magenta: 0xB48EAD,
        code: Code { keyword: 0x81A1C1, string: 0xA3BE8C, function: 0x88C0D0, kind: 0x8FBCBB, number: 0xB48EAD, property: 0xD8DEE9, operator: 0x81A1C1, builtin: 0xD08770 },
    },
    Palette {
        name: "dracula", column: 0x21222C, panel: 0x282A36, text: 0xF8F8F2, muted: 0x6272A4, faint: 0x6272A4,
        red: 0xFF5555, orange: 0xFFB86C, yellow: 0xF1FA8C, green: 0x50FA7B, cyan: 0x8BE9FD, blue: 0xBD93F9, purple: 0xD6ACFF, magenta: 0xFF79C6,
        code: Code { keyword: 0xFF79C6, string: 0xF1FA8C, function: 0x50FA7B, kind: 0x8BE9FD, number: 0xBD93F9, property: 0x8BE9FD, operator: 0xFF79C6, builtin: 0xBD93F9 },
    },
    Palette {
        name: "rose-pine", column: 0x191724, panel: 0x1F1D2E, text: 0xE0DEF4, muted: 0x908CAA, faint: 0x6E6A86,
        red: 0xEB6F92, orange: 0xEBBCBA, yellow: 0xF6C177, green: 0x95B1AC, cyan: 0x9CCFD8, blue: 0x31748F, purple: 0xC4A7E7, magenta: 0xC4A7E7,
        code: Code { keyword: 0x31748F, string: 0xF6C177, function: 0xEBBCBA, kind: 0x9CCFD8, number: 0xF6C177, property: 0x9CCFD8, operator: 0x908CAA, builtin: 0xEB6F92 },
    },
    Palette {
        name: "kanagawa", column: 0x16161D, panel: 0x1F1F28, text: 0xDCD7BA, muted: 0x727169, faint: 0x54546D,
        red: 0xE46876, orange: 0xFFA066, yellow: 0xE6C384, green: 0x98BB6C, cyan: 0x7FB4CA, blue: 0x7E9CD8, purple: 0x957FB8, magenta: 0xD27E99,
        code: Code { keyword: 0x957FB8, string: 0x98BB6C, function: 0x7E9CD8, kind: 0x7AA89F, number: 0xD27E99, property: 0xE6C384, operator: 0xC0A36E, builtin: 0xE46876 },
    },
    Palette {
        name: "everforest-dark", column: 0x232A2E, panel: 0x2D353B, text: 0xD3C6AA, muted: 0x9DA9A0, faint: 0x7A8478,
        red: 0xE67E80, orange: 0xE69875, yellow: 0xDBBC7F, green: 0xA7C080, cyan: 0x7FBBB3, blue: 0x7FBBB3, purple: 0xD699B6, magenta: 0xD699B6,
        code: Code { keyword: 0xE67E80, string: 0x83C092, function: 0xA7C080, kind: 0xDBBC7F, number: 0xD699B6, property: 0x7FBBB3, operator: 0xE69875, builtin: 0xD699B6 },
    },
    Palette {
        name: "github-dark", column: 0x010409, panel: 0x0D1117, text: 0xF0F6FC, muted: 0x9198A1, faint: 0x656C76,
        red: 0xF85149, orange: 0xDB6D28, yellow: 0xD29922, green: 0x3FB950, cyan: 0x39C5CF, blue: 0x4493F8, purple: 0xAB7DF8, magenta: 0xDB61A2,
        code: Code { keyword: 0xFF7B72, string: 0xA5D6FF, function: 0xD2A8FF, kind: 0xFFA657, number: 0x79C0FF, property: 0x79C0FF, operator: 0xFF7B72, builtin: 0x79C0FF },
    },
    Palette {
        name: "github-light", column: 0xF6F8FA, panel: 0xFFFFFF, text: 0x1F2328, muted: 0x59636E, faint: 0x818B98,
        red: 0xD1242F, orange: 0xBC4C00, yellow: 0x9A6700, green: 0x1A7F37, cyan: 0x1B7C83, blue: 0x0969DA, purple: 0x8250DF, magenta: 0xBF3989,
        code: Code { keyword: 0xCF222E, string: 0x0A3069, function: 0x6639BA, kind: 0x953800, number: 0x0550AE, property: 0x0550AE, operator: 0xCF222E, builtin: 0x0550AE },
    },
];

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENTS: [(&str, Color); 8] = [
        ("red", RED), ("orange", ORANGE), ("yellow", YELLOW), ("green", GREEN), ("cyan", CYAN), ("blue", BLUE), ("purple", PURPLE), ("magenta", MAGENTA),
    ];

    fn ratio(theme: &Theme, fg: Color, code: bool, bg: Color) -> f32 {
        contrast(luminance(rgb(theme.ink(fg, code).color)), luminance(rgb(find(&theme.fills, bg).color)))
    }

    #[test]
    fn every_theme_is_readable() {
        let mut problems = Vec::new();
        for (name, _) in all().filter(|(name, _)| *name != TERMINAL) {
            let theme = Theme::named(name);
            let mut check = |what: &str, fg, code, bg, least| {
                let ratio = ratio(&theme, fg, code, bg);
                if ratio < least {
                    problems.push(format!("{name}: {what} is {ratio:.2}, needs {least}"));
                }
            };
            for (place, bg, main, secondary) in [("panel", PANEL, 6.0, 4.5), ("column", BLACK, 6.0, 4.5), ("selected row", UI, 5.0, 4.0), ("hint bar", UI_FAINT, 5.5, 4.0)] {
                check(&format!("text on {place}"), TX, false, bg, main);
                check(&format!("secondary text on {place}"), TX2, false, bg, secondary);
            }
            for (place, bg) in [("added", ADD_BG), ("removed", DEL_BG), ("added word", ADD_WORD_BG), ("removed word", DEL_WORD_BG)] {
                check(&format!("text on {place}"), TX, false, bg, 4.5);
                check(&format!("secondary text on {place}"), TX2, false, bg, 3.0);
                for (color, role) in ACCENTS {
                    check(&format!("{color} code on {place}"), role, true, bg, 3.0);
                }
            }
            for (color, role) in ACCENTS {
                check(&format!("{color} on column"), role, false, BLACK, 3.0);
                check(&format!("{color} on selected row"), role, false, UI, 3.0);
                check(&format!("{color} on added"), role, false, ADD_BG, 3.0);
                check(&format!("{color} on removed"), role, false, DEL_BG, 3.0);
            }
            for color in extension_colors().filter(|&color| name != DEFAULT && color != TX3) {
                check(&format!("extension colour {color} on column"), color, false, BLACK, 3.0);
                check(&format!("extension colour {color} on selected row"), color, false, UI, 3.0);
            }
            for (what, fg, bg) in [("button", PAPER, BUTTON), ("danger button", PAPER, BUTTON_DANGER), ("tag", TAG, TAG_BG), ("search match", BLACK, YELLOW), ("current match", BLACK, ORANGE), ("cursor", BLACK, TX)] {
                check(what, fg, false, bg, if what.ends_with("match") { 3.0 } else { 4.5 });
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn scrollbar_marks_are_quieter_than_the_thumb() {
        let mut problems = Vec::new();
        for (name, _) in all().filter(|(name, _)| *name != TERMINAL) {
            let theme = Theme::named(name);
            let thumb = ratio(&theme, TX3, false, PANEL);
            for (unstaged, staged) in [(ADD_BAR, ADD_WORD_BG), (DEL_BAR, DEL_WORD_BG)] {
                let [unstaged, staged] = [unstaged, staged].map(|role| ratio(&theme, role, false, PANEL));
                if unstaged > thumb * 0.9 || unstaged < staged * 1.1 {
                    problems.push(format!("{name}: thumb {thumb:.2}, unstaged {unstaged:.2}, staged {staged:.2}"));
                }
            }
        }
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }

    #[test]
    fn git_colours_are_not_used_for_anything_else() {
        for (name, _) in all().filter(|(name, _)| *name != TERMINAL) {
            let theme = Theme::named(name);
            let shown = |role| rgb(theme.ink(role, false).color);
            let others = [BLUE, CYAN, PURPLE, MAGENTA, ORANGE, TAG].into_iter().chain((0..10).map(lane_color)).chain(extension_colors());
            for role in others {
                assert!([RED, YELLOW, GREEN].iter().all(|&git| shown(git) != shown(role)), "{name}: {role} looks like a git state");
            }
        }
    }

    #[test]
    fn every_role_has_a_colour() {
        let roles = include_str!("theme.rs").lines().filter_map(|line| line.strip_prefix("pub const ")?.split_once("hex(0x")?.1.get(..6));
        let roles: Vec<Color> = roles.map(|hex| Color::from_u32(u32::from_str_radix(hex, 16).unwrap())).collect();
        assert!(roles.len() > 25);
        for theme in [Theme::named("nord"), Theme::named(TERMINAL)] {
            for role in &roles {
                assert!(lookup(&theme.inks, *role).or(lookup(&theme.fills, *role)).is_some(), "{role} is missing from the themes");
            }
        }
    }

    #[test]
    fn default_and_unknown_themes_leave_the_frame_alone() {
        for name in [DEFAULT, "nope"] {
            let mut buf = Buffer::with_lines(["mg"]);
            buf[(0, 0)].set_fg(TX).set_bg(PANEL);
            let before = buf.clone();
            Theme::named(name).paint(&mut buf, None);
            assert_eq!(buf, before);
        }
    }

    #[test]
    fn repaints_roles_but_never_pictures() {
        let theme = Theme::named("github-light");
        let mut buf = Buffer::with_lines(["abc"]);
        buf[(0, 0)].set_fg(BLACK).set_bg(BLACK);
        buf[(1, 0)].set_fg(GREEN).set_bg(ADD_BG);
        buf[(1, 0)].modifier.insert(CODE | Modifier::BOLD);
        buf[(2, 0)].set_symbol("\u{10EEEE}\u{305}\u{305}").set_fg(BLUE).set_bg(UI);
        theme.paint(&mut buf, None);
        assert_eq!((buf[(0, 0)].fg, buf[(0, 0)].bg), (Color::from_u32(0xFFFFFF), Color::from_u32(0xF6F8FA)));
        assert_eq!((buf[(1, 0)].fg, buf[(1, 0)].modifier), (Color::from_u32(0xCF222E), Modifier::BOLD));
        assert_eq!(buf[(2, 0)].fg, BLUE);
        assert_ne!(buf[(2, 0)].bg, UI);
    }

    #[test]
    fn terminal_theme_only_uses_the_terminals_own_colours() {
        let theme = Theme::named(TERMINAL);
        for (_, look) in theme.inks.iter().chain(&theme.code).chain(&theme.fills) {
            assert!(![Some(look.color), look.text].iter().flatten().any(|c| matches!(c, Color::Rgb(..))), "{look:?}");
        }
    }
}
