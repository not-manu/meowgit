### Benchmark results

2026-12-24, commit a5795b8, on Linux, AMD EPYC 7763 64-Core Processor, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.16 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **25 ms** | 79 ms | 45 ms | 40 ms | 34 ms |
| opens: diff | **25 ms** | 89 ms | 51 ms | n/a | n/a |
| opens: commits | **27 ms** | 134 ms | n/a | 40 ms | n/a |
| first commit | **2.5 ms** | 25 ms | n/a | n/a | 7.6 ms |
| next commit | **2.4 ms** | 17 ms | n/a | n/a | 7.2 ms |
| after holding j | **2.1 ms** | 16 ms | n/a | n/a | 7.9 ms |
| peak memory, just opened | 35 MB | 67 MB | 33 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **37 MB** | 77 MB | n/a | n/a | 54 MB |
| CPU time, just opened | 96 ms | 2420 ms | 85 ms | 79 ms | **48 ms** |
| CPU time, browsing commits | **215 ms** | 3837 ms | n/a | n/a | 5004 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.16 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | 23 ms | 50 ms | 29 ms | 37 ms | **21 ms** |
| opens: diff | **23 ms** | 56 ms | 31 ms | n/a | n/a |
| opens: commits | **24 ms** | 82 ms | n/a | 37 ms | n/a |
| first commit | **2.2 ms** | 7.3 ms | n/a | n/a | 3.3 ms |
| next commit | **2.2 ms** | 6.2 ms | n/a | n/a | 3.0 ms |
| after holding j | **2.1 ms** | 5.8 ms | n/a | n/a | 2.6 ms |
| peak memory, just opened | 22 MB | 29 MB | 16 MB | 15 MB | **6.8 MB** |
| peak memory, browsing commits | 23 MB | 31 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 83 ms | 300 ms | 46 ms | 49 ms | **21 ms** |
| CPU time, browsing commits | **187 ms** | 952 ms | n/a | n/a | 444 ms |

Program size: meowgit 18.8 MB, lazygit 21.9 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.16 (a5795b8) | 25 ms | 25 ms | 27 ms | 2.5 ms | 2.4 ms | 2.1 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.2 ms | 1.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.0 ms | 1.8 ms | 34 MB | 37 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
