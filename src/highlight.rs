use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::{Arc, Mutex, Once, OnceLock};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use ratatui::style::{Modifier, Style};
use tree_sitter_highlight::{HighlightConfiguration, HighlightEvent, Highlighter};

use crate::theme::*;
use crate::tree;

const MAX_BYTES: usize = 256 * 1024;
const MAX_WARM: usize = 3;
const WORKERS: usize = 3;

const LANGS: usize = Lang::Vue as usize + 1;

static CONFIGS: [OnceLock<Option<HighlightConfiguration>>; LANGS] = [const { OnceLock::new() }; LANGS];
static LOADERS: [Once; LANGS] = [const { Once::new() }; LANGS];

const TSX_FRAGMENTS: &str = r#"
(html_comment) @comment
(ERROR (member_expression property: (property_identifier) @function.method) . "(")
"#;
const ASTRO: &str = r#"["{" "}" "---"] @punctuation"#;
const SVELTE: &str = r##"
["{" "}"] @punctuation
[(block_start_tag) (block_tag) (block_end_tag) (expression_tag) "as"] @keyword
(snippet_name) @function
"##;
const VUE: &str = r##"
["{{" "}}" ":" "@" "#" "." "[" "]"] @punctuation
[(directive_name) (directive_value) (dynamic_directive_inner_value) (directive_modifier)] @attribute
(directive_attribute (quoted_attribute_value (attribute_value) @none))
"##;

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
    Astro,
    Svelte,
    Vue,
}

impl Lang {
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
            "astro" => Lang::Astro,
            "svelte" => Lang::Svelte,
            "vue" => Lang::Vue,
            _ => return None,
        })
    }

    fn load_ms(self) -> u32 {
        match self {
            Lang::Latex => 22,
            Lang::Rust | Lang::TypeScript | Lang::Tsx | Lang::Astro | Lang::Svelte | Lang::Vue => 13,
            Lang::JavaScript => 5,
            Lang::Python | Lang::Bash | Lang::Yaml => 3,
            Lang::Markdown | Lang::Lua | Lang::Go => 1,
            Lang::Json | Lang::Toml | Lang::Css | Lang::Html => 0,
        }
    }

    fn config(self) -> Option<&'static HighlightConfiguration> {
        CONFIGS[self as usize].get_or_init(|| self.load()).as_ref()
    }

    fn warm(self) {
        if self.load_ms() > 0 {
            LOADERS[self as usize].call_once(|| _ = std::thread::spawn(move || self.config()));
        }
    }

    fn load(self) -> Option<HighlightConfiguration> {
        use tree_sitter_javascript as js;
        use tree_sitter_typescript as ts;
        let (script, injections) = match self {
            Lang::Html => (None, tree_sitter_html::INJECTIONS_QUERY),
            Lang::Astro => (Some(Lang::Tsx), include_str!("astro.scm")),
            Lang::Svelte => (Some(Lang::TypeScript), include_str!("svelte.scm")),
            Lang::Vue => (Some(Lang::TypeScript), include_str!("vue.scm")),
            _ => (None, ""),
        };
        script.and_then(Lang::config);
        let (language, highlights, locals): (tree_sitter::Language, String, String) = match self {
            Lang::Rust => (tree_sitter_rust::LANGUAGE.into(), tree_sitter_rust::HIGHLIGHTS_QUERY.into(), String::new()),
            Lang::TypeScript => (
                ts::LANGUAGE_TYPESCRIPT.into(),
                [ts::HIGHLIGHTS_QUERY, js::HIGHLIGHT_QUERY].concat(),
                [ts::LOCALS_QUERY, js::LOCALS_QUERY].concat(),
            ),
            Lang::Tsx => (
                ts::LANGUAGE_TSX.into(),
                [ts::HIGHLIGHTS_QUERY, js::JSX_HIGHLIGHT_QUERY, js::HIGHLIGHT_QUERY, TSX_FRAGMENTS].concat(),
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
            Lang::Astro => (tree_sitter_astro_next::LANGUAGE.into(), [tree_sitter_html::HIGHLIGHTS_QUERY, ASTRO].concat(), String::new()),
            Lang::Svelte => (tree_sitter_svelte_ng::LANGUAGE.into(), [tree_sitter_html::HIGHLIGHTS_QUERY, SVELTE].concat(), String::new()),
            Lang::Vue => (tree_sitter_vue_next::LANGUAGE.into(), [tree_sitter_html::HIGHLIGHTS_QUERY, VUE].concat(), String::new()),
        };
        let mut config = HighlightConfiguration::new(language, "mg", &highlights, injections, &locals).ok()?;
        config.configure(&CAPTURES.iter().map(|(name, _)| *name).collect::<Vec<_>>());
        Some(config)
    }
}

const fn fg(color: ratatui::style::Color) -> Style {
    Style::new().fg(color).add_modifier(CODE)
}

const fn bold(color: ratatui::style::Color) -> Style {
    fg(color).add_modifier(Modifier::BOLD)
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

#[derive(Default)]
pub struct Warmup {
    first: Option<String>,
    langs: Vec<Lang>,
}

impl Warmup {
    pub fn found(&mut self, path: &str) {
        let Some(lang) = Lang::detect(path).filter(|l| l.load_ms() > 0 && !self.langs.contains(l)) else { return };
        if self.langs.len() < MAX_WARM && self.first.as_ref().is_none_or(|first| tree::sorts_before(path, first)) {
            self.first = Some(path.to_string());
            self.langs.push(lang);
            lang.warm();
        }
    }
}

pub fn load_slowest<'a>(paths: impl Iterator<Item = &'a str>) {
    if let Some(lang) = paths.filter_map(Lang::detect).max_by_key(|l| l.load_ms()) {
        lang.config();
    }
}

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
    done: HashMap<u64, (u64, Option<Lines>)>,
    pending: HashSet<u64>,
}

impl Cache {
    pub fn new() -> Self {
        let (jobs, rx) = channel::<Job>();
        let (tx, results) = channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = generation.clone();
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..WORKERS {
            let (rx, tx, current) = (rx.clone(), tx.clone(), current.clone());
            std::thread::spawn(move || {
                let mut highlighter = Highlighter::new();
                while let Some(job) = next_job(&rx) {
                    if job.generation < current.load(Ordering::Relaxed) {
                        continue;
                    }
                    let lines = job.lang.config().and_then(|c| run(&mut highlighter, c, &job.src));
                    if tx.send((job.key, lines)).is_err() {
                        break;
                    }
                }
            });
        }
        Cache { jobs, results, generation, done: HashMap::new(), pending: HashSet::new() }
    }

    pub fn next_generation(&mut self) {
        let last = self.generation.fetch_add(1, Ordering::Relaxed);
        for key in self.pending.drain() {
            self.done.remove(&key);
        }
        if self.done.len() >= MAX_CACHED {
            self.done.retain(|_, (used, _)| *used == last);
        }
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
        let generation = self.generation.load(Ordering::Relaxed);
        if let Some((used, _)) = self.done.get_mut(&key) {
            *used = generation;
        } else if self.pending.insert(key) {
            if self.pending.len() > 1 {
                lang.warm();
            }
            let _ = self.jobs.send(Job { key, lang, src: src.to_vec(), generation });
        }
        Some(key)
    }

    pub fn blend(&mut self, lang: Option<Lang>, src: &[u8], sides: [Option<u64>; 2], origin: &[(usize, usize)]) {
        let lines: Option<Lines> = origin.iter().map(|&(side, n)| Some(self.get(sides[side]?)?.get(n).cloned().unwrap_or_default())).collect();
        if let (Some(key), Some(lines)) = (self.request(lang, src), lines) {
            self.done.entry(key).or_insert((self.generation.load(Ordering::Relaxed), Some(lines)));
        }
    }

    pub fn get(&self, key: u64) -> Option<&Lines> {
        self.done.get(&key)?.1.as_ref()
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
        self.pending.remove(&key);
        self.done.insert(key, (self.generation.load(Ordering::Relaxed), lines));
    }
}

fn next_job(jobs: &Mutex<Receiver<Job>>) -> Option<Job> {
    jobs.lock().ok()?.recv().ok()
}

fn embedded<'a>(name: &str) -> Option<&'a HighlightConfiguration> {
    match name {
        "javascript" => Lang::JavaScript.config(),
        "typescript" => Lang::TypeScript.config(),
        "tsx" => Lang::Tsx.config(),
        "css" => Lang::Css.config(),
        _ => None,
    }
}

fn run(highlighter: &mut Highlighter, config: &HighlightConfiguration, src: &[u8]) -> Option<Lines> {
    let events = highlighter.highlight(config, src, None, None, embedded).ok()?;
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
    use ratatui::style::Color;

    type Expected = &'static [(usize, &'static str, Color)];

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
            ("a.astro", "---\nconst x = 1;\n---\n<p class=\"a\">{x}</p>\n"),
            ("a.svelte", "{#if x}<p class=\"a\">{x}</p>{/if}\n"),
            ("a.vue", "<template><p class=\"a\">{{ x }}</p></template>\n"),
        ];
        let mut highlighter = Highlighter::new();
        for (path, src) in langs {
            let lang = Lang::detect(path).unwrap();
            let config = lang.config().unwrap_or_else(|| panic!("{path}: query failed to compile"));
            let lines = run(&mut highlighter, config, src.as_bytes()).unwrap();
            assert!(lines.iter().any(|l| !l.is_empty()), "{path}: nothing highlighted");
        }
    }

    #[test]
    fn colors_the_languages_inside_markup() {
        let files: [(&str, &str, Expected); 4] = [
            (
                "a.html",
                "<p class=\"x\">hi</p>\n<script>\nreturn 1;\n</script>\n<style>\np { color: red; }\n</style>\n",
                &[(0, "class", YELLOW), (2, "return", GREEN), (5, "color", BLUE)],
            ),
            (
                "a.astro",
                "---\nconst x = 1;\n---\n<p class={y.size}>{b.map((c) => <em>{c}</em>)}</p>\n<script>\nreturn 1;\n</script>\n<style>\np { color: red; }\n</style>\n",
                &[
                    (1, "const", GREEN),
                    (3, "class", YELLOW),
                    (3, "size", BLUE),
                    (3, "map", ORANGE),
                    (3, "em", BLUE),
                    (5, "return", GREEN),
                    (8, "color", BLUE),
                ],
            ),
            (
                "a.svelte",
                "<script lang=\"ts\">\nconst x = 1;\n</script>\n{#each a.list as b}\n<p on:click={() => go(2)}>{b.name}</p>\n{/each}\n<style>\np { color: red; }\n</style>\n",
                &[
                    (1, "const", GREEN),
                    (3, "#each", GREEN),
                    (3, "list", BLUE),
                    (3, "as", GREEN),
                    (4, "on:click", YELLOW),
                    (4, "go", ORANGE),
                    (4, "name", BLUE),
                    (5, "/each", GREEN),
                    (7, "color", BLUE),
                ],
            ),
            (
                "a.vue",
                "<script setup>\nconst x = 1;\n</script>\n<template>\n<p v-if=\"x > 2\" @click=\"go(x)\" class=\"c\">{{ b.name }}</p>\n</template>\n<style>\np { color: red; }\n</style>\n",
                &[
                    (1, "const", GREEN),
                    (4, "v-if", YELLOW),
                    (4, "x", TX),
                    (4, "2", PURPLE),
                    (4, "click", YELLOW),
                    (4, "go", ORANGE),
                    (4, "c\"", CYAN),
                    (4, "name", BLUE),
                    (7, "color", BLUE),
                ],
            ),
        ];
        for (path, src, expected) in files {
            let lines = run(&mut Highlighter::new(), Lang::detect(path).unwrap().config().unwrap(), src.as_bytes()).unwrap();
            for &(line, text, color) in expected {
                let start = src.lines().nth(line).unwrap().find(text).unwrap();
                let end = start + text.trim_end_matches('"').len();
                let found = lines[line].iter().rfind(|(s, e, _)| *s <= start && end <= *e).and_then(|(_, _, style)| style.fg);
                assert_eq!(found, Some(color), "{path}: {text}");
            }
        }
    }

    #[test]
    fn warms_languages_likely_to_be_shown_first() {
        let mut warmup = Warmup::default();
        for path in ["README.md", "b.lock", "a.toml", "z.go", "src/x.md", "src/lua/y.lua", "tools/z.py", "lib/z.yaml", "a/a.sh"] {
            warmup.found(path);
        }
        assert!(warmup.langs == [Lang::Markdown, Lang::Lua, Lang::Yaml]);
    }

    #[test]
    fn colors_files_of_several_languages() {
        let mut cache = Cache::new();
        let files = [("a.go", "package main\n"), ("b.lua", "local x = 1\n"), ("c.py", "import os\n"), ("d.json", "{\"a\": 1}\n"), ("e.css", "a { color: red; }\n")];
        let keys = files.map(|(path, src)| cache.request(Lang::detect(path), src.as_bytes()).unwrap());
        cache.wait(Duration::from_secs(20));
        assert!(!cache.is_pending() && keys.iter().all(|&key| cache.get(key).is_some_and(|lines| !lines[0].is_empty())));
    }

    #[test]
    fn keeps_the_colors_of_a_huge_diff_until_it_is_left() {
        let mut cache = Cache::new();
        let request = |cache: &mut Cache, from: usize, count: usize| -> Vec<u64> {
            cache.next_generation();
            let keys = (from..from + count).map(|n| cache.request(Some(Lang::Json), format!("[{n}]\n").as_bytes()).unwrap()).collect();
            cache.wait(Duration::from_secs(20));
            keys
        };
        let huge = request(&mut cache, 0, MAX_CACHED + 100);
        assert!(huge.iter().all(|&key| cache.get(key).is_some()));
        request(&mut cache, 0, MAX_CACHED + 100);
        assert!(huge.iter().all(|&key| cache.get(key).is_some()));
        request(&mut cache, 5000, 1);
        request(&mut cache, 5000, 1);
        assert_eq!(cache.done.len(), 1);
    }
}
