use std::io::{Error, Result, Write, stdout};
use std::process::{Command, Stdio};

use crate::avatar::base64;

const TOOLS: [&[&str]; 4] = [&["pbcopy"], &["wl-copy"], &["xclip", "-selection", "clipboard"], &["xsel", "-ib"]];

pub fn copy(text: &str) -> Result<()> {
    let remote = std::env::var_os("SSH_TTY").is_some();
    if !remote && TOOLS.iter().any(|tool| pipe(tool, text).is_ok()) {
        return Ok(());
    }
    let mut out = stdout();
    write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()))?;
    out.flush()
}

fn pipe(tool: &[&str], text: &str) -> Result<()> {
    let mut command = Command::new(tool[0]);
    command.args(&tool[1..]).env("LC_ALL", "en_US.UTF-8").stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = command.spawn()?;
    let sent = child.stdin.take().map_or(Ok(()), |mut stdin| stdin.write_all(text.as_bytes()));
    let status = child.wait()?;
    sent?;
    if status.success() { Ok(()) } else { Err(Error::other(tool[0])) }
}
