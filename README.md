### Benchmark results

2026-12-24, commit f7626d0, on Linux, Intel(R) Xeon(R) Platinum 8370C CPU @ 2.80GHz, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.18 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **23 ms** | 74 ms | 41 ms | 36 ms | 32 ms |
| opens: diff | **23 ms** | 87 ms | 47 ms | n/a | n/a |
| opens: commits | **24 ms** | 126 ms | n/a | 36 ms | n/a |
| first commit | **2.6 ms** | 24 ms | n/a | n/a | 6.3 ms |
| next commit | **2.7 ms** | 18 ms | n/a | n/a | 6.7 ms |
| after holding j | **2.9 ms** | 18 ms | n/a | n/a | 6.2 ms |
| peak memory, just opened | 35 MB | 67 MB | 32 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **37 MB** | 78 MB | n/a | n/a | 58 MB |
| CPU time, just opened | 91 ms | 2250 ms | 78 ms | 68 ms | **45 ms** |
| CPU time, browsing commits | **226 ms** | 3782 ms | n/a | n/a | 4941 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.18 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | 21 ms | 47 ms | 28 ms | 37 ms | **20 ms** |
| opens: diff | **21 ms** | 54 ms | 30 ms | n/a | n/a |
| opens: commits | **23 ms** | 81 ms | n/a | 37 ms | n/a |
| first commit | **2.6 ms** | 7.3 ms | n/a | n/a | 3.0 ms |
| next commit | **2.4 ms** | 6.7 ms | n/a | n/a | 2.8 ms |
| after holding j | 2.8 ms | 6.0 ms | n/a | n/a | **2.7 ms** |
| peak memory, just opened | 22 MB | 29 MB | 16 MB | 15 MB | **7.0 MB** |
| peak memory, browsing commits | 23 MB | 31 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 74 ms | 322 ms | 43 ms | 45 ms | **20 ms** |
| CPU time, browsing commits | **204 ms** | 970 ms | n/a | n/a | 414 ms |

Program size: meowgit 18.8 MB, lazygit 21.9 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.18 (f7626d0) | 23 ms | 23 ms | 24 ms | 2.6 ms | 2.7 ms | 2.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 21 ms | 21 ms | 22 ms | 2.1 ms | 2.0 ms | 1.8 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 25 ms | 25 ms | 27 ms | 2.5 ms | 2.4 ms | 2.1 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 17 ms | 17 ms | 18 ms | 2.1 ms | 2.2 ms | 1.9 ms | 35 MB | 37 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.0 ms | 1.8 ms | 34 MB | 37 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-24 | 0.3.18 (f7626d0) | 21 ms | 21 ms | 23 ms | 2.6 ms | 2.4 ms | 2.8 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
