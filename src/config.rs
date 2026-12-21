use std::borrow::Cow;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::ops::Range;
use std::path::{Path, PathBuf};

use toml_edit::{Document, Item};

use crate::themes;

pub static HINTS: Setting = Setting { key: "hints", label: "show keys in the bottom bar", default: Value::Bool(true) };
pub static AVATARS: Setting = Setting { key: "avatars", label: "profile pictures instead of letters", default: Value::Bool(true) };
pub static ICONS: Setting = Setting { key: "icons", label: "file icons, needs a nerd font", default: Value::Bool(true) };
pub static THEME: Setting = Setting { key: "theme", label: "colors", default: Value::Text(Cow::Borrowed(themes::DEFAULT)) };
pub static SIGNATURE: Setting = Setting { key: "signature", label: "add \"sent with meowgit\" to replies", default: Value::Bool(false) };
pub static ALL: [&Setting; 5] = [&THEME, &HINTS, &AVATARS, &ICONS, &SIGNATURE];

pub struct Setting {
    pub key: &'static str,
    pub label: &'static str,
    pub default: Value,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Bool(bool),
    Text(Cow<'static, str>),
}

impl Value {
    pub fn shown(&self) -> String {
        match self {
            Value::Bool(on) => if *on { "on" } else { "off" }.into(),
            Value::Text(text) => text.to_string(),
        }
    }

    fn wanted(&self) -> &'static str {
        match self {
            Value::Bool(_) => "true or false",
            Value::Text(_) => "text in quotes",
        }
    }
}

#[derive(Default)]
pub struct Config {
    path: Option<PathBuf>,
    values: HashMap<&'static str, Value>,
    pub problem: Option<String>,
}

impl Config {
    pub fn load() -> Self {
        let var = |name| std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from);
        let base = var("XDG_CONFIG_HOME").or_else(|| var("HOME").map(|home| home.join(".config")));
        Self::read(base.map(|b| b.join("meowgit").join("config.toml")))
    }

    fn read(path: Option<PathBuf>) -> Self {
        let mut config = Config { path, ..Default::default() };
        if let Err(problem) = config.fill() {
            config.problem = Some(problem);
        }
        config
    }

    fn fill(&mut self) -> Result<(), String> {
        let Some(path) = &self.path else { return Ok(()) };
        let text = contents(path)?;
        let doc = parse(&text)?;
        let mut result = Ok(());
        for setting in ALL {
            match find(&doc, &text, setting) {
                Ok(Some(Value::Text(name))) if setting.key == THEME.key && !themes::all().any(|(known, _)| known == name) => {
                    let span = doc.get_key_value(setting.key).and_then(|(key, _)| key.span());
                    result = result.and(Err(at(&text, span, &format!("no theme called {name:?}, using {}", themes::DEFAULT))));
                }
                Ok(Some(value)) => drop(self.values.insert(setting.key, value)),
                Ok(None) => {}
                Err(problem) => result = result.and(Err(problem)),
            }
        }
        result
    }

    pub fn get<'a>(&'a self, setting: &'a Setting) -> &'a Value {
        self.values.get(setting.key).unwrap_or(&setting.default)
    }

    pub fn on(&self, setting: &Setting) -> bool {
        *self.get(setting) == Value::Bool(true)
    }

    pub fn text<'a>(&'a self, setting: &'a Setting) -> &'a str {
        if let Value::Text(text) = self.get(setting) { text } else { "" }
    }

    pub fn set(&mut self, setting: &Setting, value: Value) -> Result<(), String> {
        let saved = self.save(setting, &value);
        self.values.insert(setting.key, value);
        saved.map_err(|problem| format!("not saved, {problem}"))
    }

    fn save(&self, setting: &Setting, value: &Value) -> Result<(), String> {
        let path = self.path.as_ref().ok_or("no home folder for config.toml")?;
        let text = contents(path)?;
        let doc = parse(&text)?;
        find(&doc, &text, setting)?;
        let mut doc = doc.into_mut();
        let mut new: toml_edit::Value = match value {
            Value::Bool(on) => (*on).into(),
            Value::Text(text) => text.as_ref().into(),
        };
        if let Some(old) = doc.get(setting.key).and_then(Item::as_value) {
            *new.decor_mut() = old.decor().clone();
        }
        doc[setting.key] = Item::Value(new);
        let write = || {
            std::fs::create_dir_all(path.parent().unwrap_or(path))?;
            std::fs::write(path, doc.to_string())
        };
        write().map_err(|e| format!("config.toml: {e}"))
    }
}

fn contents(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        text => text.map_err(|e| format!("config.toml: {e}")),
    }
}

fn parse(text: &str) -> Result<Document<&str>, String> {
    Document::parse(text).map_err(|e| at(text, e.span(), e.message().lines().next().unwrap_or("not valid toml")))
}

fn find(doc: &Document<&str>, text: &str, setting: &Setting) -> Result<Option<Value>, String> {
    let Some((key, item)) = doc.get_key_value(setting.key) else { return Ok(None) };
    let value = item.as_bool().map(Value::Bool).or_else(|| item.as_str().map(|s| Value::Text(s.to_string().into())));
    match value.filter(|v| std::mem::discriminant(v) == std::mem::discriminant(&setting.default)) {
        Some(value) => Ok(Some(value)),
        None => Err(at(text, key.span(), &format!("{} should be {}", setting.key, setting.default.wanted()))),
    }
}

fn at(text: &str, span: Option<Range<usize>>, what: &str) -> String {
    let start = span.map_or(0, |s| s.start.min(text.len()));
    let line = text.as_bytes()[..start].iter().filter(|&&b| b == b'\n').count() + 1;
    format!("config.toml line {line}: {what}")
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str, text: Option<&str>) -> Self {
            let dir = std::env::temp_dir().join(format!("mg-config-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let file = Scratch(dir.join("meowgit").join("config.toml"));
            if let Some(text) = text {
                std::fs::create_dir_all(file.0.parent().unwrap()).unwrap();
                std::fs::write(&file.0, text).unwrap();
            }
            file
        }

        fn load(&self) -> Config {
            Config::read(Some(self.0.clone()))
        }

        fn text(&self) -> String {
            std::fs::read_to_string(&self.0).unwrap()
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.0.parent().unwrap().parent().unwrap());
        }
    }

    #[test]
    fn missing_file_is_only_created_by_a_change() {
        let file = Scratch::new("missing", None);
        let mut config = file.load();
        assert!(config.problem.is_none() && config.on(&HINTS) && config.on(&AVATARS));
        assert!(!file.0.exists());
        config.set(&HINTS, Value::Bool(false)).unwrap();
        assert_eq!(file.text(), "hints = false\n");
        assert!(!config.on(&HINTS) && !file.load().on(&HINTS));
    }

    #[test]
    fn saving_keeps_everything_else() {
        let text = "# mine\nhints = true # keep me\n\nfuture = [1, 2] # unknown\navatars = false\n\n[table]\nx = 1\n";
        let file = Scratch::new("keeps", Some(text));
        let mut config = file.load();
        assert!(config.problem.is_none() && !config.on(&AVATARS));
        config.set(&HINTS, Value::Bool(false)).unwrap();
        assert_eq!(file.text(), text.replace("hints = true", "hints = false"));
        std::fs::write(&file.0, "[table]\nx = 1").unwrap();
        config.set(&AVATARS, Value::Bool(true)).unwrap();
        let saved = file.text();
        assert!(saved.contains("[table]\nx = 1") && file.load().on(&AVATARS), "{saved}");
    }

    #[test]
    fn broken_file_gives_defaults_and_stays_untouched() {
        let text = "avatars = false\nhints = \n";
        let file = Scratch::new("broken", Some(text));
        let mut config = file.load();
        assert!(config.problem.as_ref().is_some_and(|p| p.starts_with("config.toml line 2: ")), "{:?}", config.problem);
        assert!(config.on(&HINTS) && config.on(&AVATARS));
        assert!(config.set(&HINTS, Value::Bool(false)).is_err_and(|e| e.starts_with("not saved, config.toml line 2: ")));
        assert!(!config.on(&HINTS));
        assert_eq!(file.text(), text);
    }

    #[test]
    fn unknown_theme_gives_the_default_until_one_is_chosen() {
        let text = "icons = false\ntheme = \"nrod\" # mine\n";
        let file = Scratch::new("theme", Some(text));
        let mut config = file.load();
        assert_eq!(config.problem.as_deref(), Some("config.toml line 2: no theme called \"nrod\", using flexoki-dark"));
        assert_eq!((config.text(&THEME), config.on(&ICONS)), (themes::DEFAULT, false));
        config.set(&ICONS, Value::Bool(true)).unwrap();
        assert_eq!(file.text(), text.replace("false", "true"));
        config.set(&THEME, Value::Text("nord".into())).unwrap();
        assert_eq!(file.text(), "icons = true\ntheme = \"nord\" # mine\n");
        assert!(file.load().problem.is_none() && file.load().text(&THEME) == "nord");
    }

    #[test]
    fn wrongly_typed_value_is_reported_and_kept() {
        let file = Scratch::new("typed", Some("avatars = false\n\nhints = \"yes\"\n"));
        let mut config = file.load();
        assert_eq!(config.problem.as_deref(), Some("config.toml line 3: hints should be true or false"));
        assert!(config.on(&HINTS) && !config.on(&AVATARS));
        assert!(config.set(&HINTS, Value::Bool(false)).is_err());
        config.set(&AVATARS, Value::Bool(true)).unwrap();
        assert_eq!(file.text(), "avatars = true\n\nhints = \"yes\"\n");
    }
}
