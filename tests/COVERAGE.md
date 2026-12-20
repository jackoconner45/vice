# Stage1 parity coverage map

All 50 active Rust stage0 tests (`tests/lang.rs`, `tests/cli.rs`, `tests/golden.rs`)
are covered by compiler-independent cases that run against stage1 (`conformance.sh`)
and are compared with frozen stage0 (`differential_test.sh`). The Rust test files
remain as frozen-stage0 history and are not part of the active gate.

## `tests/lang.rs` (32)

| Rust test | Stage1 coverage |
|---|---|
| `hello` | `tests/golden/pass/hello.vc` |
| `recursion_and_if` | `tests/golden/pass/lang_core.vc` |
| `while_loop_and_var` | `tests/golden/pass/lang_core.vc` |
| `precedence_and_scalars` | `tests/golden/pass/lang_core.vc`, `tests/golden/pass/arith.vc` |
| `else_if_else` | `tests/golden/pass/lang_core.vc` |
| `rejects_assign_to_let` | `tests/golden/errors/assign_to_let.vc` (`E0302`) |
| `rejects_type_mismatch` | `errors/type_error.vc` (`E0204`), `errors/while_condition.vc` (`E0305`), `errors/json_snapshot.vc` (`E0401`) |
| `rejects_undefined_names` | `errors/json_snapshot.vc` (`E0201`), `errors/multiple_errors.vc` (`E0202`) |
| `rejects_missing_return` | `tests/golden/errors/missing_return.vc` (`E0104`) |
| `rejects_missing_main_and_syntax_errors` | `errors/missing_main.vc` (`E0102`), `errors/missing_brace.vc` / `errors/parse_recovery.vc` / `errors/top_level_recovery.vc` (`E0010`) |
| `runtime_division_by_zero` | `tests/golden/check_ok/div_zero.vc` + `.code` (`E0601`) |
| `functions_with_mixed_types_and_native_calls` | `tests/golden/pass/lang_core.vc` |
| `string_rc_paths` | `tests/golden/pass/string_rc_paths.vc` |
| `string_rc_early_returns` | `tests/golden/pass/string_rc_early_returns.vc` |
| `string_rc_loop_allocations` | `tests/golden/pass/string_rc_loop_allocations.vc` |
| `string_rc_branch_drops_and_repeated_reads` | `tests/golden/pass/string_rc_branch_drops.vc` |
| `string_rc_loop_reassignment_and_early_return` | `tests/golden/pass/string_rc_loop_reassign.vc` |
| `string_rc_calls_with_duplicate_args` | `tests/golden/pass/string_rc_duplicate_args.vc` |
| `v02_golden_example_with_modules` | `examples/v02_syntax.vc` + `examples/util.vc`, `tests/golden/modules/ok/main.vc` |
| `v02_structs_enums_and_match` | `tests/golden/pass/v02_structs_enums_match.vc`, `errors/v02_non_exhaustive.vc` (`E0307`) |
| `v02_option_result_and_try` | `tests/golden/pass/v02_option_result_try.vc`, `errors/try_non_result.vc` / `errors/try_err_type.vc` (`E0410`) |
| `v02_collections_cow_and_checked_indexing` | `pass/v02_collections_cow_index.vc`, `check_ok/index_oob.vc` + `.code` (`E0701`), `errors/v02_map_key.vc` (`E0111`), `errors/push_let.vc` (`E0302`) |
| `v02_strings_and_conversions` | `pass/v02_strings_conversions.vc`, `check_ok/slice_bounds.vc` (`E0702`), `check_ok/assert_false.vc` (`E0703`) |
| `v02_file_io_stdlib` | `tests/golden/pass/v02_file_io.vc` |
| `v02_modules_imports_and_errors` | `tests/golden/modules/ok/main.vc`; `modules/cycle/cyc.vc` (`E0121`), `modules/missing/missing.vc` (`E0120`), `modules/badname/badname.vc` (`E0123`) |
| `v03_owned_aggregate_cow_and_early_returns` | `tests/golden/pass/v03_owned_aggregate_cow.vc` |
| `v03_run_process_captures_streams_and_errors` | `tests/golden/pass/v03_run_process.vc` |
| `v04_generics_monomorphization_and_expected_inference` | `pass/v04_generics_mono.vc`, `pass/v04_dead_generic_unchecked.vc`, `cli/reach_test.vc` |
| `v04_traits_impls_and_bounds` | `pass/v04_traits_impls.vc`; `errors/trait_bound_missing.vc` (`E0902`), `errors/trait_call_no_impl.vc` (`E0907`), `errors/trait_missing_method.vc` (`E0905`), `errors/trait_method_mismatch.vc` (`E0906`), `errors/trait_dup_impl.vc` (`E0903`) |
| `v04_closures_capture_calls_and_generic_fn_values` | `pass/v04_closures.vc`; `errors/closure_capture_mut.vc` (`E0302`), `errors/closure_eq.vc` (`E0409`) |
| `v04_diagnostics_warnings_labels_and_fixits` | `warnings/unreachable.vc` + `.json` (`E0313`), `errors/missing_semi_fixit.vc` + `.json` (fixits/`col:22`), `errors/duplicate_main_labels.vc` + `.json` (labels/`E0101`) |
| `v06_pool_reuse_tagless_enums_and_borrowed_builtins` | `tests/golden/pass/v06_pool_tagless_enums.vc` |

## `tests/cli.rs` (15)

| Rust test | Stage1 coverage |
|---|---|
| `version_flag` | `conformance.sh` `--version`; `differential_test.sh` compare |
| `usage_errors_exit_2` | `conformance.sh` usage loop; differential compare (`""`, `nope`, `run`, `check a b`) |
| `missing_file_exits_2` | `conformance.sh` missing-file check; differential can't-read/exit-2 contract |
| `check_is_silent_and_does_not_run_main` | `tests/golden/check_ok/no_run.vc` loops in both scripts |
| `check_type_error_exits_1_with_diag_on_stderr` | `errors/*.vc` codes/JSON loops; `conformance.sh` single-line `--json` `E0201` check |
| `json_diagnostics_leave_runtime_stdout_untouched` | `conformance.sh` `rt.vc` `--json run`; differential `--json run tests/golden/cli/json_runtime.vc` |
| `run_prints_output` | `pass/hello.vc` / `lang_core.vc` run loops |
| `build_produces_working_native_executable` | `conformance.sh` build/run; differential `compare_build_run` |
| `fmt_is_idempotent_and_preserves_comments` | `conformance.sh` `tests/golden/cli/fmt_comments.vc` comments/idempotence/`--check`; differential `format_pair` |
| `test_runner_discovers_tests_in_order` | `tests/golden/cli/test_order.vc` + `.stdout` in both scripts |
| `test_runner_failure_and_signature_errors` | `tests/golden/cli/test_fail.vc` (`E0703`), `test_sig.vc` (`E0106`) in both scripts |
| `reachable_roots_skip_dead_functions_and_main_under_test` | `cli/dead_roots.vc` (`nm` + run in conformance, build-run parity), `cli/reach_test.vc` in both scripts |
| `run_passes_program_args_env_and_exit_code` | `tests/golden/cli/args_env.vc` with `VICE_TEST_VAR=world hello`, exit 5 in both scripts |
| `manifest_project_build_run_check_test` | `tests/golden/manifest_project` copied/run in conformance; transcript parity in differential |
| `cli_warnings_labels_and_fixits` | warnings `.json` loop, fixit/labels `.json` error snapshots, and differential checks |

## `tests/golden.rs` (3)

| Rust test | Stage1 coverage |
|---|---|
| `golden_pass_cases` | `conformance.sh` + `differential_test.sh` loops over `tests/golden/pass/*.vc` with `.stdout` |
| `golden_error_cases` | loops over `tests/golden/errors/*.vc` with `.codes` and optional `.json` snapshots |
| `golden_check_does_not_execute_main` | loops over `tests/golden/check_ok/*.vc` check-pass + runtime-fail (+ optional `.code`) |

Notes:
- `tests/golden/check_ok/*.code` files pin the runtime error code checked via
  `vice --json run` in `conformance.sh` and compared in `differential_test.sh`.
- `tests/golden/warnings/*.json`, `errors/missing_semi_fixit.json`, and
  `errors/duplicate_main_labels.json` are exact `--json check` snapshots.
- Missing-file stderr differs in wording (stage0: Rust `io::Error` detail;
  stage1: stdlib `I/O error`); the ported contract is exit 2 + `cannot read`,
  matching the original Rust test assertion.
