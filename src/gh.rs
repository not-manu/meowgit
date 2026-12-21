use std::io::Write;
use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};

pub const HOME: &str = "https://cli.github.com";
pub const UNREADABLE: &str = "github sent something unreadable";

const LOGGED_OUT: i32 = 4;
const OFFLINE: [&str; 7] = ["error connecting to", "dial tcp", "no such host", "proxyconnect", "network is unreachable", "i/o timeout", "TLS handshake timeout"];
const NO_ACCESS: [&str; 4] = ["Could not resolve to a Repository", "SAML", "HTTP 404", "Resource not accessible"];

#[derive(Clone, PartialEq, Debug)]
pub enum Trouble {
    Missing,
    LoggedOut,
    Offline,
    NoAccess(String),
    Failed(String),
}

impl Trouble {
    pub fn blocks(&self) -> bool {
        matches!(self, Trouble::Missing | Trouble::LoggedOut)
    }

    pub fn why(&self) -> &str {
        match self {
            Trouble::Missing => "github cli not installed",
            Trouble::LoggedOut => "github cli not logged in",
            Trouble::Offline => "can't reach github",
            Trouble::NoAccess(why) | Trouble::Failed(why) => why,
        }
    }
}

pub type Fetch = Receiver<Result<String, Trouble>>;

pub fn fetch(args: Vec<String>) -> Fetch {
    send(args, String::new())
}

pub fn send(args: Vec<String>, input: String) -> Fetch {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(read(run(&args, &input)));
    });
    rx
}

pub fn command(args: &[String]) -> Command {
    let mut command = Command::new("gh");
    command.args(args).env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null());
    command
}

fn run(args: &[String], input: &str) -> std::io::Result<Output> {
    if input.is_empty() {
        return command(args).output();
    }
    let mut child = command(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    let written = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(input.as_bytes()));
    let out = child.wait_with_output()?;
    if out.status.success() {
        written?;
    }
    Ok(out)
}

pub fn detach(program: &str, args: &[&str]) {
    let child = Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut child) = child {
        std::thread::spawn(move || child.wait());
    }
}

pub fn browse(url: &str) {
    detach(if cfg!(target_os = "macos") { "open" } else { "xdg-open" }, &[url]);
}

pub fn login() -> std::io::Result<ExitStatus> {
    let mut child = Command::new("gh").args(["auth", "login"]).spawn()?;
    let before = unsafe { libc::signal(libc::SIGINT, libc::SIG_IGN) };
    let status = child.wait();
    unsafe { libc::signal(libc::SIGINT, before) };
    status
}

pub fn graphql(slug: &str, query: &str, jq: &str) -> Fetch {
    let (owner, name) = slug.split_once('/').unwrap_or((slug, ""));
    let fields = [format!("owner={owner}"), format!("name={name}"), format!("query={query}")];
    let args = ["api", "graphql"].map(String::from).into_iter().chain(fields.into_iter().flat_map(|f| ["-f".into(), f]));
    fetch(args.chain(["--jq".into(), jq.into()]).collect())
}

pub fn trouble(status: Option<i32>, stderr: &str) -> Trouble {
    if status == Some(LOGGED_OUT) {
        return Trouble::LoggedOut;
    }
    let why = stderr.lines().map(|l| l.trim().trim_start_matches("gh: ").trim_start_matches("GraphQL: ")).find(|l| !l.is_empty()).unwrap_or("gh failed").to_string();
    let any = |signs: &[&str]| signs.iter().any(|s| why.contains(s));
    match () {
        _ if any(&OFFLINE) => Trouble::Offline,
        _ if any(&NO_ACCESS) => Trouble::NoAccess(why),
        _ => Trouble::Failed(why),
    }
}

pub fn not_started(e: &std::io::Error) -> Trouble {
    if e.kind() == std::io::ErrorKind::NotFound { Trouble::Missing } else { Trouble::Failed(e.to_string()) }
}

fn read(out: std::io::Result<Output>) -> Result<String, Trouble> {
    match out {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) => Err(trouble(o.status.code(), &String::from_utf8_lossy(&o.stderr))),
        Err(e) => Err(not_started(&e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Result<String, Trouble> {
        read(Command::new("sh").args(["-c", script]).output())
    }

    #[test]
    fn tells_troubles_apart() {
        assert_eq!(sh("echo hi"), Ok("hi\n".into()));
        assert_eq!(sh("echo please run gh auth login >&2; exit 4"), Err(Trouble::LoggedOut));
        assert_eq!(sh("echo >&2; echo HTTP 403: rate limit >&2; echo more >&2; exit 1"), Err(Trouble::Failed("HTTP 403: rate limit".into())));
        assert_eq!(sh("exit 1"), Err(Trouble::Failed("gh failed".into())));
        assert_eq!(sh("echo error connecting to api.github.com >&2; exit 1"), Err(Trouble::Offline));
        assert_eq!(sh("echo 'gh: Not Found (HTTP 404)' >&2; exit 1"), Err(Trouble::NoAccess("Not Found (HTTP 404)".into())));
        assert_eq!(read(Command::new("/nowhere/gh").output()), Err(Trouble::Missing));
    }
}
