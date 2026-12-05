/** Conventional Commits for triad-rs. Used by the commitlint CI workflow and locally. */
export default {
  extends: ["@commitlint/config-conventional"],
  rules: {
    // Types: feat, fix, docs, style, refactor, perf, test, build, ci, chore, revert.
    "type-enum": [
      2,
      "always",
      [
        "feat",
        "fix",
        "docs",
        "style",
        "refactor",
        "perf",
        "test",
        "build",
        "ci",
        "chore",
        "revert",
      ],
    ],
    // Known scopes; a missing or new scope is a warning so the list can grow.
    "scope-enum": [
      1,
      "always",
      [
        "core",
        "cli",
        "runtime",
        "store-postgres",
        "http",
        "cargo-triad",
        "examples",
        "docker",
        "aws-deploy",
        "plugin",
        "docs",
        "ci",
        // Dependabot commit titles use these (`build(deps):`, `ci(deps):`).
        "deps",
        "deps-dev",
      ],
    ],
    "header-max-length": [2, "always", 100],
    "body-leading-blank": [2, "always"],
    "footer-leading-blank": [2, "always"],
  },
};
