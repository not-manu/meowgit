### How meowgit compares

meowgit 0.3.13, lazygit 0.68.0, gitui 0.28.1, gitu 0.44.0 and tig 2.6.1, all with their default setup.

"yes" means built in, "no" means missing, and anything else is explained in the cell.

| | meowgit | lazygit | gitui | gitu | tig |
|---|:-:|:-:|:-:|:-:|:-:|
| **Viewing** | | | | | |
| Diff updates as you move through commits | yes | yes | no | no | in split view |
| Syntax highlighted diffs | yes | with an external tool | no | yes | no |
| Commit graph | yes | yes | no | yes | yes |
| Search inside every changed file at once | yes | no | no | yes | no |
| Blame | no | no | yes | yes | yes |
| File history | no | yes | yes | no | yes |
| **Changing** | | | | | |
| Stage files | yes | yes | yes | yes | yes |
| Stage hunks and lines | no | yes | yes | yes | yes |
| Commit | yes | yes | yes | opens your editor | opens your editor |
| Amend the last commit | no | yes | yes | yes | no |
| Reword an older commit | yes | yes | yes | through rebase | no |
| Drop a commit | yes | yes | no | through rebase | no |
| Interactive rebase | no | yes | no | yes | no |
| Cherry-pick | no | yes | no | yes | yes |
| Stash | no | yes | yes | yes | yes |
| Create and delete branches | no | yes | yes | yes | delete only |
| Push and pull | yes | yes | yes | yes | no |
| Undo | no | yes | last commit only | no | no |
| Worktrees | no | yes | no | no | no |
| **GitHub** | | | | | |
| Actions runs and jobs | yes | no | no | no | no |
| Pull requests | no | yes | no | no | no |
| **Using it** | | | | | |
| Mouse | yes | yes | no | off by default | off by default |
| Command palette | yes | keybindings menu | help screen | help menu | command prompt |
| Vim editing for commit messages | yes | no | no | in your editor | in your editor |
| Pick a repo when started outside one | yes | recent repos | no | no | no |
| Custom keys | no | yes | yes | yes | yes |
| Custom commands | no | yes | no | no | yes |
| Windows | no | yes | yes | yes | yes |

### Running the benchmark

```sh
bench/run.sh
```

It needs `uv`, `unzip`, a Rust toolchain, a C compiler and ncurses, on macOS or x86-64 Linux. The latest release of each tool goes into `.tmp/bench`, and nothing is installed or added to your PATH.

Every tool runs in a real 160×50 terminal with a clean config, the same repos and no remote. Timing stops when the content is on screen, not at the first byte of output.

- **opens:** from launch until the changed file, its diff and the newest commit are visible. tig starts in its status view, which has no diff or commits.
- **first commit:** from opening the commit list until the newest commit's diff is visible. In meowgit this includes loading that language's colours.
- **next commit:** from pressing the key until that commit's diff is visible.
- **after holding j:** 40 presses, 30ms apart, timed from the last press until the final diff is visible.
- **peak memory:** the largest single process, including any `git` it started. meowgit loads commits 200 at a time, while tig loads the whole history.
- **CPU time:** everything used during the session, including `git`.

gitui and gitu don't show diffs as you move through commits, so they have no scrolling results. gitu also starts with diffs folded, so it has no diff time.
