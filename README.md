### Benchmark results

2026-12-21, commit cbf6e4e, on Linux, Intel(R) Xeon(R) 6973P-C, 4 cores.

[How it's measured](https://github.com/not-manu/meowgit/blob/main/bench/README.md)

#### git repo, 77,403 commits

|  | meowgit 0.3.13 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | **20 ms** | 57 ms | 33 ms | 31 ms | 26 ms |
| opens: diff | **20 ms** | 67 ms | 37 ms | n/a | n/a |
| opens: commits | **21 ms** | 99 ms | n/a | 31 ms | n/a |
| first commit | 25 ms | 19 ms | n/a | n/a | **5.2 ms** |
| next commit | **2.2 ms** | 15 ms | n/a | n/a | 6.8 ms |
| after holding j | **1.8 ms** | 14 ms | n/a | n/a | 3.9 ms |
| peak memory, just opened | 35 MB | 67 MB | 33 MB | 41 MB | **15 MB** |
| peak memory, browsing commits | **35 MB** | 80 MB | n/a | n/a | 66 MB |
| CPU time, just opened | 44 ms | 1969 ms | 63 ms | 55 ms | **35 ms** |
| CPU time, browsing commits | **156 ms** | 3024 ms | n/a | n/a | 5336 ms |

#### ratatui repo, 2,145 commits

|  | meowgit 0.3.13 | lazygit 0.68.0 | gitui 0.28.1 | gitu 0.44.0 | tig 2.6.1 |
|---|--:|--:|--:|--:|--:|
| opens: changed files | 18 ms | 38 ms | 22 ms | 31 ms | **16 ms** |
| opens: diff | **18 ms** | 43 ms | 24 ms | n/a | n/a |
| opens: commits | **19 ms** | 64 ms | n/a | 31 ms | n/a |
| first commit | 24 ms | 6.2 ms | n/a | n/a | **2.7 ms** |
| next commit | **2.0 ms** | 5.5 ms | n/a | n/a | 2.5 ms |
| after holding j | **1.6 ms** | 4.5 ms | n/a | n/a | 1.9 ms |
| peak memory, just opened | 16 MB | 28 MB | 16 MB | 15 MB | **6.9 MB** |
| peak memory, browsing commits | 21 MB | 31 MB | n/a | n/a | **10 MB** |
| CPU time, just opened | 32 ms | 222 ms | 35 ms | 37 ms | **17 ms** |
| CPU time, browsing commits | **137 ms** | 742 ms | n/a | n/a | 324 ms |

Program size: meowgit 18.0 MB, lazygit 21.9 MB, gitui 14.9 MB, gitu 46.6 MB, tig 0.8 MB.


### meowgit over time

Runs can land on different machines, so small changes are noise.

#### git

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-21 | 0.3.13 (cbf6e4e) | 20 ms | 20 ms | 21 ms | 25 ms | 2.2 ms | 1.8 ms | 35 MB | 35 MB |

#### ratatui

|  | version | opens: changed files | opens: diff | opens: commits | first commit | next commit | after holding j | peak memory, just opened | peak memory, browsing commits |
|---|---|--:|--:|--:|--:|--:|--:|--:|--:|
| 2026-12-21 | 0.3.13 (cbf6e4e) | 18 ms | 18 ms | 19 ms | 24 ms | 2.0 ms | 1.6 ms | 16 MB | 21 MB |
