use ratatui::style::{Color, Modifier};

pub const CODE: Modifier = Modifier::from_bits_retain(1 << 15);

const fn hex(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const BLACK: Color = hex(0x100F0F);
pub const PANEL: Color = hex(0x161514);
pub const TX: Color = hex(0xCECDC3);
pub const TX2: Color = hex(0x878580);
pub const TX3: Color = hex(0x575653);
pub const CYAN: Color = hex(0x3AA99F);
pub const PURPLE: Color = hex(0x8B7EC8);
pub const MAGENTA: Color = hex(0xCE5D97);
pub const GREY: Color = hex(0x6F6E69);
pub const UI: Color = hex(0x282726);
pub const UI_FAINT: Color = hex(0x1C1B1A);
pub const BLUE: Color = hex(0x4385BE);
pub const GREEN: Color = hex(0x879A39);
pub const YELLOW: Color = hex(0xD0A215);
pub const RED: Color = hex(0xD14D41);
pub const ORANGE: Color = hex(0xDA702C);
pub const BLUE_DARK: Color = hex(0x205EA6);
pub const ADD_BG: Color = hex(0x1A1E0C);
pub const DEL_BG: Color = hex(0x261312);
pub const ADD_WORD_BG: Color = hex(0x252D09);
pub const DEL_WORD_BG: Color = hex(0x3E1715);
pub const ADD_BAR: Color = hex(0x434A23);
pub const DEL_BAR: Color = hex(0x612B26);
pub const TAG: Color = hex(0xC4B9E0);
pub const TAG_BG: Color = hex(0x261C39);
pub const PAPER: Color = hex(0xFFFCF0);
pub const UI_2: Color = hex(0x343331);
pub const BUTTON: Color = hex(0x163B66);
pub const BUTTON_OFF: Color = hex(0x12253B);
pub const BUTTON_DANGER: Color = hex(0x6C201C);

const AUTHORS: [u32; 10] =
    [0x4385BE, 0x3AA99F, 0x8B7EC8, 0xCE5D97, 0xDA702C, 0x92BFDB, 0x87D3C3, 0xC4B9E0, 0xF4A4C2, 0xF9AE77];

pub fn lane_color(lane: usize) -> Color {
    hex(AUTHORS[lane % AUTHORS.len()])
}

pub fn extension_colors() -> impl Iterator<Item = Color> {
    COLORS.iter().map(|&(_, color)| hex(color))
}

pub fn author_color(name: &str) -> Color {
    let hash = name.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    hex(AUTHORS[(hash % AUTHORS.len() as u64) as usize])
}

pub fn initials(name: &str) -> String {
    let mut words = name.split_whitespace();
    let first = words.next().and_then(|w| w.chars().next());
    let second = words.last().and_then(|w| w.chars().next());
    match (first, second) {
        (Some(a), Some(b)) => format!("{a}{b}"),
        (Some(_), None) => name.chars().take(2).collect(),
        _ => "  ".to_string(),
    }
}

const COLORS: &[(&str, u32)] = &[
    ("rust", 0xD34516),
    ("cloudflare", 0xFF5F08),
    ("react", 0x58C4DC),
    ("typescript", 0x3178C6),
    ("npm", 0xCB3837),
    ("git", 0xF03C2E),
    ("license", 0xD0A215),
    ("javascript", 0xF7DF1E),
    ("python", 0x5A9FD4),
    ("go", 0x00ACD7),
    ("lua", 0x6F6FE0),
    ("css", 0x9966CC),
    ("html", 0xE34F26),
    ("astro", 0xF041FF),
    ("svelte", 0xFF3E00),
    ("vue", 0x42B883),
    ("bash", 0x4EAA25),
    ("zig", 0xF7A41D),
    ("swift", 0xF05138),
    ("kotlin", 0x7F52FF),
    ("ruby", 0xCC342D),
    ("nix", 0x7EBAE4),
    ("cpp", 0x659AD2),
    ("latex", 0x008080),
    ("glsl", 0x5586A4),
    ("docker", 0x6172FF),
    ("json", 0xD0A215),
    ("data", 0xCE5D97),
    ("sql", 0x3AA99F),
    ("text", 0x878580),
    ("markdown", 0xA699D0),
    ("dim", 0x575653),
    ("image", 0xDA702C),
    ("document", 0x8B7EC8),
    ("media", 0x5ABDAC),
];

const BY_EXT: &[(&str, &str)] = &[
    ("rs", "rust"),
    ("ts", "typescript"), ("mts", "typescript"), ("cts", "typescript"),
    ("tsx", "react"), ("jsx", "react"),
    ("js", "javascript"), ("mjs", "javascript"), ("cjs", "javascript"),
    ("py", "python"), ("pyi", "python"),
    ("go", "go"),
    ("lua", "lua"),
    ("css", "css"), ("scss", "css"),
    ("html", "html"),
    ("astro", "astro"),
    ("svelte", "svelte"),
    ("vue", "vue"),
    ("sh", "bash"), ("bash", "bash"), ("zsh", "bash"),
    ("zig", "zig"),
    ("swift", "swift"),
    ("kt", "kotlin"), ("kts", "kotlin"),
    ("rb", "ruby"),
    ("nix", "nix"),
    ("c", "c"), ("h", "c"),
    ("cpp", "cpp"), ("cc", "cpp"), ("hpp", "cpp"),
    ("java", "java"),
    ("tex", "latex"), ("sty", "latex"), ("cls", "latex"),
    ("glsl", "glsl"), ("vert", "glsl"), ("frag", "glsl"),
    ("json", "json"), ("jsonc", "json"), ("toml", "data"), ("yaml", "data"), ("yml", "data"),
    ("md", "markdown"), ("mdx", "markdown"), ("mdenc", "markdown"), ("txt", "text"),
    ("lock", "dim"),
    ("sql", "sql"),
    ("png", "image"), ("jpg", "image"), ("jpeg", "image"), ("gif", "image"), ("webp", "image"), ("avif", "image"),
    ("ico", "image"), ("bmp", "image"), ("tiff", "image"), ("heic", "image"), ("svg", "image"),
    ("aseprite", "image"), ("ase", "image"), ("psd", "image"), ("fig", "image"), ("blend", "image"),
    ("pdf", "document"), ("docx", "document"), ("pptx", "document"), ("xlsx", "document"), ("epub", "document"),
    ("csv", "data"), ("tsv", "data"),
    ("mp4", "media"), ("mov", "media"), ("mkv", "media"), ("webm", "media"),
    ("mp3", "media"), ("wav", "media"), ("flac", "media"), ("ogg", "media"), ("m4a", "media"),
    ("zip", "dim"), ("tar", "dim"), ("gz", "dim"), ("tgz", "dim"), ("xz", "dim"), ("7z", "dim"), ("dmg", "dim"),
    ("ttf", "text"), ("otf", "text"), ("woff", "text"), ("woff2", "text"),
];

const BY_NAME: &[(&str, &str)] = &[
    ("wrangler.jsonc", "cloudflare"),
    ("wrangler.json", "cloudflare"),
    ("wrangler.toml", "cloudflare"),
    ("worker-configuration.d.ts", "cloudflare"),
    ("Dockerfile", "docker"),
    ("package.json", "npm"), ("package-lock.json", "npm"), (".npmrc", "npm"), (".npmignore", "npm"),
    ("go.mod", "go"), ("go.sum", "go"),
    ("Gemfile", "ruby"), ("Rakefile", "ruby"),
    (".zshrc", "bash"), (".zshenv", "bash"), (".zprofile", "bash"),
    (".bashrc", "bash"), (".bash_profile", "bash"), (".profile", "bash"),
    (".dockerignore", "docker"),
    (".gitignore", "git"), (".gitattributes", "git"), (".gitmodules", "git"), (".gitkeep", "git"), (".git-blame-ignore-revs", "git"),
    ("COPYING", "license"),
];

const BY_PREFIX: &[(&str, &str)] = &[
    ("dockerfile", "docker"),
    ("docker-compose.", "docker"),
    ("tsconfig.", "typescript"),
    ("license", "license"),
    ("licence", "license"),
];

fn lookup<'a>(table: &[(&str, &'a str)], key: &str) -> Option<&'a str> {
    table.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
}

pub fn ext_span(name: &str) -> Option<(usize, Color)> {
    let ext_start = if name.ends_with(".d.ts") && name.len() > 5 {
        Some(name.len() - 5)
    } else {
        name.rfind('.').filter(|&i| i > 0)
    };
    let lower = name.to_ascii_lowercase();
    let key = lookup(BY_NAME, name)
        .or_else(|| BY_PREFIX.iter().find(|(prefix, _)| lower.starts_with(prefix)).map(|(_, key)| *key))
        .or_else(|| ext_start.and_then(|i| lookup(BY_EXT, name[i..].rsplit('.').next()?)))
        .or_else(|| name.starts_with('.').then_some("text"))?;
    let color = COLORS.iter().find(|(k, _)| *k == key)?.1;
    Some((ext_start.unwrap_or(0), hex(color)))
}

#[cfg(test)]
pub fn coloured_names() -> impl Iterator<Item = String> {
    BY_EXT.iter().map(|(ext, _)| format!("a.{ext}")).chain(BY_NAME.iter().map(|(name, _)| name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairs(lua: &str, table: &str) -> Vec<(String, String)> {
        let start = lua.find(&format!("local {table} = {{")).expect("table in ext.lua");
        let body = &lua[start..start + lua[start..].find("\n}").expect("table end")];
        body.lines()
            .skip(1)
            .flat_map(|line| line.split(','))
            .filter_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                let k = k.trim().trim_start_matches("[\"").trim_end_matches("\"]");
                let v = v.split("--").next()?.trim().trim_matches('"');
                (!k.is_empty()).then(|| (k.to_string(), v.to_string()))
            })
            .collect()
    }

    #[test]
    fn matches_dotfiles_ext_lua() {
        let Some(home) = std::env::var_os("HOME") else { return };
        let path = std::path::Path::new(&home).join(".dotfiles/config/nvim/lua/ext.lua");
        let Ok(lua) = std::fs::read_to_string(path) else { return };
        let colors: Vec<_> = COLORS.iter().map(|(k, v)| (k.to_string(), format!("#{v:06X}"))).collect();
        let owned = |t: &[(&str, &str)]| t.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(pairs(&lua, "colors"), colors);
        assert_eq!(pairs(&lua, "by_ext"), owned(BY_EXT));
        assert_eq!(pairs(&lua, "by_name"), owned(BY_NAME));
        assert_eq!(pairs(&lua, "by_prefix"), owned(BY_PREFIX));
    }
}
