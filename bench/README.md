### How meowgit compares

meowgit 0.3.13, lazygit 0.68.0, gitui 0.28.1, gitu 0.44.0 and tig 2.6.1, all with their default setup.

✅ built in, ❌ missing. Anything in between is explained in the cell.

| | meowgit | lazygit | gitui | gitu | tig |
|---|:-:|:-:|:-:|:-:|:-:|
| **Viewing** | | | | | |
| Diff updates as you move through commits | ✅ | ✅ | ❌ | ❌ | in split view |
| Syntax highlighted diffs | ✅ | with an external tool | ❌ | ✅ | ❌ |
| Commit graph | ✅ | ✅ | ❌ | ✅ | ✅ |
| Search inside every changed file at once | ✅ | ❌ | ❌ | ✅ | ❌ |
| Blame | ❌ | ❌ | ✅ | ✅ | ✅ |
| File history | ❌ | ✅ | ✅ | ❌ | ✅ |
| **Changing** | | | | | |
| Stage files | ✅ | ✅ | ✅ | ✅ | ✅ |
| Stage hunks and lines | ❌ | ✅ | ✅ | ✅ | ✅ |
| Commit | ✅ | ✅ | ✅ | opens your editor | opens your editor |
| Amend the last commit | ❌ | ✅ | ✅ | ✅ | ❌ |
| Reword an older commit | ✅ | ✅ | ✅ | through rebase | ❌ |
| Drop a commit | ✅ | ✅ | ❌ | through rebase | ❌ |
| Interactive rebase | ❌ | ✅ | ❌ | ✅ | ❌ |
| Cherry-pick | ❌ | ✅ | ❌ | ✅ | ✅ |
| Stash | ❌ | ✅ | ✅ | ✅ | ✅ |
| Create and delete branches | ❌ | ✅ | ✅ | ✅ | delete only |
| Push and pull | ✅ | ✅ | ✅ | ✅ | ❌ |
| Undo | ❌ | ✅ | last commit only | ❌ | ❌ |
| Worktrees | ❌ | ✅ | ❌ | ❌ | ❌ |
| **GitHub** | | | | | |
| Actions runs and jobs | ✅ | ❌ | ❌ | ❌ | ❌ |
| Pull requests | ❌ | ✅ | ❌ | ❌ | ❌ |
| **Using it** | | | | | |
| Mouse | ✅ | ✅ | ❌ | off by default | off by default |
| Command palette | ✅ | keybindings menu | help screen | help menu | command prompt |
| Vim editing for commit messages | ✅ | ❌ | ❌ | in your editor | in your editor |
| Pick a repo when started outside one | ✅ | recent repos | ❌ | ❌ | ❌ |
| Custom keys | ❌ | ✅ | ✅ | ✅ | ✅ |
| Custom commands | ❌ | ✅ | ❌ | ❌ | ✅ |
| Windows | ❌ | ✅ | ✅ | ✅ | ✅ |

### Results

Lower is better, and the best in each row is bold. The time and memory rows are explained [below](#how-it-works).

<!-- results -->
December 21, 2026, macOS 26.7.3, Apple M4, 10 cores.

#### git repo, 77,403 commits

|  | meowgit 0.3.13 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **15 ms** | 139 ms | 18 ms | 73 ms | 101 ms |
| opens: diff | **15 ms** | 157 ms | 21 ms | n/a | n/a |
| opens: commits | **16 ms** | 586 ms | n/a | 73 ms | n/a |
| first commit | **12 ms** | 24 ms | n/a | n/a | 14 ms |
| next commit | **1.3 ms** | 23 ms | n/a | n/a | 14 ms |
| after holding j | **5.5 ms** | 21 ms | n/a | n/a | 15 ms |
| peak memory, just opened | 23 MB | 134 MB | 27 MB | 35 MB | **14 MB** |
| peak memory, browsing commits | **28 MB** | 134 MB | n/a | n/a | 133 MB |
| CPU time, just opened | **40 ms** | 2010 ms | 50 ms | 99 ms | 118 ms |
| CPU time, browsing commits | **231 ms** | 3150 ms | n/a | n/a | 4914 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.13 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **12 ms** | 131 ms | **12 ms** | 65 ms | 91 ms |
| opens: diff | **12 ms** | 145 ms | 13 ms | n/a | n/a |
| opens: commits | **15 ms** | 242 ms | n/a | 65 ms | n/a |
| first commit | **12 ms** | 16 ms | n/a | n/a | 14 ms |
| next commit | **1.2 ms** | 16 ms | n/a | n/a | 14 ms |
| after holding j | **4.5 ms** | 15 ms | n/a | n/a | 12 ms |
| peak memory, just opened | 13 MB | 34 MB | 17 MB | 22 MB | **5.3 MB** |
| peak memory, browsing commits | 19 MB | 39 MB | n/a | n/a | **14 MB** |
| CPU time, just opened | 26 ms | 842 ms | **22 ms** | 56 ms | 76 ms |
| CPU time, browsing commits | **217 ms** | 1746 ms | n/a | n/a | 1325 ms |

Program size: meowgit 16.7 MB, lazygit 21.0 MB, gitui 10.3 MB, gitu 44.9 MB, tig 0.7 MB.

<!-- /results -->

CI reruns this [every week and on every release](https://github.com/not-manu/meowgit/tree/bench-results), always against the newest version of each tool.

### Running the benchmark

```sh
bench/run.sh --quick
```

Compares your code with the last meowgit release in about a minute, plus build time. It fails if anything is over 25% and 2 ms slower, or uses over 50% and 1 MB more memory. A bad result is measured twice before it counts. CI runs this on every push to `main` and every pull request.

```sh
bench/run.sh
```

Compares meowgit with the other tools in about 4 minutes and updates the results above. The latest release of each one goes into `.tmp/bench`, and nothing is installed or added to your PATH.

Both need `uv` and a Rust toolchain, on an Apple silicon Mac or x86-64 Linux. The full run also needs `unzip`, a C compiler and ncurses, and Linux needs GNU `time`.

### How it works

Every tool runs in a real 160×50 terminal with a clean config, the same repos and no remote. Timing stops when the content is on screen, not at the first byte of output. The table shows medians.

The CPU is kept awake before each measurement, so every run starts the same. On a Mac that has been idle, every tool takes noticeably longer to open.

- **opens:** from launch until the changed file, its diff and the newest commit are visible. tig starts in its status view, which has no diff or commits.
- **first commit:** from opening the commit list until the newest commit's diff is visible. In meowgit this includes loading that language's colours.
- **next commit:** from pressing the key until that commit's diff is visible.
- **after holding j:** 40 presses, 30ms apart, timed from the last press until the final diff is visible.
- **peak memory:** the largest single process, including any `git` it started. meowgit loads commits 200 at a time, while tig loads the whole history.
- **CPU time:** everything used during the session, including `git`.

gitui and gitu don't show diffs as you move through commits, so they have no scrolling results. gitu also starts with diffs folded, so it has no diff time.
