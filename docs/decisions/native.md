# Native output and bootstrap

**Superseded on 2026-12-19.** The tree interpreter provided early execution
but could not exercise native storage and calling conventions. The proposed
C99 target would have mapped slots to C locals and delegated code generation
to a host C compiler. [Direct native output](#direct-native-output)
replaced both paths.

## Direct native output

**Accepted.** Use one Linux x86-64 backend for builds, runs and tests.
Generating assembly directly keeps the compilation path short and avoids
a dependency on a C frontend or LLVM. The compiler owns instruction
selection, calling conventions, runtime helpers and platform assumptions.
The host supplies an assembler, linker driver and libc. See the
[native ABI](../architecture/native-abi.md) for the calling convention,
object layouts and ownership transfers.

Revisit when a supported platform needs a different target or measured
code quality justifies another backend within the
[compile budget](performance.md). Preserve native execution coverage.

## Self-hosting

**Accepted in v0.5.** Keep Rust stage0 frozen for offline bootstrap and
behavioral comparison. Develop the compiler in Vice. This keeps one
active implementation and a stable starting point, at the cost of
restricting compiler source to what the bootstrap can compile.

Require byte-identical stage1 through stage3 compiler executables and
separate parity tests. See [compiler architecture](../architecture/compiler.md)
for the scope of the comparison. Reopen the baseline only with explicit
approval under the [freeze policy](../development/self-hosting.md).
