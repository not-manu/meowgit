### Benchmark results

2027-01-01, commit 68aa1a3, on Linux, AMD EPYC 9V74 80-Core Processor, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.23 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **22 ms** | 64 ms | 37 ms | 36 ms | 32 ms |
| opens: diff | **22 ms** | 77 ms | 43 ms | n/a | n/a |
| opens: commits | **23 ms** | 113 ms | n/a | 36 ms | n/a |
| first commit | **2.1 ms** | 19 ms | n/a | n/a | 7.3 ms |
| next commit | **2.1 ms** | 15 ms | n/a | n/a | 6.8 ms |
| after holding j | **2.0 ms** | 15 ms | n/a | n/a | 5.9 ms |
| peak memory, just opened | 35 MB | 67 MB | 32 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **37 MB** | 80 MB | n/a | n/a | 66 MB |
| CPU time, just opened | 80 ms | 1914 ms | 71 ms | 73 ms | **45 ms** |
| CPU time, browsing commits | **184 ms** | 3229 ms | n/a | n/a | 5640 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.23 | lazygit 0.69.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **18 ms** | 42 ms | 24 ms | 32 ms | 19 ms |
| opens: diff | **18 ms** | 51 ms | 26 ms | n/a | n/a |
| opens: commits | **20 ms** | 72 ms | n/a | 32 ms | n/a |
| first commit | **2.0 ms** | 6.0 ms | n/a | n/a | 2.9 ms |
| next commit | **1.9 ms** | 5.9 ms | n/a | n/a | 2.7 ms |
| after holding j | **1.9 ms** | 5.8 ms | n/a | n/a | 2.7 ms |
| peak memory, just opened | 21 MB | 29 MB | 16 MB | 15 MB | **6.9 MB** |
| peak memory, browsing commits | 23 MB | 33 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 62 ms | 252 ms | 37 ms | 42 ms | **19 ms** |
| CPU time, browsing commits | **160 ms** | 865 ms | n/a | n/a | 404 ms |

Program size: meowgit 19.0 MB, lazygit 23.0 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2027-01-01 | 0.3.23 (68aa1a3) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.1 ms | 2.0 ms | 35 MB | 37 MB |
| 2026-12-31 | 0.3.22 (bb074a7) | 17 ms | 17 ms | 18 ms | 2.2 ms | 2.2 ms | 2.1 ms | 34 MB | 37 MB |
| 2026-12-28 | 0.3.21 (5f6dcd2) | 22 ms | 22 ms | 23 ms | 2.1 ms | 2.1 ms | 2.1 ms | 35 MB | 37 MB |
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
| 2027-01-01 | 0.3.23 (68aa1a3) | 18 ms | 18 ms | 20 ms | 2.0 ms | 1.9 ms | 1.9 ms | 21 MB | 23 MB |
| 2026-12-31 | 0.3.22 (bb074a7) | 15 ms | 15 ms | 16 ms | 2.0 ms | 2.0 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-28 | 0.3.21 (5f6dcd2) | 18 ms | 18 ms | 19 ms | 2.0 ms | 1.9 ms | 1.9 ms | 22 MB | 23 MB |
| 2026-12-27 | 0.3.21 (5f6dcd2) | 14 ms | 14 ms | 15 ms | 2.0 ms | 2.0 ms | 1.9 ms | 22 MB | 23 MB |
| 2026-12-25 | 0.3.20 (274d1cb) | 24 ms | 24 ms | 25 ms | 2.3 ms | 2.3 ms | 2.3 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.19 (a972039) | 23 ms | 23 ms | 24 ms | 2.4 ms | 2.3 ms | 2.2 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.18 (f7626d0) | 21 ms | 21 ms | 23 ms | 2.6 ms | 2.4 ms | 2.8 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.17 (af730d0) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.16 (a5795b8) | 23 ms | 23 ms | 24 ms | 2.2 ms | 2.2 ms | 2.1 ms | 22 MB | 23 MB |
| 2026-12-24 | 0.3.15 (c405eaf) | 15 ms | 15 ms | 15 ms | 1.9 ms | 2.0 ms | 1.8 ms | 21 MB | 23 MB |
| 2026-12-24 | 0.3.14 (e221ed9) | 17 ms | 17 ms | 19 ms | 1.9 ms | 1.9 ms | 1.7 ms | 21 MB | 23 MB |
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
