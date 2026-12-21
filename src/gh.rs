use std::process::{Command, ExitStatus, Output, Stdio};
use std::sync::mpsc::{self, Receiver};

pub const HOME: &str = "https://cli.github.com";

const LOGGED_OUT: i32 = 4;

#[derive(Clone, PartialEq, Debug)]
pub enum Trouble {
    Missing,
    LoggedOut,
    Failed(String),
}

pub type Fetch = Receiver<Result<String, Trouble>>;

pub fn fetch(args: Vec<String>) -> Fetch {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let out = Command::new("gh").args(&args).env("GH_PROMPT_DISABLED", "1").stdin(Stdio::null()).output();
        let _ = tx.send(read(out));
    });
    rx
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

fn read(out: std::io::Result<Output>) -> Result<String, Trouble> {
    match out {
        Ok(o) if o.status.success() => Ok(String::from_utf8_lossy(&o.stdout).into_owned()),
        Ok(o) if o.status.code() == Some(LOGGED_OUT) => Err(Trouble::LoggedOut),
        Ok(o) => {
            let stderr = String::from_utf8_lossy(&o.stderr);
            Err(Trouble::Failed(stderr.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("gh failed").to_string()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(Trouble::Missing),
        Err(e) => Err(Trouble::Failed(e.to_string())),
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
        assert_eq!(read(Command::new("/nowhere/gh").output()), Err(Trouble::Missing));
    }
}
