# Large-map scaling results

- Environment: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz, 4 cores, Linux-7.0.0-44-generic-x86_64-with-glibc2.43
- Compiler: `cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0`; vice compiler: `/home/malachi/vice-worktrees/maintainability-restructure/build/vice`
- Input: insert then look up N distinct string keys in the builtin Map; output validated against C
- Method: perf_counter wall median (5 runs); warm binaries

| Map size | Vice (s) | C (s) | Vice/C |
|---:|---:|---:|---:|
| 250 | 0.0013 | 0.0012 | 1.07x |
| 500 | 0.0020 | 0.0021 | 0.99x |
| 1000 | 0.0052 | 0.0053 | 0.99x |
| 2000 | 0.0157 | 0.0163 | 0.96x |

The builtin Map scans entries linearly, matching the C baseline's
comparison algorithm. Ratios show scaling overhead rather than an
absolute performance target.
