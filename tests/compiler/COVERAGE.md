# Stage1 parity coverage map

All 50 active Rust stage0 tests (`tests/compiler/stage0/lang.rs`, `tests/compiler/stage0/cli.rs`, `tests/compiler/stage0/golden.rs`)
are covered by compiler-independent cases that run against stage1 (`conformance.sh`)
and are compared with frozen stage0 (`differential_test.sh`). The Rust test files
remain as frozen-stage0 history and are not part of the active gate.

## `tests/compiler/stage0/lang.rs` (32)

| Rust test | Stage1 coverage |
|---|---|
| `hello` | `tests/language/pass/hello.vc` |
| `recursion_and_if` | `tests/language/pass/lang_core.vc` |
| `while_loop_and_var` | `tests/language/pass/lang_core.vc` |
| `precedence_and_scalars` | `tests/language/pass/lang_core.vc`, `tests/language/pass/arith.vc` |
| `else_if_else` | `tests/language/pass/lang_core.vc` |
| `rejects_assign_to_let` | `tests/diagnostics/errors/assign_to_let.vc` (`E0302`) |
| `rejects_type_mismatch` | `tests/diagnostics/errors/type_error.vc` (`E0204`), `tests/diagnostics/errors/while_condition.vc` (`E0305`), `tests/diagnostics/errors/json_snapshot.vc` (`E0401`) |
| `rejects_undefined_names` | `tests/diagnostics/errors/json_snapshot.vc` (`E0201`), `tests/diagnostics/errors/multiple_errors.vc` (`E0202`) |
| `rejects_missing_return` | `tests/diagnostics/errors/missing_return.vc` (`E0104`) |
| `rejects_missing_main_and_syntax_errors` | `tests/diagnostics/errors/missing_main.vc` (`E0102`), `tests/diagnostics/errors/missing_brace.vc` / `tests/diagnostics/errors/parse_recovery.vc` / `tests/diagnostics/errors/top_level_recovery.vc` (`E0010`) |
| `runtime_division_by_zero` | `tests/runtime/check_ok/div_zero.vc` + `.code` (`E0601`) |
| `functions_with_mixed_types_and_native_calls` | `tests/language/pass/lang_core.vc` |
| `string_rc_paths` | `tests/language/pass/string_rc_paths.vc` |
| `string_rc_early_returns` | `tests/language/pass/string_rc_early_returns.vc` |
| `string_rc_loop_allocations` | `tests/language/pass/string_rc_loop_allocations.vc` |
| `string_rc_branch_drops_and_repeated_reads` | `tests/language/pass/string_rc_branch_drops.vc` |
| `string_rc_loop_reassignment_and_early_return` | `tests/language/pass/string_rc_loop_reassign.vc` |
| `string_rc_calls_with_duplicate_args` | `tests/language/pass/string_rc_duplicate_args.vc` |
| `v02_golden_example_with_modules` | `examples/v02_syntax.vc` + `examples/util.vc`, `tests/compiler/modules/ok/main.vc` |
| `v02_structs_enums_and_match` | `tests/language/pass/v02_structs_enums_match.vc`, `tests/diagnostics/errors/v02_non_exhaustive.vc` (`E0307`) |
| `v02_option_result_and_try` | `tests/language/pass/v02_option_result_try.vc`, `tests/diagnostics/errors/try_non_result.vc` / `tests/diagnostics/errors/try_err_type.vc` (`E0410`) |
| `v02_collections_cow_and_checked_indexing` | `tests/language/pass/v02_collections_cow_index.vc`, `tests/runtime/check_ok/index_oob.vc` + `.code` (`E0701`), `tests/diagnostics/errors/v02_map_key.vc` (`E0111`), `tests/diagnostics/errors/push_let.vc` (`E0302`) |
| `v02_strings_and_conversions` | `tests/language/pass/v02_strings_conversions.vc`, `tests/runtime/check_ok/slice_bounds.vc` (`E0702`), `tests/runtime/check_ok/assert_false.vc` (`E0703`) |
| `v02_file_io_stdlib` | `tests/language/pass/v02_file_io.vc` |
| `v02_modules_imports_and_errors` | `tests/compiler/modules/ok/main.vc`; `tests/compiler/modules/cycle/cyc.vc` (`E0121`), `tests/compiler/modules/missing/missing.vc` (`E0120`), `tests/compiler/modules/badname/badname.vc` (`E0123`) |
| `v03_owned_aggregate_cow_and_early_returns` | `tests/language/pass/v03_owned_aggregate_cow.vc` |
| `v03_run_process_captures_streams_and_errors` | `tests/language/pass/v03_run_process.vc` |
| `v04_generics_monomorphization_and_expected_inference` | `tests/language/pass/v04_generics_mono.vc`, `tests/language/pass/v04_dead_generic_unchecked.vc`, `cli/reach_test.vc` |
| `v04_traits_impls_and_bounds` | `tests/language/pass/v04_traits_impls.vc`; `tests/diagnostics/errors/trait_bound_missing.vc` (`E0902`), `tests/diagnostics/errors/trait_call_no_impl.vc` (`E0907`), `tests/diagnostics/errors/trait_missing_method.vc` (`E0905`), `tests/diagnostics/errors/trait_method_mismatch.vc` (`E0906`), `tests/diagnostics/errors/trait_dup_impl.vc` (`E0903`) |
| `v04_closures_capture_calls_and_generic_fn_values` | `tests/language/pass/v04_closures.vc`; `tests/diagnostics/errors/closure_capture_mut.vc` (`E0302`), `tests/diagnostics/errors/closure_eq.vc` (`E0409`) |
| `v04_diagnostics_warnings_labels_and_fixits` | `tests/diagnostics/warnings/unreachable.vc` + `.json` (`E0313`), `tests/diagnostics/errors/missing_semi_fixit.vc` + `.json` (fixits/`col:22`), `tests/diagnostics/errors/duplicate_main_labels.vc` + `.json` (labels/`E0101`) |
| `v06_pool_reuse_tagless_enums_and_borrowed_builtins` | `tests/language/pass/v06_pool_tagless_enums.vc` |

## `tests/compiler/stage0/cli.rs` (15)

| Rust test | Stage1 coverage |
|---|---|
| `version_flag` | `conformance.sh` `--version`; `differential_test.sh` compare |
| `usage_errors_exit_2` | `conformance.sh` usage loop; differential compare (`""`, `nope`, `run`, `check a b`) |
| `missing_file_exits_2` | `conformance.sh` missing-file check; differential can't-read/exit-2 contract |
| `check_is_silent_and_does_not_run_main` | `tests/runtime/check_ok/no_run.vc` loops in both scripts |
| `check_type_error_exits_1_with_diag_on_stderr` | `tests/diagnostics/errors/*.vc` codes/JSON loops; `conformance.sh` single-line `--json` `E0201` check |
| `json_diagnostics_leave_runtime_stdout_untouched` | `conformance.sh` `rt.vc` `--json run`; differential `--json run tests/compiler/cli/json_runtime.vc` |
| `run_prints_output` | `tests/language/pass/hello.vc` / `lang_core.vc` run loops |
| `build_produces_working_native_executable` | `conformance.sh` build/run; differential `compare_build_run` |
| `fmt_is_idempotent_and_preserves_comments` | `conformance.sh` `tests/compiler/cli/fmt_comments.vc` comments/idempotence/`--check`; differential `format_pair` |
| `test_runner_discovers_tests_in_order` | `tests/compiler/cli/test_order.vc` + `.stdout` in both scripts |
| `test_runner_failure_and_signature_errors` | `tests/compiler/cli/test_fail.vc` (`E0703`), `test_sig.vc` (`E0106`) in both scripts |
| `reachable_roots_skip_dead_functions_and_main_under_test` | `cli/dead_roots.vc` (`nm` + run in conformance, build-run parity), `cli/reach_test.vc` in both scripts |
| `run_passes_program_args_env_and_exit_code` | `tests/compiler/cli/args_env.vc` with `VICE_TEST_VAR=world hello`, exit 5 in both scripts |
| `manifest_project_build_run_check_test` | `tests/integration/manifest_project` copied/run in conformance; transcript parity in differential |
| `cli_warnings_labels_and_fixits` | warnings `.json` loop, fixit/labels `.json` error snapshots, and differential checks |

## `tests/compiler/stage0/golden.rs` (3)

| Rust test | Stage1 coverage |
|---|---|
| `golden_pass_cases` | `conformance.sh` + `differential_test.sh` loops over `tests/language/pass/*.vc` with `.stdout` |
| `golden_error_cases` | loops over `tests/diagnostics/errors/*.vc` with `.codes` and optional `.json` snapshots |
| `golden_check_does_not_execute_main` | loops over `tests/runtime/check_ok/*.vc` check-pass + runtime-fail (+ optional `.code`) |

Notes:
- `tests/runtime/check_ok/*.code` files pin the runtime error code checked via
  `vice --json run` in `conformance.sh` and compared in `differential_test.sh`.
- `tests/diagnostics/warnings/*.json`, `tests/diagnostics/errors/missing_semi_fixit.json`, and
  `tests/diagnostics/errors/duplicate_main_labels.json` are exact `--json check` snapshots.
- Missing-file stderr differs in wording (stage0: Rust `io::Error` detail;
  stage1: stdlib `I/O error`); the ported contract is exit 2 + `cannot read`,
  matching the original Rust test assertion.
