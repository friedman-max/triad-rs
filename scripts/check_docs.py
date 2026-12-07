#!/usr/bin/env python3
"""Docs checks that need no Docker, database or AWS.

1. Relative Markdown links (files and #anchors) resolve.
2. Every ```console block in CONSOLE_DOCS whose first line starts with `$ ` is re-run and its
   output must match exactly (so documented CLI output stays real). A non-zero exit status
   must be shown as a final `[exit N]` line.
   `cargo triad ...` commands run the freshly built `cargo-triad` from this checkout. A line
   `<!-- check-cwd: PATH -->` right before a block sets the working directory (relative to the
   repo root); `@my-app` means a project scaffolded by `cargo triad new my-app` (path source);
   `@my-web` the same with `--with web`;
   `@tmp` means a fresh empty directory outside the repository (for `cargo triad new` itself).
3. Plugin manifests parse; every skill/command has frontmatter and is listed in docs/skills.md.

Usage: scripts/check_docs.py [--update-cli]   (--update-cli rewrites the console blocks)
"""
import pathlib
import re
import json
import os
import shutil
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
SKIP_DIRS = {"target", ".git", ".terraform", "research", "node_modules"}
CONSOLE_DOCS = ["docs/cli.md", "docs/quickstart.md", "docs/tutorial.md", "docs/unreleased.md"]
LINK = re.compile(r"(?<!!)\[[^\]]*\]\(([^)\s]+)\)")


def markdown_files():
    for path in ROOT.rglob("*.md"):
        if not any(part in SKIP_DIRS for part in path.relative_to(ROOT).parts):
            yield path


def slug(heading):
    text = heading.strip().lower()
    text = re.sub(r"[`*_]", "", text)
    text = re.sub(r"[^\w\- ]", "", text)
    return text.replace(" ", "-")


def anchors(path, cache={}):
    if path not in cache:
        seen = {}
        result = set()
        in_code = False
        for line in path.read_text().splitlines():
            if line.startswith("```"):
                in_code = not in_code
            if in_code:
                continue
            m = re.match(r"^#{1,6}\s+(.*)$", line)
            if m:
                s = slug(m.group(1))
                n = seen.get(s, 0)
                seen[s] = n + 1
                result.add(s if n == 0 else f"{s}-{n}")
        cache[path] = result
    return cache[path]


def check_links():
    errors = []
    for md in markdown_files():
        in_code = False
        for number, line in enumerate(md.read_text().splitlines(), 1):
            if line.startswith("```"):
                in_code = not in_code
            if in_code:
                continue
            for target in LINK.findall(line):
                if re.match(r"^[a-z]+:", target):
                    continue  # http(s), mailto: external links are not checked offline
                file_part, _, anchor = target.partition("#")
                dest = md if not file_part else (md.parent / file_part).resolve()
                if not dest.exists():
                    errors.append(f"{md.relative_to(ROOT)}:{number}: missing {target}")
                elif anchor and dest.suffix == ".md" and anchor not in anchors(dest):
                    errors.append(f"{md.relative_to(ROOT)}:{number}: no anchor #{anchor} in {file_part or md.name}")
    return errors


_CARGO_TRIAD = {}
_SCAFFOLD = {}
CWD_DIRECTIVE = re.compile(r"<!-- check-cwd: (\S+) -->\n$")
# `cargo triad` is run as the cargo-triad built from this checkout, never an installed one.
SHIM = 'cargo() { if [ "${1:-}" = triad ]; then shift; "$CARGO_TRIAD" triad "$@"; else command cargo "$@"; fi; }; '


def cargo_triad():
    if "bin" not in _CARGO_TRIAD:
        build = subprocess.run(["cargo", "build", "-q", "-p", "cargo-triad", "--message-format=json"],
                               cwd=ROOT, check=True, capture_output=True, text=True)
        for line in build.stdout.splitlines():
            try:
                message = json.loads(line)
            except ValueError:
                continue
            if message.get("reason") == "compiler-artifact" and message.get("executable") \
                    and message["target"]["name"] == "cargo-triad":
                _CARGO_TRIAD["bin"] = message["executable"]
        if "bin" not in _CARGO_TRIAD:  # fully cached builds still report the artifact; be explicit if not
            raise SystemExit("could not locate the cargo-triad executable from cargo's output")
    return _CARGO_TRIAD["bin"]


def scaffold_my_app(name="my-app", extra=()):
    """A fresh `cargo triad new NAME`, created once per run in a temp dir outside the repo."""
    if name not in _SCAFFOLD:
        tmp = tempfile.mkdtemp(prefix="triad-docs-")
        subprocess.run([cargo_triad(), "triad", "new", name, *extra, "--path-to-triad", str(ROOT)],
                       cwd=tmp, check=True, capture_output=True)
        _SCAFFOLD[name] = pathlib.Path(tmp) / name
    return _SCAFFOLD[name]


def check_console(rel, update):
    path = ROOT / rel
    text = path.read_text()
    blocks = list(re.finditer(r"```console\n(.*?)```", text, re.S))
    errors, new_text, last = [], [], 0
    for block in blocks:
        body = block.group(1)
        first = body.splitlines()[0] if body else ""
        if not first.startswith("$ "):
            continue
        command = first[2:]
        cwd = ROOT
        directive = CWD_DIRECTIVE.search(text[:block.start()])
        if directive:
            where = directive.group(1)
            if where == "@my-app":
                cwd = scaffold_my_app()
            elif where == "@my-web":
                cwd = scaffold_my_app("my-web", ("--with", "web"))
            elif where == "@tmp":
                cwd = tempfile.mkdtemp(prefix="triad-docs-new-")
            else:
                cwd = ROOT / where
        env = dict(os.environ)
        if "cargo triad" in command:
            env["CARGO_TRIAD"] = cargo_triad()
        run = subprocess.run(["bash", "-c", SHIM + "{ " + command + "; } 2>&1"], cwd=cwd, env=env,
                             capture_output=True, text=True)
        actual = f"$ {command}\n{run.stdout}"
        if not actual.endswith("\n"):
            actual += "\n"
        if run.returncode != 0:
            actual += f"[exit {run.returncode}]\n"
        if actual != body:
            errors.append(f"{rel}: output of `{command}` changed:\n--- documented\n{body}--- actual\n{actual}")
        new_text.append(text[last:block.start(1)] + actual)
        last = block.end(1)
    if update:
        path.write_text("".join(new_text) + text[last:])
        return []
    return errors


def check_cli(update):
    errors = []
    for rel in CONSOLE_DOCS:
        errors += check_console(rel, update)
    return errors


def frontmatter(path):
    text = path.read_text()
    if not text.startswith("---\n"):
        return None
    end = text.find("\n---\n", 4)
    if end < 0:
        return None
    fields = {}
    for line in text[4:end].splitlines():
        key, sep, value = line.partition(":")
        if sep:
            fields[key.strip()] = value.strip()
    return fields


def check_plugin():
    errors = []
    for manifest in [ROOT / ".claude-plugin" / "marketplace.json", ROOT / "plugin" / ".claude-plugin" / "plugin.json"]:
        try:
            json.loads(manifest.read_text())
        except Exception as e:  # noqa: BLE001
            errors.append(f"{manifest.relative_to(ROOT)}: invalid JSON: {e}")
    listing = (ROOT / "docs" / "skills.md").read_text()
    for skill in sorted((ROOT / "plugin" / "skills").glob("*/SKILL.md")):
        name = skill.parent.name
        fm = frontmatter(skill)
        if not fm or fm.get("name") != name or len(fm.get("description", "")) < 40:
            errors.append(f"{skill.relative_to(ROOT)}: frontmatter needs name: {name} and a description with triggers")
        if f"`{name}`" not in listing:
            errors.append(f"docs/skills.md does not list skill `{name}`")
    for command in sorted((ROOT / "plugin" / "commands").glob("*.md")):
        fm = frontmatter(command)
        if not fm or not fm.get("description"):
            errors.append(f"{command.relative_to(ROOT)}: frontmatter needs a description")
        if f"/triad-rs:{command.stem}" not in listing:
            errors.append(f"docs/skills.md does not list command /triad-rs:{command.stem}")
    return errors


def main():
    update = "--update-cli" in sys.argv
    try:
        errors = check_links() + check_cli(update) + check_plugin()
    finally:
        for project in _SCAFFOLD.values():
            shutil.rmtree(project.parent, ignore_errors=True)
    for e in errors:
        print(e, file=sys.stderr)
    if errors:
        print(f"{len(errors)} docs problem(s)", file=sys.stderr)
        return 1
    print("docs: links OK, CLI output matches, plugin manifests and skills OK")
    return 0


if __name__ == "__main__":
    sys.exit(main())
