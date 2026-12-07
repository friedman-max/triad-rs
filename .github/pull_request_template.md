## Summary

<!-- What changed, in plain words. -->

## Why

<!-- Why this change, and the context a reviewer needs. If it follows an ADR, link the file under docs/adr/. -->

## Linked issue

<!--
Use a closing keyword when this pull request finishes the issue. GitHub closes it on merge into the default branch only; the keyword is ignored otherwise.
Same repository: `Closes #N` (also `Fixes` or `Resolves`). Another repository: `Fixes owner/repo#N`.
Use `Refs #N` to mention an issue and leave it open. `Refs` is not a GitHub closing keyword.
Do not leave an example issue number here.
-->

Refs #

## How to test

<!-- Numbered steps a reviewer can copy. One command per block, and the result you expect. -->

1. Full gate, the same command as `.github/workflows/check.yml`. Postgres must be listening at that URL. Expect the last line `ALL CHECKS PASSED`.

   ```sh
   TRIAD_TEST_DATABASE_URL=postgres://triad:triad@localhost:5432/triad scripts/check.sh
   ```

   <!-- With no database, omit the variable: Postgres tests print `skipped:` and the script still ends with `ALL CHECKS PASSED`. A URL that nothing answers fails the tests. -->

2. Supply-chain gate. The pull-request job checks bans, licenses and sources. Expect exit 0.

   ```sh
   cargo deny --locked check bans licenses sources
   ```

   The thorough check, including advisories, is what runs on push to `main`. Run it before merge. Expect exit 0.

   ```sh
   cargo deny --locked check
   ```

3. Docs and examples (required when those change). Expect `DOCS CHECKS PASSED`. A tool that is not installed prints `SKIPPED`.

   ```sh
   scripts/check-docs.sh
   ```

4. Scenarios. `test` is the same gate as `check`. Expect `N scenarios, 0 failed, PASS` and exit 0. Run one of these.

   One app in this workspace (swap the package name):

   ```sh
   cargo triad -p bank-triad test
   ```

   Every app:

   ```sh
   cargo triad --workspace test
   ```

   The same binary when `cargo-triad` is not installed:

   ```sh
   cargo run -q -p bank-triad -- test
   ```

   A project from `cargo triad new`, from that project's directory (`cargo triad test` in this repository exits 2):

   ```sh
   cargo triad test
   ```

## Playwright video / screenshots (optional)

<!--
Optional. Delete this whole section when there is no UI change.
The bank-web browser suite records a video and a Playwright trace per window: `examples/bank-web/e2e/run.sh` locally (files in <tmp>/bank-web-artifacts), and the check workflow's bank-web-e2e job uploads them as the `bank-web-e2e` artifact.
To attach a recording, drag the .webm or .mp4 into this description so GitHub uploads it, or paste a link to that workflow artifact.
The CI smoke job runs examples/local-ministack/smoke.sh. It does not upload a Playwright video.
-->

## Checklist

<!-- commitlint runs on the pull request (`.github/workflows/commitlint.yml`). The check workflow runs `scripts/check.sh` with `TRIAD_TEST_DATABASE_URL`, and `scripts/check-docs.sh`. pr-hygiene labels a base other than main and fails when that base's pull request is already merged or closed (docs/merging.md). -->

- [ ] Base is main (or this is a stacked PR and docs/merging.md was followed)
- [ ] Conventional commit title (commitlint: `type(scope): summary`, at most 100 characters)
- [ ] Tests and scenarios added or updated
- [ ] Docs and the ADR updated (link `docs/adr/` when this records a decision)
- [ ] No breaking change, or a breaking change described (`BREAKING CHANGE:` footer, or `!` after the type)
- [ ] No secrets
