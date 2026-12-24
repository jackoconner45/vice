# Vice v0.6 RC gate results

- Environment: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz, 4 cores, Linux-7.0.0-44-generic-x86_64-with-glibc2.43
- Compiler: `cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0`; vice compiler: `build/vice (stage1)`
- Method: perf_counter wall median (15 runs); /usr/bin/time peak RSS median (5 runs); warm binaries
- Gate: every workload median wall time and peak RSS <= 2.0x hand-written C at `cc -O2`

| Workload | Vice wall (s) | C wall (s) | Wall ratio | Vice RSS (KB) | C RSS (KB) | RSS ratio | Result |
|---|---:|---:|---:|---:|---:|---:|---|
| `list_sum` | 0.025 | 0.064 | 0.39x | 25216 | 33016 | 0.76x | PASS |
| `string_build` | 0.011 | 0.029 | 0.39x | 9076 | 10744 | 0.84x | PASS |
| `tree_fold` | 0.046 | 0.075 | 0.62x | 34688 | 34552 | 1.00x | PASS |
| `mut_loop` | 0.025 | 0.078 | 0.32x | 9204 | 9464 | 0.97x | PASS |

Raw min/max values are in [results.json](results.json). The C baselines free their data
explicitly (libc `malloc`/`free`/`realloc`) so they are lifecycle-equivalent to Vice's
automatic RC cleanup. Peak RSS excludes shell/harness overhead because `/usr/bin/time`
measures only the child executable.
