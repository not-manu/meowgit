use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::time::{Duration, Instant};

use ratatui::style::{Modifier, Style};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use crate::theme::*;

const MAX_BYTES: usize = 256 * 1024;

pub type Lines = Vec<Vec<(usize, usize, Style)>>;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    Rust,
    TypeScript,
    Tsx,
    JavaScript,
    Lua,
    Python,
    Go,
    Json,
    Toml,
    Yaml,
    Markdown,
    Bash,
    Css,
    Html,
    Latex,
}

impl Lang {
    const ALL: [Lang; 15] = [
        Lang::Rust,
        Lang::TypeScript,
        Lang::Tsx,
        Lang::JavaScript,
        Lang::Lua,
        Lang::Python,
        Lang::Go,
        Lang::Json,
        Lang::Toml,
        Lang::Yaml,
        Lang::Markdown,
        Lang::Bash,
        Lang::Css,
        Lang::Html,
        Lang::Latex,
    ];

    pub fn detect(path: &str) -> Option<Lang> {
        Some(match path.rsplit_once('.')?.1 {
            "rs" => Lang::Rust,
            "ts" | "mts" | "cts" => Lang::TypeScript,
            "tsx" => Lang::Tsx,
            "js" | "mjs" | "cjs" | "jsx" => Lang::JavaScript,
            "lua" => Lang::Lua,
            "py" | "pyi" => Lang::Python,
            "go" => Lang::Go,
            "json" | "jsonc" => Lang::Json,
            "toml" => Lang::Toml,
            "yaml" | "yml" => Lang::Yaml,
            "md" | "mdx" => Lang::Markdown,
            "sh" | "bash" | "zsh" => Lang::Bash,
            "css" | "scss" => Lang::Css,
            "html" => Lang::Html,
            "tex" | "sty" | "cls" | "ltx" => Lang::Latex,
            _ => return None,
        })
    }

    fn config(self) -> Option<HighlightConfiguration> {
        use tree_sitter_javascript as js;
        use tree_sitter_typescript as ts;
        let (language, highlights, locals): (tree_sitter::Language, String, String) = match self {
            Lang::Rust => (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::TypeScript => (
                ts::LANGUAGE_TYPESCRIPT.into(),
                [ts::HIGHLIGHTS_QUERY, js::HIGHLIGHT_QUERY].concat(),
                [ts::LOCALS_QUERY, js::LOCALS_QUERY].concat(),
            ),
            Lang::Tsx => (
                ts::LANGUAGE_TSX.into(),
                [ts::HIGHLIGHTS_QUERY, js::JSX_HIGHLIGHT_QUERY, js::HIGHLIGHT_QUERY].concat(),
                [ts::LOCALS_QUERY, js::LOCALS_QUERY].concat(),
            ),
            Lang::JavaScript => (
                js::LANGUAGE.into(),
                [js::JSX_HIGHLIGHT_QUERY, js::HIGHLIGHT_QUERY].concat(),
                js::LOCALS_QUERY.into(),
            ),
            Lang::Lua => (tree_sitter_lua::LANGUAGE.into(), tree_sitter_lua::HIGHLIGHTS_QUERY.into(), tree_sitter_lua::LOCALS_QUERY.into()),
            Lang::Python => (tree_sitter_python::LANGUAGE.into(), tree_sitter_python::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Go => (tree_sitter_go::LANGUAGE.into(), tree_sitter_go::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Json => (tree_sitter_json::LANGUAGE.into(), tree_sitter_json::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Toml => (tree_sitter_toml_ng::LANGUAGE.into(), tree_sitter_toml_ng::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Yaml => (tree_sitter_yaml::LANGUAGE.into(), tree_sitter_yaml::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Markdown => (tree_sitter_md::LANGUAGE.into(), tree_sitter_md::HIGHLIGHT_QUERY_BLOCK.into(), String::new()),
            Lang::Bash => (tree_sitter_bash::LANGUAGE.into(), tree_sitter_bash::HIGHLIGHT_QUERY.into(), String::new()),
            Lang::Css => (tree_sitter_css::LANGUAGE.into(), tree_sitter_css::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Html => (tree_sitter_html::LANGUAGE.into(), tree_sitter_html::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::Latex => (codebook_tree_sitter_latex::LANGUAGE.into(), include_str!("latex.scm").into(), String::new()),
        };
        let mut config = HighlightConfiguration::new(language, "mg", &highlights, "", &locals).ok()?;
        config.configure(&CAPTURES.iter().map(|(name, _)| *name).collect::<Vec<_>>());
        Some(config)
    }
}

const fn fg(color: ratatui::style::Color) -> Style {
    Style::new().fg(color)
}

const fn bold(color: ratatui::style::Color) -> Style {
    Style::new().fg(color).add_modifier(Modifier::BOLD)
}

const CAPTURES: &[(&str, Style)] = &[
    ("attribute", fg(YELLOW)),
    ("boolean", fg(YELLOW)),
    ("character", fg(CYAN)),
    ("character.special", fg(TX)),
    ("charset", fg(MAGENTA)),
    ("comment", fg(TX2)),
    ("comment.documentation", fg(TX3)),
    ("conditional", fg(GREEN)),
    ("constant", fg(TX)),
    ("constant.builtin", fg(YELLOW)),
    ("constant.macro", fg(MAGENTA)),
    ("constructor", bold(ORANGE)),
    ("embedded", fg(TX)),
    ("escape", fg(TX)),
    ("field", fg(BLUE)),
    ("function", bold(ORANGE)),
    ("function.macro", fg(BLUE)),
    ("import", fg(RED)),
    ("include", fg(RED)),
    ("keyframes", fg(MAGENTA)),
    ("keyword", fg(GREEN)),
    ("keyword.directive", fg(MAGENTA)),
    ("keyword.exception", fg(MAGENTA)),
    ("keyword.import", fg(RED)),
    ("keyword.modifier", fg(BLUE)),
    ("keyword.operator", fg(RED)),
    ("keyword.type", fg(BLUE)),
    ("label", fg(MAGENTA)),
    ("markup.heading", bold(YELLOW)),
    ("markup.italic", fg(CYAN).add_modifier(Modifier::ITALIC)),
    ("markup.link", fg(BLUE)),
    ("markup.list", fg(YELLOW)),
    ("markup.math", fg(PURPLE)),
    ("markup.quote", fg(YELLOW)),
    ("markup.raw", fg(CYAN)),
    ("markup.strong", bold(YELLOW)),
    ("media", fg(MAGENTA)),
    ("method", bold(ORANGE)),
    ("module", fg(YELLOW)),
    ("namespace", fg(YELLOW)),
    ("number", fg(PURPLE)),
    ("operator", fg(RED)),
    ("parameter", fg(TX)),
    ("preproc", fg(MAGENTA)),
    ("property", fg(BLUE)),
    ("punctuation", fg(TX2)),
    ("punctuation.special", fg(RED)),
    ("repeat", fg(GREEN)),
    ("string", fg(CYAN)),
    ("string.escape", fg(TX)),
    ("string.special.key", fg(ORANGE)),
    ("supports", fg(MAGENTA)),
    ("tag", fg(BLUE)),
    ("tag.attribute", fg(YELLOW)),
    ("tag.delimiter", fg(TX2)),
    ("tag.error", fg(RED)),
    ("text.emphasis", fg(CYAN).add_modifier(Modifier::ITALIC)),
    ("text.literal", fg(CYAN)),
    ("text.reference", fg(BLUE)),
    ("text.strong", bold(YELLOW)),
    ("text.title", bold(YELLOW)),
    ("text.uri", fg(BLUE)),
    ("type", fg(YELLOW)),
    ("variable", fg(TX)),
    ("variable.builtin", fg(MAGENTA)),
    ("variable.member", fg(BLUE)),
    ("variable.member.key", fg(ORANGE)),
    ("variable.parameter", fg(TX)),
];

const MAX_CACHED: usize = 512;

struct Job {
    key: u64,
    lang: Lang,
    src: Vec<u8>,
    generation: u64,
}

pub struct Cache {
    jobs: Sender<Job>,
    results: Receiver<(u64, Option<Lines>)>,
    generation: Arc<AtomicU64>,
    done: HashMap<u64, Option<Lines>>,
    pending: HashSet<u64>,
}

impl Cache {
    pub fn new() -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, results) = channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        std::thread::spawn(move || {
            let mut highlighter = Highlighter::new();
            let mut configs: HashMap<Lang, Option<HighlightConfiguration>> = HashMap::new();
            let mut warm = Lang::ALL.into_iter();
            loop {
                let job = match rx.try_recv() {
                    Ok(job) => job,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => match warm.next() {
                        Some(lang) => {
                            configs.entry(lang).or_insert_with(|| lang.config());
                            continue;
                        }
                        None => match rx.recv() {
                            Ok(job) => job,
                            Err(_) => break,
                        },
                    },
                };
                if job.generation < current.load(Ordering::Relaxed) {
                    continue;
                }
                let config = configs.entry(job.lang).or_insert_with(|| job.lang.config());
                let lines = config.as_ref().and_then(|c| run(&mut highlighter, c, &job.src));
                if tx.send((job.key, lines)).is_err() {
                    break;
                }
            }
        });
        Cache { jobs, results, generation, done: HashMap::new(), pending: HashSet::new() }
    }

    pub fn next_generation(&mut self) {
        self.generation.fetch_add(1, Ordering::Relaxed);
        self.pending.clear();
    }

    pub fn request(&mut self, lang: Option<Lang>, src: &[u8]) -> Option<u64> {
        let lang = lang?;
        if src.len() > MAX_BYTES || std::str::from_utf8(src).is_err() {
            return None;
        }
        let mut hasher = DefaultHasher::new();
        lang.hash(&mut hasher);
        src.hash(&mut hasher);
        let key = hasher.finish();
        if !self.done.contains_key(&key) && self.pending.insert(key) {
            let generation = self.generation.load(Ordering::Relaxed);
            let _ = self.jobs.send(Job { key, lang, src: src.to_vec(), generation });
        }
        Some(key)
    }

    pub fn get(&self, key: u64) -> Option<&Lines> {
        self.done.get(&key)?.as_ref()
    }

    pub fn ready(&self, key: u64) -> bool {
        self.done.contains_key(&key)
    }

    pub fn is_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    pub fn drain(&mut self) {
        while let Ok(result) = self.results.try_recv() {
            self.store(result);
        }
    }

    pub fn wait(&mut self, budget: Duration) {
        let deadline = Instant::now() + budget;
        while self.is_pending() {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.results.recv_timeout(left) {
                Ok(result) => self.store(result),
                Err(_) => break,
            }
        }
    }

    fn store(&mut self, (key, lines): (u64, Option<Lines>)) {
        if self.done.len() >= MAX_CACHED {
            self.done.clear();
        }
        self.pending.remove(&key);
        self.done.insert(key, lines);
    }
}

fn run(highlighter: &mut Highlighter, config: &HighlightConfiguration, src: &[u8]) -> Option<Lines> {
    let events = highlighter.highlight(config, src, None, None, |_| None).ok()?;
    let mut lines = vec![Vec::new()];
    let mut line_start = 0;
    let mut stack: Vec<Style> = Vec::new();
    for event in events {
        match event.ok()? {
            HighlightEvent::HighlightStart(h) => stack.push(CAPTURES[h.0].1),
            HighlightEvent::HighlightEnd => {
                stack.pop();
            }
            HighlightEvent::Source { mut start, end } => {
                while start < end {
                    let newline = src[start..end].iter().position(|&b| b == b'\n').map(|i| start + i);
                    let stop = newline.unwrap_or(end);
                    if let Some(style) = stack.last()
                        && stop > start
                    {
                        lines.last_mut()?.push((start - line_start, stop - line_start, *style));
                    }
                    match newline {
                        Some(i) => {
                            lines.push(Vec::new());
                            line_start = i + 1;
                            start = i + 1;
                        }
                        None => start = end,
                    }
                }
            }
        }
    }
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_compiles_and_highlights() {
        let langs = [
            ("a.rs", "fn main() { let x = \"s\"; }\n"),
            ("a.ts", "const x: number = 1;\n"),
            ("a.tsx", "const x = <div a=\"b\">{y}</div>;\n"),
            ("a.js", "function f() { return 1; }\n"),
            ("a.lua", "local x = require(\"y\")\n"),
            ("a.py", "def f():\n    return 'x'\n"),
            ("a.go", "package main\nfunc main() {}\n"),
            ("a.json", "{\"a\": 1}\n"),
            ("a.toml", "a = \"b\"\n"),
            ("a.yaml", "a: b\n"),
            ("a.md", "# title\n\ntext\n"),
            ("a.sh", "echo \"hi\"\n"),
            ("a.css", "a { color: red; }\n"),
            ("a.html", "<p class=\"x\">hi</p>\n"),
            ("a.tex", "\\section{Hi}\n\\begin{document}\n\\emph{a} $x^2$ % c\n\\end{document}\n"),
        ];
        let mut highlighter = Highlighter::new();
        for (path, src) in langs {
            let lang = Lang::detect(path).unwrap();
            let config = lang.config().unwrap_or_else(|| panic!("{path}: query failed to compile"));
            let lines = run(&mut highlighter, &config, src.as_bytes()).unwrap();
            assert!(lines.iter().any(|l| !l.is_empty()), "{path}: nothing highlighted");
        }
    }
}
