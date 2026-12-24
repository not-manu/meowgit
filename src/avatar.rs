use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const SIZE: u32 = 32;
const DIACRITICS: [char; 2] = ['\u{0305}', '\u{030D}'];
const CHUNK: usize = 512;
const LOADERS: usize = 4;
const WAITING: usize = 100;
const IDS: u32 = 0xFFF;
const RECHECK: Duration = Duration::from_secs(5);
const REPEATS: usize = 2;
const REPEAT_AFTER: Duration = Duration::from_millis(200);
const CLIENTS: &str = "client|#{client_control_mode}|#{client_activity}|#{client_pid}|#{client_termname}|#{client_termtype}|#{client_termfeatures}|#{window_id}";
const PANES: &str = "pane|#{pane_tty}|#{window_id}|#{allow-passthrough}|#{pane_in_mode}|#{&&:#{window_zoomed_flag},#{?pane_active,0,1}}";

type Pixels = Vec<u8>;

struct Face {
    id: u32,
    pixels: Pixels,
    sent: u32,
    shown: bool,
}

struct Want {
    email: String,
    sha: String,
    slug: Option<String>,
}

#[derive(Default)]
struct Queue {
    wants: Vec<Want>,
    loaders: usize,
    paused: bool,
}

#[derive(Debug, PartialEq)]
enum Route {
    Direct,
    Pane,
    PaneBelow(String),
}

#[derive(Debug, PartialEq)]
struct Link {
    route: Route,
    viewers: Vec<String>,
}

struct Carrier {
    messages: Sender<String>,
    closed: Receiver<()>,
}

enum Event {
    Checked(Option<Link>),
    Loaded(Want, Option<Option<Pixels>>),
}

pub struct Avatars {
    enabled: bool,
    tmux: bool,
    link: Option<Link>,
    carrier: Option<Carrier>,
    checking: bool,
    check_again: bool,
    checked: Option<Instant>,
    base: u32,
    round: u32,
    faces: HashMap<String, Option<Face>>,
    unsent: HashSet<String>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    queue: Arc<Mutex<Queue>>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
}

impl Avatars {
    pub fn new() -> Self {
        let colored = !crossterm::style::Colored::ansi_color_disabled();
        let tmux = colored && is_set("TMUX");
        let link = (colored && !tmux && terminal_shows_images()).then(|| Link { route: Route::Direct, viewers: Vec::new() });
        Self::with(tmux, link)
    }

    fn with(tmux: bool, link: Option<Link>) -> Self {
        let (tx, rx) = channel();
        Avatars {
            enabled: true,
            tmux,
            link,
            carrier: None,
            checking: false,
            check_again: false,
            checked: None,
            base: (std::process::id() & 0xFFF).max(1) << 12,
            round: 1,
            faces: HashMap::new(),
            unsent: HashSet::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            queue: Default::default(),
            tx,
            rx,
        }
    }

    pub fn set_enabled(&mut self, on: bool) {
        self.enabled = on;
        self.advance();
    }

    fn ready(&self) -> bool {
        self.enabled && self.link.is_some()
    }

    pub fn request(&mut self, email: &str, sha: String, slug: Option<String>) {
        if !self.tmux && self.link.is_none() {
            return;
        }
        self.watch();
        match self.faces.get(email) {
            Some(Some(face)) if face.sent != self.round => _ = self.unsent.insert(email.to_string()),
            Some(_) => {}
            None if self.failed.contains(&sha) => {}
            None => self.enqueue(Want { email: email.to_string(), sha, slug }),
        }
        self.advance();
    }

    fn enqueue(&mut self, want: Want) {
        let mut queue = self.queue.lock().unwrap();
        if self.pending.insert(want.email.clone()) {
            queue.wants.push(want);
        } else if let Some(i) = queue.wants.iter().position(|w| w.email == want.email) {
            queue.wants[i..].rotate_left(1);
        }
        if queue.wants.len() > WAITING {
            self.pending.remove(&queue.wants.remove(0).email);
        }
    }

    fn advance(&mut self) {
        let ready = self.ready();
        let mut queue = self.queue.lock().unwrap();
        queue.paused = !ready;
        while ready && queue.loaders < LOADERS.min(queue.wants.len()) {
            queue.loaders += 1;
            let (queue, tx) = (self.queue.clone(), self.tx.clone());
            std::thread::spawn(move || load_all(&queue, &tx));
        }
    }

    fn watch(&mut self) {
        if self.enabled && self.tmux && !self.checking && self.checked.is_none_or(|t| t.elapsed() > RECHECK) {
            self.check();
        }
    }

    fn check(&mut self) {
        self.round += 1;
        self.checking = true;
        self.checked = Some(Instant::now());
        let tx = self.tx.clone();
        std::thread::spawn(move || tx.send(Event::Checked(find_link())));
    }

    pub fn refocus(&mut self) {
        if self.checking {
            self.check_again = true;
        } else if self.enabled && self.checked.is_some() {
            self.check();
        }
    }

    pub fn start_over(&mut self) {
        self.drain();
        self.failed.clear();
        self.round += 1;
        self.faces.values_mut().flatten().for_each(|f| f.shown = false);
        self.refocus();
    }

    pub fn cells(&self, email: &str) -> Option<[(String, ratatui::style::Color); 2]> {
        let face = self.faces.get(email).filter(|_| self.ready())?.as_ref().filter(|f| f.shown)?;
        let [_, r, g, b] = face.id.to_be_bytes();
        Some(DIACRITICS.map(|col| (format!("\u{10EEEE}{}{col}", DIACRITICS[0]), ratatui::style::Color::Rgb(r, g, b))))
    }

    pub fn transmit(&mut self, out: &mut impl Write) -> std::io::Result<()> {
        if self.checking || !self.ready() || self.unsent.is_empty() {
            return Ok(());
        }
        for email in std::mem::take(&mut self.unsent) {
            let Some(Some(face)) = self.faces.get_mut(&email) else { continue };
            if std::mem::replace(&mut face.sent, self.round) == self.round {
                continue;
            }
            face.shown = true;
            let below = matches!(self.link, Some(Link { route: Route::PaneBelow(_), .. }));
            let file = below.then(|| cache_file(&email, "rgb")).flatten().filter(|_| !is_set("SSH_CONNECTION"));
            for message in file.map_or_else(|| picture(face.id, &face.pixels), |f| vec![picture_file(face.id, &f)]) {
                self.send(message, out)?;
            }
        }
        out.flush()
    }

    pub fn clear(&mut self, out: &mut impl Write) -> std::io::Result<()> {
        let ids: Vec<u32> = self.faces.values().flatten().map(|f| f.id).collect();
        for id in ids {
            self.send(format!("\x1b_Ga=d,d=I,i={id},q=2\x1b\\"), out)?;
        }
        if let Some(Carrier { messages, closed }) = self.carrier.take() {
            drop(messages);
            let _ = closed.recv_timeout(Duration::from_millis(100));
        }
        out.flush()
    }

    fn send(&mut self, message: String, out: &mut impl Write) -> std::io::Result<()> {
        match self.link.as_ref().map(|l| &l.route) {
            Some(Route::Direct) => out.write_all(message.as_bytes())?,
            Some(Route::Pane) => out.write_all(through_tmux(&message).as_bytes())?,
            Some(Route::PaneBelow(_)) if self.carrier.as_ref().is_none_or(|c| c.messages.send(through_tmux(&message)).is_err()) => self.connect(None),
            _ => {}
        }
        Ok(())
    }

    pub fn is_pending(&self) -> bool {
        self.enabled && (self.checking || self.link.is_some() && !(self.pending.is_empty() && self.unsent.is_empty()))
    }

    pub fn drain(&mut self) -> bool {
        let mut any = false;
        while let Ok(event) = self.rx.try_recv() {
            match event {
                Event::Checked(link) => {
                    self.checking = false;
                    self.connect(link);
                    if std::mem::take(&mut self.check_again) {
                        self.check();
                    }
                }
                Event::Loaded(want, pixels) => self.loaded(want, pixels),
            }
            any = true;
        }
        if any {
            self.advance();
        }
        any
    }

    fn connect(&mut self, link: Option<Link>) {
        if self.link == link {
            return;
        }
        for face in self.faces.values_mut().flatten() {
            (face.sent, face.shown) = (0, false);
        }
        self.carrier = match &link {
            Some(Link { route: Route::PaneBelow(tty), .. }) => Some(Carrier::open(tty.clone())),
            _ => None,
        };
        self.link = link;
    }

    fn loaded(&mut self, want: Want, pixels: Option<Option<Pixels>>) {
        self.pending.remove(&want.email);
        let Some(pixels) = pixels else {
            self.failed.insert(want.sha);
            return;
        };
        let id = self.base + self.faces.len() as u32 + 1;
        let face = pixels.filter(|_| id <= self.base + IDS).map(|pixels| Face { id, pixels, sent: 0, shown: false });
        if face.is_some() {
            self.unsent.insert(want.email.clone());
        }
        self.faces.insert(want.email, face);
    }
}

impl Carrier {
    fn open(tty: String) -> Self {
        use std::os::unix::fs::OpenOptionsExt;
        let (messages, inbox) = channel::<String>();
        let (closing, closed) = channel();
        std::thread::spawn(move || {
            let _closing = closing;
            let Ok(mut tty) = std::fs::OpenOptions::new().write(true).custom_flags(libc::O_NOCTTY).open(tty) else { return };
            let (mut recent, mut repeats) = (Vec::new(), 0);
            loop {
                let next = if repeats > 0 { inbox.recv_timeout(REPEAT_AFTER) } else { inbox.recv().map_err(Into::into) };
                let sent = match next {
                    Ok(message) => {
                        repeats = REPEATS;
                        recent.push(message);
                        tty.write_all(recent[recent.len() - 1].as_bytes())
                    }
                    Err(RecvTimeoutError::Timeout) => {
                        repeats -= 1;
                        recent.iter().try_for_each(|m: &String| tty.write_all(m.as_bytes()))
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                };
                if sent.is_err() {
                    return;
                }
                if repeats == 0 {
                    recent.clear();
                }
            }
        });
        Carrier { messages, closed }
    }
}

fn is_set(name: &str) -> bool {
    std::env::var_os(name).is_some()
}

fn known(terminal: &str) -> bool {
    ["ghostty", "kitty"].iter().any(|t| terminal.contains(t))
}

fn terminal_shows_images() -> bool {
    let [term, program] = ["TERM", "TERM_PROGRAM"].map(|k| std::env::var(k).unwrap_or_default());
    let nested = ["STY", "ZELLIJ", "NVIM"].into_iter().any(is_set);
    !nested && (known(&term) || known(&program) || program.is_empty() && is_set("KITTY_WINDOW_ID"))
}

fn find_link() -> Option<Link> {
    let own = unsafe {
        let name = libc::ttyname(1);
        (!name.is_null()).then(|| std::ffi::CStr::from_ptr(name).to_string_lossy().into_owned())
    }?;
    let out = Command::new("tmux")
        .args(["list-clients", "-F", CLIENTS, ";", "list-panes", "-a", "-F", PANES])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    resolve(&String::from_utf8_lossy(&out.stdout), &own, !is_set("TMUX_PANE"))
}

fn resolve(listing: &str, own: &str, popup: bool) -> Option<Link> {
    let (mut clients, mut panes) = (Vec::new(), Vec::new());
    for line in listing.lines() {
        match line.split('|').collect::<Vec<_>>()[..] {
            ["client", control, activity, pid, name, kind, features, window] if control != "1" => {
                let shows = known(if kind.is_empty() { name } else { kind }) && (known(name) || features.split(',').any(|f| f == "RGB"));
                clients.push((window, activity.parse::<u64>().unwrap_or(0), pid, shows));
            }
            ["pane", tty, window, passthrough, mode, hidden] => panes.push((window, tty, passthrough != "off" && hidden != "1", mode == "0")),
            _ => {}
        }
    }
    let inside = panes.iter().find(|p| p.1 == own);
    let below = || {
        let window = clients.iter().max_by_key(|c| c.1)?.0;
        panes.iter().find(|p| p.0 == window && p.2 && p.3)
    };
    let &(window, tty, open, _) = inside.or_else(|| popup.then(below)?)?;
    let viewers: Vec<_> = clients.iter().filter(|c| c.0 == window).collect();
    (open && !viewers.is_empty() && viewers.iter().all(|c| c.3)).then(|| Link {
        route: if inside.is_some() { Route::Pane } else { Route::PaneBelow(tty.to_string()) },
        viewers: viewers.iter().map(|c| c.2.to_string()).collect(),
    })
}

fn placement(id: u32) -> String {
    format!("a=T,U=1,f=24,s={SIZE},v={SIZE},i={id},c=2,r=1,q=2")
}

fn picture_file(id: u32, file: &Path) -> String {
    format!("\x1b_G{},t=f;{}\x1b\\", placement(id), base64(file.as_os_str().as_encoded_bytes()))
}

fn picture(id: u32, pixels: &[u8]) -> Vec<String> {
    let data = base64(pixels);
    let last = data.len().div_ceil(CHUNK) - 1;
    let message = |(i, chunk)| {
        let more = u8::from(i < last);
        let keys = if i == 0 { format!("{},m={more}", placement(id)) } else { format!("m={more}") };
        format!("\x1b_G{keys};{}\x1b\\", String::from_utf8_lossy(chunk))
    };
    data.as_bytes().chunks(CHUNK).enumerate().map(message).collect()
}

fn through_tmux(message: &str) -> String {
    format!("\x1bPtmux;{}\x1b\\", message.replace('\x1b', "\x1b\x1b"))
}

fn load_all(queue: &Mutex<Queue>, tx: &Sender<Event>) {
    loop {
        let want = {
            let mut queue = queue.lock().unwrap();
            let next = if queue.paused { None } else { queue.wants.pop() };
            let Some(want) = next else {
                queue.loaders -= 1;
                return;
            };
            want
        };
        let pixels = load(&want.email, &want.sha, want.slug.as_deref());
        let _ = tx.send(Event::Loaded(want, pixels));
    }
}

fn cache_file(email: &str, kind: &str) -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))?;
    let key: String = email.chars().map(|c| if c.is_ascii_alphanumeric() || "@.+-_".contains(c) { c } else { '_' }).collect();
    Some(base.join("mg").join("avatars").join(format!("{key}.{kind}")))
}

fn load(email: &str, sha: &str, slug: Option<&str>) -> Option<Option<Pixels>> {
    let [Some(raw), Some(file), Some(missing)] = ["rgb", "img", "none"].map(|kind| cache_file(email, kind)) else { return Some(None) };
    if let Ok(pixels) = std::fs::read(&raw)
        && pixels.len() == (SIZE * SIZE * 3) as usize
    {
        return Some(Some(pixels));
    }
    if missing.exists() {
        return Some(None);
    }
    let bytes = match std::fs::read(&file) {
        Ok(bytes) => bytes,
        Err(_) => {
            std::fs::create_dir_all(file.parent()?).ok()?;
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
    std::fs::write(&raw, image.as_raw()).ok()?;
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

pub fn base64(bytes: &[u8]) -> String {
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

#[cfg(test)]
mod tests {
    use super::*;

    const GHOSTTY: &str = "xterm-ghostty|ghostty 1.4.0|bpaste,RGB,title";

    fn link(route: Route) -> Option<Link> {
        Some(Link { route, viewers: vec!["7".into()] })
    }

    fn want(name: &str) -> Want {
        Want { email: name.into(), sha: name.into(), slug: None }
    }

    fn with_face(route: Route) -> Avatars {
        let mut avatars = Avatars::with(false, link(route));
        avatars.base = 0x123000;
        avatars.loaded(want("ann"), Some(Some(vec![7; (SIZE * SIZE * 3) as usize])));
        avatars
    }

    fn sent(avatars: &mut Avatars) -> String {
        let mut out = Vec::new();
        avatars.transmit(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    fn seen(clients: &[&str], panes: &[&str], own: &str, popup: bool) -> Option<Link> {
        let clients = clients.iter().map(|c| format!("client|{c}\n"));
        resolve(&clients.chain(panes.iter().map(|p| format!("pane|{p}\n"))).collect::<String>(), own, popup)
    }

    #[test]
    fn writes_the_exact_graphics_bytes() {
        let plain = "\x1b_Ga=T,U=1,f=24,s=32,v=32,i=1193046,c=2,r=1,q=2,m=0;AQID\x1b\\";
        assert_eq!(picture(0x123456, &[1, 2, 3]), [plain]);
        assert_eq!(through_tmux(plain), "\x1bPtmux;\x1b\x1b_Ga=T,U=1,f=24,s=32,v=32,i=1193046,c=2,r=1,q=2,m=0;AQID\x1b\x1b\\\x1b\\");
        assert_eq!(picture_file(1, Path::new("/a")), "\x1b_Ga=T,U=1,f=24,s=32,v=32,i=1,c=2,r=1,q=2,t=f;L2E=\x1b\\");
    }

    #[test]
    fn splits_pictures_into_chunks_that_join_back() {
        let pixels: Vec<u8> = (0..SIZE * SIZE * 3).map(|n| (n % 251) as u8).collect();
        let messages = picture(9, &pixels);
        let body = |m: &str| m.trim_end_matches("\x1b\\").split_once(';').unwrap().1.to_string();
        assert_eq!(messages.iter().map(|m| body(m)).collect::<String>(), base64(&pixels));
        assert!(messages.iter().all(|m| body(m).len() <= CHUNK && body(m).len() % 4 == 0));
        let (last, rest) = messages.split_last().unwrap();
        assert!(last.starts_with("\x1b_Gm=0;") && rest[0].contains(",m=1;") && rest[1..].iter().all(|m| m.starts_with("\x1b_Gm=1;")));
    }

    #[test]
    fn cells_carry_the_id_as_a_colour() {
        let mut avatars = with_face(Route::Direct);
        assert!(avatars.cells("ann").is_none());
        assert!(sent(&mut avatars).contains(&format!("i={},", 0x123001)));
        let colour = ratatui::style::Color::Rgb(0x12, 0x30, 0x01);
        assert_eq!(avatars.cells("ann"), Some([("\u{10EEEE}\u{305}\u{305}".into(), colour), ("\u{10EEEE}\u{305}\u{30D}".into(), colour)]));
        assert!(Avatars::with(false, None).base + IDS <= 0xFFFFFF);
    }

    #[test]
    fn switching_off_stops_everything_and_on_brings_it_back() {
        let mut avatars = with_face(Route::Direct);
        avatars.set_enabled(false);
        assert_eq!((sent(&mut avatars), avatars.cells("ann")), (String::new(), None));
        avatars.request("bob", "b".into(), None);
        assert!(!avatars.is_pending() && avatars.queue.lock().unwrap().loaders == 0);
        avatars.queue.lock().unwrap().wants.clear();
        avatars.set_enabled(true);
        assert!(!sent(&mut avatars).is_empty() && avatars.cells("ann").is_some());
    }

    #[test]
    fn a_new_viewer_gets_letters_until_the_picture_is_sent_again() {
        let mut avatars = with_face(Route::Pane);
        assert!(sent(&mut avatars).starts_with("\x1bPtmux;\x1b\x1b_Ga=T"));
        avatars.connect(link(Route::Pane));
        assert!(avatars.cells("ann").is_some());
        avatars.connect(Some(Link { route: Route::Pane, viewers: vec!["8".into()] }));
        assert!(avatars.cells("ann").is_none());
        avatars.request("ann", "a".into(), None);
        assert!(avatars.is_pending());
        assert!(!sent(&mut avatars).is_empty() && avatars.cells("ann").is_some());
        avatars.connect(None);
        assert!(avatars.cells("ann").is_none());
    }

    #[test]
    fn starting_over_sends_again_and_retries_failures() {
        let mut avatars = with_face(Route::Direct);
        sent(&mut avatars);
        avatars.tx.send(Event::Loaded(want("bob"), None)).unwrap();
        avatars.start_over();
        assert!(avatars.failed.is_empty() && avatars.cells("ann").is_none());
        avatars.request("ann", "a".into(), None);
        assert!(!sent(&mut avatars).is_empty() && avatars.cells("ann").is_some());
    }

    #[test]
    fn quitting_deletes_our_pictures() {
        let mut avatars = with_face(Route::Direct);
        sent(&mut avatars);
        let mut out = Vec::new();
        avatars.clear(&mut out).unwrap();
        assert_eq!(out, format!("\x1b_Ga=d,d=I,i={},q=2\x1b\\", 0x123001).as_bytes());
    }

    #[test]
    fn newest_requests_load_first_and_old_ones_are_dropped() {
        let mut avatars = Avatars::with(false, None);
        for n in 0..=WAITING {
            avatars.enqueue(want(&n.to_string()));
        }
        avatars.enqueue(want("5"));
        let queue = avatars.queue.lock().unwrap();
        assert_eq!((queue.wants.len(), queue.wants[0].email.as_str(), queue.wants[WAITING - 1].email.as_str()), (WAITING, "1", "5"));
        assert!(!avatars.pending.contains("0") && avatars.pending.len() == WAITING);
    }

    #[test]
    fn finds_the_way_through_tmux() {
        let ghostty = format!("0|10|7|{GHOSTTY}|@1");
        let pane = "/dev/a|@1|on|0|0";
        assert_eq!(seen(&[&ghostty], &[pane], "/dev/a", false), link(Route::Pane));
        assert_eq!(seen(&["0|10|7|xterm-ghostty||title|@1"], &[pane], "/dev/a", false), link(Route::Pane));
        assert_eq!(seen(&["0|10|7|xterm-256color|ghostty 1.4.0|title|@1"], &[pane], "/dev/a", false), None);
        assert_eq!(seen(&["0|10|7|xterm-ghostty|WezTerm 1|RGB|@1"], &[pane], "/dev/a", false), None);
        assert_eq!(seen(&[&ghostty, "0|10|8|xterm-256color|iTerm2 3|RGB|@1"], &[pane], "/dev/a", false), None);
        assert_eq!(seen(&[&ghostty, "1|10|8|xterm-256color||RGB|@1"], &[pane], "/dev/a", false), link(Route::Pane));
        assert_eq!(seen(&[&ghostty], &["/dev/a|@1|off|0|0"], "/dev/a", false), None);
        assert_eq!(seen(&[&ghostty], &["/dev/a|@1|on|0|1"], "/dev/a", false), None);
        assert_eq!(seen(&[&ghostty], &["/dev/a|@2|on|0|0"], "/dev/a", false), None);
        assert_eq!(seen(&[&ghostty], &[pane], "/dev/other", false), None);
    }

    #[test]
    fn a_popup_uses_a_pane_below_it() {
        let clients = [&format!("0|10|6|{GHOSTTY}|@1") as &str, &format!("0|20|7|{GHOSTTY}|@2")];
        let below = |tty: &str| link(Route::PaneBelow(tty.into()));
        assert_eq!(seen(&clients, &["/dev/a|@1|on|0|0", "/dev/b|@2|on|0|0"], "/dev/popup", true), below("/dev/b"));
        assert_eq!(seen(&clients, &["/dev/b|@2|on|1|0", "/dev/c|@2|on|0|0"], "/dev/popup", true), below("/dev/c"));
        assert_eq!(seen(&clients, &["/dev/a|@1|on|0|0", "/dev/b|@2|on|1|0"], "/dev/popup", true), None);
        assert_eq!(seen(&[], &["/dev/a|@1|on|0|0"], "/dev/popup", true), None);
    }

    #[test]
    fn the_carrier_repeats_a_message_that_tmux_may_have_dropped() {
        let file = std::env::temp_dir().join(format!("mg-carrier-{}", std::process::id()));
        std::fs::write(&file, "").unwrap();
        let carrier = Carrier::open(file.to_string_lossy().into_owned());
        carrier.messages.send("x".into()).unwrap();
        std::thread::sleep(REPEAT_AFTER * 4);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "xxx");
        std::fs::remove_file(&file).unwrap();
    }
}
