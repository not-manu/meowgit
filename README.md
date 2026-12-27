### Benchmark results

2026-12-27, commit 5f6dcd2, on Linux, Intel(R) Xeon(R) 6975P-C, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.21 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **17 ms** | 50 ms | 27 ms | 28 ms | 23 ms |
| opens: diff | **17 ms** | 62 ms | 31 ms | n/a | n/a |
| opens: commits | **18 ms** | 89 ms | n/a | 28 ms | n/a |
| first commit | **2.1 ms** | 18 ms | n/a | n/a | 4.9 ms |
| next commit | **2.1 ms** | 15 ms | n/a | n/a | 6.1 ms |
| after holding j | **2.0 ms** | 13 ms | n/a | n/a | 3.4 ms |
| peak memory, just opened | 34 MB | 67 MB | 32 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **37 MB** | 81 MB | n/a | n/a | 66 MB |
| CPU time, just opened | 58 ms | 1554 ms | 54 ms | 48 ms | **32 ms** |
| CPU time, browsing commits | **149 ms** | 2534 ms | n/a | n/a | 4788 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.21 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **14 ms** | 35 ms | 18 ms | 27 ms | **14 ms** |
| opens: diff | **14 ms** | 39 ms | 19 ms | n/a | n/a |
| opens: commits | **15 ms** | 57 ms | n/a | 27 ms | n/a |
| first commit | **2.0 ms** | 5.9 ms | n/a | n/a | 2.4 ms |
| next commit | **2.0 ms** | 5.0 ms | n/a | n/a | 2.3 ms |
| after holding j | 1.9 ms | 4.1 ms | n/a | n/a | **1.7 ms** |
| peak memory, just opened | 22 MB | 30 MB | 16 MB | 15 MB | **6.9 MB** |
| peak memory, browsing commits | 23 MB | 33 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 51 ms | 196 ms | 30 ms | 33 ms | **15 ms** |
| CPU time, browsing commits | **130 ms** | 702 ms | n/a | n/a | 266 ms |

Program size: meowgit 18.8 MB, lazygit 23.0 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-27 | 0.3.21 (5f6dcd2) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.1 ms | 2.0 ms | 34 MB | 37 MB |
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
| 2026-12-27 | 0.3.21 (5f6dcd2) | 14 ms | 14 ms | 15 ms | 2.0 ms | 2.0 ms | 1.9 ms | 22 MB | 23 MB |
| 2026-12-25 | 0.3.20 (274d1cb) | 24 ms | 24 ms | 25 ms | 2.3 ms | 2.3 ms | 2.3 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.19 (a972039) | 23 ms | 23 ms | 24 ms | 2.4 ms | 2.3 ms | 2.2 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.18 (f7626d0) | 21 ms | 21 ms | 23 ms | 2.6 ms | 2.4 ms | 2.8 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
