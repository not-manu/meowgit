### Benchmark results

2026-12-24, commit af730d0, on Linux, AMD EPYC 9V74 80-Core Processor, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.17 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **21 ms** | 60 ms | 36 ms | 34 ms | 30 ms |
| opens: diff | **21 ms** | 70 ms | 41 ms | n/a | n/a |
| opens: commits | **22 ms** | 104 ms | n/a | 34 ms | n/a |
| first commit | **2.1 ms** | 21 ms | n/a | n/a | 6.8 ms |
| next commit | **2.0 ms** | 15 ms | n/a | n/a | 6.6 ms |
| after holding j | **1.8 ms** | 14 ms | n/a | n/a | 5.0 ms |
| peak memory, just opened | 35 MB | 67 MB | 32 MB | 41 MB | **16 MB** |
| peak memory, browsing commits | **37 MB** | 79 MB | n/a | n/a | 66 MB |
| CPU time, just opened | 77 ms | 1892 ms | 70 ms | 68 ms | **42 ms** |
| CPU time, browsing commits | **169 ms** | 3081 ms | n/a | n/a | 5460 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.17 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **17 ms** | 41 ms | 23 ms | 32 ms | 19 ms |
| opens: diff | **17 ms** | 46 ms | 25 ms | n/a | n/a |
| opens: commits | **19 ms** | 69 ms | n/a | 32 ms | n/a |
| first commit | **1.9 ms** | 6.2 ms | n/a | n/a | 2.9 ms |
| next commit | **1.9 ms** | 5.4 ms | n/a | n/a | 2.7 ms |
| after holding j | **1.7 ms** | 4.8 ms | n/a | n/a | 2.2 ms |
| peak memory, just opened | 22 MB | 29 MB | 16 MB | 15 MB | **6.9 MB** |
| peak memory, browsing commits | 23 MB | 32 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 61 ms | 234 ms | 38 ms | 42 ms | **19 ms** |
| CPU time, browsing commits | **145 ms** | 778 ms | n/a | n/a | 382 ms |

Program size: meowgit 18.8 MB, lazygit 21.9 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.17 (af730d0) | 21 ms | 21 ms | 22 ms | 2.1 ms | 2.0 ms | 1.8 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 25 ms | 25 ms | 27 ms | 2.5 ms | 2.4 ms | 2.1 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.2 ms | 1.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.0 ms | 1.8 ms | 34 MB | 37 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.17 (af730d0) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
