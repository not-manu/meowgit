### meowgit

The fastest Git TUI. Built for humans and agents.

Written in Rust, opens instantly.

![meowgit](docs/shots/demo-fbc45675.gif)

### Try it out (without installing)

```sh
bunx meowgit@latest
```

#### Install

```sh
bun add -g meowgit
```

Then run `mg` (or `meowgit`) in any repo.

### Settings

Press `,` in the app to change them. They're saved in `~/.config/meowgit/config.toml`.

| setting | default | what it does |
| --- | --- | --- |
| `theme` | `"flexoki-dark"` | colors, with a live preview while you pick |
| `icons` | `true` | file icons |
| `avatars` | `true` | profile pictures instead of letters |
| `hints` | `true` | keys in the bottom bar |
| `signature` | `false` | adds "sent with meowgit" to GitHub replies |

Icons need a [Nerd Font](https://www.nerdfonts.com). Ghostty and Kitty have the symbols built in.
