### Benchmark results

2026-12-25, commit 274d1cb, on Linux, AMD EPYC 7763 64-Core Processor, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.20 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **28 ms** | 86 ms | 46 ms | 42 ms | 37 ms |
| opens: diff | **28 ms** | 98 ms | 53 ms | n/a | n/a |
| opens: commits | **29 ms** | 142 ms | n/a | 42 ms | n/a |
| first commit | **2.5 ms** | 25 ms | n/a | n/a | 6.2 ms |
| next commit | **2.5 ms** | 19 ms | n/a | n/a | 8.1 ms |
| after holding j | **2.5 ms** | 19 ms | n/a | n/a | 10 ms |
| peak memory, just opened | 35 MB | 67 MB | 32 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **37 MB** | 81 MB | n/a | n/a | 53 MB |
| CPU time, just opened | 97 ms | 2483 ms | 87 ms | 83 ms | **51 ms** |
| CPU time, browsing commits | **222 ms** | 4342 ms | n/a | n/a | 5072 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.20 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | 24 ms | 54 ms | 31 ms | 39 ms | **23 ms** |
| opens: diff | **24 ms** | 61 ms | 33 ms | n/a | n/a |
| opens: commits | **25 ms** | 92 ms | n/a | 39 ms | n/a |
| first commit | **2.3 ms** | 8.0 ms | n/a | n/a | 3.5 ms |
| next commit | **2.3 ms** | 7.2 ms | n/a | n/a | 3.2 ms |
| after holding j | **2.3 ms** | 6.7 ms | n/a | n/a | 3.1 ms |
| peak memory, just opened | 22 MB | 29 MB | 16 MB | 15 MB | **6.8 MB** |
| peak memory, browsing commits | 23 MB | 33 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 79 ms | 304 ms | 47 ms | 49 ms | **22 ms** |
| CPU time, browsing commits | **195 ms** | 1105 ms | n/a | n/a | 482 ms |

Program size: meowgit 18.8 MB, lazygit 23.0 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-25 | 0.3.20 (274d1cb) | 28 ms | 28 ms | 29 ms | 2.5 ms | 2.5 ms | 2.5 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.19 (a972039) | 27 ms | 27 ms | 28 ms | 2.7 ms | 2.5 ms | 2.5 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.18 (f7626d0) | 23 ms | 23 ms | 24 ms | 2.6 ms | 2.7 ms | 2.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 21 ms | 21 ms | 22 ms | 2.1 ms | 2.0 ms | 1.8 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 25 ms | 25 ms | 27 ms | 2.5 ms | 2.4 ms | 2.1 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.2 ms | 1.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.0 ms | 1.8 ms | 34 MB | 37 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-25 | 0.3.20 (274d1cb) | 24 ms | 24 ms | 25 ms | 2.3 ms | 2.3 ms | 2.3 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.19 (a972039) | 23 ms | 23 ms | 24 ms | 2.4 ms | 2.3 ms | 2.2 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.18 (f7626d0) | 21 ms | 21 ms | 23 ms | 2.6 ms | 2.4 ms | 2.8 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
