# Merging pull requests

**Works today:** the rules on this page. The order and the base-branch decision are covered by [`.github/pr-hygiene.test.cjs`](../.github/pr-hygiene.test.cjs). What those words mean is in [status.md](status.md).

**Written, not yet run:** a push to `main` and the daily schedule of [`.github/workflows/pr-hygiene.yml`](../.github/workflows/pr-hygiene.yml) have not been observed on GitHub yet. The pull-request path has run ([run 47589051545](https://github.com/justhamade/triad-rs/actions/runs/47589051545)).

**Planned:** nothing on this page.

## Base is main

Open every pull request against `main`.

```sh
gh pr create --base main
```

## Stacked pull requests

A stack is allowed. The child pull request uses the parent pull request's branch as its base. Merge the parent first. As soon as that parent is on `main`, retarget the child:

```sh
gh pr edit <n> --base main
```

Then rebase the child onto `main` and force-push with `--force-with-lease`.

Merge a child only after its base is `main`, or while the parent pull request is still open. A merge into a parent branch that has already been merged does not update `main`.

That is how #47 and #50 were lost. #36 was squash-merged into `main`. #50 and then #47 were merged later into #36's branch (`claude/happy-turing-xoxq1r`). Those commits stayed on that branch. They never became ancestors of `main`.

`.github/workflows/pr-hygiene.yml` runs on each pull request. When the base is a branch other than `main`, it adds the `stacked` label and posts one warning comment (the same comment is updated, not repeated). When that base branch is the head of a pull request that is already merged or closed, the check fails and names the retarget command.

A push to `main`, the daily schedule, a manual run, a closed pull request, and the end of the `check`, `commitlint`, or `supply-chain` workflow repeat that label and comment for every open pull request whose base is not `main`. That refresh does not fail the push to `main`. Merging the parent does not push to the child, so the refresh is what replaces a comment that still says the parent is open. The failing check itself runs when the child's pull request workflow runs. The labels `stacked` and `needs-rebase` have to exist already:

```sh
gh label create stacked --color FBCA04 --description "Base branch is not main. Retarget to main after the parent merges."
gh label create needs-rebase --color D93F0B --description "GitHub reports this pull request as CONFLICTING."
```

## Squash merges

This repository squash-merges. GitHub adds one new commit on `main`. That commit's parent is the previous tip of `main`. The commits on the pull request branch stay on the branch. They are not ancestors of the squash commit, so Git does not treat the branch as already merged.

A later merge of that same branch computes its merge-base from before the squash. Paths the branch added, which the squash commit also added, show up as add/add conflicts. `Cargo.lock` and files both sides edited show up as content conflicts. Keeping `main`'s copy of an add/add path drops the work that was merged only into the old branch. Keeping the branch copy keeps that work, and any edit that landed on `main` after the squash has to be re-applied on top.

## Recovering commits

Recover the commits onto a branch whose base is `main`.

Rebase, when the parent branch still exists:

```sh
git fetch origin
git rebase --onto origin/main origin/<parent-branch> <branch>
```

`origin/<parent-branch>` is the upstream after the fetch. A local branch of that name can be behind, and the rebase would then replay the wrong commits.

Cherry-pick, when the parent branch is gone. `<first>` is the first commit that is missing from `main`, and `<last>` is the last:

```sh
git fetch origin
git switch -c <branch>-on-main origin/main
git cherry-pick <first>^..<last>
```

For an add/add path, keep the file that has the work `main` is missing. If `main` changed that same file after the squash, re-apply that change on the recovered file. Then follow the conflict checklist below and open the pull request against `main`.

## Merge order

1. Merge stack parents before their children.
2. Merge dependency and CI pull requests before features. That is Dependabot (`build(deps)` and `ci(deps)`), and other pull requests titled `build` or `ci`.
3. Otherwise merge older pull requests first.
4. After each merge to `main`, rebase the open pull requests onto `main` before merging the next one.

On every pull request, on every push to `main`, every day at 07:23 UTC, when a pull request is closed, and when `check`, `commitlint`, or `supply-chain` finishes, the workflow posts one **Merge order** comment on each open pull request and writes the same list to the job summary. The comment lists each open pull request with its base, conflict state, and CI state, in the order above. Run the workflow by hand with `workflow_dispatch` to refresh it sooner. The `needs-rebase` label still changes only on a push to `main`, on the daily schedule, and on a manual run.

## Conflicts

GitHub reports a conflicting pull request as `CONFLICTING` (`mergeable_state` `dirty`). On a push to `main`, on the daily schedule, and on a manual run, the workflow adds the `needs-rebase` label and posts one comment. It removes the label when a later check shows the pull request is no longer conflicting (`clean`, `behind`, `blocked`, or `unstable`). An unknown result leaves the label as it is.

Checklist:

1. Rebase onto the current base. For a pull request against `main`:

   ```sh
   git fetch origin
   git rebase origin/main
   ```

2. Resolve `Cargo.toml` before the lockfile when both conflict.
3. Restore `Cargo.lock` from the base, then let Cargo update only the entries the manifest no longer satisfies. `cargo generate-lockfile` and a bare `cargo update` rebuild the lockfile at the newest version of every dependency, so the restored file is thrown away. During a rebase, `--ours` means the base you are rebasing onto, so name the ref:

   ```sh
   git checkout origin/main -- Cargo.lock
   cargo metadata --format-version 1 >/dev/null
   git add Cargo.lock
   ```

   When one crate's requirement changed and that crate should move, name it: `cargo update -p <crate>`. Use the parent ref in place of `origin/main` when the base is still a stack parent (`git checkout origin/<parent-branch> -- Cargo.lock`).

4. Run the full gate. The last line is `ALL CHECKS PASSED`.

   ```sh
   scripts/check.sh
   ```

5. Run the supply-chain gate. `--locked` is a global flag and comes before `check`. Exit 0.

   ```sh
   cargo deny --locked check
   ```

6. Push the rebased commits:

   ```sh
   git push --force-with-lease
   ```
