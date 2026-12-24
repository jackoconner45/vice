# Compute-heavy loop result

- Environment: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz, 4 cores, Linux-7.0.0-44-generic-x86_64-with-glibc2.43
- Compiler: `cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0`; vice compiler: `build/vice`
- Input: 5,000,000-iteration wrapping arithmetic recurrence; output validated against C
- Method: perf_counter wall median (15 runs); warm binaries

| Workload | Vice (s) | C (s) | Vice/C |
|---|---:|---:|---:|
| `compute_loop` | 0.0306 | 0.0276 | 1.11x |

This benchmark is tracked as a compute-throughput trend rather than in
the RC memory/lifecycle gate; the current ratio exposes the register and
instruction-selection gap to revisit with profiles.
