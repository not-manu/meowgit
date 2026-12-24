### Benchmark results

2026-12-24, commit c405eaf, on Linux, Intel(R) Xeon(R) 6975P-C, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.15 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **17 ms** | 48 ms | 28 ms | 28 ms | 24 ms |
| opens: diff | **17 ms** | 59 ms | 32 ms | n/a | n/a |
| opens: commits | **18 ms** | 84 ms | n/a | 28 ms | n/a |
| first commit | **2.1 ms** | 17 ms | n/a | n/a | 5.5 ms |
| next commit | **2.2 ms** | 14 ms | n/a | n/a | 6.2 ms |
| after holding j | **1.9 ms** | 12 ms | n/a | n/a | 3.6 ms |
| peak memory, just opened | 35 MB | 67 MB | 32 MB | 41 MB | **16 MB** |
| peak memory, browsing commits | **37 MB** | 77 MB | n/a | n/a | 66 MB |
| CPU time, just opened | 59 ms | 1545 ms | 55 ms | 48 ms | **33 ms** |
| CPU time, browsing commits | **148 ms** | 2497 ms | n/a | n/a | 4849 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.15 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **15 ms** | 34 ms | 19 ms | 28 ms | **15 ms** |
| opens: diff | **15 ms** | 38 ms | 20 ms | n/a | n/a |
| opens: commits | **15 ms** | 55 ms | n/a | 28 ms | n/a |
| first commit | **1.9 ms** | 6.0 ms | n/a | n/a | 2.5 ms |
| next commit | **2.0 ms** | 4.9 ms | n/a | n/a | 2.4 ms |
| after holding j | **1.8 ms** | 4.9 ms | n/a | n/a | 2.3 ms |
| peak memory, just opened | 21 MB | 29 MB | 16 MB | 15 MB | **6.9 MB** |
| peak memory, browsing commits | 23 MB | 31 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 52 ms | 210 ms | 30 ms | 33 ms | **15 ms** |
| CPU time, browsing commits | **137 ms** | 685 ms | n/a | n/a | 286 ms |

Program size: meowgit 18.8 MB, lazygit 21.9 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.15 (c405eaf) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.2 ms | 1.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.0 ms | 1.8 ms | 34 MB | 37 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
