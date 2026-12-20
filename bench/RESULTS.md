# Vice v0.6 RC gate results

- Environment: Intel(R) Core(TM) i5-6500T CPU @ 2.50GHz, 4 cores, Linux-7.0.0-44-generic-x86_64-with-glibc2.43
- Compiler: `cc (Ubuntu 15.2.0-16ubuntu1) 15.2.0`
- Method: perf_counter wall median (15 runs); /usr/bin/time peak RSS median (5 runs); warm binaries
- Gate: every workload median wall time and peak RSS <= 2.0x hand-written C at `cc -O2`

| Workload | Vice wall (s) | C wall (s) | Wall ratio | Vice RSS (KB) | C RSS (KB) | RSS ratio | Result |
|---|---:|---:|---:|---:|---:|---:|---|
| `list_sum` | 0.043 | 0.064 | 0.67x | 33152 | 33016 | 1.00x | PASS |
| `string_build` | 0.027 | 0.029 | 0.94x | 10752 | 10744 | 1.00x | PASS |
| `tree_fold` | 0.087 | 0.073 | 1.20x | 42752 | 34552 | 1.24x | PASS |
| `mut_loop` | 0.103 | 0.073 | 1.43x | 9348 | 9464 | 0.99x | PASS |

Raw min/max values are in `bench/results.json`. The C baselines free their data
explicitly (libc `malloc`/`free`/`realloc`) so they are lifecycle-equivalent to Vice's
automatic RC cleanup. Peak RSS excludes shell/harness overhead because `/usr/bin/time`
measures only the child executable.
