const FILE: char = '\u{f15b}';

pub fn folder(open: bool) -> char {
    if open { '\u{e5fe}' } else { '\u{e5ff}' }
}

pub fn file(name: &str) -> char {
    let name = name.to_ascii_lowercase();
    by_name(&name).or_else(|| by_extension(name.rsplit_once('.')?.1)).unwrap_or(FILE)
}

fn by_name(name: &str) -> Option<char> {
    Some(match name {
        "package.json" | "package-lock.json" | ".npmrc" | ".npmignore" => '\u{e616}',
        "yarn.lock" => '\u{e6a7}',
        "wrangler.jsonc" | "wrangler.json" | "wrangler.toml" | "worker-configuration.d.ts" => '\u{e792}',
        "makefile" | "gnumakefile" | "justfile" => '\u{e673}',
        "cmakelists.txt" => '\u{e794}',
        "gemfile" | "rakefile" => '\u{e605}',
        "jenkinsfile" => '\u{e66e}',
        "go.mod" | "go.sum" => '\u{e627}',
        "favicon.ico" => '\u{e623}',
        ".gitignore" | ".gitattributes" | ".gitmodules" | ".gitkeep" | ".git-blame-ignore-revs" => '\u{e65d}',
        ".gitlab-ci.yml" => '\u{e65c}',
        ".ds_store" => '\u{f179}',
        ".editorconfig" => '\u{e652}',
        ".prettierrc" | ".prettierignore" => '\u{e6b4}',
        ".eslintrc" | ".eslintignore" => '\u{e655}',
        ".vimrc" => '\u{e62b}',
        ".zshrc" | ".zshenv" | ".zprofile" => '\u{e6b9}',
        ".bashrc" | ".bash_profile" | ".profile" => '\u{e691}',
        "codeowners" => '\u{e65b}',
        _ if name.starts_with("dockerfile") || name.starts_with("docker-compose.") || name == ".dockerignore" => '\u{e650}',
        _ if name.starts_with("license") || name.starts_with("licence") || name == "copying" => '\u{e60a}',
        _ if name.starts_with("tsconfig.") => '\u{e69d}',
        _ if name.starts_with("eslint.config.") || name.starts_with(".eslintrc.") => '\u{e655}',
        _ if name.starts_with("prettier.config.") || name.starts_with(".prettierrc.") => '\u{e6b4}',
        _ if name.starts_with("webpack.config.") => '\u{e6a3}',
        _ if name.starts_with("rollup.config.") => '\u{e689}',
        _ if name.starts_with(".env") => '\u{e615}',
        _ => return None,
    })
}

fn by_extension(extension: &str) -> Option<char> {
    Some(match extension {
        "rs" => '\u{e68b}',
        "ts" | "mts" | "cts" => '\u{e628}',
        "tsx" | "jsx" => '\u{e625}',
        "js" | "mjs" | "cjs" => '\u{e60c}',
        "py" | "pyi" => '\u{e606}',
        "ipynb" => '\u{e678}',
        "go" => '\u{e627}',
        "lua" => '\u{e620}',
        "css" => '\u{e614}',
        "scss" | "sass" => '\u{e603}',
        "less" | "json" | "jsonc" | "json5" => '\u{e60b}',
        "styl" => '\u{e600}',
        "html" | "htm" => '\u{e60e}',
        "astro" => '\u{e6b3}',
        "svelte" => '\u{e697}',
        "vue" => '\u{e6a0}',
        "sh" | "bash" | "fish" | "ksh" => '\u{e691}',
        "zsh" => '\u{e6b9}',
        "ps1" | "psm1" => '\u{e683}',
        "bat" | "cmd" => '\u{e629}',
        "zig" | "zon" => '\u{e6a9}',
        "swift" => '\u{e699}',
        "kt" | "kts" => '\u{e634}',
        "rb" | "gemspec" | "rake" => '\u{e605}',
        "erb" => '\u{e604}',
        "nix" => '\u{f313}',
        "c" | "h" | "m" => '\u{e649}',
        "cpp" | "cc" | "cxx" | "hpp" | "hh" | "mm" => '\u{e646}',
        "cs" => '\u{e648}',
        "fs" | "fsx" => '\u{e65a}',
        "java" | "jar" => '\u{e66d}',
        "gradle" => '\u{e660}',
        "scala" | "sc" => '\u{e68e}',
        "sbt" => '\u{e68d}',
        "groovy" => '\u{e775}',
        "clj" | "cljs" | "cljc" | "edn" => '\u{e642}',
        "ex" => '\u{e62d}',
        "exs" | "heex" => '\u{e653}',
        "erl" | "hrl" => '\u{e7b1}',
        "elm" => '\u{e62c}',
        "hs" => '\u{e61f}',
        "ml" | "mli" => '\u{e67a}',
        "nim" => '\u{e677}',
        "cr" => '\u{e62f}',
        "d" => '\u{e651}',
        "v" => '\u{e6ac}',
        "dart" => '\u{e64c}',
        "jl" => '\u{e624}',
        "r" | "rmd" => '\u{e68a}',
        "pl" | "pm" => '\u{e67e}',
        "php" => '\u{e608}',
        "el" => '\u{e632}',
        "lisp" => '\u{e6b0}',
        "scm" | "rkt" => '\u{e6b1}',
        "vim" => '\u{e62b}',
        "asm" | "s" => '\u{e637}',
        "wasm" => '\u{e6a1}',
        "wat" => '\u{e6a2}',
        "tf" | "tfvars" | "hcl" => '\u{e69a}',
        "graphql" | "gql" => '\u{e662}',
        "prisma" => '\u{e684}',
        "tex" | "sty" | "cls" | "bib" => '\u{e69b}',
        "glsl" | "vert" | "frag" | "wgsl" | "hlsl" | "metal" => '\u{f1b2}',
        "toml" => '\u{e6b2}',
        "xml" | "plist" | "xsd" => '\u{e619}',
        "yaml" | "yml" | "ini" | "conf" | "cfg" | "properties" | "env" => '\u{e615}',
        "md" | "mdx" | "mdenc" | "markdown" => '\u{e609}',
        "org" => '\u{e633}',
        "txt" | "text" | "rst" | "log" => '\u{f15c}',
        "lock" => '\u{e672}',
        "pem" | "crt" | "cer" | "key" | "pub" => '\u{f084}',
        "sql" | "db" | "sqlite" | "sqlite3" => '\u{e64d}',
        "csv" | "tsv" => '\u{e64a}',
        "svg" => '\u{e698}',
        "psd" => '\u{e67f}',
        "ai" => '\u{e669}',
        "fig" => '\u{e7da}',
        "blend" => '\u{e766}',
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "avif" | "ico" | "bmp" | "tiff" | "heic" | "aseprite" | "ase" => '\u{e60d}',
        "pdf" => '\u{e67d}',
        "docx" | "doc" => '\u{e6a5}',
        "xlsx" | "xls" => '\u{e6a6}',
        "pptx" | "ppt" => '\u{f1c4}',
        "epub" => '\u{f02d}',
        "mp4" | "mov" | "mkv" | "webm" | "avi" => '\u{e69f}',
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => '\u{e638}',
        "zip" | "tar" | "gz" | "tgz" | "xz" | "bz2" | "zst" | "7z" | "rar" | "dmg" => '\u{e6aa}',
        "ttf" | "otf" | "woff" | "woff2" => '\u{e659}',
        "patch" | "diff" => '\u{f440}',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use unicode_width::UnicodeWidthChar;

    use super::*;

    #[test]
    fn known_names_win_over_extensions() {
        assert_eq!(file("main.rs"), file("lib.rs"));
        assert_eq!(file("PHOTO.PNG"), file("photo.png"));
        assert_ne!(file("package.json"), file("data.json"));
        assert_eq!(file("Dockerfile.dev"), file("Dockerfile"));
        assert_eq!(file("worker.d.ts"), file("worker.ts"));
        assert_eq!([file("unknown.thing"), file("noextension"), file("")], [FILE; 3]);
    }

    #[test]
    fn icons_are_one_cell_wide() {
        for icon in ["a.rs", "a.nix", "a.pptx", "a.patch", "a.fig", "README", "wrangler.toml"].map(file).into_iter().chain([true, false].map(folder)) {
            assert_eq!(icon.width(), Some(1));
        }
    }

    #[test]
    fn every_coloured_extension_has_its_own_icon() {
        for name in crate::theme::coloured_names() {
            assert_ne!(file(&name), FILE, "{name}");
        }
    }
}
