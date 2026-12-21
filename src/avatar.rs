use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

const SIZE: u32 = 32;
const DIACRITICS: [char; 2] = ['\u{0305}', '\u{030D}'];

type Pixels = Vec<u8>;

pub struct Avatars {
    enabled: bool,
    base: u32,
    ids: HashMap<String, u32>,
    unsent: Vec<(u32, Pixels)>,
    map: HashMap<String, Option<Pixels>>,
    pending: HashSet<String>,
    tried: HashSet<String>,
    tx: Sender<(String, Option<Option<Pixels>>)>,
    rx: Receiver<(String, Option<Option<Pixels>>)>,
}

impl Avatars {
    pub fn new() -> Self {
        let (tx, rx) = channel();
        let enabled = std::env::var_os("TMUX").is_none()
            && (std::env::var_os("GHOSTTY_RESOURCES_DIR").is_some()
            || std::env::var_os("KITTY_WINDOW_ID").is_some()
            || std::env::var("TERM_PROGRAM").is_ok_and(|t| t == "ghostty" || t == "kitty")
            || std::env::var("TERM").is_ok_and(|t| t.contains("kitty") || t.contains("ghostty")));
        let base = ((std::process::id() & 0xFF) << 16) | 0x8000;
        Avatars { enabled, base, ids: HashMap::new(), unsent: Vec::new(), map: HashMap::new(), pending: HashSet::new(), tried: HashSet::new(), tx, rx }
    }

    pub fn set_enabled(&mut self, on: bool) {
        let _ = on;
    }

    pub fn request(&mut self, email: &str, sha: String, slug: Option<String>) {
        if !self.enabled || self.map.contains_key(email) || self.tried.contains(&sha) || !self.pending.insert(email.to_string()) {
            return;
        }
        self.tried.insert(sha.clone());
        let tx = self.tx.clone();
        let email = email.to_string();
        std::thread::spawn(move || {
            let pixels = load(&email, &sha, slug.as_deref());
            let _ = tx.send((email, pixels));
        });
    }

    pub fn cells(&self, email: &str) -> Option<[(String, ratatui::style::Color); 2]> {
        let id = *self.ids.get(email)?;
        let color = ratatui::style::Color::Rgb((id >> 16) as u8, (id >> 8) as u8, id as u8);
        Some(DIACRITICS.map(|col| (format!("\u{10EEEE}{}{col}", DIACRITICS[0]), color)))
    }

    pub fn transmit(&mut self, out: &mut impl std::io::Write) -> std::io::Result<()> {
        let tmux = std::env::var_os("TMUX").is_some();
        for (id, pixels) in self.unsent.drain(..) {
            let data = base64(&pixels);
            let chunks: Vec<&[u8]> = data.as_bytes().chunks(4096).collect();
            for (i, chunk) in chunks.iter().enumerate() {
                let more = u8::from(i + 1 < chunks.len());
                let keys = if i == 0 { format!("a=T,U=1,f=24,s={SIZE},v={SIZE},i={id},c=2,r=1,q=2,m={more}") } else { format!("m={more}") };
                let seq = format!("\x1b_G{keys};{}\x1b\\", std::str::from_utf8(chunk).unwrap_or_default());
                if tmux {
                    write!(out, "\x1bPtmux;{}\x1b\\", seq.replace('\x1b', "\x1b\x1b"))?;
                } else {
                    out.write_all(seq.as_bytes())?;
                }
            }
        }
        out.flush()
    }

    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn drain(&mut self) -> bool {
        let mut any = false;
        while let Ok((email, pixels)) = self.rx.try_recv() {
            self.pending.remove(&email);
            if let Some(pixels) = pixels {
                if let Some(pixels) = &pixels {
                    let id = self.base + self.ids.len() as u32 + 1;
                    self.ids.insert(email.clone(), id);
                    self.unsent.push((id, pixels.clone()));
                }
                self.map.insert(email, pixels);
            }
            any = true;
        }
        any
    }
}

fn cache_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    Some(base.join("mg").join("avatars"))
}

fn load(email: &str, sha: &str, slug: Option<&str>) -> Option<Option<Pixels>> {
    let Some(dir) = cache_dir() else { return Some(None) };
    let key: String = email.chars().map(|c| if c.is_ascii_alphanumeric() || "@.+-_".contains(c) { c } else { '_' }).collect();
    let file = dir.join(format!("{key}.img"));
    let missing = dir.join(format!("{key}.none"));
    if missing.exists() {
        return Some(None);
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(_) => {
            std::fs::create_dir_all(&dir).ok()?;
            let found = url(email, sha, slug).ok()?;
            let Some(url) = found else {
                let _ = std::fs::write(&missing, "");
                return Some(None);
            };
            let bytes = fetch(&url)?;
            std::fs::write(&file, &bytes).ok()?;
            bytes
        }
    };
    let Ok(image) = image::load_from_memory(&bytes) else { return Some(None) };
    let image = image::imageops::resize(&image.to_rgb8(), SIZE, SIZE, image::imageops::FilterType::Triangle);
    Some(Some(image.into_raw()))
}

fn url(email: &str, sha: &str, slug: Option<&str>) -> Result<Option<String>, ()> {
    if let Some(user) = email.strip_suffix("@users.noreply.github.com") {
        return Ok(Some(match user.split_once('+') {
            Some((id, _)) => format!("https://avatars.githubusercontent.com/u/{id}?s=64"),
            None => format!("https://github.com/{user}.png?size=64"),
        }));
    }
    let Some(slug) = slug else { return Ok(None) };
    let out = Command::new("gh")
        .args(["api", &format!("repos/{slug}/commits/{sha}"), "--jq", ".author.avatar_url"])
        .env("GH_PROMPT_DISABLED", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .map_err(|_| ())?;
    if !out.status.success() {
        return Err(());
    }
    let url = String::from_utf8_lossy(&out.stdout).trim().to_string();
    Ok(url.starts_with("https://").then(|| format!("{url}&s=64")))
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    let out = Command::new("curl")
        .args(["-sfL", "--max-time", "10", url])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    (out.status.success() && !out.stdout.is_empty()).then_some(out.stdout)
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk.iter().enumerate().fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { ABC[(n >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    out
}
