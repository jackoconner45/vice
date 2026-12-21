# One worktree per task

Keep the primary checkout on local `main` for integration. Use a separate
worktree for every change, including solo work. Read-only inspection can
happen anywhere. The helper uses Bash, Git and util-linux `flock` on Linux.
Run commands from a checkout root.

## Start or resume

```sh
scripts/task list
task_dir=$(scripts/task start map-growth) && cd "$task_dir"
git status -sb
```

This creates branch `agent/map-growth` from committed local `main` in
`../vice-worktrees/map-growth` for a checkout named `vice`. Use a unique
lowercase name with digits or hyphens. To resume, enter the path shown by
`scripts/task list`. Each agent should own one task directory. Give a new
agent the absolute path and make sure subsequent commands run there.

Start independent tasks from the same primary checkout. Uncommitted files
stay with their original owner. Coordinate shared interfaces and integrate
a prerequisite before starting dependent work.

## Build and validate

```sh
scripts/task build
scripts/task run build/vice run hello.vc
scripts/task run build/vice test tests/stdlib/test_suite.vc
scripts/task test
scripts/task run bash scripts/compile_budget.sh --check
```

`build` produces build/vice. Rebuild after compiler edits. `test` runs the
bootstrap, formatting, conformance and differential gate from source. Use
`run` for a single command and its arguments. Choose checks per AGENTS.md.
Run timing comparisons without competing workloads.

These commands use local target/, build/ and libs/ and serialize runs within
one worktree. Bubblewrap gives each command a private /tmp when available.
Save outputs under build/ to keep them. This isolates temporary files only.
When Bubblewrap cannot run or the checkout is under /tmp, a shared lock
serializes wrapped runs across this repository. Direct compiler and script
invocations bypass the lock. Avoid running them concurrently. Do not nest
task build, test or run commands.

## Review and integrate

In the task worktree, stage only relevant files, inspect the staged diff and
commit the work. Review the complete task before handing it to the integrator.

```sh
git status --short
git diff --cached --check
git diff --cached
git commit -m "Grow maps without changing iteration order"
git diff main...HEAD
```

If main advanced, run `git merge --no-edit main` in the task worktree,
resolve conflicts there and repeat affected checks. Use `git merge --abort`
to abandon an unresolved merge started from a clean task.

Once the task is tested and its owner is finished, integrate from the primary
checkout. Keep tracked files clean. Each merge creates a rollback point.

```sh
scripts/task merge map-growth
git log -1 --oneline
```

Repeat affected checks on the merged revision in a fresh verification worktree
created with `scripts/task start verify-map-growth`. A verification worktree
with no changes can be removed immediately after the checks. From main, remove
finished worktrees after saving any needed outputs from build/, target/ and
bench/bin/. Removal discards those directories and refuses other ignored files.

```sh
scripts/task remove verify-map-growth
scripts/task remove map-growth
```

Removal requires a clean task whose commits are already on main. To pause
unmerged work, leave the branch and worktree intact. Avoid forced cleanup,
shared stashes and history rewrites. The helper never pushes.

## Roll back a merged task

Find the original merge on main with `git log --first-parent --merges --oneline`.
Create a new task, then run `git revert -m 1 MERGE_SHA` there with the recorded
merge ID. Review and test the result, then integrate the rollback like any
other task. This preserves later history. Resolve any dependencies on the
reverted behavior before merging.

Run `bash tests/worktrees.sh` to exercise the helper in a disposable repository.
